//! 桌面管理视图与桌面栅栏窗口：控制页（栅栏/规则/智能栅栏/快照备份/桌面图标）
//! 与常驻桌面的栅栏浮窗（GPUI 多窗口，原生重写 PecoFence 的核心交互）。

mod fence_render;
mod render;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::desktop::model::{
    DesktopConfig, DesktopItem, DesktopViewMode, Fence, FenceKind, FenceSort, Rect, path_key,
};
use crate::desktop::{ops, rules, smart, store, win};
use crate::theme;

const ICON_SIZE_PRESETS: &[u32] = &[32, 48, 64, 80];
const TABS_BAR_HEIGHT: f32 = 28.0;
const OPACITY_PRESETS: &[f32] = &[0.6, 0.82, 1.0];
const DESKTOP_REFRESH_MS: u64 = 1200;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 主显示器逻辑工作区（GPUI 逻辑像素，与 WindowBounds 同坐标；避免高 DPI 下种子栅栏飞出屏幕）。
fn app_work_area(cx: &App) -> Rect {
    if let Some(display) = cx.primary_display() {
        let b = display.visible_bounds();
        return Rect::new(
            b.origin.x.as_f32(),
            b.origin.y.as_f32(),
            b.size.width.as_f32(),
            b.size.height.as_f32(),
        );
    }
    win::primary_work_area()
}

/// 可撤销的一步操作：桌面项归属变更与文件移动（撤销时反向执行）。
#[derive(Clone)]
pub struct UndoEntry {
    pub label: String,
    pub assignments: Vec<(String, Option<u64>)>,
    pub moves: Vec<(PathBuf, PathBuf)>,
}

/// 共享给所有桌面栅栏窗口与控制页的运行时状态。
pub struct DesktopRuntime {
    pub config: DesktopConfig,
    pub items: Vec<DesktopItem>,
    pub version: u64,
    pub desktop_dir: PathBuf,
    pub active: bool,
    pub icons_hidden: bool,
    pub open_fences: HashSet<u64>,
    pub loaded: bool,
    /// 正在跨窗口拖拽的桌面项与来源栅栏。
    pub drag: Option<DesktopDrag>,
    /// 栅栏窗口句柄 -> 窗口主键（跨窗口拖放命中目标）。
    pub fence_hwnds: HashMap<isize, u64>,
    /// 标签页栅栏：分组 id -> 当前显示的栅栏 id。
    pub active_tabs: HashMap<u64, u64>,
    /// 最近的桌面操作（Ctrl+Z 撤销）。
    pub undo: Vec<UndoEntry>,
    /// 临时隐藏全部桌面栅栏（可从控制页恢复）。
    pub hidden_all: bool,
    /// 正在拖拽的标签页（拖到另一标签上排序，拖出标签栏拆为独立栅栏）。
    pub tab_drag: Option<TabDragPayload>,
    /// 拖入/移动文件后请求立即重扫桌面目录。
    pub rescan: bool,
}

impl DesktopRuntime {
    fn new() -> Self {
        Self {
            config: DesktopConfig::default(),
            items: Vec::new(),
            version: 0,
            desktop_dir: win::desktop_dir(),
            active: false,
            icons_hidden: false,
            open_fences: HashSet::new(),
            loaded: false,
            drag: None,
            fence_hwnds: HashMap::new(),
            active_tabs: HashMap::new(),
            undo: Vec::new(),
            hidden_all: false,
            tab_drag: None,
            rescan: false,
        }
    }

    pub fn record_undo(
        &mut self,
        label: &str,
        assignments: Vec<(String, Option<u64>)>,
        moves: Vec<(PathBuf, PathBuf)>,
    ) {
        if assignments.is_empty() && moves.is_empty() {
            return;
        }
        self.undo.push(UndoEntry {
            label: label.into(),
            assignments,
            moves,
        });
        if self.undo.len() > 20 {
            self.undo.remove(0);
        }
    }
}

/// 设置窗口与主窗口共享的桌面运行时句柄（通过 GPUI Global 暴露）。
#[derive(Clone)]
pub struct DesktopHandle {
    pub runtime: Arc<Mutex<DesktopRuntime>>,
}

impl Global for DesktopHandle {}

impl DesktopHandle {
    /// 返回 (设置, 是否运行中, 桌面项数, 是否隐藏全部栅栏)。
    pub fn snapshot(&self) -> (crate::desktop::model::DesktopSettings, bool, usize, bool) {
        let rt = lock(&self.runtime);
        (
            rt.config.settings.clone(),
            rt.active,
            rt.items.len(),
            rt.hidden_all,
        )
    }

    pub fn update_settings(
        &self,
        change: impl FnOnce(&mut crate::desktop::model::DesktopSettings),
    ) {
        let mut rt = lock(&self.runtime);
        change(&mut rt.config.settings);
        let _ = store::save(&rt.config);
        rt.version += 1;
    }

    pub fn toggle_hidden_all(&self) {
        let mut rt = lock(&self.runtime);
        rt.hidden_all = !rt.hidden_all;
        rt.version += 1;
    }
}

/// 根据窗口主键求当前应显示的栅栏（同组标签页取 active_tabs，否则取组内最小 id）。
pub fn active_fence_id(rt: &DesktopRuntime, window_key: u64) -> Option<u64> {
    let f = rt.config.fence(window_key)?;
    if let Some(g) = f.tab_group {
        let members: Vec<u64> = rt
            .config
            .fences
            .iter()
            .filter(|x| x.tab_group == Some(g))
            .map(|x| x.id)
            .collect();
        if members.len() > 1 {
            if let Some(a) = rt.active_tabs.get(&g).copied()
                && members.contains(&a)
            {
                return Some(a);
            }
            return members.into_iter().min();
        }
    }
    Some(window_key)
}

pub struct DesktopState {
    pub runtime: Arc<Mutex<DesktopRuntime>>,
    pub notice: Option<String>,
    pub file_name: String,
    pub selected_fence: Option<u64>,
    pub new_title: Entity<InputState>,
    pub icon_pattern: Entity<InputState>,
    pending_items: Option<std::sync::mpsc::Receiver<Option<Vec<DesktopItem>>>>,
    pending_icon_layout:
        Option<std::sync::mpsc::Receiver<Result<crate::desktop::icons::LayoutResult, String>>>,
    last_refresh: Instant,
    last_icon_check: Instant,
    snapshots: Vec<store::SnapshotInfo>,
    backups: Vec<store::BackupInfo>,
}

