mod commands;
mod modals;
mod render;
mod windows;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;
use std::time::Duration;
use windows::restore_window_foreground;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::assets::{self, Icon};
use crate::history::History;
use crate::hotkey::{HotkeyEvent, HotkeyService};
use crate::instance::CliRequest;
use crate::manifest::{self, BuiltinManifests};
use crate::prefs::{CloseAction, DockSide, PanelId, PanelMode, Prefs};
use crate::settings::{SettingsTab, SettingsView};
use crate::taskbar_monitor::{MonitorConfig, TaskbarMonitor};
use crate::theme;
use crate::tray::{Tray, TrayEvent};
use crate::views::ai::{AiDockCommand, AiDockShared, AiDockSnapshot, AiDockView, AiState};
use crate::views::archive::ArchiveState;
use crate::views::clean::CleanState;
use crate::views::download::DownloadState;
use crate::views::files::{FilesState, Location};
use crate::views::image::ImageView;
use crate::views::markdown::{MarkdownState, MdMode};
use crate::views::media::MediaState;
use crate::views::notes::NotesState;
use crate::views::office::OfficeState;
use crate::views::text::TextState;

const HISTORY_PANEL_GAP: f32 = 8.0;
const AUTO_HIDE_EDGE_PX: f32 = 12.0;
const AUTO_HIDE_KEEP_PX: f32 = 10.0;
/// `--extract` 启动后等待归档视图完成首次加载的轮询次数（16ms/次）。
const CLI_EXTRACT_READY_TICKS: u8 = 20;
/// 单实例转发请求的轮询间隔（毫秒）。
const IPC_POLL_MS: u64 = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Image,
    Text,
    Markdown,
    Office,
    Archive,
    Media,
    Download,
    Files,
    Ai,
    Clean,
    Monitor,
    Notes,
    Clipboard,
    Desktop,
    Recommend,
}

impl Tab {
    /// 支持文件路由的功能标签（与 assoc::FEATURES 的 key 对应）。
    pub const FILE_TABS: [Tab; 7] = [
        Tab::Image,
        Tab::Text,
        Tab::Markdown,
        Tab::Office,
        Tab::Archive,
        Tab::Media,
        Tab::Download,
    ];
    /// 插件市场的展示顺序。
    pub const ALL: [Tab; 15] = [
        Tab::Image,
        Tab::Text,
        Tab::Markdown,
        Tab::Office,
        Tab::Archive,
        Tab::Media,
        Tab::Download,
        Tab::Ai,
        Tab::Clean,
        Tab::Monitor,
        Tab::Files,
        Tab::Notes,
        Tab::Clipboard,
        Tab::Desktop,
        Tab::Recommend,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Tab::Image => "image",
            Tab::Text => "text",
            Tab::Markdown => "markdown",
            Tab::Office => "office",
            Tab::Archive => "archive",
            Tab::Media => "media",
            Tab::Download => "download",
            Tab::Files => "files",
            Tab::Ai => "ai",
            Tab::Clean => "clean",
            Tab::Monitor => "monitor",
            Tab::Notes => "notes",
            Tab::Clipboard => "clipboard",
            Tab::Desktop => "desktop",
            Tab::Recommend => "recommend",
        }
    }

    pub fn from_key(key: &str) -> Option<Tab> {
        match key {
            "image" => Some(Tab::Image),
            "text" => Some(Tab::Text),
            "markdown" => Some(Tab::Markdown),
            "office" => Some(Tab::Office),
            "archive" => Some(Tab::Archive),
            "media" => Some(Tab::Media),
            "download" => Some(Tab::Download),
            "files" => Some(Tab::Files),
            "ai" => Some(Tab::Ai),
            "clean" => Some(Tab::Clean),
            "monitor" => Some(Tab::Monitor),
            "notes" => Some(Tab::Notes),
            "clipboard" => Some(Tab::Clipboard),
            "desktop" => Some(Tab::Desktop),
            "recommend" => Some(Tab::Recommend),
            _ => None,
        }
    }

    pub fn from_feature_key(key: &str) -> Option<Tab> {
        Tab::from_key(key).filter(|tab| Self::FILE_TABS.contains(tab))
    }

    pub fn icon(self) -> Icon {
        match self {
            Tab::Image => Icon::Image,
            Tab::Text => Icon::Text,
            Tab::Markdown => Icon::Markdown,
            Tab::Office => Icon::Office,
            Tab::Archive => Icon::Archive,
            Tab::Media => Icon::Media,
            Tab::Download => Icon::Download,
            Tab::Files => Icon::Files,
            Tab::Ai => Icon::Ai,
            Tab::Clean => Icon::Clean,
            Tab::Monitor => Icon::Chip,
            Tab::Notes => Icon::Markdown,
            Tab::Clipboard => Icon::Clipboard,
            Tab::Desktop => Icon::Desktop,
            Tab::Recommend => Icon::Recommend,
        }
    }

    pub fn panel_id(self) -> PanelId {
        match self {
            Tab::Image => PanelId::Image,
            Tab::Text => PanelId::Text,
            Tab::Markdown => PanelId::Markdown,
            Tab::Office => PanelId::Office,
            Tab::Archive => PanelId::Archive,
            Tab::Media => PanelId::Media,
            Tab::Download => PanelId::Download,
            Tab::Files => PanelId::Files,
            Tab::Ai => PanelId::Ai,
            Tab::Clean => PanelId::Clean,
            Tab::Monitor => PanelId::Monitor,
            Tab::Notes => PanelId::Notes,
            Tab::Clipboard => PanelId::Clipboard,
            Tab::Desktop => PanelId::Desktop,
            Tab::Recommend => PanelId::Recommend,
        }
    }

    pub fn enabled_in(self, prefs: &Prefs) -> bool {
        prefs.layout.panel(self.panel_id()).enabled
    }

    pub fn manifest(self, manifests: &BuiltinManifests) -> &crate::manifest::Manifest {
        match self {
            Tab::Image => &manifests.image,
            Tab::Text => &manifests.text,
            Tab::Markdown => &manifests.markdown,
            Tab::Office => &manifests.office,
            Tab::Archive => &manifests.archive,
            Tab::Media => &manifests.media,
            Tab::Download => &manifests.download,
            Tab::Files => &manifests.files,
            Tab::Ai => &manifests.ai,
            Tab::Clean => &manifests.clean,
            Tab::Monitor => &manifests.monitor,
            Tab::Notes => &manifests.notes,
            Tab::Clipboard => &manifests.clipboard,
            Tab::Desktop => &manifests.desktop,
            Tab::Recommend => &manifests.recommend,
        }
    }
}

#[derive(Clone)]
struct AppTab {
    id: u64,
    kind: Tab,
    path: Option<std::path::PathBuf>,
    label: String,
    cached_text: Option<String>,
    cached_md_mode: Option<MdMode>,
}

#[derive(Clone)]
struct AppTabDrag {
    id: u64,
    label: String,
}

struct AppTabDragGhost {
    label: String,
}

impl Render for AppTabDragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(theme::space_xs())
            .rounded(theme::radius_sm())
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::accent())
            .text_size(theme::text_meta())
            .text_color(theme::ink())
            .child(self.label.clone())
    }
}

#[derive(Clone, Debug)]
enum NavStep {
    Tab {
        from: u64,
        to: u64,
    },
    Dir {
        file_tab: usize,
        pane: usize,
        from: Location,
        to: Location,
    },
}

#[derive(Clone)]
struct ExtractRequest {
    path: PathBuf,
    dest: PathBuf,
    label: String,
    entry: Option<String>,
    in_files: bool,
}

enum PasswordAction {
    OpenArchive {
        path: PathBuf,
    },
    PreviewArchive {
        entry: crate::archive::EntryInfo,
        kind: crate::archive::PreviewKind,
    },
    ExtractArchive(ExtractRequest),
    CreateArchive {
        out: PathBuf,
        files: Vec<PathBuf>,
    },
}

pub(crate) struct AiDockSession {
    handle: AnyWindowHandle,
    side_hwnd: isize,
    view: WeakEntity<AiDockView>,
    shared: std::sync::Arc<AiDockShared>,
}

struct PasswordPrompt {
    title: String,
    hint: String,
    confirm_label: &'static str,
    input: Entity<InputState>,
    action: PasswordAction,
    allow_empty: bool,
    error: Option<String>,
    _sub: Subscription,
}

