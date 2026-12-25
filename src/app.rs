use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;
use std::time::Duration;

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
    pub const ALL: [Tab; 14] = [
        Tab::Image,
        Tab::Text,
        Tab::Markdown,
        Tab::Office,
        Tab::Archive,
        Tab::Media,
        Tab::Download,
        Tab::Ai,
        Tab::Clean,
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
            Tab::Notes => PanelId::Notes,
            Tab::Clipboard => PanelId::Clipboard,
            Tab::Desktop => PanelId::Desktop,
            Tab::Recommend => PanelId::Recommend,
        }
    }

    pub fn enabled_in(self, prefs: &Prefs) -> bool {
        prefs.layout.panel(self.panel_id()).enabled
    }

    pub fn manifest<'a>(self, manifests: &'a BuiltinManifests) -> &'a crate::manifest::Manifest {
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
            .py(px(4.))
            .rounded(px(7.))
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::accent())
            .text_size(px(12.))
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
    feature_enabled: [bool; 14],
    /// 单实例设置窗口句柄与视图，保证设置窗口始终只有一个。
    settings_window: Option<(AnyWindowHandle, Entity<SettingsView>)>,
    settings_opening: bool,
    settings_pending_tab: Option<SettingsTab>,
    /// 单实例浏览器弹窗（持有窗口句柄与弱引用，窗口关闭后视图释放，避免 WebView2 残留）。
    browser_window: Option<(AnyWindowHandle, WeakEntity<crate::views::browser::BrowserView>)>,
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
    Theme::change(if p.dark { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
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
        "recommend.open_ibisoffice" | "recommend.open_argus" | "recommend.open_lightc"
        | "recommend.open_arke" => Icon::Download,
        "ai.new" => Icon::Plus,
        "ai.settings" => Icon::Settings,
        _ => Icon::Open,
    }
}

fn restore_window_foreground(window: &Window) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
        };
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(win) = handle.as_raw()
        {
            let hwnd = win.hwnd.get() as HWND;
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                } else {
                    ShowWindow(hwnd, SW_SHOW);
                }
                SetForegroundWindow(hwnd);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
    }
}


fn ai_dock_initial_bounds(main_bounds: Bounds<Pixels>, width: f32) -> Bounds<Pixels> {
    let mx = main_bounds.origin.x.as_f32();
    let my = main_bounds.origin.y.as_f32();
    let mw = main_bounds.size.width.as_f32();
    let mh = main_bounds.size.height.as_f32();
    let width = width.clamp(300.0, 560.0);
    Bounds::new(point(px(mx + mw + 4.0), px(my)), size(px(width), px(mh)))
}

#[cfg(windows)]
fn window_outer_rect(hwnd: isize) -> Option<(f32, f32, f32, f32)> {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    if hwnd == 0 {
        return None;
    }
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetWindowRect(hwnd as HWND, &mut r) } == 0 {
        return None;
    }
    Some((
        r.left as f32,
        r.top as f32,
        (r.right - r.left) as f32,
        (r.bottom - r.top) as f32,
    ))
}

#[cfg(not(windows))]
fn window_outer_rect(_hwnd: isize) -> Option<(f32, f32, f32, f32)> {
    None
}

fn ai_dock_outer_target(
    main_rect: (f32, f32, f32, f32),
    side_width: f32,
) -> (f32, f32, f32, f32) {
    let (mx, my, mw, mh) = main_rect;
    let width = side_width.clamp(300.0, 720.0);
    let gap = 4.0;
    let mut x = mx + mw + gap;
    let mut y = my;
    let height = mh;
    let monitors = crate::desktop::win::monitors();
    let center_x = mx + mw / 2.0;
    let center_y = my + mh / 2.0;
    let work = monitors
        .iter()
        .find(|m| {
            center_x >= m.bounds.x
                && center_x <= m.bounds.x + m.bounds.w
                && center_y >= m.bounds.y
                && center_y <= m.bounds.y + m.bounds.h
        })
        .or_else(|| monitors.first())
        .map(|m| (m.work.x, m.work.y, m.work.w, m.work.h));
    if let Some((wx, wy, ww, wh)) = work {
        if x + width > wx + ww {
            x = (wx + ww - width).max(wx);
        }
        let h = height.min(wh);
        y = my.clamp(wy, (wy + wh - h).max(wy));
        return (x, y, width, h);
    }
    (x, y, width, height)
}