impl DesktopState {
    pub fn new(window: &mut Window, cx: &mut Context<Omall>) -> Self {
        let new_title = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("新栅栏名称（留空自动命名）"))
        });
        let icon_pattern = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("文字图案（A-Z / 0-9）"))
        });
        let runtime = Arc::new(Mutex::new(DesktopRuntime::new()));
        cx.set_global(DesktopHandle {
            runtime: runtime.clone(),
        });
        Self {
            runtime,
            notice: None,
            file_name: "桌面整理".into(),
            selected_fence: None,
            new_title,
            icon_pattern,
            pending_items: None,
            pending_icon_layout: None,
            last_refresh: Instant::now() - Duration::from_secs(5),
            last_icon_check: Instant::now() - Duration::from_secs(5),
            snapshots: Vec::new(),
            backups: Vec::new(),
        }
    }

    fn run_icon_layout<F>(&mut self, label: &str, job: F)
    where
        F: FnOnce() -> Result<crate::desktop::icons::LayoutResult, String> + Send + 'static,
    {
        if self.pending_icon_layout.is_some() {
            self.notice = Some("正在排版桌面图标，请稍候…".into());
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.pending_icon_layout = Some(rx);
        let name = label.to_string();
        let spawned = std::thread::Builder::new()
            .name("omall-desktop-icons".into())
            .spawn(move || {
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                    .unwrap_or_else(|_| Err(format!("{name} 执行异常")));
                let _ = tx.send(res);
            });
        match spawned {
            Ok(_) => self.notice = Some(format!("正在{label}…")),
            Err(e) => {
                self.pending_icon_layout = None;
                self.notice = Some(format!("无法启动桌面图标排版任务：{e}"));
            }
        }
    }

    fn finish_icon_layout(&mut self, res: Result<crate::desktop::icons::LayoutResult, String>) {
        self.notice = Some(match res {
            Ok(r) => {
                let mut msg = format!("已排版 {} 个桌面图标", r.applied);
                if !r.failed.is_empty() {
                    msg.push_str(&format!(
                        "，{} 个未精确到位：{}",
                        r.failed.len(),
                        r.failed.join("；")
                    ));
                }
                if r.backup.is_some() {
                    msg.push_str("（已备份原布局，可恢复）");
                }
                msg
            }
            Err(e) => format!("桌面图标排版失败：{e}"),
        });
    }

    pub fn ensure_loaded(&mut self) {
        let mut rt = lock(&self.runtime);
        if rt.loaded {
            return;
        }
        rt.config = store::load();
        rt.desktop_dir = win::desktop_dir();
        rt.loaded = true;
        rt.version += 1;
        if win::icons_hidden_by_us() {
            rt.icons_hidden = true;
        }
        drop(rt);
        self.refresh_meta();
    }

    fn refresh_meta(&mut self) {
        let dir = store::dir();
        self.snapshots = store::list_snapshots_in(&dir);
        self.backups = store::list_backups_in(&dir);
    }

    pub fn activate(&mut self) {
        self.ensure_loaded();
        self.refresh_meta();
    }

    /// 功能关闭：恢复桌面图标与失活；栅栏窗口在各自 tick 中自行关闭。
    pub fn shutdown(&mut self) {
        let restore = {
            let mut rt = lock(&self.runtime);
            let restore = rt.active && rt.icons_hidden;
            rt.active = false;
            rt.icons_hidden = false;
            rt.open_fences.clear();
            rt.items.clear();
            rt.loaded = false;
            rt.undo.clear();
            rt.drag = None;
            rt.tab_drag = None;
            rt.active_tabs.clear();
            rt.fence_hwnds.clear();
            rt.hidden_all = false;
            rt.rescan = false;
            rt.version += 1;
            restore
        };
        self.pending_items = None;
        if restore {
            win::restore_desktop_icons();
        }
    }

    /// 功能启用期间由主循环轮询：激活、同步桌面图标、后台扫描桌面项、应用规则、打开栅栏窗口。
    pub fn poll(&mut self, cx: &mut Context<Omall>) -> bool {
        self.ensure_loaded();
        let mut changed = false;
        let pid = std::process::id();

        // 1. 首次激活：载入/初始化配置、同步桌面图标隐藏状态
        let need_activate = !lock(&self.runtime).active;
        if need_activate {
            let area = app_work_area(cx);
            let mut rt = lock(&self.runtime);
            if rt.config.fences.is_empty() {
                rt.config.seed_defaults(area);
                let _ = store::save(&rt.config);
            }
            rt.active = true;
            rt.version += 1;
            changed = true;
        }
        let (want_hidden, icons_hidden) = {
            let rt = lock(&self.runtime);
            // 桌面整理运行且显示栅栏期间始终隐藏 Windows 桌面图标，退出/关闭功能/隐藏全部栅栏时恢复。
            let any_visible_fence = !rt.hidden_all && rt.config.fences.iter().any(|f| f.visible);
            (
                rt.config.settings.show_fence_windows && any_visible_fence,
                rt.icons_hidden,
            )
        };
        if want_hidden && !icons_hidden {
            match win::hide_desktop_icons(pid) {
                Ok(()) => {
                    lock(&self.runtime).icons_hidden = true;
                    changed = true;
                }
                Err(e) => {
                    self.notice = Some(format!("隐藏 Windows 桌面图标失败：{e}"));
                }
            }
        } else if !want_hidden && icons_hidden {
            win::restore_desktop_icons();
            lock(&self.runtime).icons_hidden = false;
            changed = true;
        } else if want_hidden
            && icons_hidden
            && self.last_icon_check.elapsed() >= Duration::from_millis(500)
        {
            self.last_icon_check = Instant::now();
            win::rehide_desktop_icons();
        }
        if !want_hidden {
            self.last_icon_check = Instant::now();
        }

        // 2. 后台扫描桌面项并应用自动整理规则
        let need_rescan = {
            let mut rt = lock(&self.runtime);
            let forced = rt.rescan;
            rt.rescan = false;
            forced
        };
        if self.pending_items.is_none()
            && (self.last_refresh.elapsed() >= Duration::from_millis(DESKTOP_REFRESH_MS)
                || need_rescan)
        {
            self.last_refresh = Instant::now();
            let (tx, rx) = std::sync::mpsc::channel();
            self.pending_items = Some(rx);
            let dir = lock(&self.runtime).desktop_dir.clone();
            let _ = std::thread::Builder::new()
                .name("omall-desktop-scan".into())
                .spawn(move || {
                    let _ = tx.send(list_desktop_items(&dir));
                });
        }
        if let Some(rx) = &self.pending_items {
            match rx.try_recv() {
                Ok(Some(items)) => {
                    self.pending_items = None;
                    let mut rt = lock(&self.runtime);
                    let items_changed = rt.items != items;
                    rt.items = items;
                    rt.version += 1;
                    if rt.config.settings.auto_apply_rules {
                        let items_for_rules = rt.items.clone();
                        let assigned = rules::apply_rules(&mut rt.config, &items_for_rules);
                        if assigned > 0 {
                            let _ = store::save(&rt.config);
                        }
                    }
                    changed |= items_changed;
                }
                Ok(None) => {
                    self.pending_items = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pending_items = None;
                }
            }
        }

        if let Some(rx) = &self.pending_icon_layout {
            match rx.try_recv() {
                Ok(res) => {
                    self.pending_icon_layout = None;
                    self.finish_icon_layout(res);
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pending_icon_layout = None;
                    self.notice = Some("桌面图标排版任务异常结束".into());
                    changed = true;
                }
            }
        }

        // 3. 按配置打开未显示的桌面栅栏窗口（同组标签页只开一个窗口）
        let to_open: Vec<(u64, Fence)> = {
            let rt = lock(&self.runtime);
            let mut out = Vec::new();
            if rt.config.settings.show_fence_windows && !rt.hidden_all {
                for f in &rt.config.fences {
                    let leader = if let Some(g) = f.tab_group {
                        rt.config
                            .fences
                            .iter()
                            .filter(|x| x.tab_group == Some(g))
                            .map(|x| x.id)
                            .min()
                            .unwrap_or(f.id)
                    } else {
                        f.id
                    };
                    if f.id != leader || rt.open_fences.contains(&leader) {
                        continue;
                    }
                    let Some(display) = active_fence_id(&rt, leader) else {
                        continue;
                    };
                    let Some(df) = rt.config.fence(display) else {
                        continue;
                    };
                    if !df.visible {
                        continue;
                    }
                    out.push((leader, df.clone()));
                }
            }
            out
        };
        for (window_key, fence) in to_open {
            let runtime = self.runtime.clone();
            let height = if fence.rolled {
                Fence::TITLE_HEIGHT
            } else {
                fence.h
            };
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(fence.x), px(fence.y)),
                    size(px(fence.w), px(height)),
                ))),
                titlebar: None,
                focus: false,
                show: true,
                kind: WindowKind::PopUp,
                is_movable: true,
                is_resizable: true,
                is_minimizable: false,
                window_min_size: Some(size(px(220.), px(Fence::TITLE_HEIGHT))),
                window_background: WindowBackgroundAppearance::Blurred,
                ..Default::default()
            };
            let display_id = fence.id;
            // 不走 gpui_kit::open_window / base::Root（其 WindowState 插件会铺不透明主题底色）；
            // 直接把 FenceView 作为窗口根视图，透明清屏与亚克力模糊才生效。
            cx.open_window(options, move |window, cx| {
                cx.new(|cx| FenceView::new(window, cx, runtime, window_key, display_id))
            })
            .detach_and_log_err(cx);
        }
        changed
    }
}