pub struct Omall {
    pub manifests: BuiltinManifests,
    pub active: Tab,
    pub image: ImageView,
    pub text: TextState,
    pub md: MarkdownState,
    pub office: OfficeState,
    pub archive: ArchiveState,
    pub media: MediaState,
    pub download: DownloadState,
    pub files: FilesState,
    pub ai: AiState,
    pub(crate) ai_dock: Option<AiDockSession>,
    ai_dock_opening: bool,
    main_window: AnyWindowHandle,
    pub clean: CleanState,
    pub monitor: crate::views::monitor::MonitorState,
    pub notes: NotesState,
    pub clipboard: crate::views::clipboard::ClipboardState,
    pub desktop: crate::views::desktop::DesktopState,
    pub recommend: crate::views::recommend::RecommendState,
    pub(crate) download_prompt: Option<crate::views::download_prompt::DownloadPromptState>,
    pub(crate) download_prompt_focus: FocusHandle,
    pub more_menu_open: bool,
    pub find_input: Entity<InputState>,
    pub(crate) app_tab_menu: Option<(u64, f32, f32)>,
    pub view_context_menu: Option<(f32, f32)>,
    pub taskbar_monitor: TaskbarMonitor,
    /// 上一次同步给任务栏监控的配置，用于避免每轮 tick 重建。
    taskbar_config: Option<MonitorConfig>,
    pub self_monitor: crate::self_monitor::SelfMonitor,
    tray: Tray,
    hotkey: HotkeyService,
    hotkey_status: String,
    close_prompt: bool,
    close_remember: bool,
    pub history: History,
    pub history_hovered: bool,
    pub image_focus: FocusHandle,
    fullscreen_focus: FocusHandle,
    pub menu_open: bool,
    password_prompt: Option<PasswordPrompt>,
    password_prompt_scheduled: bool,
    pending_extract: Option<ExtractRequest>,
    nav_back: Vec<NavStep>,
    nav_forward: Vec<NavStep>,
    nav_suppress: bool,
    tabs: Vec<AppTab>,
    active_tab_id: u64,
    next_tab_id: u64,
    native_title: String,
    pending_cli_extract: Option<std::path::PathBuf>,
    cli_extract_delay: u8,
    /// 上一轮各功能开关状态；开→关时触发该功能后台清理。
    feature_enabled: [bool; 15],
    /// 单实例设置窗口句柄与视图，保证设置窗口始终只有一个。
    settings_window: Option<(AnyWindowHandle, Entity<SettingsView>)>,
    settings_opening: bool,
    settings_pending_tab: Option<SettingsTab>,
    /// 单实例浏览器弹窗（持有窗口句柄与弱引用，窗口关闭后视图释放，避免 WebView2 残留）。
    browser_window: Option<(
        AnyWindowHandle,
        WeakEntity<crate::views::browser::BrowserView>,
    )>,
    browser_opening: bool,
    browser_pending_url: Option<String>,
    miniapp_home_window: Option<AnyWindowHandle>,
    miniapp_home_opening: bool,
    _subs: Vec<Subscription>,
    _media_tick: Task<()>,
    _ipc_task: Option<Task<()>>,
}

/// 同步 GPUI Component 的输入组件主题（Textarea 等）到当前全局主题。
pub fn apply_component_theme(window: &mut Window, cx: &mut App) {
    let p = theme::component_palette();
    Theme::change(
        if p.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        Some(window),
        cx,
    );
    let theme = Theme::global_mut(cx);
    theme.colors.background = p.background;
    theme.colors.foreground = p.foreground;
    theme.colors.primary = p.primary;
    theme.colors.primary_foreground = p.primary_foreground;
    theme.colors.border = p.border;
    theme.colors.muted = p.muted;
    theme.colors.muted_foreground = p.muted_foreground;
    theme.colors.input = p.input;
    theme.colors.ring = p.ring;
    theme.colors.secondary = p.secondary;
    theme.colors.secondary_foreground = p.secondary_foreground;
    theme.colors.accent = p.accent;
    theme.colors.accent_foreground = p.accent_foreground;
    theme.font_family = theme::ui_font_family().into();
    theme.mono_font_family = theme::FONT_MONO.to_string().into();
}

fn command_icon(id: &str) -> Icon {
    match id {
        "image.open" | "text.open" | "md.open" | "office.open" | "archive.open" => Icon::Open,
        "office.edit" => Icon::Edit,
        "image.prev" => Icon::Prev,
        "image.next" => Icon::Next,
        "image.zoom_out" => Icon::ZoomOut,
        "image.zoom_in" => Icon::ZoomIn,
        "image.rotate" => Icon::Rotate,
        "image.fit" => Icon::Fit,
        "image.set_wallpaper" => Icon::Wallpaper,
        "text.save" | "md.save" => Icon::Save,
        "text.format_json" => Icon::ViewList,
        "md.toggle" => Icon::Edit,
        "archive.extract_all" => Icon::Extract,
        "archive.create" => Icon::Archive,
        "media.open" => Icon::Open,
        "media.toggle_play" => Icon::Play,
        "media.stop" => Icon::Stop,
        "media.toggle_hwdec" => Icon::Chip,
        "media.fullscreen" => Icon::Fullscreen,
        "media.open_subtitle" => Icon::Text,
        "media.speed" => Icon::Play,
        "download.open_torrent" => Icon::Magnet,
        "download.pause_all" => Icon::Pause,
        "download.resume_all" => Icon::Play,
        "files.up" => Icon::Up,
        "files.refresh" => Icon::Refresh,
        "files.new_folder" => Icon::Files,
        "files.rename" => Icon::Edit,
        "files.delete" => Icon::Trash,
        "clean.scan" => Icon::Refresh,
        "clean.clean" => Icon::Trash,
        "monitor.refresh" => Icon::Refresh,
        "recommend.open_ibisoffice"
        | "recommend.open_argus"
        | "recommend.open_lightc"
        | "recommend.open_arke" => Icon::Download,
        "ai.new" => Icon::Plus,
        "ai.settings" => Icon::Settings,
        _ => Icon::Open,
    }
}