fn apply_ai_dock_window(main_hwnd: isize, side_hwnd: isize, rect: (f32, f32, f32, f32)) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GWLP_HWNDPARENT, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
        };
        if side_hwnd == 0 {
            return;
        }
        let h = side_hwnd as HWND;
        let (x, y, w, hh) = rect;
        unsafe {
            if main_hwnd != 0 {
                let _ = SetWindowLongPtrW(h, GWLP_HWNDPARENT, main_hwnd as isize);
            }
            SetWindowPos(
                h,
                std::ptr::null_mut(),
                x.round() as i32,
                y.round() as i32,
                w.round() as i32,
                hh.round() as i32,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (main_hwnd, side_hwnd, rect);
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
        let notes = NotesState::new(window, cx);
        let clipboard = crate::views::clipboard::ClipboardState::new(window, cx);
        let desktop = crate::views::desktop::DesktopState::new(window, cx);
        let recommend = crate::views::recommend::RecommendState::new();
        let download_prompt_focus = cx.focus_handle();
        let taskbar_monitor = TaskbarMonitor::new();
        let self_monitor = crate::self_monitor::SelfMonitor::new();
        crate::startup::mark("omall.views_rest");
        let arg_path = cli.path.clone();
        let arg_is_file = arg_path
            .as_ref()
            .map(|p| p.is_file())
            .unwrap_or(false);
        let arg_dir = arg_path
            .as_ref()
            .filter(|p| p.is_dir())
            .cloned();
        let files = FilesState::new(window, cx, arg_dir);
        crate::startup::mark("omall.files_done");

        let find_input = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("查找…")));
        let mut subs = Vec::new();
        let find_sub = find_input.clone();
        subs.push(cx.subscribe_in(
            &find_sub,
            window,
            |this: &mut Omall, input, event: &InputEvent, _window, cx| {
                match event {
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
                }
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
                        let _ = input.update(cx, |st, cx| st.set_value("", window, cx));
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
                    if this.files.sync_show_hidden(cx.global::<Prefs>().files_show_hidden) {
                        changed = true;
                    }
                    if this.files.sync_preview_width(cx.global::<Prefs>().files_preview_width()) {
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
                        this.files
                            .auto_refresh_if_due(this.active == Tab::Files);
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
                        let enabled = prefs.layout.taskbar.enabled;
                        let dark = prefs.is_dark();
                        let font = tb.font_family.trim();
                        let font = if font.is_empty() {
                            "Microsoft YaHei UI"
                        } else {
                            font
                        };
                        let cpu_color =
                            crate::taskbar_monitor::parse_color(&tb.cpu_color, [0x6E, 0xC8, 0xFF]);
                        let memory_color =
                            crate::taskbar_monitor::parse_color(&tb.memory_color, [0xBC, 0xAA, 0xFF]);
                        let network_color =
                            crate::taskbar_monitor::parse_color(&tb.network_color, [0x7F, 0xE0, 0xC0]);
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
    fn handle_cli_request(
        &mut self,
        req: CliRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = req.path else {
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
                Tab::Files | Tab::Ai | Tab::Clean | Tab::Notes | Tab::Clipboard | Tab::Desktop | Tab::Recommend => {}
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

    fn ensure_app_tab(&mut self, kind: Tab, path: Option<std::path::PathBuf>, label: String) -> u64 {
        if let Some(tab) = self.tabs.iter().find(|t| {
            t.kind == kind
                && (matches!(
                    kind,
                    Tab::Files | Tab::Download | Tab::Ai | Tab::Clean | Tab::Notes | Tab::Clipboard | Tab::Desktop | Tab::Recommend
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
            Tab::Download | Tab::Files | Tab::Ai | Tab::Clean | Tab::Notes | Tab::Clipboard | Tab::Desktop | Tab::Recommend => {}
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
                    && let Some(id) = self.tabs.iter().find(|t| t.kind == Tab::Files).map(|t| t.id)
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
        let content_top = 32.0
            + if self.tabs.len() > 1 { 34.0 } else { 0.0 }
            + 44.0;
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

        if self.active == Tab::Image
            && self.image.gallery.len() > 1
            && !gallery_pinned
        {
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
                let password = if !in_files
                    && this.archive.path.as_deref() == Some(path.as_path())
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
                    entry,
                    kind,
                    error,
                    ..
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

    fn render_close_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let box_el: AnyElement = if self.close_remember {
            div()
                .w(px(16.))
                .h(px(16.))
                .rounded(px(4.))
                .bg(theme::accent())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::hex(0xffffff))
                        .child("✓"),
                )
                .into_any_element()
        } else {
            div()
                .w(px(16.))
                .h(px(16.))
                .rounded(px(4.))
                .border_1()
                .border_color(theme::stroke_strong())
                .into_any_element()
        };
        let checkbox = div()
            .id("close-remember-toggle")
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.close_remember = !this.close_remember;
                cx.notify();
            }))
            .child(box_el)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("下次不再提醒")),
            );

        let min_btn = div()
            .id("close-minimize-tray")
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(12.))
            .rounded(px(9.))
            .bg(theme::accent().opacity(0.12))
            .border_1()
            .border_color(theme::accent().opacity(0.35))
            .cursor_pointer()
            .hover(|s| s.bg(theme::accent().opacity(0.2)))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::accent())
                    .child(crate::i18n::t("最小化到任务栏")),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(relative(1.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("隐藏到任务栏通知区域，点击托盘图标可恢复")),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.close_prompt_choose(CloseAction::MinimizeToTray, window, cx);
            }));
        let exit_btn = div()
            .id("close-exit-direct")
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(12.))
            .rounded(px(9.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .cursor_pointer()
            .hover(|s| s.bg(theme::hover_strong()))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::ink())
                    .child(crate::i18n::t("直接退出")),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(relative(1.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("关闭窗口并结束 omall 进程")),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.close_prompt_choose(CloseAction::Exit, window, cx);
            }));
        let cancel_btn = div()
            .id("close-prompt-cancel")
            .h(px(28.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(px(7.))
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(theme::ink2())
            .bg(theme::hover_strong())
            .hover(|s| s.bg(theme::stroke()))
            .child(crate::i18n::t("取消"))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.cancel_close_prompt(cx);
            }));

        let card = div()
            .id("close-modal-card")
            .w(px(460.))
            .p(px(18.))
            .rounded(px(12.))
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::stroke_strong())
            .flex()
            .flex_col()
            .gap(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::ink())
                    .child(crate::i18n::t("关闭 omall")),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(relative(1.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("点击关闭按钮时希望如何处理？可在 设置 → 功能开关 → 窗口行为 中修改。")),
            )
            .child(div().flex().gap(px(10.)).child(min_btn).child(exit_btn))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(checkbox)
                    .child(div().flex_1())
                    .child(cancel_btn),
            );
        div()
            .id("close-modal-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::hex(0x000000).opacity(0.35))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(card)
            .into_any_element()
    }

    fn render_password_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(prompt) = &self.password_prompt else {
            return div().into_any_element();
        };
        let input_el = Input::new(&prompt.input)
            .appearance(false)
            .bordered(true)
            .w_full()
            .h(px(32.))
            .px(px(9.))
            .text_size(px(12.5));
        let mut card = div()
            .id("password-modal-card")
            .w(px(380.))
            .p(px(18.))
            .rounded(px(12.))
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::stroke_strong())
            .flex()
            .flex_col()
            .gap(px(10.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::ink())
                    .child(crate::i18n::s(&prompt.title)),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(relative(1.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::s(&prompt.hint)),
            )
            .child(input_el);
        if let Some(err) = &prompt.error {
            card = card.child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::danger())
                    .child(err.clone()),
            );
        }
        card = card.child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .child(
                    div()
                        .id("password-cancel")
                        .h(px(28.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(theme::ink2())
                        .bg(theme::hover_strong())
                        .hover(|s| s.bg(theme::stroke()))
                        .child(crate::i18n::t("取消"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.cancel_password_prompt(cx);
                        })),
                )
                .child(
                    div()
                        .id("password-confirm")
                        .h(px(28.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::accent())
                        .bg(theme::accent().opacity(0.14))
                        .hover(|s| s.bg(theme::accent().opacity(0.22)))
                        .child(crate::i18n::t(prompt.confirm_label))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.confirm_password_prompt(window, cx);
                        })),
                ),
        );
        div()
            .id("password-modal-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::hex(0x000000).opacity(0.35))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(card)
            .into_any_element()
    }

    fn render_more_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let tile = |id: &'static str,
                    icon: Icon,
                    _color: Hsla,
                    label: &'static str,
                    target: &'static str,
                    cx: &mut Context<Self>| {
            let target = target.to_string();
            div()
                .id(id)
                .w_full()
                .h(px(112.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(9.))
                .rounded(px(12.))
                .cursor_pointer()
                .hover(|s| s.bg(theme::hover_strong()))
                .child(
                    div()
                        .w(px(54.))
                        .h(px(54.))
                        .rounded(px(12.))
                        .bg(theme::layer())
                        .border_1()
                        .border_color(theme::stroke())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(icon, 25., theme::ink2())),
                )
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink())
                        .child(crate::i18n::t(label)),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.more_menu_open = false;
                    match target.as_str() {
                        "notes" => this.show_notes_tab(window, cx),
                        "ai" => this.show_ai_tab(window, cx),
                        "clean" => this.show_clean_tab(window, cx),
                        "download" => this.show_download_tab(window, cx),
                        "clipboard" => this.show_clipboard_tab(window, cx),
                        "desktop" => this.show_desktop_tab(window, cx),
                        "recommend" => this.show_recommend_tab(window, cx),
                        "browser" => this.open_browser_window(window, cx),
                        "miniapp" => this.open_miniapp_home(window, cx),
                        _ => {}
                    }
                    cx.notify();
                }))
        };

        let card = div()
            .id("more-functions-popup")
            .w(px(840.))
            .h(px(540.))
            .p(px(28.))
            .rounded(px(22.))
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::stroke_strong())
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div().flex().items_center().justify_end().child(
                    div()
                        .id("more-functions-close")
                        .w(px(26.))
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .text_size(px(17.))
                        .text_color(theme::ink2())
                        .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                        .child("×")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.more_menu_open = false;
                            cx.notify();
                        })),
                ),
            )
            .child(
                div().flex_1().min_h_0().flex().items_center().child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(5)
                        .gap(px(14.))
                        .child(tile(
                            "more-download",
                            Icon::Download,
                            theme::hex(0x0ea5e9),
                            "下载",
                            "download",
                            cx,
                        ))
                        .child(tile(
                            "more-browser",
                            Icon::Browser,
                            theme::hex(0x2563eb),
                            "浏览器",
                            "browser",
                            cx,
                        ))
                        .child(tile(
                            "more-miniapp",
                            Icon::Miniapp,
                            theme::hex(0x0891b2),
                            "小程序",
                            "miniapp",
                            cx,
                        ))
                        .child(tile(
                            "more-clipboard",
                            Icon::Clipboard,
                            theme::hex(0x0d9488),
                            "剪贴板",
                            "clipboard",
                            cx,
                        ))
                        .child(tile(
                            "more-desktop",
                            Icon::Desktop,
                            theme::hex(0x6366f1),
                            "桌面整理",
                            "desktop",
                            cx,
                        ))
                        .child(tile(
                            "more-recommend",
                            Icon::Recommend,
                            theme::hex(0xf59e0b),
                            "软件推荐",
                            "recommend",
                            cx,
                        ))
                        .child(tile(
                            "more-notes",
                            Icon::Markdown,
                            theme::accent(),
                            "记事本",
                            "notes",
                            cx,
                        ))
                        .child(tile(
                            "more-ai",
                            Icon::Ai,
                            theme::hex(0x8b5cf6),
                            "AI 对话",
                            "ai",
                            cx,
                        ))
                        .child(tile(
                            "more-clean",
                            Icon::Clean,
                            theme::hex(0x10b981),
                            "系统清理",
                            "clean",
                            cx,
                        )),
                ),
            )
            .child(
                div()
                    .text_center()
                    .text_size(px(12.))
                    .text_color(theme::ink2().opacity(0.8))
                    .child(crate::i18n::t("后续更多功能将陆续加入")),
            );

        div()
            .id("more-functions-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::hex(0x000000).opacity(0.28))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.more_menu_open = false;
                    cx.notify();
                }),
            )
            .child(card)
            .into_any_element()
    }

    fn wrap_password_modal(&self, mut base: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        if self.password_prompt.is_some() {
            base = div()
                .size_full()
                .relative()
                .child(base)
                .child(self.render_password_modal(cx))
                .into_any_element();
        }
        if self.close_prompt {
            base = div()
                .size_full()
                .relative()
                .child(base)
                .child(self.render_close_modal(cx))
                .into_any_element();
        }
        if self.more_menu_open {
            base = div()
                .size_full()
                .relative()
                .child(base)
                .child(self.render_more_menu(cx))
                .into_any_element();
        }
        if self.download_prompt.is_some() {
            base = div()
                .size_full()
                .relative()
                .child(base)
                .child(self.render_download_prompt_modal(cx))
                .into_any_element();
        }
        base
    }

    /// 模态弹窗打开时拦截底层视图快捷键（含下载确认、密码、关闭确认、更多功能）。
    pub(crate) fn modal_blocks_pane_keys(&self) -> bool {
        self.download_prompt.is_some()
            || self.password_prompt.is_some()
            || self.close_prompt
            || self.more_menu_open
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

    pub(crate) fn extract_archive_entry_dialog(
        &mut self,
        entry: String,
        cx: &mut Context<Self>,
    ) {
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

    fn shortcut_matches(shortcut: &str, ev: &KeyDownEvent) -> bool {
        let mut ctrl = false;
        let mut shift = false;
        let mut alt = false;
        let mut key = String::new();
        for part in shortcut.split('+') {
            let lower = part.trim().to_ascii_lowercase();
            match lower.as_str() {
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                "alt" => alt = true,
                "" => key = "+".to_string(),
                other => key = other.to_string(),
            }
        }
        if key.is_empty() {
            return false;
        }
        let m = &ev.keystroke.modifiers;
        m.control == ctrl
            && m.shift == shift
            && m.alt == alt
            && ev.keystroke.key.eq_ignore_ascii_case(&key)
    }

    /// 全局快捷键事件：截图打开选区覆盖层，录屏在录制中切换停止。
    fn handle_hotkey_event(&mut self, ev: HotkeyEvent, cx: &mut Context<Self>) {
        match ev {
            HotkeyEvent::Screenshot => {
                if crate::screenshot::overlay_active() {
                    return;
                }
                let save_dir = cx.global::<Prefs>().shortcuts.save_dir_path();
                crate::views::overlay::open_overlay(
                    crate::screenshot::OverlayMode::Screenshot,
                    save_dir,
                    cx,
                );
            }
            HotkeyEvent::Recording => {
                if crate::record::is_recording() {
                    crate::record::stop();
                    return;
                }
                if crate::screenshot::overlay_active() {
                    return;
                }
                let save_dir = cx.global::<Prefs>().shortcuts.save_dir_path();
                crate::views::overlay::open_overlay(
                    crate::screenshot::OverlayMode::RecordRegion,
                    save_dir,
                    cx,
                );
            }
        }
    }

    /// 根节点统一承接 manifest 中声明的快捷键（文件管理已有自己的键盘处理）。
    fn handle_manifest_shortcut(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modal_blocks_pane_keys() {
            return false;
        }
        if self.active == Tab::Files {
            return false;
        }
        // 功能关闭时不响应其 manifest 快捷键。
        if !self.active.enabled_in(cx.global::<Prefs>()) {
            return false;
        }
        let manifest = self.active.manifest(&self.manifests);
        let Some(cmd) = manifest
            .commands
            .iter()
            .find(|c| {
                c.shortcut
                    .as_deref()
                    .is_some_and(|s| Self::shortcut_matches(s, ev))
            })
            .cloned()
        else {
            return false;
        };
        self.handle_command(&cmd.id, window, cx);
        true
    }

    pub(crate) fn handle_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "ai.new" => {
                self.ai.new_chat(window, cx);
                cx.notify();
            }
            "clean.scan" => {
                self.clean.start_scan();
                cx.notify();
            }
            "clean.clean" => {
                self.clean.request_clean();
                cx.notify();
            }
            "ai.settings" => {
                self.open_settings(window, cx, SettingsTab::Ai);
            }
            "image.open" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("图片"),
                            crate::views::IMAGE_EXTS,
                        )
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "image.prev" => self.image.prev(),
            "image.next" => self.image.next(),
            "image.find" => self.open_pdf_find(window, cx),
            "image.zoom_out" => self.image.zoom_out(),
            "image.zoom_in" => self.image.zoom_in(),
            "image.rotate" => self.image.rotate_right(),
            "image.fit" => self.image.fit(),
            "image.set_wallpaper" => {
                match self.image.set_wallpaper() {
                    Ok(()) => self.image.notice = Some("已设为桌面壁纸".into()),
                    Err(e) => self.image.notice = Some(format!("设置壁纸失败：{e}")),
                }
            }
            "text.open" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("文本"),
                            &[
                                "txt", "log", "json", "xml", "yaml", "yml", "toml", "ini",
                                "csv", "md",
                            ],
                        )
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "text.find" => self.open_text_find(false, window, cx),
            "text.replace" => self.open_text_find(true, window, cx),
            "text.save" => {
                if self.text.path.is_some() {
                    self.text.save(cx);
                } else {
                    let file_name = self.text.file_name.clone();
                    let text = self.text.editor.read(cx).value().to_string();
                    crate::dialog::save_file(
                        window,
                        cx,
                        move |dialog| dialog.set_file_name(file_name),
                        |picked, this, _window, cx| {
                            if let Some(path) = picked {
                                this.text.write_to(path, text);
                                cx.notify();
                            }
                        },
                    );
                }
            }
            "md.open" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            "Markdown",
                            &["md", "markdown", "mdown", "mkd", "txt"],
                        )
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "md.find" => self.open_markdown_find(false, window, cx),
            "md.replace" => self.open_markdown_find(true, window, cx),
            "md.save" => {
                if self.md.path.is_some() {
                    self.md.save(cx);
                } else {
                    let file_name = self.md.file_name.clone();
                    let text = self.md.editor.read(cx).value().to_string();
                    crate::dialog::save_file(
                        window,
                        cx,
                        move |dialog| dialog.set_file_name(file_name),
                        |picked, this, _window, cx| {
                            if let Some(path) = picked {
                                this.md.write_to(path, text);
                                cx.notify();
                            }
                        },
                    );
                }
            }
            "md.toggle" => {
                self.md.mode = match self.md.mode {
                    MdMode::Read => MdMode::Edit,
                    MdMode::Edit => MdMode::Split,
                    MdMode::Split => MdMode::Read,
                };
            }
            "office.open" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("Office 文档"),
                            &["doc", "docx", "xls", "xlsx", "ppt", "pptx"],
                        )
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "office.find" => self.open_office_find(window, cx),
            "office.edit" => {
                if let Some(path) = self.office.path.clone() {
                    match crate::office::open_as_with_editor(&path) {
                        Ok(()) => {
                            self.office.notice = Some(
                                "已打开系统「打开方式」，请选择本机 Office 编辑软件".into(),
                            )
                        }
                        Err(e) => self.office.notice = Some(e),
                    }
                } else {
                    self.office.notice = Some("请先打开一个 Office 文件".into());
                }
            }
            "archive.open" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("压缩包"),
                            &[
                                "zip", "7z", "rar", "tar", "tgz", "gz", "txz", "xz",
                                "tzst", "zst", "tbz2", "bz2", "lz4", "iso", "cab",
                                "deb", "rpm", "cpio", "jar", "apk", "whl", "epub",
                            ],
                        )
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "archive.extract_all" => {
                if let Some(path) = self.archive.path.clone() {
                    self.extract_archive_dialog(path, cx);
                } else {
                    self.archive.notice = Some("请先打开一个压缩包".into());
                }
            }
            "archive.create" => {
                crate::dialog::pick_files(
                    window,
                    cx,
                    |dialog| {
                        dialog.set_title(crate::i18n::t("选择要压缩的文件"))
                    },
                    |picked, _this, window, cx| {
                        let Some(files) = picked else {
                            return;
                        };
                        if files.is_empty() {
                            return;
                        }
                        crate::dialog::save_file(
                            window,
                            cx,
                            |dialog| {
                                dialog
                                    .add_filter(crate::i18n::t("ZIP 压缩包"), &["zip"])
                                    .add_filter(crate::i18n::t("RAR 压缩包"), &["rar"])
                                    .add_filter(crate::i18n::t("7Z 压缩包"), &["7z"])
                                    .add_filter(crate::i18n::t("TAR / 压缩 TAR"), &["tar", "gz", "xz", "zst", "bz2", "lz4"])
                                    .set_file_name("archive.zip")
                            },
                            |picked_out, this, window, cx| {
                                let Some(mut out) = picked_out else {
                                    return;
                                };
                                if out.extension().is_none() {
                                    out.set_extension("zip");
                                }
                                let lower = out
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                                    .unwrap_or_default();
                                let creatable = [
                                    ".zip", ".rar", ".7z", ".tar", ".tar.gz", ".tgz",
                                    ".tar.xz", ".txz", ".tar.zst", ".tzst", ".tar.bz2",
                                    ".tbz2", ".tbz", ".tar.lz4", ".tlz4", ".gz", ".xz",
                                    ".zst", ".bz2", ".lz4",
                                ]
                                .iter()
                                .any(|suffix| lower.ends_with(suffix));
                                if creatable {
                                    this.open_password_prompt(
                                        crate::i18n::t("创建压缩包"),
                                        crate::i18n::t(
                                            "设置压缩密码（留空则不加密）：仅 ZIP 使用 AES-256、RAR 使用 RAR5 AES-256；其他格式请留空",
                                        ),
                                        "创建",
                                        PasswordAction::CreateArchive { out, files },
                                        true,
                                        None,
                                        window,
                                        cx,
                                    );
                                } else {
                                    this.archive.notice = Some(format!(
                                        "不支持的压缩创建格式：{lower}"
                                    ));
                                    cx.notify();
                                }
                            },
                        );
                    },
                );
            }
            "media.open" => {
                let exts: Vec<String> = self
                    .manifests
                    .media
                    .file_bindings
                    .iter()
                    .flat_map(|b| b.extensions.iter().cloned())
                    .collect();
                crate::dialog::pick_file(
                    window,
                    cx,
                    move |dialog| {
                        let refs: Vec<&str> =
                            exts.iter().map(String::as_str).collect();
                        dialog.add_filter(crate::i18n::t("音视频"), &refs)
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "media.toggle_play" => self.media.toggle_play(),
            "media.stop" => self.media.stop(),
            "media.toggle_hwdec" => self.media.toggle_hw(),
            "media.fullscreen" => {
                crate::fullscreen::toggle(window);
                cx.notify();
            }
            "media.open_subtitle" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("字幕文件"),
                            &["srt", "ass", "ssa", "vtt", "sub"],
                        )
                    },
                    |picked, this, _window, cx| {
                        if let Some(path) = picked {
                            this.media.open_subtitle(&path);
                        } else {
                            this.media.notice =
                                Some(crate::i18n::t("已取消加载字幕").to_string());
                        }
                        cx.notify();
                    },
                );
            }
            "media.speed" => self.media.cycle_speed(),
            "download.open_torrent" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("BitTorrent 种子"),
                            &["torrent"],
                        )
                    },
                    |picked, this, _window, cx| {
                        if let Some(path) = picked {
                            this.download.add_torrent_file(&path);
                            cx.notify();
                        }
                    },
                );
            }
            "download.pause_all" => self.download.manager.pause_all(),
            "download.resume_all" => self.download.manager.resume_all(),
            "files.up" => self.files.go_up(window, cx),
            "files.refresh" => self.files.refresh(),
            "files.new_folder" => self.files.new_folder(),
            "files.rename" => self.files.begin_rename(window, cx),
            "files.delete" => self.files.begin_delete(),
            "recommend.open_ibisoffice" => self.open_recommend_target("ibisoffice"),
            "recommend.open_argus" => self.open_recommend_target("argus"),
            "recommend.open_lightc" => self.open_recommend_target("lightc"),
            "recommend.open_arke" => self.open_recommend_target("arke"),
            _ => {}
        }
        cx.notify();
    }

    fn tab_label(&self, tab: &AppTab) -> String {
        if tab.kind == Tab::Files {
            if self.files.file_name.trim().is_empty() {
                "文件管理".to_string()
            } else {
                self.files.file_name.clone()
            }
        } else {
            tab.label.clone()
        }
    }

    fn render_app_tabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.tabs.len() <= 1 {
            return None;
        }
        let mut tabs: Vec<AnyElement> = Vec::new();
        for tab in &self.tabs {
            let id = tab.id;
            let active = id == self.active_tab_id;
            let label = crate::i18n::s(&self.tab_label(tab));
            let icon = tab.kind.icon();
            let closable = true;
            let mut row = div()
                .id(SharedString::from(format!("app-tab-{id}")))
                .max_w(px(210.))
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(8.))
                .border_1()
                .border_color(if active {
                    theme::stroke()
                } else {
                    theme::accent().opacity(0.0)
                })
                .cursor_pointer()
                .text_size(px(12.))
                .when(active, |d| {
                    d.bg(theme::card())
                        .text_color(theme::ink())
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!active, |d| d.text_color(theme::ink2()))
                .hover(|s| s.bg(theme::panel_bg()).text_color(theme::ink()))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.activate_app_tab(id, window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                        this.app_tab_menu = Some((
                            id,
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32(),
                        ));
                        this.menu_open = false;
                        this.view_context_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_drag(
                    AppTabDrag {
                        id,
                        label: label.clone(),
                    },
                    |drag, _, _, cx| {
                        cx.new(|_| AppTabDragGhost {
                            label: drag.label.clone(),
                        })
                    },
                )
                .on_drop(cx.listener(move |this, drag: &AppTabDrag, _window, cx| {
                    this.reorder_app_tab(drag.id, id);
                    cx.notify();
                }))
                .child(assets::icon(
                    icon,
                    13.,
                    if active {
                        theme::accent()
                    } else {
                        theme::ink2().opacity(0.75)
                    },
                ))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(label),
                );
            if closable {
                row = row.child(
                    div()
                        .id(SharedString::from(format!("app-tab-close-{id}")))
                        .w(px(16.))
                        .h(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_size(px(11.))
                        .text_color(theme::ink2().opacity(0.7))
                        .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.close_app_tab(id, window, cx);
                        }))
                        .child("×"),
                );
            }
            tabs.push(row.into_any_element());
        }
        Some(
            div()
                .h(px(38.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(10.))
                .bg(theme::window_bg())
                .border_b_1()
                .border_color(theme::stroke())
                .overflow_hidden()
                .children(tabs)
                .into_any_element(),
        )
    }

    fn render_app_tab_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((tab_id, mx, my)) = self.app_tab_menu else {
            return div().into_any_element();
        };
        let Some(index) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return div().into_any_element();
        };
        let count = self.tabs.len();
        let card = theme::panel_bg();
        let ink = theme::ink();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let item = |id: &'static str, label: &'static str, enabled: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(28.))
                .px(px(9.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(!enabled, |d| d.opacity(0.4))
                .text_size(px(12.))
                .text_color(ink)
                .when(enabled, |d| d.hover(move |s| s.bg(soft)))
                .child(crate::i18n::t(label))
        };
        let other_ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.id != tab_id)
            .map(|t| t.id)
            .collect();
        let left_ids: Vec<u64> = self.tabs[..index].iter().map(|t| t.id).collect();
        let right_ids: Vec<u64> = self.tabs[index + 1..].iter().map(|t| t.id).collect();
        let all_ids: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        let rows = vec![
            item("app-tab-ctx-other", "关闭除此之外全部", !other_ids.is_empty())
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.close_app_tabs_batch(&other_ids, Some(tab_id), window, cx);
                }))
                .into_any_element(),
            item("app-tab-ctx-left", "关闭左侧", !left_ids.is_empty())
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.close_app_tabs_batch(&left_ids, Some(tab_id), window, cx);
                }))
                .into_any_element(),
            item("app-tab-ctx-right", "关闭右侧", !right_ids.is_empty())
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.close_app_tabs_batch(&right_ids, Some(tab_id), window, cx);
                }))
                .into_any_element(),
            div().h(px(1.)).bg(line).my(px(3.)).into_any_element(),
            item("app-tab-ctx-all", "关闭所有标签页", count > 0)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.close_app_tabs_batch(&all_ids, None, window, cx);
                }))
                .into_any_element(),
        ];
        div()
            .id("app-tab-ctx-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.app_tab_menu = None;
                    this.menu_open = false;
                    this.view_context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("app-tab-ctx-menu")
                    .absolute()
                    .left(px(mx))
                    .top(px(my))
                    .w(px(180.))
                    .p(px(5.))
                    .rounded(px(9.))
                    .bg(card)
                    .border_1()
                    .border_color(line)
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let file_name = self.current_file_name();
        let menu_fg = if self.menu_open {
            theme::ink()
        } else {
            theme::ink2()
        };
        let menu_btn = div()
            .id("title-menu-btn")
            .w(px(34.))
            .h(px(32.))
            .mr(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .cursor_pointer()
            .when(self.menu_open, |d| d.bg(theme::hover_strong()))
            .hover(|s| s.bg(theme::hover_strong()))
            .child(assets::icon(Icon::Menu, 16., menu_fg))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.menu_open = !this.menu_open;
                cx.notify();
            }));
        div()
            .h(px(44.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(px(14.))
            .bg(theme::window_bg())
            .border_b_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(img(assets::brand_image()).w(px(22.)).h(px(22.)))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::ink())
                            .child("omall"),
                    ),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(14.))
                    .mx(px(12.))
                    .bg(theme::stroke()),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(12.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::s(&file_name)),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(menu_btn)
            .child(caption_button("win-min", Icon::WinMin, WindowControlArea::Min, false))
            .child(if window.is_maximized() {
                caption_button("win-restore", Icon::WinMax, WindowControlArea::Max, false)
                    .into_any_element()
            } else {
                caption_button("win-max", Icon::WinMax, WindowControlArea::Max, false)
                    .into_any_element()
            })
            .child(caption_button("win-close", Icon::WinClose, WindowControlArea::Close, true))
    }

    /// 顶部工具菜单栏：根据当前打开的视图，渲染其 manifest 声明的工具栏命令。
    fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
        // 功能关闭时不渲染该功能的工具栏命令，避免绕过入口门禁。
        if !self.active.enabled_in(cx.global::<Prefs>()) {
            return div();
        }
        let manifest = self.active.manifest(&self.manifests);
        let tab_icon = self.active.icon();
        let commands = manifest.toolbar_commands("viewer.toolbar");
        let title = crate::i18n::s(&manifest.name);
        let version = manifest.version.clone();

        let mut els: Vec<AnyElement> = Vec::new();
        for cmd in commands {
            if cmd.id == "md.toggle" {
                continue;
            }
            let icon = command_icon(&cmd.id);
            let label = crate::i18n::s(&cmd.title);
            let is_open = cmd.id.ends_with(".open");
            let fg = if is_open { theme::accent() } else { theme::ink2() };
            let cmd_id = cmd.id.clone();
            els.push(
                div()
                    .id(SharedString::from(format!("toolbar-{}", cmd.id)))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_weight(if is_open {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(fg)
                    .when(is_open, |d| d.bg(theme::accent_soft()))
                    .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                    .child(assets::icon(icon, 16., fg))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.handle_command(&cmd_id, window, cx);
                    }))
                    .into_any_element(),
            );
        }

        div()
            .h(px(54.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(14.))
            .bg(theme::card())
            .border_b_1()
            .border_color(theme::stroke())
            .children(els)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(24.))
                    .px(px(4.))
                    .child(assets::icon(tab_icon, 13., theme::ink2().opacity(0.75)))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::ink2())
                            .child(format!("{title} · v{version}")),
                    ),
            )
    }

    pub(crate) fn open_settings(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
        tab: SettingsTab,
    ) {
        if let Some((handle, view)) = self.settings_window.clone() {
            if cx
                .update_window(handle, |_root, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                let _ = view.update(cx, |view, cx| {
                    if view.tab != tab {
                        view.tab = tab;
                        view.feature_detail = None;
                        view.message = None;
                        cx.notify();
                    }
                });
                return;
            }
            self.settings_window = None;
        }
        if self.settings_opening {
            self.settings_pending_tab = Some(tab);
            return;
        }
        self.settings_opening = true;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1120.), px(760.)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("omall · {}", crate::i18n::t("设置")).into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(920.), px(640.))),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| SettingsView::new(window, cx, tab))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this: &mut Omall, cx| {
                this.settings_opening = false;
                if let Ok((handle, view)) = result {
                    let pending_view = view.clone();
                    this.settings_window = Some((handle, view));
                    if let Some(tab) = this.settings_pending_tab.take() {
                        let _ = pending_view.update(cx, |view, cx| {
                            view.tab = tab;
                            view.feature_detail = None;
                            view.message = None;
                            cx.notify();
                        });
                    }
                    cx.notify();
                } else {
                    this.settings_pending_tab = None;
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_browser_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_browser_with_url(None, window, cx);
    }

    pub(crate) fn open_browser_url(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_browser_with_url(Some(url), window, cx);
    }

    fn open_browser_with_url(
        &mut self,
        url: Option<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((handle, weak)) = self.browser_window.clone() {
            if cx
                .update_window(handle, |_root, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                if let Some(url) = url {
                    let _ = weak.update(cx, |view, cx| view.open_url_from_external(&url, cx));
                }
                return;
            }
            self.browser_window = None;
        }
        if self.browser_opening {
            if let Some(url) = url {
                self.browser_pending_url = Some(url);
            }
            return;
        }
        self.browser_opening = true;
        let title = format!("omall · {}", self.manifests.browser.name);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1180.), px(780.)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(780.), px(520.))),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let initial_url = url;
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| crate::views::browser::BrowserView::new(window, cx, initial_url))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this: &mut Omall, cx| {
                this.browser_opening = false;
                let pending = this.browser_pending_url.take();
                if let Ok((handle, view)) = result {
                    let weak = view.downgrade();
                    this.browser_window = Some((handle, weak));
                    if let Some(url) = pending {
                        let _ = view.update(cx, |view, cx| {
                            view.open_url_from_external(&url, cx);
                        });
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_miniapp_home(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(handle) = self.miniapp_home_window {
            if cx
                .update_window(handle, |_root, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.miniapp_home_window = None;
        }
        if self.miniapp_home_opening {
            return;
        }
        self.miniapp_home_opening = true;
        let title = format!("omall · {}", crate::i18n::t("小程序"));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(860.), px(620.)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(680.), px(480.))),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| crate::views::miniapp::MiniAppHomeView::new(window, cx))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this: &mut Omall, cx| {
                this.miniapp_home_opening = false;
                if let Ok((handle, _view)) = result {
                    this.miniapp_home_window = Some(handle);
                    cx.notify();
                }
            });
        })
        .detach();
    }


    pub(crate) fn detach_ai_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = &self.ai_dock {
            let handle = session.handle;
            let _ = cx.update_window(handle, |_, window, _| window.activate_window());
            return;
        }
        if self.ai_dock_opening {
            return;
        }
        if !Tab::Ai.enabled_in(cx.global::<Prefs>()) {
            return;
        }
        self.ai_dock_opening = true;
        let draft = self.ai.input.read(cx).value().to_string();
        self.ai.input
            .update(cx, |state, cx| state.set_value("", window, cx));
        // 停靠后会话由右侧独立窗口承载，主窗体不再保留重复的 AI 标签。
        self.remove_ai_tab_for_dock(window, cx);
        let shared = std::sync::Arc::new(AiDockShared::new());
        let main_bounds = window.bounds();
        let initial = ai_dock_initial_bounds(
            main_bounds,
            420.0 * theme::ui_scale().clamp(0.85, 1.15),
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(initial)),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("omall · {}", crate::i18n::t("AI 对话")).into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(320.), px(420.))),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let shared_for_window = shared.clone();
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            apply_component_theme(window, cx);
            cx.new(|cx| AiDockView::new(window, cx, shared_for_window, draft))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this: &mut Omall, cx| {
                this.ai_dock_opening = false;
                if let Ok((handle, view)) = result {
                    let side_hwnd = cx
                        .update_window(handle, |_, window, _| crate::tray::window_hwnd(window))
                        .unwrap_or(0);
                    this.ai_dock = Some(AiDockSession {
                        handle,
                        side_hwnd,
                        view: view.downgrade(),
                        shared,
                    });
                    this.sync_ai_dock(cx);
                    this.sync_ai_dock_geometry(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn remove_ai_tab_for_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|t| t.kind == Tab::Ai) else {
            return;
        };
        let was_active = self.tabs[index].id == self.active_tab_id;
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            let id = self.ensure_app_tab(Tab::Files, None, "文件管理".into());
            self.active_tab_id = u64::MAX;
            self.nav_suppress = true;
            self.activate_app_tab(id, window, cx);
            self.nav_suppress = false;
        } else if was_active {
            let target = index.saturating_sub(1).min(self.tabs.len() - 1);
            let id = self.tabs[target].id;
            self.active_tab_id = u64::MAX;
            self.nav_suppress = true;
            self.activate_app_tab(id, window, cx);
            self.nav_suppress = false;
        }
        cx.notify();
    }

    pub(crate) fn dock_ai_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_ai_back_with_draft(window, cx, String::new(), true);
    }

    fn dock_ai_back_with_draft(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        draft: String,
        focus_tab: bool,
    ) {
        let Some(session) = self.ai_dock.take() else {
            return;
        };
        let _ = cx.update_window(session.handle, |_, window, _| {
            window.remove_window();
        });
        if !draft.is_empty() {
            self.ai
                .input
                .update(cx, |state, cx| state.set_value(draft, window, cx));
        }
        if focus_tab {
            self.show_ai_tab(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn export_ai_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut content = String::from("# omall AI 对话

");
        for msg in &self.ai.messages {
            match msg.role {
                crate::ai::Role::User => {
                    content.push_str("## 用户

");
                    content.push_str(&msg.content);
                    content.push_str("

");
                }
                crate::ai::Role::Assistant => {
                    if !msg.content.trim().is_empty() {
                        content.push_str("## AI

");
                        content.push_str(&msg.content);
                        content.push_str("

");
                    }
                }
                _ => {}
            }
        }
        crate::dialog::save_file(
            window,
            cx,
            |dialog| {
                dialog
                    .add_filter("Markdown", &["md"])
                    .set_file_name("omall-ai-chat.md")
            },
            move |picked, this, _window, cx| {
                if let Some(path) = picked {
                    match std::fs::write(&path, content.as_bytes()) {
                        Ok(()) => {
                            this.ai.notice = Some(format!("已导出会话：{}", path.display()));
                        }
                        Err(e) => {
                            this.ai.error = Some(format!("导出失败：{e}"));
                        }
                    }
                    cx.notify();
                }
            },
        );
    }

    pub(crate) fn focus_ai_dock(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.ai_dock {
            let handle = session.handle;
            let _ = cx.update_window(handle, |_, window, _| window.activate_window());
        }
    }

    pub(crate) fn close_ai_dock(&mut self, cx: &mut App) {
        if let Some(session) = self.ai_dock.take() {
            let _ = cx.update_window(session.handle, |_, window, _| {
                window.remove_window();
            });
        }
    }

    fn ai_dock_alive(&self, cx: &mut Context<Self>) -> bool {
        let Some(session) = &self.ai_dock else {
            return false;
        };
        let handle = session.handle;
        cx.update_window(handle, |_, _, _| {}).is_ok()
    }

    pub(crate) fn process_ai_dock_commands(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = &self.ai_dock else {
            return false;
        };
        let shared = session.shared.clone();
        let cmds: Vec<AiDockCommand> = shared
            .commands
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default();
        if cmds.is_empty() {
            return false;
        }
        let mut changed = false;
        for cmd in cmds {
            match cmd {
                AiDockCommand::Send(text) => {
                    self.ai.send_text(text, cx);
                    changed = true;
                }
                AiDockCommand::Stop => {
                    self.ai.stop();
                    changed = true;
                }
                AiDockCommand::NewChat => {
                    self.ai.reset_conversation();
                    changed = true;
                }
                AiDockCommand::ToggleTool(id) => {
                    if !self.ai.expanded_tools.remove(&id) {
                        self.ai.expanded_tools.insert(id);
                    }
                    changed = true;
                }
                AiDockCommand::Regenerate => {
                    self.ai.regenerate(cx);
                    changed = true;
                }
                AiDockCommand::ExportChat => {
                    self.export_ai_chat(window, cx);
                }
                AiDockCommand::Decide(decision) => {
                    self.decide_ai_tool(window, cx, decision);
                    changed = true;
                }
                AiDockCommand::OpenSettings => {
                    self.open_settings(window, cx, SettingsTab::Ai);
                }
                AiDockCommand::DockBack(draft) => {
                    self.dock_ai_back_with_draft(window, cx, draft, true);
                    changed = true;
                }
            }
        }
        changed
    }

    pub(crate) fn sync_ai_dock(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.ai_dock else {
            return;
        };
        let shared = session.shared.clone();
        let view = session.view.clone();
        let prefs = cx.global::<Prefs>();
        let configured =
            !prefs.ai.base_url.trim().is_empty() && !prefs.ai.model.trim().is_empty();
        let format = prefs.ai.format.label().to_string();
        let model = prefs.ai.model.clone();
        let revision = shared
            .snapshot
            .lock()
            .map(|s| s.revision + 1)
            .unwrap_or(1);
        let snapshot = AiDockSnapshot {
            revision,
            messages: self.ai.messages.clone(),
            streaming: self.ai.streaming,
            error: self.ai.error.clone(),
            notice: self.ai.notice.clone(),
            pending_tool: self.ai.pending_tool.clone(),
            expanded_tools: self.ai.expanded_tools.clone(),
            configured,
            format,
            model,
        };
        if let Ok(mut slot) = shared.snapshot.lock() {
            *slot = snapshot;
        }
        let _ = view.update(cx, |view, cx| view.on_external_update(cx));
    }

    fn sync_ai_dock_geometry(&mut self, cx: &mut Context<Self>) {
        let main_hwnd = cx
            .update_window(self.main_window, |_, window, _| crate::tray::window_hwnd(window))
            .unwrap_or(0);
        self.sync_ai_dock_geometry_with_main(main_hwnd, cx);
    }

    fn sync_ai_dock_geometry_with_main(&mut self, main_hwnd: isize, _cx: &mut Context<Self>) {
        if main_hwnd == 0 {
            return;
        }
        let Some(side_hwnd) = self.ai_dock.as_ref().map(|s| s.side_hwnd).filter(|h| *h != 0)
        else {
            return;
        };
        let (Some(main_rect), Some(side_rect)) = (
            window_outer_rect(main_hwnd),
            window_outer_rect(side_hwnd),
        ) else {
            return;
        };
        // 用双方外框矩形对齐：顶边/底边与主窗体一致，宽度保留用户手动调整后的值。
        let target = ai_dock_outer_target(main_rect, side_rect.2);
        apply_ai_dock_window(main_hwnd, side_hwnd, target);
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let items = [
            (SettingsTab::General, "设置", Icon::Settings, "menu-settings"),
            (SettingsTab::About, "关于", Icon::Info, "menu-about"),
        ];
        let mut rows: Vec<AnyElement> = Vec::new();
        rows.push(
            div()
                .id("menu-files")
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(36.))
                .px(px(10.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(theme::ink())
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(Icon::Files, 15., theme::ink2()))
                .child(crate::i18n::t("文件管理"))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.menu_open = false;
                    this.show_files_tab(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        rows.push(
            div()
                .id("menu-browser")
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(36.))
                .px(px(10.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(theme::ink())
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(Icon::Browser, 15., theme::ink2()))
                .child(crate::i18n::t("浏览器"))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.menu_open = false;
                    this.open_browser_window(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        rows.push(
            div()
                .id("menu-miniapp")
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(36.))
                .px(px(10.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(theme::ink())
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(Icon::Miniapp, 15., theme::ink2()))
                .child(crate::i18n::t("小程序"))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.menu_open = false;
                    this.open_miniapp_home(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        rows.push(div().h(px(1.)).bg(theme::stroke_strong()).my(px(2.)).into_any_element());
        for (tab, label, icon, id) in items {
            rows.push(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(theme::ink())
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(icon, 15., theme::ink2()))
                    .child(crate::i18n::t(label))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.menu_open = false;
                        this.open_settings(window, cx, tab);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        div()
            .id("menu-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    if this.menu_open {
                        this.menu_open = false;
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .id("menu-panel")
                    .absolute()
                    .top(px(34.))
                    .right(px(138.))
                    .w(px(228.))
                    .p(px(6.))
                    .rounded(px(10.))
                    .bg(theme::panel_bg())
                    .border_1()
                    .border_color(theme::stroke_strong())
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_history_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.history.entries.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .rounded(px(10.))
                .bg(theme::layer())
                .border_1()
                .border_color(theme::stroke())
                .child(assets::icon(Icon::History, 26., theme::ink2()))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(theme::ink())
                        .child(crate::i18n::t("还没有打开记录")),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme::ink2())
                        .child(crate::i18n::t("打开文件后会出现在这里")),
                )
                .into_any_element();
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, entry) in self.history.entries.iter().enumerate() {
            let icon = match entry.kind.as_str() {
                "image" => Icon::Image,
                "markdown" => Icon::Markdown,
                "office" => Icon::Office,
                "archive" => Icon::Archive,
                "media" => Icon::Media,
                "download" => Icon::Download,
                "files" => Icon::Files,
                _ => Icon::Text,
            };
            let path = std::path::PathBuf::from(&entry.path);
            let time = History::format_time(entry.opened_at);
            rows.push(
                div()
                    .id(SharedString::from(format!("history-item-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(px(8.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(icon, 15., theme::accent()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::ink())
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(entry.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme::ink2())
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(entry.path.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(theme::ink2())
                            .child(time),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if path.is_file() {
                            this.route_path(path.clone(), window, cx);
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
        }
        div()
            .id("history-scroll")
            .size_full()
            .rounded(px(10.))
            .bg(theme::layer())
            .border_1()
            .border_color(theme::stroke())
            .overflow_y_scroll()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(rows)
            .into_any_element()
    }

    fn render_panel(
        &mut self,
        id: PanelId,
        elevated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, icon): (String, Icon) = match id {
            PanelId::History => ("文件历史".to_string(), Icon::History),
            PanelId::Image => (self.manifests.image.name.clone(), Icon::Image),
            PanelId::Text => (self.manifests.text.name.clone(), Icon::Text),
            PanelId::Markdown => (self.manifests.markdown.name.clone(), Icon::Markdown),
            PanelId::Office => (self.manifests.office.name.clone(), Icon::Office),
            PanelId::Archive => (self.manifests.archive.name.clone(), Icon::Archive),
            PanelId::Media => (self.manifests.media.name.clone(), Icon::Media),
            PanelId::Download => (self.manifests.download.name.clone(), Icon::Download),
            PanelId::Files => (self.manifests.files.name.clone(), Icon::Files),
            PanelId::Ai => (self.manifests.ai.name.clone(), Icon::Ai),
            PanelId::Clean => (self.manifests.clean.name.clone(), Icon::Clean),
            PanelId::Notes => (self.manifests.notes.name.clone(), Icon::Markdown),
            PanelId::Clipboard => (self.manifests.clipboard.name.clone(), Icon::Clipboard),
            PanelId::Desktop => (self.manifests.desktop.name.clone(), Icon::Desktop),
            PanelId::Recommend => (self.manifests.recommend.name.clone(), Icon::Recommend),
            PanelId::Taskbar => ("任务栏监控".into(), Icon::Chip),
        };
        let mut header = div()
            .h(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(7.))
            .px(px(12.))
            .bg(if elevated {
                theme::panel_bg()
            } else {
                theme::card()
            })
            .border_b_1()
            .border_color(theme::stroke())
            .child(assets::icon(icon, 14., theme::ink2().opacity(0.75)))
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::ink2())
                    .child(crate::i18n::s(&title)),
            )
            .child(div().flex_1());
        if id == PanelId::History {
            let history_cfg = cx.global::<Prefs>().layout.history;
            if history_cfg.mode == PanelMode::Docked
                && matches!(history_cfg.side, DockSide::Left | DockSide::Right)
            {
                let pinned = cx.global::<Prefs>().history_pinned;
                header = header.child(
                    div()
                        .id("history-pin")
                        .px(px(6.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::hover_strong()))
                        .child(assets::icon(
                            Icon::Pin,
                            12.,
                            if pinned { theme::accent() } else { theme::ink2() },
                        ))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            let mut prefs = cx.global::<Prefs>().clone();
                            prefs.history_pinned = !prefs.history_pinned;
                            crate::settings::commit_prefs(cx, &prefs);
                            this.history_hovered = true;
                            cx.notify();
                        })),
                );
            }
            header = header.child(
                div()
                    .id("history-clear")
                    .px(px(8.))
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(theme::ink2())
                    .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                    .child(crate::i18n::t("清空"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.history.clear();
                        cx.notify();
                    })),
            );
        }
        let body: AnyElement = match id {
            PanelId::History => self.render_history_body(cx),
            PanelId::Image => self.render_image(window, cx),
            PanelId::Text => self.render_text(window, cx),
            PanelId::Markdown => self.render_markdown(window, cx),
            PanelId::Office => self.render_office(window, cx),
            PanelId::Archive => self.render_archive(window, cx),
            PanelId::Media => self.render_media(window, cx),
            PanelId::Download => self.render_download(window, cx),
            PanelId::Files => self.render_files(window, cx),
            PanelId::Ai => self.render_ai(window, cx),
            PanelId::Clean => self.render_clean(window, cx),
            PanelId::Notes => self.render_notes(window, cx),
            PanelId::Clipboard => self.render_clipboard(window, cx),
            PanelId::Desktop => self.render_desktop(window, cx),
            PanelId::Recommend => self.render_recommend(window, cx),
            PanelId::Taskbar => div().into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(if elevated {
                theme::stroke_strong()
            } else {
                theme::stroke()
            })
            .bg(if elevated {
                theme::panel_bg()
            } else {
                theme::window_bg()
            })
            .overflow_hidden()
            .child(header)
            .child(div().flex_1().min_h_0().p(px(8.)).child(body))
            .into_any_element()
    }

    fn render_disabled_feature(&self, cx: &mut Context<Self>) -> AnyElement {
        let icon = self.active.icon();
        let name = crate::i18n::s(&self.active.manifest(&self.manifests).name);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .rounded(px(12.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .w(px(52.))
                    .h(px(52.))
                    .rounded(px(15.))
                    .bg(theme::hover_strong())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(assets::icon(icon, 26., theme::ink2())),
            )
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::ink())
                    .child(crate::i18n::feature_disabled(&name)),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("可在 设置 → 功能开关 中重新开启该功能")),
            )
            .child(
                div()
                    .id("disabled-open-layout")
                    .mt(px(6.))
                    .h(px(32.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .bg(theme::accent().opacity(0.14))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::accent())
                    .hover(|s| s.bg(theme::accent().opacity(0.22)))
                    .child(crate::i18n::t("打开功能开关设置"))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_settings(window, cx, SettingsTab::Layout);
                    })),
            )
            .into_any_element()
    }
}

impl Render for Omall {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        static FIRST_RENDER: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !FIRST_RENDER.swap(true, std::sync::atomic::Ordering::Relaxed)
            && crate::startup::enabled()
        {
            crate::startup::mark("render.first");
            window.on_next_frame(|_, _| crate::startup::mark("render.first_frame_painted"));
        }
        if self.download_prompt.is_some()
            && !self.download_prompt_focus.is_focused(window)
        {
            self.download_prompt_focus.focus(window, cx);
        }
        let native_title = format!("omall | {}", crate::i18n::s(&self.current_file_name()));
        if self.native_title != native_title {
            self.native_title = native_title;
            window.set_window_title(&self.native_title);
        }
        if !self.password_prompt_scheduled
            && self.password_prompt.is_none()
            && (self.archive.has_pending_password() || self.files.has_pending_password())
        {
            self.password_prompt_scheduled = true;
            cx.defer_in(window, |this, window, cx| {
                this.password_prompt_scheduled = false;
                this.present_pending_password_request(window, cx);
            });
        }
        // 中间主区域：当前文件对应的功能视图；功能关闭时显示提示。
        let active_enabled = self.active.enabled_in(cx.global::<Prefs>());
        let center: AnyElement = if active_enabled {
            match self.active {
                Tab::Image => self.render_image(window, cx),
                Tab::Text => self.render_text(window, cx),
                Tab::Markdown => self.render_markdown(window, cx),
                Tab::Office => self.render_office(window, cx),
                Tab::Archive => self.render_archive(window, cx),
                Tab::Media => self.render_media(window, cx),
                Tab::Download => self.render_download(window, cx),
                Tab::Files => self.render_files(window, cx),
                Tab::Ai => self.render_ai(window, cx),
                Tab::Clean => self.render_clean(window, cx),
                Tab::Notes => self.render_notes(window, cx),
                Tab::Clipboard => self.render_clipboard(window, cx),
                Tab::Desktop => self.render_desktop(window, cx),
                Tab::Recommend => self.render_recommend(window, cx),
            }
        } else {
            self.render_disabled_feature(cx)
        };
        if crate::fullscreen::is_fullscreen(window) {
            if !self.fullscreen_focus.is_focused(window) {
                self.fullscreen_focus.focus(window, cx);
            }
            let mut base = div()
                .id("omall-root-fullscreen")
                .track_focus(&self.fullscreen_focus)
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .bg(theme::window_bg())
                .font_family(theme::ui_font_family())
                .text_size(px(theme::ui_font_size()))
                .text_color(theme::ink())
                .on_mouse_down(
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Back),
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.handle_mouse_navigation(gpui_kit::NavigationDirection::Back, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Forward),
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.handle_mouse_navigation(gpui_kit::NavigationDirection::Forward, window, cx);
                    }),
                )
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    let key = ev.keystroke.key.as_str();
                    if crate::fullscreen::is_fullscreen(window) {
                        if key.eq_ignore_ascii_case("escape") {
                            crate::fullscreen::exit(window);
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                        if key.eq_ignore_ascii_case("f11") {
                            crate::fullscreen::toggle(window);
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                    }
                    if this.handle_manifest_shortcut(ev, window, cx) {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .child(div().size_full().min_h_0().min_w_0().child(center));
            if let Some(menu) = self.render_view_context_menu(window, cx) {
                base = base.child(menu);
            }
            if self.app_tab_menu.is_some() {
                base = base.child(self.render_app_tab_menu(cx));
            }
            let base = base.into_any_element();
            return self.wrap_password_modal(base, cx);
        }
        let title = self.render_title_bar(window, cx);
        let app_tabs = self.render_app_tabs(cx);
        let layout = cx.global::<Prefs>().layout;
        let history_cfg = layout.history;
        let history_applies = cx.global::<Prefs>().history_applies_to(self.active.key());
        let is_files = matches!(self.active, Tab::Files);

        // 文件管理采用 Arke 风格整屏布局：标题栏下直接铺满文件管理器（含自有顶栏/侧栏/预览/状态栏），
        // 不再叠加通用工具菜单栏与文件历史侧栏；其余查看器保留原有工具菜单栏与历史栏逻辑。
        if is_files {
            let mut root = div()
                .id("omall-root-files")
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .bg(theme::window_bg())
                .font_family(theme::ui_font_family())
                .text_size(px(theme::ui_font_size()))
                .text_color(theme::ink())
                .on_mouse_down(
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Back),
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.handle_mouse_navigation(gpui_kit::NavigationDirection::Back, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Forward),
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.handle_mouse_navigation(gpui_kit::NavigationDirection::Forward, window, cx);
                    }),
                )
                .child(title)
                .when_some(app_tabs, |d, t| d.child(t))
                .child(div().flex_1().min_h_0().min_w_0().child(center));
            if self.app_tab_menu.is_some() {
                root = root.child(self.render_app_tab_menu(cx));
            }
            let base = root
                .when(self.menu_open, |d| d.child(self.render_menu(cx)))
                .into_any_element();
            return self.wrap_password_modal(base, cx);
        }
        if matches!(self.active, Tab::Notes) {
            let mut root = div()
                .id("omall-root-notes")
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .bg(theme::window_bg())
                .font_family(theme::ui_font_family())
                .text_size(px(theme::ui_font_size()))
                .text_color(theme::ink())
                .child(title)
                .when_some(app_tabs, |d, t| d.child(t))
                .child(div().flex_1().min_h_0().min_w_0().child(center));
            if self.app_tab_menu.is_some() {
                root = root.child(self.render_app_tab_menu(cx));
            }
            let base = root
                .when(self.menu_open, |d| d.child(self.render_menu(cx)))
                .into_any_element();
            return self.wrap_password_modal(base, cx);
        }

        let toolbar = self.render_toolbar(cx);

        // 文件历史栏：可停靠在 上 / 下 / 左 / 右，或悬浮在对应方位。
        let history_docked =
            history_applies && history_cfg.enabled && history_cfg.mode == PanelMode::Docked;
        let history_floating =
            history_applies && history_cfg.enabled && history_cfg.mode == PanelMode::Floating;

        let horizontal_history = matches!(history_cfg.side, DockSide::Top | DockSide::Bottom);
        let history_pinned = cx.global::<Prefs>().history_pinned;
        let history_width = cx.global::<Prefs>().history_width();
        let history_auto_hide = history_docked && !horizontal_history && !history_pinned;
        let history_expanded = !history_auto_hide || self.history_hovered;
        let mut content_children: Vec<AnyElement> = Vec::new();
        if history_docked {
            let history_el = self.render_panel(PanelId::History, false, window, cx);
            if horizontal_history {
                let strip = div()
                    .w_full()
                    .h(px(200.))
                    .flex_shrink_0()
                    .child(history_el)
                    .into_any_element();
                if history_cfg.side == DockSide::Top {
                    content_children.push(strip);
                    content_children.push(div().flex_1().min_h_0().child(center).into_any_element());
                } else {
                    content_children.push(div().flex_1().min_h_0().child(center).into_any_element());
                    content_children.push(strip);
                }
            } else {
                let strip = crate::views::animated_side_panel(
                    "history-side-panel",
                    if history_expanded { history_width } else { 0.0 },
                    history_cfg.side == DockSide::Right,
                    history_width,
                    HISTORY_PANEL_GAP,
                    history_el,
                );
                if history_cfg.side == DockSide::Left {
                    content_children.push(strip);
                    content_children.push(div().flex_1().min_w_0().child(center).into_any_element());
                } else {
                    content_children.push(div().flex_1().min_w_0().child(center).into_any_element());
                    content_children.push(strip);
                }
            }
        } else {
            content_children.push(div().flex_1().min_w_0().min_h_0().child(center).into_any_element());
        }

        let content = div()
            .flex_1()
            .min_h_0()
            .px(px(12.))
            .pb(px(12.))
            .flex()
            .gap(px(if history_docked && !horizontal_history { 0. } else { 8. }))
            .when(horizontal_history && history_docked, |d| d.flex_col())
            .children(content_children);

        let mut root = div()
            .id("omall-root")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .font_family(theme::ui_font_family())
            .text_size(px(theme::ui_font_size()))
            .text_color(theme::ink())
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                let width = window.bounds().size.width.as_f32();
                this.update_side_hover_from_pointer(
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    width,
                    cx,
                );
            }))
            .on_mouse_exit(cx.listener(|this, _, _, cx| {
                this.clear_side_hover(cx);
            }))
                .on_mouse_down(
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Back),
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.handle_mouse_navigation(gpui_kit::NavigationDirection::Back, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Forward),
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.handle_mouse_navigation(gpui_kit::NavigationDirection::Forward, window, cx);
                    }),
                )
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.handle_manifest_shortcut(ev, window, cx) {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(title)
            .when_some(app_tabs, |d, t| d.child(t))
            .child(toolbar)
            .child(content);

        if history_floating {
            let el = self.render_panel(PanelId::History, true, window, cx);
            let (w, h) = if horizontal_history {
                (px(560.), px(240.))
            } else {
                (px(300.), px(380.))
            };
            let base = div().absolute().w(w).h(h);
            let pos = match history_cfg.side {
                DockSide::Top => base.top(px(66.)).left(px(280.)),
                DockSide::Bottom => base.bottom(px(24.)).left(px(280.)),
                DockSide::Left => base.left(px(20.)).top(px(92.)),
                DockSide::Right => base.right(px(20.)).top(px(92.)),
            };
            root = root.child(pos.child(el));
        }
        if self.active == Tab::Archive && self.archive.context_menu.is_some() {
            let menu = self.render_archive_context_menu(window, cx);
            root = root.child(menu);
        }
        if let Some(menu) = self.render_view_context_menu(window, cx) {
            root = root.child(menu);
        }
        if self.app_tab_menu.is_some() {
            root = root.child(self.render_app_tab_menu(cx));
        }
        let base = root
            .when(self.menu_open, |d| d.child(self.render_menu(cx)))
            .into_any_element();
        self.wrap_password_modal(base, cx)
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