impl Drop for DesktopState {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 列出目录的桌面项（供桌面扫描）；目录无法读取时返回 None。
pub fn list_desktop_items(dir: &Path) -> Option<Vec<DesktopItem>> {
    let entries = crate::files::list_dir(dir, false).ok()?;
    Some(entries.iter().map(DesktopItem::from_entry).collect())
}

fn sorted_items(fence: &Fence, mut items: Vec<DesktopItem>) -> Vec<DesktopItem> {
    let asc = fence.ascending;
    match fence.sort {
        FenceSort::Name => {
            if asc {
                items.sort_by_cached_key(|a| a.name.to_lowercase());
            } else {
                items.sort_by_cached_key(|a| std::cmp::Reverse(a.name.to_lowercase()));
            }
        }
        FenceSort::Size => {
            if asc {
                items.sort_by_cached_key(|a| (a.size, a.name.to_lowercase()));
            } else {
                items.sort_by_cached_key(|a| std::cmp::Reverse((a.size, a.name.to_lowercase())));
            }
        }
        FenceSort::Modified => {
            if asc {
                items.sort_by_cached_key(|a| (a.modified, a.name.to_lowercase()));
            } else {
                items
                    .sort_by_cached_key(|a| std::cmp::Reverse((a.modified, a.name.to_lowercase())));
            }
        }
        FenceSort::Kind => {
            if asc {
                items.sort_by_cached_key(|a| (a.ext.clone(), a.name.to_lowercase()));
            } else {
                items.sort_by_cached_key(|a| {
                    std::cmp::Reverse((a.ext.clone(), a.name.to_lowercase()))
                });
            }
        }
    }
    items
}

fn fence_items(fence: &Fence, runtime: &DesktopRuntime) -> Vec<DesktopItem> {
    let items = match fence.kind {
        FenceKind::Virtual => runtime
            .items
            .iter()
            .filter(|item| runtime.config.assignments.get(&item.key()) == Some(&fence.id))
            .cloned()
            .collect(),
        FenceKind::Desktop => runtime
            .items
            .iter()
            .filter(|item| match runtime.config.assignments.get(&item.key()) {
                None => true,
                Some(id) => *id == fence.id,
            })
            .cloned()
            .collect(),
        FenceKind::Folder => fence
            .folder
            .as_deref()
            .map(Path::new)
            .and_then(list_desktop_items)
            .unwrap_or_default(),
        FenceKind::Smart => {
            if let Some(q) = &fence.smart {
                if q.roots.is_empty() {
                    q.filter(&runtime.items)
                } else {
                    smart::collect(q, &runtime.desktop_dir, 500)
                }
            } else {
                Vec::new()
            }
        }
    };
    sorted_items(fence, items)
}

fn resize_fence_window(window: &mut Window, hwnd: isize, w: f32, h: f32) {
    if hwnd != 0
        && let Some((left, top, _, _)) = win::window_rect(hwnd)
    {
        let s = window.scale_factor();
        win::set_window_rect(
            hwnd,
            left,
            top,
            (w * s).round() as i32,
            (h * s).round() as i32,
        );
    } else {
        window.resize(size(px(w), px(h)));
    }
}

fn window_hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// 桌面栅栏窗口
// ---------------------------------------------------------------------------

#[derive(Default)]
struct TickOutcome {
    close: bool,
    changed: bool,
    resize: Option<(f32, f32)>,
    fast_poll: bool,
}

/// 手动拖动/缩放状态：由栅栏窗口轮询光标位置并调用 SetWindowPos，不阻塞 GPUI 消息循环。
#[derive(Clone, Copy)]
enum WindowDragOp {
    Move {
        hwnd: isize,
        start_cursor: (i32, i32),
        start_left: i32,
        start_top: i32,
    },
    Resize {
        hwnd: isize,
        start_cursor: (i32, i32),
        start_w: i32,
        start_h: i32,
    },
}

/// 内部拖拽负载（栅栏之间、栅栏到桌面/文件夹）。
#[derive(Clone)]
pub struct DesktopDrag {
    pub paths: Vec<PathBuf>,
    pub source_fence: u64,
}

/// 标签页拖拽负载：用于标签排序与拖出拆分为独立栅栏。
#[derive(Clone)]
pub struct TabDragPayload {
    pub fence_id: u64,
    pub source_window: u64,
    pub title: String,
}

struct DesktopDragGhost {
    label: String,
}

impl DesktopDragGhost {
    fn from_label(label: String) -> Self {
        Self { label }
    }

    fn new(drag: &DesktopDrag) -> Self {
        let label = match drag.paths.as_slice() {
            [] => "拖拽项".into(),
            [one] => one
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "拖拽项".into()),
            many => format!("{} 项", many.len()),
        };
        Self { label }
    }
}

impl Render for DesktopDragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(theme::radius_sm())
            .bg(theme::black(0.78))
            .border_1()
            .border_color(theme::white(0.24))
            .text_size(theme::text_meta())
            .text_color(theme::white(0.92))
            .child(self.label.clone())
    }
}

#[derive(Clone)]
struct ContextMenuState {
    path: Option<PathBuf>,
    is_dir: bool,
    fence_menu: bool,
    x: f32,
    y: f32,
}

#[derive(Clone)]
enum EditKind {
    Rename(PathBuf),
    NewFolder,
}

#[derive(Clone)]
struct EditState {
    kind: EditKind,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FenceCategory {
    All,
    Docs,
    Images,
    Archives,
    Av,
    Apps,
    Folders,
    Other,
}

fn category_of(item: &DesktopItem) -> FenceCategory {
    if item.is_dir {
        return FenceCategory::Folders;
    }
    let ext = item.ext.as_str();
    if matches!(
        ext,
        "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "pdf"
            | "txt"
            | "md"
            | "rtf"
            | "csv"
            | "odt"
            | "ods"
            | "odp"
    ) {
        return FenceCategory::Docs;
    }
    if crate::views::is_image_ext(ext) {
        return FenceCategory::Images;
    }
    if matches!(
        ext,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" | "tgz" | "iso"
    ) {
        return FenceCategory::Archives;
    }
    if crate::views::is_video_ext(ext) || crate::views::is_audio_ext(ext) {
        return FenceCategory::Av;
    }
    if matches!(
        ext,
        "exe" | "lnk" | "url" | "msi" | "msp" | "bat" | "cmd" | "scr" | "com" | "cpl" | "appref-ms"
    ) {
        return FenceCategory::Apps;
    }
    FenceCategory::Other
}

fn category_label(cat: FenceCategory) -> &'static str {
    match cat {
        FenceCategory::All => "全部",
        FenceCategory::Docs => "文档",
        FenceCategory::Images => "图片",
        FenceCategory::Archives => "压缩包",
        FenceCategory::Av => "音视频",
        FenceCategory::Apps => "程序",
        FenceCategory::Folders => "文件夹",
        FenceCategory::Other => "其它",
    }
}

fn available_categories(items: &[DesktopItem]) -> Vec<FenceCategory> {
    let mut cats = vec![FenceCategory::All];
    for cat in [
        FenceCategory::Docs,
        FenceCategory::Images,
        FenceCategory::Archives,
        FenceCategory::Av,
        FenceCategory::Apps,
        FenceCategory::Folders,
        FenceCategory::Other,
    ] {
        if items.iter().any(|i| category_of(i) == cat) {
            cats.push(cat);
        }
    }
    cats
}