impl Omall {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        cli: CliRequest,
        ipc_rx: Option<Receiver<CliRequest>>,
    ) -> Self {
        window.on_next_frame(|window, _| crate::window_frame::install(window));
        crate::startup::mark("omall.new.begin");
        let _ = crate::ai_tools::load_config();
        let manifests = manifest::builtin().clone();
        crate::startup::mark("omall.manifests_loaded");
        let image = ImageView::new();
        let image_focus = cx.focus_handle();
        let fullscreen_focus = cx.focus_handle();
        let text = TextState::new(window, cx);
        let md = MarkdownState::new(window, cx);
        let office = OfficeState::new();
        let archive = ArchiveState::new();
        let media = MediaState::new(cx.global::<Prefs>().media_volume);
        crate::startup::mark("omall.views_basic");
        let download = DownloadState::new(window, cx);
        crate::startup::mark("omall.download_done");
        let ai = AiState::new(window, cx);
        let clean = CleanState::new();
        let monitor = crate::views::monitor::MonitorState::new(window, cx);
        let notes = NotesState::new(window, cx);
        let clipboard = crate::views::clipboard::ClipboardState::new(window, cx);
        let desktop = crate::views::desktop::DesktopState::new(window, cx);
        let recommend = crate::views::recommend::RecommendState::new();
        let download_prompt_focus = cx.focus_handle();
        let taskbar_monitor = TaskbarMonitor::new();
        let self_monitor = crate::self_monitor::SelfMonitor::new();
        crate::startup::mark("omall.views_rest");
        let arg_path = cli.path.clone();
        let arg_is_file = arg_path.as_ref().map(|p| p.is_file()).unwrap_or(false);
        let arg_dir = arg_path.as_ref().filter(|p| p.is_dir()).cloned();
        let files = FilesState::new(window, cx, arg_dir);
        crate::startup::mark("omall.files_done");

        let find_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("查找…")));
        let mut subs = Vec::new();
        let find_sub = find_input.clone();
        subs.push(cx.subscribe_in(
            &find_sub,
            window,
            |this: &mut Omall, input, event: &InputEvent, _window, cx| match event {
                InputEvent::Change => {
                    let q = input.read(cx).value().to_string();
                    this.office.find_query = q.clone();
                    this.image.pdf_find_query = q;
                    if this.office.find_open {
                        this.office_find_refresh(cx);
                    }
                    if this.image.pdf_find_open {
                        this.pdf_find_refresh(cx);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } => {
                    let delta = if *shift { -1 } else { 1 };
                    if this.office.find_open {
                        this.office_find_step(delta, cx);
                    }
                    if this.image.pdf_find_open {
                        this.pdf_find_step(delta, cx);
                    }
                    cx.notify();
                }
                _ => {}
            },
        ));
        let text_editor = text.editor.clone();
        subs.push(cx.subscribe_in(
            &text_editor,
            window,
            |_this: &mut Omall, _editor, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        let md_editor = md.editor.clone();
        subs.push(cx.subscribe_in(
            &md_editor,
            window,
            |_this: &mut Omall, _editor, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        let goto_input = text.goto_input.clone();
        subs.push(cx.subscribe_in(
            &goto_input,
            window,
            |this: &mut Omall, _input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.text.apply_goto(cx);
                    cx.notify();
                }
            },
        ));
        let dl_input = download.input.clone();
        subs.push(cx.subscribe_in(
            &dl_input,
            window,
            |this: &mut Omall, _input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.download.add_from_input(window, cx);
                    cx.notify();
                }
            },
        ));
        let files_query = files.query_input.clone();
        subs.push(cx.subscribe_in(
            &files_query,
            window,
            |this: &mut Omall, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let q = input.read(cx).value().to_string();
                    this.files.set_query(q);
                    cx.notify();
                } else if matches!(event, InputEvent::PressEnter { .. }) {
                    let v = input.read(cx).value().to_string();
                    if let Some(url) = crate::views::browser::detect_url(&v) {
                        this.files.set_query(String::new());
                        input.update(cx, |st, cx| st.set_value("", window, cx));
                        this.open_browser_url(url, window, cx);
                        cx.notify();
                    } else if this.files.search_active()
                        && let Some(hit) = this
                            .files
                            .search_results
                            .get(this.files.search_selected)
                            .cloned()
                    {
                        this.open_search_hit(&hit, window, cx);
                        cx.notify();
                    }
                }
            },
        ));
        let files_path = files.path_input.clone();
        subs.push(cx.subscribe_in(
            &files_path,
            window,
            |this: &mut Omall, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let v = input.read(cx).value().to_string();
                    if let Some(url) = crate::views::browser::detect_url(&v) {
                        this.files.cancel_path_edit();
                        this.open_browser_url(url, window, cx);
                    } else {
                        this.files.navigate_from_input(&v, window, cx);
                    }
                    cx.notify();
                } else if matches!(event, InputEvent::Blur) && this.files.cancel_path_edit() {
                    cx.notify();
                }
            },
        ));
        let files_rename = files.rename_input.clone();
        subs.push(cx.subscribe_in(
            &files_rename,
            window,
            |this: &mut Omall, _input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.files.confirm_rename(cx);
                    cx.notify();
                }
            },
        ));
        let notes_editor = notes.editor.clone();
        subs.push(cx.subscribe_in(
            &notes_editor,
            window,
            |this: &mut Omall, input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.notes.on_editor_change(input.read(cx).value());
                    cx.notify();
                }
            },
        ));
        let notes_rename = notes.rename_input.clone();
        subs.push(cx.subscribe_in(
            &notes_rename,
            window,
            |this: &mut Omall, _input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.notes.confirm_rename(cx);
                    cx.notify();
                }
            },
        ));
        let ai_input = ai.input.clone();
        subs.push(cx.subscribe_in(
            &ai_input,
            window,
            |this: &mut Omall, _input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { shift: false, .. } => {
                    this.ai.send(window, cx);
                    cx.notify();
                }
                _ => {}
            },
        ));

        subs.push(cx.observe_window_bounds(window, |this, window, cx| {
            if this.ai_dock.is_some() {
                // 回调发生在主窗体 bounds 更新期间，不能再次用 update_window 重入借用主窗体，
                // 直接使用回调传入的 window 取 HWND，否则会取到 0 导致停靠窗不跟随。
                let main_hwnd = crate::tray::window_hwnd(window);
                this.sync_ai_dock_geometry_with_main(main_hwnd, cx);
            }
        }));
        crate::startup::mark("omall.subs_done");
        // 自适应轮询：播放中 16ms；文件后台操作 33ms；下载/预览/索引/压缩包 100ms；空闲 250ms。
        let media_tick = cx.spawn_in(window, async move |this, cx| {
            let mut interval_ms = 100u64;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(interval_ms))
                    .await;
                let alive = this.update_in(cx, |this: &mut Omall, window, cx| {
                    this.drain_file_nav_events();
                    let layout = cx.global::<Prefs>().layout;
                    let mut changed = false;
                    if this.monitor.poll() {
                        changed = true;
                    }
                    if this.active == Tab::Monitor
                        && layout.panel(Tab::Monitor.panel_id()).enabled
                        && this.monitor.maybe_refresh()
                    {
                        changed = true;
                    }
                    // 功能开关由开→关：清理该功能的后台线程/引擎/任务。
                    for (i, tab) in Tab::ALL.iter().enumerate() {
                        let enabled = layout.panel(tab.panel_id()).enabled;
                        if this.feature_enabled[i] && !enabled {
                            this.cleanup_feature(*tab, window, cx);
                            changed = true;
                        }
                        this.feature_enabled[i] = enabled;
                    }
                    if crate::history::take_clear_request() {
                        this.history.clear();
                        changed = true;
                    }
                    if this
                        .files
                        .sync_show_hidden(cx.global::<Prefs>().files_show_hidden)
                    {
                        changed = true;
                    }
                    if this
                        .files
                        .sync_preview_width(cx.global::<Prefs>().files_preview_width())
                    {
                        changed = true;
                    }
                    if this.download.sync_defaults(cx.global::<Prefs>()) {
                        changed = true;
                    }
                    if this.pending_cli_extract.is_some() && !layout.archive.enabled {
                        this.pending_cli_extract = None;
                    }
                    if this.pending_cli_extract.is_some() {
                        if this.cli_extract_delay > 0 {
                            this.cli_extract_delay -= 1;
                        }
                        if this.cli_extract_delay == 0
                            && let Some(path) = this.pending_cli_extract.take()
                        {
                            this.extract_archive_dialog(path, cx);
                            changed = true;
                        }
                    }
                    if layout.media.enabled && this.media.poll() {
                        changed = true;
                    }
                    if layout.text.enabled && this.text.poll_large() {
                        changed = true;
                    }
                    if layout.download.enabled && this.download.poll() {
                        changed = true;
                    }
                    if layout.files.enabled {
                        this.files.auto_refresh_if_due(this.active == Tab::Files);
                        if this.files.poll() {
                            changed = true;
                        }
                        this.files.drain_image_releases(cx);
                    }
                    if layout.image.enabled && this.image.poll() {
                        changed = true;
                    }
                    if layout.archive.enabled && this.archive.poll() {
                        changed = true;
                    }
                    if this.ai_dock.is_some() && !this.ai_dock_alive(cx) {
                        this.ai_dock = None;
                        this.show_ai_tab(window, cx);
                        changed = true;
                    }
                    let mut ai_changed = false;
                    if layout.ai.enabled {
                        if this.poll_ai(window, cx) {
                            ai_changed = true;
                        }
                        if this.process_ai_dock_commands(window, cx) {
                            ai_changed = true;
                        }
                    }
                    if ai_changed {
                        changed = true;
                        if this.ai_dock.is_some() {
                            this.sync_ai_dock(cx);
                        }
                    }
                    if layout.clean.enabled && this.clean.poll() {
                        changed = true;
                    }
                    if layout.notes.enabled && this.notes.poll() {
                        changed = true;
                    }
                    if this.clipboard.poll() {
                        changed = true;
                    }
                    if layout.desktop.enabled && this.desktop.poll(cx) {
                        changed = true;
                    }
                    if this.poll_download_prompt() {
                        changed = true;
                    }
                    for ev in crate::clipboard::take_events() {
                        if let crate::clipboard::ClipboardEvent::DownloadCandidate(candidate) = ev {
                            let prefs = cx.global::<Prefs>();
                            if prefs.layout.download.enabled
                                && prefs.download_watch_clipboard
                                && this.download_prompt.is_none()
                            {
                                this.open_download_prompt(candidate, cx);
                                changed = true;
                            }
                        }
                    }
                    for ev in this.tray.poll() {
                        match ev {
                            TrayEvent::Restore => {
                                cx.refresh_windows();
                                changed = true;
                            }
                            TrayEvent::Quit => {
                                let auto_update = cx.global::<Prefs>().auto_update;
                                crate::update::install_on_exit_if_ready(auto_update);
                                this.close_ai_dock(cx);
                                this.tray.stop();
                                this.hotkey.stop();
                                crate::record::shutdown();
                                this.desktop.shutdown();
                                cx.quit();
                                changed = true;
                            }
                        }
                    }
                    {
                        let shortcuts = cx.global::<Prefs>().shortcuts.clone();
                        if this.hotkey.sync(&shortcuts) {
                            changed = true;
                        }
                        let status = crate::hotkey::status();
                        if status != this.hotkey_status {
                            this.hotkey_status = status;
                            cx.refresh_windows();
                            changed = true;
                        }
                        for ev in this.hotkey.poll() {
                            this.handle_hotkey_event(ev, cx);
                            changed = true;
                        }
                        if let Some(outcome) = crate::screenshot::take_outcome() {
                            if outcome.mode == crate::screenshot::OverlayMode::RecordRegion
                                && let Some(selection) = outcome.selection
                            {
                                let shortcuts = cx.global::<Prefs>().shortcuts.clone();
                                match crate::record::start(
                                    selection,
                                    shortcuts.record_fps(),
                                    shortcuts.record_bitrate_kbps(),
                                    shortcuts.save_dir_path(),
                                ) {
                                    Ok(()) => crate::views::record_bar::open_record_bar(
                                        selection, None, cx,
                                    ),
                                    Err(err) => {
                                        crate::logging::info(format!("启动录屏失败：{err}"));
                                        crate::views::record_bar::open_record_bar(
                                            selection,
                                            Some(err),
                                            cx,
                                        );
                                    }
                                }
                            }
                            changed = true;
                        }
                    }
                    if this.taskbar_monitor.take_close_request() {
                        let mut p = cx.global::<Prefs>().clone();
                        p.layout.taskbar.enabled = false;
                        crate::settings::commit_prefs(cx, &p);
                        changed = true;
                    }
                    {
                        let prefs = cx.global::<Prefs>();
                        let tb = &prefs.taskbar_monitor;
                        let enabled = prefs.layout.monitor.enabled && prefs.layout.taskbar.enabled;
                        let dark = prefs.is_dark();
                        let font = tb.font_family.trim();
                        let font = if font.is_empty() {
                            "Microsoft YaHei UI"
                        } else {
                            font
                        };
                        let cpu_color =
                            crate::taskbar_monitor::parse_color(&tb.cpu_color, [0x6E, 0xC8, 0xFF]);
                        let memory_color = crate::taskbar_monitor::parse_color(
                            &tb.memory_color,
                            [0xBC, 0xAA, 0xFF],
                        );
                        let network_color = crate::taskbar_monitor::parse_color(
                            &tb.network_color,
                            [0x7F, 0xE0, 0xC0],
                        );
                        let config_changed = this.taskbar_config.as_ref().is_none_or(|c| {
                            c.enabled != enabled
                                || c.show_cpu != tb.show_cpu
                                || c.show_memory != tb.show_memory
                                || c.show_network != tb.show_network
                                || c.interval_ms != tb.interval_ms
                                || c.dark != dark
                                || c.font_family != font
                                || c.cpu_color != cpu_color
                                || c.memory_color != memory_color
                                || c.network_color != network_color
                        });
                        if config_changed {
                            let config = MonitorConfig {
                                enabled,
                                show_cpu: tb.show_cpu,
                                show_memory: tb.show_memory,
                                show_network: tb.show_network,
                                interval_ms: tb.interval_ms,
                                dark,
                                font_family: font.to_string(),
                                cpu_color,
                                memory_color,
                                network_color,
                            };
                            this.taskbar_monitor.sync(config.clone());
                            this.taskbar_config = Some(config);
                        }
                    }
                    this.self_monitor
                        .sync(cx.global::<Prefs>().self_monitor_enabled);
                    let (auto_check, auto_update, interval, last_check) = {
                        let prefs = cx.global::<Prefs>();
                        (
                            prefs.auto_check_update,
                            prefs.auto_update,
                            prefs.update_interval_hours,
                            prefs.last_update_check_unix,
                        )
                    };
                    if crate::update::drive_background(
                        auto_check,
                        auto_update,
                        interval,
                        last_check,
                    ) {
                        cx.refresh_windows();
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                    this.tick_interval_ms()
                });
                match alive {
                    Ok(ms) => interval_ms = ms,
                    Err(_) => break,
                }
            }
        });

        crate::startup::mark("omall.history_begin");
        let mut this = Self {
            manifests,
            active: Tab::Files,
            image,
            text,
            md,
            office,
            archive,
            media,
            download,
            files,
            ai,
            clean,
            monitor,
            notes,
            clipboard,
            desktop,
            recommend,
            download_prompt: None,
            download_prompt_focus,
            more_menu_open: false,
            find_input,
            app_tab_menu: None,
            view_context_menu: None,
            taskbar_monitor,
            taskbar_config: None,
            self_monitor,
            tray: Tray::new(),
            hotkey: HotkeyService::new(),
            hotkey_status: String::new(),
            close_prompt: false,
            close_remember: false,
            history: History::load(),
            history_hovered: false,
            image_focus,
            fullscreen_focus,
            menu_open: false,
            password_prompt: None,
            password_prompt_scheduled: false,
            pending_extract: None,
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            nav_suppress: false,
            tabs: vec![AppTab {
                id: 0,
                kind: Tab::Files,
                path: None,
                label: String::new(),
                cached_text: None,
                cached_md_mode: None,
            }],
            active_tab_id: 0,
            next_tab_id: 1,
            native_title: String::new(),
            pending_cli_extract: None,
            cli_extract_delay: 0,
            feature_enabled: Tab::ALL.map(|t| t.enabled_in(cx.global::<Prefs>())),
            settings_window: None,
            settings_opening: false,
            settings_pending_tab: None,
            browser_window: None,
            browser_opening: false,
            browser_pending_url: None,
            miniapp_home_window: None,
            miniapp_home_opening: false,
            ai_dock: None,
            ai_dock_opening: false,
            main_window: window.window_handle(),
            _subs: subs,
            _media_tick: media_tick,
            _ipc_task: None,
        };
        crate::startup::mark("omall.new_done");
        let close_weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            close_weak
                .update(cx, |this, cx| this.handle_window_close(window, cx))
                .unwrap_or(true)
        });

        // 无参数启动默认显示文件管理；传入目录直接打开该目录；传入文件则按已绑定格式打开查看窗口。
        if arg_is_file {
            this.handle_cli_request(cli, window, cx);
        }
        crate::startup::mark("omall.cli_handled");
        if let Some(rx) = ipc_rx {
            this._ipc_task = Some(cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(IPC_POLL_MS))
                        .await;
                    let alive = this.update_in(cx, |this, window, cx| {
                        let mut any = false;
                        while let Ok(req) = rx.try_recv() {
                            any = true;
                            restore_window_foreground(window);
                            window.activate_window();
                            this.handle_cli_request(req, window, cx);
                        }
                        if any {
                            crate::startup::mark("ipc.request");
                            cx.notify();
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            }));
        }
        if this.active == Tab::Image {
            this.image_focus.focus(window, cx);
        }
        this.native_title = format!("omall | {}", crate::i18n::s(&this.current_file_name()));
        window.set_window_title(&this.native_title);
        crate::startup::mark("omall.new_complete");
        this
    }

    /// 处理首次启动与后续单实例转发的命令行请求：文件按格式开标签页，目录切到文件管理。
    fn handle_cli_request(&mut self, req: CliRequest, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = req.path else {
            self.show_files_tab(window, cx);
            self.files.open_home(window, cx);
            window.activate_window();
            cx.notify();
            return;
        };
        if path.is_file() {
            self.route_path(path.clone(), window, cx);
            if req.extract
                && self.active == Tab::Archive
                && Tab::Archive.enabled_in(cx.global::<Prefs>())
            {
                self.pending_cli_extract = Some(path);
                self.cli_extract_delay = CLI_EXTRACT_READY_TICKS;
            }
        } else if path.is_dir() {
            crate::logging::info(format!("打开目录 {}", path.display()));
            self.show_files_tab(window, cx);
            if Tab::Files.enabled_in(cx.global::<Prefs>()) {
                self.files.open_dir(path, window, cx);
            }
        }
    }

    /// 统一的文件功能路由：自定义关联规则优先，否则按 manifest.file_bindings 的 priority 取最高。
    pub(crate) fn resolve_file_feature(&self, path: &std::path::Path, cx: &App) -> Option<Tab> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())?;
        if ext.is_empty() {
            return None;
        }
        if let Some(rule) = cx
            .global::<Prefs>()
            .assoc_rules
            .iter()
            .find(|r| r.ext.eq_ignore_ascii_case(&ext))
            && let Some(tab) = Tab::from_feature_key(&rule.feature)
        {
            return Some(tab);
        }
        let mut best: Option<(i32, Tab)> = None;
        for tab in Tab::FILE_TABS {
            for binding in &tab.manifest(&self.manifests).file_bindings {
                let matched = binding
                    .extensions
                    .iter()
                    .any(|e| e.eq_ignore_ascii_case(&ext));
                if matched && best.is_none_or(|(p, _)| binding.priority > p) {
                    best = Some((binding.priority, tab));
                }
            }
        }
        best.map(|(_, tab)| tab)
    }

    /// 按 manifest.file_bindings 路由文件到对应视图，并记录到文件历史。
    pub fn route_path(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !path.is_file() {
            return;
        }
        let tab = self.resolve_file_feature(&path, cx).unwrap_or(Tab::Text);
        let kind = tab.key();
        crate::logging::info(format!("打开文件 [{}] {}", kind, path.display()));
        crate::startup::mark_detail("route.begin", kind);
        if let Some(existing) = self
            .tabs
            .iter()
            .find(|t| t.kind == tab && t.path.as_deref() == Some(path.as_path()))
            .cloned()
        {
            self.activate_app_tab(existing.id, window, cx);
            self.history.record(&path, kind);
            return;
        }
        self.stash_active_tab_state(cx);
        // 功能关闭时不执行任何打开/加载，只开标签页展示「已关闭」提示。
        if tab.enabled_in(cx.global::<Prefs>()) {
            match tab {
                Tab::Markdown => self.md.open(path.clone(), window, cx),
                Tab::Office => self.office.open(path.clone()),
                Tab::Image => self.image.open_path(path.clone()),
                Tab::Text => self.text.open(path.clone(), window, cx),
                Tab::Archive => self.archive.open(path.clone()),
                Tab::Media => self.media.open(path.clone(), window),
                Tab::Download => self.download.open_torrent(&path),
                Tab::Files
                | Tab::Ai
                | Tab::Clean
                | Tab::Monitor
                | Tab::Notes
                | Tab::Clipboard
                | Tab::Desktop
                | Tab::Recommend => {}
            }
        }
        crate::startup::mark_detail("route.opened", kind);
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| kind.to_string());
        let id = self.ensure_app_tab(tab, Some(path.clone()), label);
        let previous_tab_id = self.active_tab_id;
        self.record_tab_step(previous_tab_id, id);
        self.active_tab_id = id;
        self.active = tab;
        if tab == Tab::Image {
            self.image_focus.focus(window, cx);
        }
        self.history.record(&path, kind);
        crate::startup::mark("route.done");
    }

    fn ensure_app_tab(
        &mut self,
        kind: Tab,
        path: Option<std::path::PathBuf>,
        label: String,
    ) -> u64 {
        if let Some(tab) = self.tabs.iter().find(|t| {
            t.kind == kind
                && (matches!(
                    kind,
                    Tab::Files
                        | Tab::Download
                        | Tab::Ai
                        | Tab::Clean
                        | Tab::Monitor
                        | Tab::Notes
                        | Tab::Clipboard
                        | Tab::Desktop
                        | Tab::Recommend
                ) || t.path == path)
        }) {
            return tab.id;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(AppTab {
            id,
            kind,
            path,
            label,
            cached_text: None,
            cached_md_mode: None,
        });
        id
    }

    fn stash_active_tab_state(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self
            .tabs
            .iter()
            .find(|t| t.id == self.active_tab_id)
            .map(|t| t.kind)
        else {
            return;
        };
        let (text, mode) = match kind {
            Tab::Text => (Some(self.text.editor.read(cx).value().to_string()), None),
            Tab::Markdown => (
                Some(self.md.editor.read(cx).value().to_string()),
                Some(self.md.mode),
            ),
            _ => return,
        };
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active_tab_id) {
            tab.cached_text = text;
            tab.cached_md_mode = mode;
        }
    }

    fn load_view_for(
        &mut self,
        kind: Tab,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            Tab::Image => self.image.show_path(path.to_path_buf()),
            Tab::Text => {
                if self.text.path.as_deref() != Some(path) {
                    self.text.open(path.to_path_buf(), window, cx);
                }
            }
            Tab::Markdown => {
                if self.md.path.as_deref() != Some(path) {
                    self.md.open(path.to_path_buf(), window, cx);
                }
            }
            Tab::Office => {
                if self.office.path.as_deref() != Some(path) {
                    self.office.open(path.to_path_buf());
                }
            }
            Tab::Archive => {
                if self.archive.path.as_deref() != Some(path) {
                    self.archive.open(path.to_path_buf());
                }
            }
            Tab::Media => {
                if self.media.path.as_deref() != Some(path) {
                    self.media.open(path.to_path_buf(), window);
                }
            }
            Tab::Download
            | Tab::Files
            | Tab::Ai
            | Tab::Clean
            | Tab::Monitor
            | Tab::Notes
            | Tab::Clipboard
            | Tab::Desktop
            | Tab::Recommend => {}
        }
    }

    fn restore_text_tab(
        &mut self,
        path: &std::path::Path,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text.large.take();
        self.text.path = Some(path.to_path_buf());
        self.text.file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "文本".into());
        self.text.notice = None;
        self.text
            .editor
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }

    fn restore_markdown_tab(
        &mut self,
        path: &std::path::Path,
        text: String,
        mode: MdMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.md.path = Some(path.to_path_buf());
        self.md.file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Markdown".into());
        self.md.mode = mode;
        self.md.notice = None;
        self.md
            .editor
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }

    fn activate_app_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let previous_tab_id = self.active_tab_id;
        let Some(tab) = self.tabs.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        if self.active_tab_id == id {
            self.active = tab.kind;
            // 清理后再次双击同一文件时，按标签路径补做加载（不改变禁用态行为）。
            if self.active.enabled_in(cx.global::<Prefs>())
                && let Some(path) = tab.path.as_deref()
            {
                match tab.kind {
                    Tab::Text if tab.cached_text.is_some() => {}
                    _ => self.load_view_for(tab.kind, path, window, cx),
                }
            }
            if tab.kind == Tab::Image {
                self.image_focus.focus(window, cx);
            }
            cx.notify();
            return;
        }
        if self.active == Tab::Notes && tab.kind != Tab::Notes {
            self.notes.save_now();
        }
        self.more_menu_open = false;
        self.view_context_menu = None;
        self.app_tab_menu = None;
        self.record_tab_step(previous_tab_id, id);
        self.stash_active_tab_state(cx);
        self.archive.context_menu = None;
        self.active_tab_id = id;
        // 功能关闭时仅切到禁用提示，不启动/加载该功能视图。
        if !tab.kind.enabled_in(cx.global::<Prefs>()) {
            self.active = tab.kind;
            cx.notify();
            return;
        }
        match tab.kind {
            Tab::Files => {
                self.files.activate();
                self.active = Tab::Files;
            }
            Tab::Download => {
                self.download.activate();
                self.active = Tab::Download;
            }
            Tab::Ai => {
                self.active = Tab::Ai;
            }
            Tab::Clean => {
                self.clean.ensure_started();
                self.active = Tab::Clean;
            }
            Tab::Monitor => {
                self.monitor.ensure_started();
                self.active = Tab::Monitor;
            }
            Tab::Notes => {
                self.notes.ensure_started(window, cx);
                self.active = Tab::Notes;
            }
            Tab::Clipboard => {
                self.clipboard.ensure_loaded();
                self.clipboard.refresh();
                self.active = Tab::Clipboard;
            }
            Tab::Desktop => {
                self.desktop.activate();
                self.active = Tab::Desktop;
            }
            Tab::Recommend => {
                self.active = Tab::Recommend;
            }
            _ => {
                let Some(path) = tab.path.clone() else {
                    return;
                };
                let restored_cached = tab.cached_text.is_some();
                match tab.kind {
                    Tab::Text if tab.cached_text.is_some() => {
                        self.restore_text_tab(&path, tab.cached_text.clone().unwrap(), window, cx)
                    }
                    Tab::Markdown if tab.cached_text.is_some() => self.restore_markdown_tab(
                        &path,
                        tab.cached_text.clone().unwrap(),
                        tab.cached_md_mode.unwrap_or(MdMode::Read),
                        window,
                        cx,
                    ),
                    _ => self.load_view_for(tab.kind, &path, window, cx),
                }
                // 文本已恢复到当前视图，清空标签上的后台副本以释放内存。
                if restored_cached
                    && matches!(tab.kind, Tab::Text | Tab::Markdown)
                    && let Some(stored) = self.tabs.iter_mut().find(|t| t.id == id)
                {
                    stored.cached_text = None;
                    stored.cached_md_mode = None;
                }
                self.active = tab.kind;
                if tab.kind == Tab::Image {
                    self.image_focus.focus(window, cx);
                }
            }
        }
        cx.notify();
    }

    fn cleanup_feature(&mut self, kind: Tab, window: &mut Window, cx: &mut App) {
        match kind {
            Tab::Image => self.image.release_background(window, cx),
            Tab::Text => self.text.release(window, cx),
            Tab::Markdown => self.md.release(window, cx),
            Tab::Office => self.office.release(cx),
            Tab::Archive => {
                self.archive.release_background(cx);
                self.pending_cli_extract = None;
            }
            Tab::Media => self.media.shutdown(window),
            Tab::Download => self.download.stop_all(),
            Tab::Files => self.files.release_background(cx),
            Tab::Ai => {
                self.close_ai_dock(cx);
                self.ai.shutdown(window, cx);
            }
            Tab::Clean => self.clean.cancel(),
            Tab::Monitor => self.monitor.shutdown(),
            Tab::Notes => self.notes.shutdown(window, cx),
            Tab::Clipboard => self.clipboard.shutdown(window, cx),
            Tab::Desktop => self.desktop.shutdown(),
            Tab::Recommend => self.recommend.shutdown(),
        }
    }

    fn reorder_app_tab(&mut self, from_id: u64, to_id: u64) {
        if from_id == to_id {
            return;
        }
        let Some(from) = self.tabs.iter().position(|t| t.id == from_id) else {
            return;
        };
        let Some(to) = self.tabs.iter().position(|t| t.id == to_id) else {
            return;
        };
        let tab = self.tabs.remove(from);
        self.tabs.insert(to.min(self.tabs.len()), tab);
    }

    fn close_app_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let was_active = id == self.active_tab_id;
        let kind = self.tabs[index].kind;
        self.tabs.remove(index);
        // 同功能仍有其它标签时保持其后台运行；全部关闭后才清理该功能。
        // 下载标签只是查看入口：关闭标签不暂停任务，仅在「功能开关」关闭下载功能时才暂停。
        if kind != Tab::Download && !self.tabs.iter().any(|t| t.kind == kind) {
            self.cleanup_feature(kind, window, cx);
        }
        // 所有标签关闭后默认回到文件管理，避免文件管理失去入口只能重启。
        if self.tabs.is_empty() {
            let id = self.ensure_app_tab(Tab::Files, None, "文件管理".into());
            self.active_tab_id = u64::MAX;
            self.nav_suppress = true;
            self.activate_app_tab(id, window, cx);
            self.nav_suppress = false;
            cx.notify();
            return;
        }
        if was_active {
            self.active_tab_id = u64::MAX;
            if let Some(next) = self
                .tabs
                .get(index.min(self.tabs.len().saturating_sub(1)))
                .map(|t| t.id)
            {
                self.nav_suppress = true;
                self.activate_app_tab(next, window, cx);
                self.nav_suppress = false;
            }
        }
        cx.notify();
    }

    fn close_app_tabs_batch(
        &mut self,
        close_ids: &[u64],
        keep_active: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.app_tab_menu = None;
        if close_ids.is_empty() {
            cx.notify();
            return;
        }
        let mut remaining = self.tabs.clone();
        remaining.retain(|t| !close_ids.contains(&t.id));
        let mut cleaned: Vec<Tab> = Vec::new();
        for tab in &self.tabs {
            if close_ids.contains(&tab.id)
                && !remaining.iter().any(|r| r.kind == tab.kind)
                && !cleaned.contains(&tab.kind)
                && tab.kind != Tab::Download
            {
                cleaned.push(tab.kind);
            }
        }
        for kind in cleaned {
            self.cleanup_feature(kind, window, cx);
        }
        self.tabs = remaining;
        if self.tabs.is_empty() {
            let id = self.ensure_app_tab(Tab::Files, None, "文件管理".into());
            self.active_tab_id = u64::MAX;
            self.nav_suppress = true;
            self.activate_app_tab(id, window, cx);
            self.nav_suppress = false;
            cx.notify();
            return;
        }
        if !self.tabs.iter().any(|t| t.id == self.active_tab_id) {
            let target = keep_active
                .filter(|id| self.tabs.iter().any(|t| t.id == *id))
                .or_else(|| self.tabs.first().map(|t| t.id));
            if let Some(id) = target {
                self.active_tab_id = u64::MAX;
                self.nav_suppress = true;
                self.activate_app_tab(id, window, cx);
                self.nav_suppress = false;
            }
        }
        cx.notify();
    }

    pub(crate) fn show_tab_by_kind(
        &mut self,
        kind: Tab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind == Tab::Ai && self.ai_dock.is_some() {
            self.focus_ai_dock(cx);
            return;
        }
        let label = match kind {
            Tab::Image => "图像查看",
            Tab::Text => "文本编辑器",
            Tab::Markdown => "Markdown",
            Tab::Office => "Office 查看",
            Tab::Archive => "压缩包",
            Tab::Media => "媒体播放",
            Tab::Download => "下载",
            Tab::Files => "文件管理",
            Tab::Ai => "AI 对话",
            Tab::Clean => "系统清理",
            Tab::Monitor => "系统监控",
            Tab::Notes => "记事本",
            Tab::Clipboard => "剪贴板",
            Tab::Desktop => "桌面整理",
            Tab::Recommend => "软件推荐",
        };
        let id = self.ensure_app_tab(kind, None, label.into());
        self.activate_app_tab(id, window, cx);
    }

    pub(crate) fn show_files_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.ensure_app_tab(Tab::Files, None, "文件管理".into());
        self.activate_app_tab(id, window, cx);
    }

    pub(crate) fn show_download_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.ensure_app_tab(Tab::Download, None, "下载".into());
        self.activate_app_tab(id, window, cx);
    }

    pub(crate) fn show_ai_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai_dock.is_some() {
            self.focus_ai_dock(cx);
            return;
        }
        let id = self.ensure_app_tab(Tab::Ai, None, "AI 对话".into());
        self.activate_app_tab(id, window, cx);
    }

    pub(crate) fn show_clean_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.ensure_app_tab(Tab::Clean, None, "系统清理".into());
        self.activate_app_tab(id, window, cx);
    }

    pub(crate) fn show_monitor_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.ensure_app_tab(Tab::Monitor, None, "系统监控".into());
        self.activate_app_tab(id, window, cx);
    }

    pub(crate) fn show_notes_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.ensure_app_tab(Tab::Notes, None, "记事本".into());
        self.activate_app_tab(id, window, cx);
    }

    pub(crate) fn show_clipboard_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.ensure_app_tab(Tab::Clipboard, None, "剪贴板".into());
        self.activate_app_tab(id, window, cx);
    }

    pub(crate) fn show_desktop_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.ensure_app_tab(Tab::Desktop, None, "桌面整理".into());
        self.activate_app_tab(id, window, cx);
    }

    pub(crate) fn show_recommend_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.ensure_app_tab(Tab::Recommend, None, "软件推荐".into());
        self.activate_app_tab(id, window, cx);
    }

    fn drain_file_nav_events(&mut self) {
        let events = self.files.take_nav_events();
        for ev in events {
            self.push_nav_step(NavStep::Dir {
                file_tab: ev.tab,
                pane: ev.pane,
                from: ev.from,
                to: ev.to,
            });
        }
    }

    fn push_nav_step(&mut self, step: NavStep) {
        self.nav_back.push(step);
        if self.nav_back.len() > 100 {
            self.nav_back.remove(0);
        }
        self.nav_forward.clear();
    }

    fn record_tab_step(&mut self, from: u64, to: u64) {
        if self.nav_suppress || from == to || from == u64::MAX {
            return;
        }
        self.drain_file_nav_events();
        self.push_nav_step(NavStep::Tab { from, to });
    }

    fn apply_nav_step(
        &mut self,
        step: &NavStep,
        going_back: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match step {
            NavStep::Tab { from, to } => {
                let target = if going_back { *from } else { *to };
                if !self.tabs.iter().any(|t| t.id == target) {
                    return false;
                }
                self.nav_suppress = true;
                self.activate_app_tab(target, window, cx);
                self.nav_suppress = false;
                true
            }
            NavStep::Dir {
                file_tab,
                pane,
                from,
                to,
            } => {
                if self.active != Tab::Files
                    && let Some(id) = self
                        .tabs
                        .iter()
                        .find(|t| t.kind == Tab::Files)
                        .map(|t| t.id)
                {
                    self.nav_suppress = true;
                    self.activate_app_tab(id, window, cx);
                    self.nav_suppress = false;
                }
                self.files.restore_nav_dir(
                    *file_tab,
                    *pane,
                    from.clone(),
                    to.clone(),
                    going_back,
                    window,
                    cx,
                )
            }
        }
    }

    pub(crate) fn handle_mouse_navigation(
        &mut self,
        direction: gpui_kit::NavigationDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drain_file_nav_events();
        let moved = match direction {
            gpui_kit::NavigationDirection::Back => {
                let mut moved = false;
                while let Some(step) = self.nav_back.pop() {
                    if self.apply_nav_step(&step, true, window, cx) {
                        self.nav_forward.push(step);
                        moved = true;
                        break;
                    }
                }
                moved
            }
            gpui_kit::NavigationDirection::Forward => {
                let mut moved = false;
                while let Some(step) = self.nav_forward.pop() {
                    if self.apply_nav_step(&step, false, window, cx) {
                        self.nav_back.push(step);
                        moved = true;
                        break;
                    }
                }
                moved
            }
        };
        if moved {
            cx.notify();
        }
    }

    fn current_file_name(&self) -> String {
        match self.active {
            Tab::Image => self
                .image
                .items
                .get(self.image.active)
                .map(|it| it.name.clone())
                .unwrap_or_else(|| "图像查看".into()),
            Tab::Text => self.text.file_name.clone(),
            Tab::Markdown => self.md.file_name.clone(),
            Tab::Office => self.office.file_name.clone(),
            Tab::Archive => self.archive.file_name.clone(),
            Tab::Media => self.media.file_name.clone(),
            Tab::Download => self.download.file_name.clone(),
            Tab::Files => self.files.file_name.clone(),
            Tab::Ai => self.ai.file_name.clone(),
            Tab::Clean => self.clean.file_name.clone(),
            Tab::Monitor => self.monitor.file_name.clone(),
            Tab::Notes => self.notes.file_name.clone(),
            Tab::Clipboard => self.clipboard.file_name.clone(),
            Tab::Desktop => self.desktop.file_name.clone(),
            Tab::Recommend => self.recommend.file_name.clone(),
        }
    }

    fn tick_interval_ms(&self) -> u64 {
        if self.media.is_playing()
            || self.pending_cli_extract.is_some()
            || (matches!(self.active, Tab::Image) && self.image.is_animating())
        {
            16
        } else if self.files.is_busy() {
            33
        } else if self.ai.is_active() {
            60
        } else if self.ai_dock.is_some() {
            80
        } else if self.archive.is_busy()
            || self.image.is_busy()
            || self.text.is_indexing()
            || self.download.is_active()
            || self.media.is_active()
            || self.clean.is_active()
            || self.monitor.is_loading()
            || self.notes.dirty
        {
            100
        } else {
            250
        }
    }

    fn update_side_hover_from_pointer(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        cx: &mut Context<Self>,
    ) {
        let history_cfg = cx.global::<Prefs>().layout.history;
        let history_applies = cx.global::<Prefs>().history_applies_to(self.active.key());
        let history_pinned = cx.global::<Prefs>().history_pinned;
        let gallery_pinned = cx.global::<Prefs>().image_gallery_pinned;
        let content_top = 32.0 + if self.tabs.len() > 1 { 34.0 } else { 0.0 } + 44.0;
        let in_content = y >= content_top;
        let mut changed = false;

        if self.active != Tab::Files
            && history_applies
            && history_cfg.enabled
            && history_cfg.mode == PanelMode::Docked
            && !matches!(history_cfg.side, DockSide::Top | DockSide::Bottom)
            && !history_pinned
        {
            let panel = cx.global::<Prefs>().history_width() + HISTORY_PANEL_GAP;
            let should = in_content
                && match history_cfg.side {
                    DockSide::Left => {
                        x <= AUTO_HIDE_EDGE_PX
                            || (self.history_hovered
                                && x <= panel + AUTO_HIDE_EDGE_PX + AUTO_HIDE_KEEP_PX)
                    }
                    DockSide::Right => {
                        x >= width - AUTO_HIDE_EDGE_PX
                            || (self.history_hovered
                                && x >= width - panel - AUTO_HIDE_EDGE_PX - AUTO_HIDE_KEEP_PX)
                    }
                    _ => false,
                };
            if self.history_hovered != should {
                self.history_hovered = should;
                changed = true;
            }
        }

        if self.active == Tab::Image && self.image.gallery.len() > 1 && !gallery_pinned {
            let panel = crate::views::image::GALLERY_PANEL_W;
            let should = in_content
                && (x >= width - AUTO_HIDE_EDGE_PX
                    || (self.image.gallery_hovered
                        && x >= width - panel - AUTO_HIDE_EDGE_PX - AUTO_HIDE_KEEP_PX));
            if self.image.gallery_hovered != should {
                self.image.gallery_hovered = should;
                changed = true;
            }
        }

        if changed {
            cx.notify();
        }
    }

    fn clear_side_hover(&mut self, cx: &mut Context<Self>) {
        if self.history_hovered || self.image.gallery_hovered {
            self.history_hovered = false;
            self.image.gallery_hovered = false;
            cx.notify();
        }
    }

    /// 统一解压入口：选目标目录 → 后台解压 → 统一提示文案；`in_files` 决定提示显示在哪个视图。
    fn extract_with_dialog(
        &mut self,
        path: std::path::PathBuf,
        label: String,
        entry: Option<String>,
        in_files: bool,
        cx: &mut Context<Self>,
    ) {
        crate::dialog::pick_folder_ctx(
            cx,
            |dialog| dialog.set_title(crate::i18n::t("选择解压目标文件夹")),
            move |picked, this, cx| {
                let Some(dest) = picked else {
                    let msg = Some("已取消解压".into());
                    if in_files {
                        this.files.notice = msg;
                    } else {
                        this.archive.notice = msg;
                    }
                    cx.notify();
                    return;
                };
                let password = if !in_files && this.archive.path.as_deref() == Some(path.as_path())
                {
                    this.archive.password.clone().filter(|p| !p.is_empty())
                } else {
                    None
                };
                this.start_extract(
                    ExtractRequest {
                        path,
                        dest,
                        label,
                        entry,
                        in_files,
                    },
                    password,
                    cx,
                );
                cx.notify();
            },
        );
    }

    fn start_extract(
        &mut self,
        req: ExtractRequest,
        password: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let msg = Some(format!("正在解压 {} …", req.label));
        if req.in_files {
            self.files.notice = msg;
        } else {
            self.archive.notice = msg;
        }
        self.pending_extract = Some(req.clone());
        if req.in_files {
            self.files.spawn_op(move || {
                let cancel = Arc::new(AtomicBool::new(false));
                crate::archive::extract_to_message(
                    &req.path,
                    &req.dest,
                    req.entry.as_deref(),
                    &cancel,
                    password.as_deref(),
                )
            });
        } else {
            self.archive.spawn_op(move |cancel: Arc<AtomicBool>| {
                crate::archive::extract_to_message(
                    &req.path,
                    &req.dest,
                    req.entry.as_deref(),
                    &cancel,
                    password.as_deref(),
                )
            });
        }
        cx.notify();
    }

    fn do_create_archive(
        &mut self,
        out: PathBuf,
        files: Vec<PathBuf>,
        password: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let password = password.filter(|p| !p.is_empty());
        match crate::archive::create_archive(&out, &files, password.as_deref()) {
            Ok(sum) => {
                self.route_path(out, window, cx);
                self.archive.notice = Some(format!(
                    "已创建{}压缩包（{} 个文件，{}）",
                    if password.is_some() { "加密" } else { "" },
                    sum.files,
                    crate::views::format_size(sum.bytes.min(usize::MAX as u64) as usize)
                ));
            }
            Err(e) => self.archive.notice = Some(format!("创建失败：{e}")),
        }
        cx.notify();
    }

    fn present_pending_password_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.password_prompt.is_some() {
            return;
        }
        if let Some(failure) = self.archive.take_password_failure() {
            match failure {
                crate::views::archive::PasswordFailure::Open { path, error } => {
                    let err = if error == crate::archive::PW_WRONG {
                        Some(crate::i18n::t("密码错误，请重试").into())
                    } else {
                        None
                    };
                    self.open_password_prompt(
                        crate::i18n::t("输入压缩包密码"),
                        crate::i18n::t("该压缩包已加密，请输入密码："),
                        "确定",
                        PasswordAction::OpenArchive { path },
                        false,
                        err,
                        window,
                        cx,
                    );
                }
                crate::views::archive::PasswordFailure::Preview {
                    entry, kind, error, ..
                } => {
                    let err = if error == crate::archive::PW_WRONG {
                        Some(crate::i18n::t("密码错误，请重试").into())
                    } else {
                        None
                    };
                    self.open_password_prompt(
                        crate::i18n::t("输入压缩包密码"),
                        crate::i18n::t("该条目已加密，请输入密码后预览："),
                        "确定",
                        PasswordAction::PreviewArchive { entry, kind },
                        false,
                        err,
                        window,
                        cx,
                    );
                }
            }
            return;
        }
        let op_err = self
            .archive
            .take_op_password_error()
            .or_else(|| self.files.take_op_password_error());
        if let Some(error) = op_err
            && let Some(req) = self.pending_extract.clone()
        {
            let err = if error == crate::archive::PW_WRONG {
                Some(crate::i18n::t("密码错误，请重试").into())
            } else {
                None
            };
            self.open_password_prompt(
                crate::i18n::t("输入解压密码"),
                crate::i18n::t("该压缩包已加密，请输入解压密码："),
                "确定",
                PasswordAction::ExtractArchive(req),
                false,
                err,
                window,
                cx,
            );
        }
    }

    fn open_password_prompt(
        &mut self,
        title: &str,
        hint: &str,
        confirm_label: &'static str,
        action: PasswordAction,
        allow_empty: bool,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder(crate::i18n::t("密码"));
            st.set_masked(true, window, cx);
            st
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            |this: &mut Omall, _input, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.confirm_password_prompt(window, cx);
                }
            },
        );
        self.password_prompt = Some(PasswordPrompt {
            title: title.to_string(),
            hint: hint.to_string(),
            confirm_label,
            input: input.clone(),
            action,
            allow_empty,
            error,
            _sub: sub,
        });
        input.update(cx, |st, cx| st.focus(window, cx));
        cx.notify();
    }

    fn confirm_password_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.password_prompt.as_ref() else {
            return;
        };
        let pwd = prompt.input.read(cx).value().to_string();
        if !prompt.allow_empty && pwd.is_empty() {
            if let Some(p) = self.password_prompt.as_mut() {
                p.error = Some("请输入密码".into());
            }
            cx.notify();
            return;
        }
        let Some(prompt) = self.password_prompt.take() else {
            return;
        };
        match prompt.action {
            PasswordAction::OpenArchive { path } => {
                self.archive.open_with_password(path, Some(pwd));
                cx.notify();
            }
            PasswordAction::PreviewArchive { entry, kind } => {
                self.archive
                    .retry_preview_with_password(entry, kind, Some(pwd));
                cx.notify();
            }
            PasswordAction::ExtractArchive(req) => {
                if !req.in_files && self.archive.path.as_deref() == Some(req.path.as_path()) {
                    self.archive.password = Some(pwd.clone());
                }
                self.start_extract(req, Some(pwd), cx);
            }
            PasswordAction::CreateArchive { out, files } => {
                self.do_create_archive(out, files, Some(pwd), window, cx);
            }
        }
    }

    fn cancel_password_prompt(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.password_prompt.take() else {
            return;
        };
        match prompt.action {
            PasswordAction::OpenArchive { .. } => {
                if self.archive.doc.is_none() {
                    self.archive.error = Some("需要密码，已取消打开".into());
                }
            }
            PasswordAction::PreviewArchive { .. } => {
                self.archive.notice = Some("已取消输入密码".into());
            }
            PasswordAction::ExtractArchive(req) => {
                if req.in_files {
                    self.files.notice = Some("已取消解压（需要密码）".into());
                } else {
                    self.archive.notice = Some("已取消解压（需要密码）".into());
                }
            }
            PasswordAction::CreateArchive { .. } => {}
        }
        cx.notify();
    }

    fn handle_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let action = cx.global::<Prefs>().close_action;
        match action {
            CloseAction::Exit => {
                let auto_update = cx.global::<Prefs>().auto_update;
                crate::update::install_on_exit_if_ready(auto_update);
                self.close_ai_dock(cx);
                self.tray.stop();
                self.hotkey.stop();
                crate::record::shutdown();
                self.desktop.shutdown();
                true
            }
            CloseAction::MinimizeToTray => {
                self.minimize_to_tray(window, cx);
                false
            }
            CloseAction::Ask => {
                if !self.close_prompt {
                    self.close_prompt = true;
                    self.close_remember = false;
                    cx.notify();
                }
                false
            }
        }
    }

    fn minimize_to_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_prompt = false;
        self.close_remember = false;
        let hwnd = crate::tray::window_hwnd(window);
        if hwnd != 0 {
            self.tray.show(hwnd);
            unsafe {
                use windows_sys::Win32::Foundation::HWND;
                use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
                ShowWindow(hwnd as HWND, SW_HIDE);
            }
        } else {
            window.minimize_window();
        }
        cx.notify();
    }

    fn close_prompt_choose(
        &mut self,
        action: CloseAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let remember = self.close_remember;
        self.close_prompt = false;
        self.close_remember = false;
        if remember {
            let mut prefs = cx.global::<Prefs>().clone();
            prefs.close_action = action;
            crate::settings::commit_prefs(cx, &prefs);
        }
        match action {
            CloseAction::MinimizeToTray => self.minimize_to_tray(window, cx),
            CloseAction::Exit => {
                let auto_update = cx.global::<Prefs>().auto_update;
                crate::update::install_on_exit_if_ready(auto_update);
                self.tray.stop();
                self.hotkey.stop();
                crate::record::shutdown();
                self.desktop.shutdown();
                cx.quit();
            }
            CloseAction::Ask => {}
        }
        cx.notify();
    }

    fn cancel_close_prompt(&mut self, cx: &mut Context<Self>) {
        self.close_prompt = false;
        self.close_remember = false;
        cx.notify();
    }

    pub(crate) fn extract_archive_dialog(
        &mut self,
        path: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "压缩包".into());
        self.extract_with_dialog(path, label, None, false, cx);
    }

    pub(crate) fn extract_archive_entry_dialog(&mut self, entry: String, cx: &mut Context<Self>) {
        let Some(path) = self.archive.path.clone() else {
            self.archive.notice = Some("请先打开一个压缩包".into());
            cx.notify();
            return;
        };
        self.extract_with_dialog(path, entry.clone(), Some(entry), false, cx);
    }

    pub(crate) fn extract_selected_file_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.files.selected_entry() else {
            self.files.notice = Some("请先选择一个压缩包".into());
            cx.notify();
            return;
        };
        self.extract_with_dialog(entry.path, entry.name, None, true, cx);
    }
}

pub(crate) fn caption_button(
    id: &'static str,
    icon: Icon,
    area: WindowControlArea,
    close: bool,
) -> Stateful<Div> {
    let fg = if close { theme::ink() } else { theme::ink2() };
    div()
        .id(id)
        .w(px(46.))
        .h(px(44.))
        .flex()
        .items_center()
        .justify_center()
        .window_control_area(area)
        .hover(move |s| {
            if close {
                s.bg(theme::danger()).text_color(theme::danger_ink())
            } else {
                s.bg(theme::hover_strong())
            }
        })
        .active(move |s| {
            if close {
                s.bg(theme::danger_press())
            } else {
                s.bg(theme::press())
            }
        })
        .child(assets::icon(icon, 14., fg))
}