fn format_item_time(t: Option<std::time::SystemTime>) -> String {
    let Some(t) = t else {
        return "—".into();
    };
    let secs = t
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let fmt = time::format_description::parse_borrowed::<2>("[month]-[day] [hour]:[minute]")
        .expect("valid time format");
    let Ok(utc) = time::OffsetDateTime::from_unix_timestamp(secs) else {
        return "—".into();
    };
    let offset = crate::history::cached_local_now()
        .map(|n| n.offset())
        .unwrap_or(time::UtcOffset::UTC);
    utc.to_offset(offset).format(&fmt).unwrap_or_default()
}

fn fence_accent(fence: &Fence) -> Hsla {
    fence
        .color
        .as_deref()
        .map(|c| crate::theme::parse_hex(c, theme::hex(0x4ade80)))
        .unwrap_or_else(|| theme::hex(0x4ade80))
}

fn desktop_item_needs_icon_load(item: &DesktopItem) -> bool {
    if item.is_dir {
        return false;
    }
    let ext = item.ext.to_ascii_lowercase();
    crate::views::is_image_ext(&ext)
        || crate::views::is_video_ext(&ext)
        || crate::files::has_embedded_icon(&ext)
}

/// 与文件管理一致的图标加载顺序：图片缩略图 → 视频 Shell 缩略图 → 带内嵌图标的 Shell 图标。
fn load_desktop_icon_png(path: &Path, is_dir: bool, ext: &str) -> Option<Vec<u8>> {
    if is_dir {
        return None;
    }
    if crate::views::is_image_ext(ext) {
        return crate::views::image::make_thumbnail(path);
    }
    if crate::views::is_video_ext(ext) {
        return crate::files::shell_thumbnail_png(path);
    }
    if crate::files::has_embedded_icon(ext) {
        return crate::files::shell_icon_png(path);
    }
    None
}

fn desktop_file_entry(item: &DesktopItem) -> crate::files::FileEntry {
    crate::files::FileEntry {
        name: item.name.clone(),
        path: item.path.clone(),
        is_dir: item.is_dir,
        is_drive: false,
        size: item.size,
        modified: item.modified,
        created: None,
        ext: item.ext.to_ascii_lowercase(),
        hidden: false,
        kind: String::new(),
    }
}

fn item_icon_el(
    icons: &HashMap<PathBuf, Option<Arc<Image>>>,
    item: &DesktopItem,
    size: f32,
    large: bool,
) -> AnyElement {
    let ext = item.ext.to_ascii_lowercase();
    let is_media_thumb =
        !item.is_dir && (crate::views::is_image_ext(&ext) || crate::views::is_video_ext(&ext));
    let is_embedded = !item.is_dir && crate::files::has_embedded_icon(&ext);
    if (is_media_thumb || is_embedded)
        && let Some(Some(handle)) = icons.get(&item.path)
    {
        let extra = if large { 14. } else { 5. };
        let box_size = size + extra;
        if is_media_thumb {
            return div()
                .w(px(box_size))
                .h(px(box_size))
                .flex_shrink_0()
                .rounded(px(if large { box_size * 0.24 } else { 3. }))
                .overflow_hidden()
                .bg(theme::panel_bg())
                .child(img(handle.clone()).size_full().object_fit(ObjectFit::Cover))
                .into_any_element();
        }
        let mut box_el = div()
            .w(px(box_size))
            .h(px(box_size))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center();
        if large {
            box_el = box_el.rounded(px(box_size * 0.24));
        }
        return box_el
            .child(
                img(handle.clone())
                    .w(px(size))
                    .h(px(size))
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element();
    }
    let entry = desktop_file_entry(item);
    if large {
        crate::views::files::views::large_file_icon(&entry, size)
    } else {
        crate::views::files::views::file_icon(&entry, size)
    }
}

struct FenceView {
    runtime: Arc<Mutex<DesktopRuntime>>,
    /// 窗口主键（标签组为组内最小栅栏 id）。
    window_key: u64,
    /// 当前显示/操作的栅栏 id（标签页切换后变化）。
    id: u64,
    hwnd: isize,
    scale: f32,
    items: Vec<DesktopItem>,
    icons: HashMap<PathBuf, Option<Arc<Image>>>,
    icon_tx: Option<std::sync::mpsc::Sender<(PathBuf, bool, String)>>,
    icon_rx: Option<std::sync::mpsc::Receiver<(PathBuf, Option<Vec<u8>>)>>,
    selected: HashSet<PathBuf>,
    context_menu: Option<ContextMenuState>,
    edit: Option<EditState>,
    edit_input: Entity<InputState>,
    focus: FocusHandle,
    filter: FenceCategory,
    notice: Option<(String, Instant)>,
    styled: bool,
    last_scan: Instant,
    last_bounds_save: Instant,
    last_rolled: Option<bool>,
    last_size: (f32, f32),
    drag_op: Option<WindowDragOp>,
    _task: Task<()>,
}

impl FenceView {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        runtime: Arc<Mutex<DesktopRuntime>>,
        window_key: u64,
        id: u64,
    ) -> Self {
        let hwnd = window_hwnd(window).unwrap_or(0);
        let focus = cx.focus_handle();
        let edit_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("输入名称")));
        let (items, rolled, fence_size) = {
            let mut rt = lock(&runtime);
            rt.open_fences.insert(window_key);
            if hwnd != 0 {
                rt.fence_hwnds.insert(hwnd, window_key);
            }
            let fence = rt.config.fence(id).cloned();
            let items = match &fence {
                Some(f) => fence_items(f, &rt),
                None => Vec::new(),
            };
            let fence_size = fence.as_ref().map(|f| (f.w, f.h)).unwrap_or((340.0, 380.0));
            (items, fence.map(|f| f.rolled), fence_size)
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let mut first = true;
            let mut delay_ms = 80u64;
            loop {
                if first {
                    let _ = cx.update(|window, _| {
                        if let Some(hwnd) = window_hwnd(window) {
                            win::apply_fence_window_style(hwnd);
                        }
                    });
                    first = false;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(delay_ms))
                    .await;
                let bounds = cx.update(|window, _| window.bounds()).ok();
                let outcome = match this.update(cx, |view, cx| view.tick(cx, bounds)) {
                    Ok(o) => o,
                    Err(_) => break,
                };
                delay_ms = if outcome.fast_poll { 16 } else { 80 };
                if let Some((w, h)) = outcome.resize {
                    let hwnd = this.read_with(cx, |view, _| view.hwnd).ok().unwrap_or(0);
                    let _ = cx.update(|window, _| resize_fence_window(window, hwnd, w, h));
                }
                if outcome.close {
                    let _ = cx.update(|window, _| window.remove_window());
                    break;
                }
            }
        });
        Self {
            runtime,
            window_key,
            id,
            hwnd,
            scale: 1.0,
            items,
            icons: HashMap::new(),
            icon_tx: None,
            icon_rx: None,
            selected: HashSet::new(),
            context_menu: None,
            edit: None,
            edit_input,
            focus,
            filter: FenceCategory::All,
            notice: None,
            styled: false,
            last_scan: Instant::now(),
            last_bounds_save: Instant::now() - Duration::from_secs(2),
            last_rolled: rolled,
            last_size: fence_size,
            drag_op: None,
            _task: task,
        }
    }

    fn set_notice(&mut self, msg: String) {
        self.notice = Some((msg, Instant::now()));
    }

    fn ensure_icon_worker(&mut self) {
        if self.icon_tx.is_some() {
            return;
        }
        let (ptx, prx) = std::sync::mpsc::channel::<(PathBuf, bool, String)>();
        let (mtx, mrx) = std::sync::mpsc::channel::<(PathBuf, Option<Vec<u8>>)>();
        self.icon_tx = Some(ptx);
        self.icon_rx = Some(mrx);
        let _ = std::thread::Builder::new()
            .name("omall-desktop-icons".into())
            .spawn(move || {
                #[cfg(windows)]
                unsafe {
                    windows_sys::Win32::System::Com::CoInitializeEx(
                        std::ptr::null(),
                        (windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED
                            | windows_sys::Win32::System::Com::COINIT_DISABLE_OLE1DDE)
                            as u32,
                    );
                }
                while let Ok((path, is_dir, ext)) = prx.recv() {
                    let png = load_desktop_icon_png(&path, is_dir, &ext);
                    if mtx.send((path, png)).is_err() {
                        break;
                    }
                }
                #[cfg(windows)]
                unsafe {
                    windows_sys::Win32::System::Com::CoUninitialize();
                }
            });
    }

    fn request_icon(&mut self, path: &Path, is_dir: bool, ext: String) {
        if self.icons.contains_key(path) {
            return;
        }
        self.ensure_icon_worker();
        self.icons.insert(path.to_path_buf(), None);
        if let Some(tx) = &self.icon_tx {
            let _ = tx.send((path.to_path_buf(), is_dir, ext));
        }
    }

    fn drain_icons(&mut self) -> bool {
        let mut changed = false;
        let mut ready: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
        if let Some(rx) = &self.icon_rx {
            while let Ok(msg) = rx.try_recv() {
                ready.push(msg);
            }
        }
        for (path, png) in ready {
            let img = png.map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Png, bytes)));
            self.icons.insert(path, img);
            changed = true;
        }
        changed
    }

    fn set_rolled(&mut self, rolled: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (w, h) = {
            let mut rt = lock(&self.runtime);
            let Some(fence) = rt.config.fence_mut(self.id) else {
                return;
            };
            fence.rolled = rolled;
            let w = fence.w;
            let h = if rolled { Fence::TITLE_HEIGHT } else { fence.h };
            let _ = store::save(&rt.config);
            rt.version += 1;
            (w, h)
        };
        self.last_rolled = Some(rolled);
        resize_fence_window(window, self.hwnd, w, h);
        cx.notify();
    }

    fn hide_window(&mut self, cx: &mut Context<Self>) {
        let mut rt = lock(&self.runtime);
        if let Some(fence) = rt.config.fence_mut(self.id) {
            fence.visible = false;
            let _ = store::save(&rt.config);
            rt.version += 1;
        }
        drop(rt);
        cx.notify();
    }

    fn navigate_folder(&mut self, dir: &Path) {
        let mut rt = lock(&self.runtime);
        let Some(fence) = rt.config.fence_mut(self.id) else {
            return;
        };
        if fence.kind != FenceKind::Folder {
            return;
        }
        fence.folder = Some(dir.to_string_lossy().to_string());
        if let Some(name) = dir.file_name() {
            fence.title = name.to_string_lossy().to_string();
        }
        let _ = store::save(&rt.config);
        rt.version += 1;
        self.last_scan = Instant::now() - Duration::from_secs(2);
    }

    fn folder_up(&mut self) {
        let cur = {
            let rt = lock(&self.runtime);
            rt.config.fence(self.id).and_then(|f| f.folder.clone())
        };
        if let Some(cur) = cur
            && let Some(parent) = Path::new(&cur).parent()
            && parent != Path::new(&cur)
        {
            self.navigate_folder(parent);
        }
    }

    fn move_back_to_desktop(&mut self, path: &Path) {
        let mut rt = lock(&self.runtime);
        let key = path_key(path);
        let desktop_fence = rt
            .config
            .fences
            .iter()
            .find(|f| f.kind == FenceKind::Desktop)
            .map(|f| f.id);
        let prev = rt.config.assignments.get(&key).copied();
        match desktop_fence {
            Some(did) => {
                if prev != Some(did) {
                    rt.record_undo("移回桌面", vec![(key.clone(), prev)], Vec::new());
                    rt.config.assignments.insert(key, did);
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    self.set_notice("已移回桌面".into());
                }
            }
            None => {
                if let Some(prev_id) = rt.config.assignments.remove(&key) {
                    rt.record_undo("移回桌面", vec![(key, Some(prev_id))], Vec::new());
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    self.set_notice("已移回桌面".into());
                }
            }
        }
    }

    fn delete_paths(&mut self, paths: &[PathBuf]) {
        let targets: Vec<PathBuf> = paths.iter().filter(|p| p.exists()).cloned().collect();
        if targets.is_empty() {
            return;
        }
        match win::recycle(&targets) {
            Ok(()) => {
                {
                    let mut rt = lock(&self.runtime);
                    for p in &targets {
                        rt.config.assignments.remove(&path_key(p));
                    }
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                }
                self.selected.clear();
                self.set_notice(format!("已删除 {} 项到回收站", targets.len()));
            }
            Err(e) => self.set_notice(format!("删除失败：{e}")),
        }
    }

    fn delete_selected(&mut self) {
        let paths: Vec<PathBuf> = self.selected.iter().cloned().collect();
        self.delete_paths(&paths);
    }

    fn select_all(&mut self) {
        let cats = available_categories(&self.items);
        let active_cat = if cats.contains(&self.filter) {
            self.filter
        } else {
            FenceCategory::All
        };
        self.selected = self
            .items
            .iter()
            .filter(|item| active_cat == FenceCategory::All || category_of(item) == active_cat)
            .map(|item| item.path.clone())
            .collect();
        self.context_menu = None;
    }

    fn begin_rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.context_menu = None;
        self.edit = Some(EditState {
            kind: EditKind::Rename(path),
            error: None,
        });
        self.edit_input.update(cx, |st, cx| {
            st.set_value(name, window, cx);
            st.focus(window, cx);
        });
        cx.notify();
    }

    fn begin_new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.edit = Some(EditState {
            kind: EditKind::NewFolder,
            error: None,
        });
        self.edit_input.update(cx, |st, cx| {
            st.set_value("新建文件夹", window, cx);
            st.focus(window, cx);
        });
        cx.notify();
    }

    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn edit_error(&mut self, msg: String, cx: &mut Context<Self>) {
        if let Some(edit) = self.edit.as_mut() {
            edit.error = Some(msg);
        }
        cx.notify();
    }

    fn confirm_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.edit.clone() else {
            return;
        };
        let raw = self.edit_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.edit_error("名称不能为空".into(), cx);
            return;
        }
        if raw.contains(['/', '\\', '*', '?', '"', '<', '>', '|']) || raw == "." || raw == ".." {
            self.edit_error("名称包含非法字符".into(), cx);
            return;
        }
        match edit.kind {
            EditKind::Rename(old) => {
                let Some(parent) = old.parent().map(Path::to_path_buf) else {
                    self.edit_error("无法重命名该位置".into(), cx);
                    return;
                };
                let new_path = parent.join(&raw);
                if new_path == old {
                    self.edit = None;
                    self.focus.focus(window, cx);
                    cx.notify();
                    return;
                }
                if new_path.exists() {
                    self.edit_error("目标位置已存在同名项目".into(), cx);
                    return;
                }
                match std::fs::rename(&old, &new_path) {
                    Ok(()) => {
                        {
                            let mut rt = lock(&self.runtime);
                            let old_key = path_key(&old);
                            let new_key = path_key(&new_path);
                            if let Some(fid) = rt.config.assignments.remove(&old_key) {
                                rt.config.assignments.insert(new_key, fid);
                            }
                            let _ = store::save(&rt.config);
                            rt.version += 1;
                        }
                        self.edit = None;
                        self.selected.clear();
                        self.selected.insert(new_path);
                        self.last_scan = Instant::now() - Duration::from_secs(2);
                        self.set_notice("已重命名".into());
                        self.focus.focus(window, cx);
                    }
                    Err(e) => self.edit_error(format!("重命名失败：{e}"), cx),
                }
            }
            EditKind::NewFolder => {
                let fence = {
                    let rt = lock(&self.runtime);
                    rt.config.fence(self.id).cloned()
                };
                let Some(fence) = fence else {
                    self.edit = None;
                    return;
                };
                let (dir, _) = {
                    let rt = lock(&self.runtime);
                    let dir = if fence.kind == FenceKind::Folder {
                        fence
                            .folder
                            .as_deref()
                            .map(PathBuf::from)
                            .unwrap_or_else(|| rt.desktop_dir.clone())
                    } else {
                        rt.desktop_dir.clone()
                    };
                    (dir, fence.id)
                };
                let target = dir.join(&raw);
                if target.exists() {
                    self.edit_error("目标位置已存在同名项目".into(), cx);
                    return;
                }
                match std::fs::create_dir(&target) {
                    Ok(()) => {
                        {
                            let mut rt = lock(&self.runtime);
                            if fence.kind == FenceKind::Virtual {
                                rt.config.assignments.insert(path_key(&target), fence.id);
                            }
                            let _ = store::save(&rt.config);
                            rt.version += 1;
                        }
                        self.edit = None;
                        self.selected.clear();
                        self.selected.insert(target);
                        self.last_scan = Instant::now() - Duration::from_secs(2);
                        self.set_notice("已新建文件夹".into());
                        self.focus.focus(window, cx);
                    }
                    Err(e) => self.edit_error(format!("新建文件夹失败：{e}"), cx),
                }
            }
        }
    }

    fn handle_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = ev.keystroke.key.as_str();
        let mods = ev.keystroke.modifiers;
        if self.edit.is_some() {
            if key.eq_ignore_ascii_case("escape") {
                self.cancel_edit(window, cx);
                cx.stop_propagation();
                return true;
            }
            if key.eq_ignore_ascii_case("enter") {
                self.confirm_edit(window, cx);
                cx.stop_propagation();
                return true;
            }
            return false;
        }
        if key.eq_ignore_ascii_case("escape") {
            if self.context_menu.is_some() {
                self.context_menu = None;
                return true;
            }
            return false;
        }
        if key.eq_ignore_ascii_case("delete") {
            self.delete_selected();
            return true;
        }
        if key.eq_ignore_ascii_case("f2") {
            if let Some(p) = self.selected.iter().next().cloned() {
                self.begin_rename(p, window, cx);
                return true;
            }
            return false;
        }
        if mods.control && key.eq_ignore_ascii_case("a") {
            self.select_all();
            return true;
        }
        if mods.control && key.eq_ignore_ascii_case("z") {
            self.undo_last();
            return true;
        }
        if mods.control && key.eq_ignore_ascii_case("n") {
            self.begin_new_folder(window, cx);
            return true;
        }
        if key.eq_ignore_ascii_case("enter") && self.selected.len() == 1 {
            let Some(path) = self.selected.iter().next().cloned() else {
                return false;
            };
            let folder_nav = {
                let rt = lock(&self.runtime);
                rt.config
                    .fence(self.id)
                    .map(|f| f.kind == FenceKind::Folder)
                    .unwrap_or(false)
            };
            if folder_nav && path.is_dir() {
                self.navigate_folder(&path);
            } else {
                let _ = win::open_path(&path);
            }
            return true;
        }
        false
    }

    fn undo_last(&mut self) {
        let entry = {
            let mut rt = lock(&self.runtime);
            let Some(entry) = rt.undo.pop() else {
                drop(rt);
                self.set_notice("没有可撤销的操作".into());
                return;
            };
            for (from, to) in entry.moves.iter().rev() {
                if to.exists() {
                    let parent = from
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| rt.desktop_dir.clone());
                    let _ = ops::move_into_dir(to, &parent);
                }
            }
            for (key, prev) in entry.assignments.iter().rev() {
                if let Some(id) = prev {
                    rt.config.assignments.insert(key.clone(), *id);
                } else {
                    rt.config.assignments.remove(key);
                }
            }
            let _ = store::save(&rt.config);
            rt.version += 1;
            entry
        };
        self.selected.clear();
        self.last_scan = Instant::now() - Duration::from_secs(2);
        self.set_notice(format!("已撤销：{}", entry.label));
    }

    fn switch_tab(&mut self, group: u64, target_id: u64, cx: &mut Context<Self>) {
        {
            let mut rt = lock(&self.runtime);
            if rt.config.fence(target_id).is_some() {
                rt.active_tabs.insert(group, target_id);
                rt.version += 1;
            }
        }
        self.context_menu = None;
        self.edit = None;
        cx.notify();
    }

    fn reorder_tab(&mut self, dragged: u64, target: u64) {
        let mut rt = lock(&self.runtime);
        rt.tab_drag = None;
        if rt.config.move_tab_to(dragged, target) {
            let _ = store::save(&rt.config);
            rt.version += 1;
        }
        drop(rt);
        self.context_menu = None;
        self.edit = None;
    }

    /// 把标签拖出标签栏/窗口：拆为独立栅栏并落到光标位置。
    fn detach_tab_to(&mut self, fence_id: u64, cursor: Option<(i32, i32)>) -> bool {
        let detached = {
            let mut rt = lock(&self.runtime);
            if !rt.config.detach_tab(fence_id) {
                false
            } else {
                if let Some((cx_now, cy_now)) = cursor
                    && let Some(f) = rt.config.fence_mut(fence_id)
                {
                    f.x = (cx_now as f32 / self.scale - 24.0).max(0.0);
                    f.y = (cy_now as f32 / self.scale - 12.0).max(0.0);
                    f.visible = true;
                }
                let _ = store::save(&rt.config);
                rt.version += 1;
                true
            }
        };
        if detached {
            self.context_menu = None;
            self.edit = None;
            self.set_notice("已拆出为独立栅栏".into());
        }
        detached
    }

    fn drop_into_folder(&mut self, drag: &DesktopDrag, folder: &Path) {
        let mut rt = lock(&self.runtime);
        rt.drag = None;
        let mut notice = None;
        let mut changed = false;
        let mut undo_assign = Vec::new();
        let mut undo_moves = Vec::new();
        for path in &drag.paths {
            let key = path_key(path);
            let prev = rt.config.assignments.get(&key).copied();
            match ops::move_into_dir(path, folder) {
                Ok(newp) => {
                    if prev.is_some() {
                        undo_assign.push((key.clone(), prev));
                    }
                    rt.config.assignments.remove(&key);
                    rt.config.assignments.remove(&path_key(&newp));
                    if newp != *path {
                        undo_moves.push((path.clone(), newp));
                    }
                    changed = true;
                }
                Err(e) => notice = Some(e),
            }
        }
        if changed {
            rt.record_undo("移入文件夹", undo_assign, undo_moves);
            let _ = store::save(&rt.config);
            rt.version += 1;
        }
        drop(rt);
        if let Some(n) = notice {
            self.set_notice(n);
        } else if changed {
            self.set_notice("已移入文件夹".into());
        }
    }

    fn handle_external_drop(&mut self, paths: &[PathBuf]) {
        let fence = { lock(&self.runtime).config.fence(self.id).cloned() };
        let Some(fence) = fence else {
            return;
        };
        let mut rt = lock(&self.runtime);
        let desktop_dir = rt.desktop_dir.clone();
        let mut notice = None;
        let mut changed = false;
        let mut undo_assign = Vec::new();
        let mut undo_moves = Vec::new();
        match fence.kind {
            FenceKind::Folder => {
                if let Some(folder) = fence.folder.as_deref() {
                    for p in paths {
                        match ops::move_into_dir(p, Path::new(folder)) {
                            Ok(newp) => {
                                if newp != *p {
                                    undo_moves.push((p.clone(), newp));
                                }
                                let key = path_key(p);
                                if rt.config.assignments.contains_key(&key) {
                                    let prev = rt.config.assignments.remove(&key);
                                    undo_assign.push((key, prev));
                                }
                                changed = true;
                            }
                            Err(e) => notice = Some(e),
                        }
                    }
                } else {
                    notice = Some("文件夹门户未设置目录".into());
                }
            }
            FenceKind::Virtual => {
                for p in paths {
                    match ops::move_into_dir(p, &desktop_dir) {
                        Ok(newp) => {
                            if newp != *p {
                                undo_moves.push((p.clone(), newp.clone()));
                            }
                            let key = path_key(&newp);
                            let prev = rt.config.assignments.get(&key).copied();
                            if prev != Some(fence.id) {
                                undo_assign.push((key.clone(), prev));
                                rt.config.assignments.insert(key, fence.id);
                                rt.rescan = true;
                                changed = true;
                            }
                        }
                        Err(e) => notice = Some(e),
                    }
                }
            }
            FenceKind::Desktop => {
                let desktop_id = fence.id;
                for p in paths {
                    match ops::move_into_dir(p, &desktop_dir) {
                        Ok(newp) => {
                            if newp != *p {
                                undo_moves.push((p.clone(), newp.clone()));
                                rt.rescan = true;
                            }
                            let key = path_key(&newp);
                            let prev = rt.config.assignments.get(&key).copied();
                            if prev != Some(desktop_id) {
                                undo_assign.push((key.clone(), prev));
                                rt.config.assignments.insert(key, desktop_id);
                                changed = true;
                            }
                        }
                        Err(e) => notice = Some(e),
                    }
                }
            }
            FenceKind::Smart => {
                notice = Some("智能栅栏是只读搜索结果，不能放入文件".into());
            }
        }
        if changed {
            rt.record_undo("拖入文件", undo_assign, undo_moves);
            let _ = store::save(&rt.config);
            rt.version += 1;
            rt.rescan = true;
        }
        drop(rt);
        if changed {
            // 拖入后恢复“全部”分类，避免当前按后缀筛选导致看不到新增项。
            self.filter = FenceCategory::All;
        }
        if let Some(n) = notice {
            self.set_notice(n);
        } else if changed {
            self.set_notice("已放入栅栏".into());
        }
    }

    fn resolve_drag_drop(&mut self, drag: &DesktopDrag, target: Option<u64>) -> bool {
        let mut rt = lock(&self.runtime);
        rt.drag = None;
        let source_fence = rt.config.fence(drag.source_fence).cloned();
        let target_fence = target.and_then(|tid| rt.config.fence(tid).cloned());
        if let Some(tf) = &target_fence
            && tf.id == drag.source_fence
        {
            return false;
        }
        let desktop_dir = rt.desktop_dir.clone();
        let src_kind = source_fence
            .as_ref()
            .map(|f| f.kind)
            .unwrap_or(FenceKind::Virtual);
        let mut notice = None;
        let mut changed = false;
        let mut undo_assign: Vec<(String, Option<u64>)> = Vec::new();
        let mut undo_moves: Vec<(PathBuf, PathBuf)> = Vec::new();
        for path in &drag.paths {
            let key = path_key(path);
            match target_fence.as_ref() {
                Some(tf) => match tf.kind {
                    FenceKind::Virtual => {
                        if matches!(src_kind, FenceKind::Folder | FenceKind::Smart) {
                            match ops::move_into_dir(path, &desktop_dir) {
                                Ok(newp) => {
                                    if newp != *path {
                                        undo_moves.push((path.clone(), newp.clone()));
                                        rt.rescan = true;
                                    }
                                    let new_key = path_key(&newp);
                                    let prev = rt.config.assignments.insert(new_key.clone(), tf.id);
                                    undo_assign.push((new_key, prev));
                                    changed = true;
                                }
                                Err(e) => notice = Some(e),
                            }
                        } else {
                            let prev = rt.config.assignments.get(&key).copied();
                            if prev != Some(tf.id) {
                                undo_assign.push((key.clone(), prev));
                                rt.config.assignments.insert(key, tf.id);
                                changed = true;
                            }
                        }
                    }
                    FenceKind::Desktop => {
                        if src_kind == FenceKind::Folder {
                            match ops::move_into_dir(path, &desktop_dir) {
                                Ok(newp) => {
                                    if newp != *path {
                                        undo_moves.push((path.clone(), newp.clone()));
                                        rt.rescan = true;
                                    }
                                    let new_key = path_key(&newp);
                                    let prev = rt.config.assignments.get(&new_key).copied();
                                    if prev != Some(tf.id) {
                                        undo_assign.push((new_key.clone(), prev));
                                        rt.config.assignments.insert(new_key, tf.id);
                                        changed = true;
                                    }
                                }
                                Err(e) => notice = Some(e),
                            }
                        } else {
                            let prev = rt.config.assignments.get(&key).copied();
                            if prev != Some(tf.id) {
                                undo_assign.push((key.clone(), prev));
                                rt.config.assignments.insert(key, tf.id);
                                changed = true;
                            }
                        }
                    }
                    FenceKind::Folder => {
                        if let Some(folder) = tf.folder.as_deref() {
                            let prev = rt.config.assignments.get(&key).copied();
                            match ops::move_into_dir(path, Path::new(folder)) {
                                Ok(newp) => {
                                    if prev.is_some() {
                                        undo_assign.push((key.clone(), prev));
                                    }
                                    rt.config.assignments.remove(&key);
                                    rt.config.assignments.remove(&path_key(&newp));
                                    if newp != *path {
                                        undo_moves.push((path.clone(), newp));
                                    }
                                    changed = true;
                                }
                                Err(e) => notice = Some(e),
                            }
                        }
                    }
                    FenceKind::Smart => {
                        notice = Some("智能栅栏是只读搜索结果，不能放入项目".into());
                    }
                },
                None => {
                    if src_kind == FenceKind::Virtual {
                        if let Some(prev) = rt.config.assignments.get(&key).copied() {
                            undo_assign.push((key.clone(), Some(prev)));
                            rt.config.assignments.remove(&key);
                            changed = true;
                        }
                    } else if src_kind == FenceKind::Folder {
                        match ops::move_into_dir(path, &desktop_dir) {
                            Ok(newp) => {
                                if newp != *path {
                                    undo_moves.push((path.clone(), newp));
                                }
                                changed = true;
                            }
                            Err(e) => notice = Some(e),
                        }
                    }
                }
            }
        }
        if changed {
            rt.record_undo("移动项目", undo_assign, undo_moves);
            let _ = store::save(&rt.config);
            rt.version += 1;
        }
        drop(rt);
        if let Some(n) = notice {
            self.set_notice(n);
        } else if changed {
            self.set_notice("已移动项目".into());
        }
        changed
    }

    fn tick(&mut self, cx: &mut Context<Self>, bounds: Option<Bounds<Pixels>>) -> TickOutcome {
        let mut outcome = TickOutcome {
            changed: self.drain_icons(),
            ..Default::default()
        };
        let (active_id, fence, scan_due) = {
            let rt = lock(&self.runtime);
            if !rt.active || !rt.config.settings.show_fence_windows || rt.hidden_all {
                return TickOutcome {
                    close: true,
                    ..outcome
                };
            }
            // 合并为标签页后只保留组内最小 id 的窗口，其余成员窗口自行关闭，避免同组重复窗口。
            if let Some(g) = rt.config.fence(self.window_key).and_then(|f| f.tab_group) {
                let leader = rt
                    .config
                    .fences
                    .iter()
                    .filter(|f| f.tab_group == Some(g))
                    .map(|f| f.id)
                    .min();
                if leader != Some(self.window_key) {
                    return TickOutcome {
                        close: true,
                        ..outcome
                    };
                }
            }
            let Some(active_id) = active_fence_id(&rt, self.window_key) else {
                return TickOutcome {
                    close: true,
                    ..outcome
                };
            };
            let Some(fence) = rt.config.fence(active_id).cloned() else {
                return TickOutcome {
                    close: true,
                    ..outcome
                };
            };
            if !fence.visible {
                return TickOutcome {
                    close: true,
                    ..outcome
                };
            }
            let scan_due = self.last_scan.elapsed() >= Duration::from_millis(1500)
                && matches!(fence.kind, FenceKind::Folder | FenceKind::Smart);
            (active_id, fence, scan_due)
        };
        if active_id != self.id {
            self.id = active_id;
            self.selected.clear();
            self.context_menu = None;
            self.edit = None;
            self.filter = FenceCategory::All;
            self.last_size = (fence.w, fence.h);
            self.last_rolled = Some(fence.rolled);
            self.last_scan = Instant::now() - Duration::from_secs(2);
            outcome.resize = Some((
                fence.w,
                if fence.rolled {
                    Fence::TITLE_HEIGHT
                } else {
                    fence.h
                },
            ));
            outcome.changed = true;
        }

        // 手动窗口拖动/缩放（非阻塞 SetWindowPos，16ms 快速轮询直到松开鼠标）
        if let Some(op) = self.drag_op {
            outcome.fast_poll = true;
            if !win::left_button_down() {
                self.drag_op = None;
                self.last_bounds_save = Instant::now() - Duration::from_secs(2);
                outcome.changed = true;
            } else if let Some((cx_now, cy_now)) = win::cursor_pos() {
                match op {
                    WindowDragOp::Move {
                        hwnd,
                        start_cursor,
                        start_left,
                        start_top,
                    } => {
                        let nx = start_left + (cx_now - start_cursor.0);
                        let ny = start_top + (cy_now - start_cursor.1);
                        if let Some((l, t, r, b)) = win::window_rect(hwnd)
                            && (l != nx || t != ny)
                        {
                            win::set_window_rect(hwnd, nx, ny, r - l, b - t);
                        }
                    }
                    WindowDragOp::Resize {
                        hwnd,
                        start_cursor,
                        start_w,
                        start_h,
                    } => {
                        let nw = (start_w + (cx_now - start_cursor.0)).max(220);
                        let nh =
                            (start_h + (cy_now - start_cursor.1)).max(Fence::TITLE_HEIGHT as i32);
                        if let Some((l, t, r, b)) = win::window_rect(hwnd)
                            && (r - l != nw || b - t != nh)
                        {
                            win::set_window_rect(hwnd, l, t, nw, nh);
                        }
                    }
                }
            }
        }

        if scan_due {
            self.last_scan = Instant::now();
        }
        // 文件夹门户/智能栅栏按 1.5s 节流读盘；虚拟/桌面/桌面栅栏仅内存过滤可每轮刷新。
        let refresh_items = scan_due
            || self.items.is_empty()
            || !matches!(fence.kind, FenceKind::Folder | FenceKind::Smart);
        if refresh_items {
            let fresh_items = {
                let rt = lock(&self.runtime);
                fence_items(&fence, &rt)
            };
            if fresh_items != self.items {
                let added = fresh_items
                    .iter()
                    .filter(|item| !self.items.iter().any(|old| old.path == item.path));
                if self.filter != FenceCategory::All
                    && added.clone().any(|item| category_of(item) != self.filter)
                {
                    self.filter = FenceCategory::All;
                }
                self.items = fresh_items;
                outcome.changed = true;
            }
        }
        let missing_icons: Vec<(PathBuf, bool, String)> = self
            .items
            .iter()
            .filter(|item| {
                desktop_item_needs_icon_load(item) && !self.icons.contains_key(&item.path)
            })
            .map(|item| {
                (
                    item.path.clone(),
                    item.is_dir,
                    item.ext.to_ascii_lowercase(),
                )
            })
            .collect();
        for (path, is_dir, ext) in missing_icons {
            self.request_icon(&path, is_dir, ext);
            outcome.changed = true;
        }

        // 标签页拖拽：拖到其他标签上由 on_drop 排序；拖出标签栏/窗口后松开则拆为独立栅栏。
        let active_tab_drag = lock(&self.runtime).tab_drag.clone();
        if let Some(td) = active_tab_drag
            && td.source_window == self.window_key
        {
            outcome.fast_poll = true;
            if !win::left_button_down() {
                lock(&self.runtime).tab_drag = None;
                let cursor = win::cursor_pos();
                let outside_bar = match (cursor, win::window_rect(self.hwnd)) {
                    (Some((x, y)), Some((l, t, r, b))) => {
                        let bar_bottom = t
                            + ((Fence::TITLE_HEIGHT + TABS_BAR_HEIGHT) * self.scale).round() as i32;
                        x < l || x >= r || y < t || y >= b || y > bar_bottom
                    }
                    _ => true,
                };
                if outside_bar && self.detach_tab_to(td.fence_id, cursor) {
                    if td.fence_id == self.window_key {
                        outcome.close = true;
                    }
                    outcome.changed = true;
                }
                cx.notify();
            }
        }

        // 跨栅栏窗口拖拽：GPUI 内部拖拽只在源窗口内分发，释放时用光标命中的顶层窗口解析目标栅栏。
        let active_drag = lock(&self.runtime).drag.clone();
        if let Some(drag) = active_drag {
            let released = !cx.has_active_drag() || !win::left_button_down();
            if released {
                let target = win::cursor_pos().and_then(|(x, y)| {
                    let rt = lock(&self.runtime);
                    rt.fence_hwnds.iter().find_map(|(hwnd, key)| {
                        let (l, t, r, b) = win::window_rect(*hwnd)?;
                        if x >= l && x < r && y >= t && y < b {
                            active_fence_id(&rt, *key)
                        } else {
                            None
                        }
                    })
                });
                if self.resolve_drag_drop(&drag, target) {
                    outcome.changed = true;
                    self.last_scan = Instant::now() - Duration::from_millis(2000);
                }
                cx.notify();
            }
        }

        if let Some((_, at)) = &self.notice
            && at.elapsed() >= Duration::from_secs(4)
        {
            self.notice = None;
            outcome.changed = true;
        }

        if self.last_rolled != Some(fence.rolled) {
            self.last_rolled = Some(fence.rolled);
            let h = if fence.rolled {
                Fence::TITLE_HEIGHT
            } else {
                fence.h
            };
            outcome.resize = Some((fence.w, h));
        }
        let mut resized_from_config = false;
        if (fence.w - self.last_size.0).abs() > 1.0 || (fence.h - self.last_size.1).abs() > 1.0 {
            self.last_size = (fence.w, fence.h);
            self.last_bounds_save = Instant::now();
            if !fence.rolled {
                outcome.resize = Some((fence.w, fence.h));
                resized_from_config = true;
            }
        }

        if let Some(b) = bounds
            && !fence.locked
            && !resized_from_config
            && self.last_bounds_save.elapsed() >= Duration::from_millis(500)
        {
            let x = b.origin.x.as_f32();
            let y = b.origin.y.as_f32();
            let w = b.size.width.as_f32();
            let h = b.size.height.as_f32();
            let mut rt = lock(&self.runtime);
            if let Some(f) = rt.config.fence_mut(self.id) {
                let mut moved = false;
                if (f.x - x).abs() > 1.5 {
                    f.x = x;
                    moved = true;
                }
                if (f.y - y).abs() > 1.5 {
                    f.y = y;
                    moved = true;
                }
                if (f.w - w).abs() > 1.5 {
                    f.w = w;
                    moved = true;
                }
                if !f.rolled && (f.h - h).abs() > 1.5 {
                    f.h = h;
                    moved = true;
                }
                if moved {
                    let _ = store::save(&rt.config);
                    self.last_bounds_save = Instant::now();
                }
            }
        }

        if outcome.changed {
            cx.notify();
        }
        outcome
    }
}

impl Drop for FenceView {
    fn drop(&mut self) {
        if let Ok(mut rt) = self.runtime.lock() {
            rt.open_fences.remove(&self.window_key);
            if self.hwnd != 0 && rt.fence_hwnds.get(&self.hwnd) == Some(&self.window_key) {
                rt.fence_hwnds.remove(&self.hwnd);
            }
        }
    }
}
