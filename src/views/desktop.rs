//! 桌面管理视图与桌面栅栏窗口：控制页（栅栏/规则/智能栅栏/快照备份/桌面图标）
//! 与常驻桌面的栅栏浮窗（GPUI 多窗口，原生重写 PecoFence 的核心交互）。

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

    pub fn update_settings(&self, change: impl FnOnce(&mut crate::desktop::model::DesktopSettings)) {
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
        F: FnOnce() -> Result<crate::desktop::icons::LayoutResult, String>
            + Send
            + 'static,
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
            if rt.config.fences.is_empty() && !rt.config.seeded {
                rt.config.seed_defaults(area);
                let _ = store::save(&rt.config);
            } else if rt.config.fences.is_empty() {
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
            let height = if fence.rolled { Fence::TITLE_HEIGHT } else { fence.h };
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
        FenceSort::Name => items.sort_by(|a, b| {
            let ord = a.name.to_lowercase().cmp(&b.name.to_lowercase());
            if asc { ord } else { ord.reverse() }
        }),
        FenceSort::Size => items.sort_by(|a, b| {
            let ord = a.size.cmp(&b.size).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            if asc { ord } else { ord.reverse() }
        }),
        FenceSort::Modified => items.sort_by(|a, b| {
            let ord = a.modified.cmp(&b.modified).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            if asc { ord } else { ord.reverse() }
        }),
        FenceSort::Kind => items.sort_by(|a, b| {
            let ord = a.ext.cmp(&b.ext).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            if asc { ord } else { ord.reverse() }
        }),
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

struct TickOutcome {
    close: bool,
    changed: bool,
    resize: Option<(f32, f32)>,
    fast_poll: bool,
}

impl Default for TickOutcome {
    fn default() -> Self {
        Self {
            close: false,
            changed: false,
            resize: None,
            fast_poll: false,
        }
    }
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
            .rounded(px(8.))
            .bg(theme::black(0.78))
            .border_1()
            .border_color(theme::white(0.24))
            .text_size(px(11.5))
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
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pdf" | "txt" | "md" | "rtf" | "csv" | "odt" | "ods" | "odp"
    ) {
        return FenceCategory::Docs;
    }
    if crate::views::is_image_ext(ext) {
        return FenceCategory::Images;
    }
    if matches!(ext, "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" | "tgz" | "iso") {
        return FenceCategory::Archives;
    }
    if crate::views::is_video_ext(ext) || crate::views::is_audio_ext(ext) {
        return FenceCategory::Av;
    }
    if matches!(ext, "exe" | "lnk" | "url" | "msi" | "msp" | "bat" | "cmd" | "scr" | "com" | "cpl" | "appref-ms") {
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
    let is_media_thumb = !item.is_dir
        && (crate::views::is_image_ext(&ext) || crate::views::is_video_ext(&ext));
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
        let edit_input = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("输入名称")));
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
                    let hwnd = this
                        .read_with(cx, |view, _| view.hwnd)
                        .ok()
                        .unwrap_or(0);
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
                        let nh = (start_h + (cy_now - start_cursor.1))
                            .max(Fence::TITLE_HEIGHT as i32);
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
            .filter(|item| desktop_item_needs_icon_load(item) && !self.icons.contains_key(&item.path))
            .map(|item| (item.path.clone(), item.is_dir, item.ext.to_ascii_lowercase()))
            .collect();
        for (path, is_dir, ext) in missing_icons {
            self.request_icon(&path, is_dir, ext);
            outcome.changed = true;
        }

        // 标签页拖拽：拖到其他标签上由 on_drop 排序；拖出标签栏/窗口后松开则拆为独立栅栏。
        let active_tab_drag = lock(&self.runtime).tab_drag.clone();
        if let Some(td) = active_tab_drag {
            if td.source_window == self.window_key {
                outcome.fast_poll = true;
                if !win::left_button_down() {
                    lock(&self.runtime).tab_drag = None;
                    let cursor = win::cursor_pos();
                    let outside_bar = match (cursor, win::window_rect(self.hwnd)) {
                        (Some((x, y)), Some((l, t, r, b))) => {
                            let bar_bottom = t
                                + ((Fence::TITLE_HEIGHT + TABS_BAR_HEIGHT) * self.scale).round()
                                    as i32;
                            x < l || x >= r || y < t || y >= b || y > bar_bottom
                        }
                        _ => true,
                    };
                    if outside_bar {
                        if self.detach_tab_to(td.fence_id, cursor) {
                            if td.fence_id == self.window_key {
                                outcome.close = true;
                            }
                            outcome.changed = true;
                        }
                    }
                    cx.notify();
                }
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
            let h = if fence.rolled { Fence::TITLE_HEIGHT } else { fence.h };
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

impl Render for FenceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale = window.scale_factor();
        if !self.styled
            && let Some(hwnd) = window_hwnd(window)
        {
            win::apply_fence_window_style(hwnd);
            self.styled = true;
            self.hwnd = hwnd;
            lock(&self.runtime).fence_hwnds.insert(hwnd, self.id);
        }
        let (fence, group_tabs) = {
            let rt = lock(&self.runtime);
            let fence = rt.config.fence(self.id).cloned();
            let tabs = fence
                .as_ref()
                .and_then(|f| f.tab_group)
                .map(|g| {
                    let v: Vec<(u64, String)> = rt
                        .config
                        .fences
                        .iter()
                        .filter(|x| x.tab_group == Some(g))
                        .map(|x| (x.id, x.title.clone()))
                        .collect();
                    v
                })
                .unwrap_or_default();
            (fence, tabs)
        };
        let Some(fence) = fence else {
            return div().size_full().into_any_element();
        };
        let accent = fence_accent(&fence);
        let muted = theme::white(0.55);
        let line = theme::white(0.13);
        let bg_alpha = (fence.opacity * 0.26).clamp(0.10, 0.42);
        let rolled = fence.rolled;
        let locked = fence.locked;
        let view_mode = fence.view;

        // ---- 标题栏 ----
        let mut buttons: Vec<AnyElement> = Vec::new();
        if fence.kind == FenceKind::Folder {
            let has_parent = fence
                .folder
                .as_deref()
                .and_then(|f| Path::new(f).parent())
                .is_some();
            if has_parent {
                buttons.push(
                    header_button(
                        format!("dfence-up-{}", self.id),
                        Icon::Up,
                        cx,
                        |view, _window, cx| {
                            view.folder_up();
                            view.last_scan = Instant::now() - Duration::from_secs(2);
                            cx.notify();
                        },
                    )
                    .into_any_element(),
                );
            }
            buttons.push(
                header_button(
                    format!("dfence-openfolder-{}", self.id),
                    Icon::Open,
                    cx,
                    move |view, _window, cx| {
                        let folder = {
                            lock(&view.runtime)
                                .config
                                .fence(view.id)
                                .and_then(|f| f.folder.clone())
                        };
                        if let Some(folder) = folder {
                            let _ = win::open_path(Path::new(&folder));
                        }
                        cx.notify();
                    },
                )
                .into_any_element(),
            );
        }
        let next_view = match view_mode {
            DesktopViewMode::List => DesktopViewMode::Icons,
            DesktopViewMode::Icons => DesktopViewMode::Details,
            DesktopViewMode::Details => DesktopViewMode::List,
        };
        let view_icon = match next_view {
            DesktopViewMode::List => Icon::ViewList,
            DesktopViewMode::Icons => Icon::ViewIcons,
            DesktopViewMode::Details => Icon::ViewDetails,
        };
        buttons.push(
            header_button(
                format!("dfence-view-{}", self.id),
                view_icon,
                cx,
                move |view, _window, cx| {
                    let mut rt = lock(&view.runtime);
                    if let Some(f) = rt.config.fence_mut(view.id) {
                        f.view = next_view;
                    }
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    cx.notify();
                },
            )
            .into_any_element(),
        );
        buttons.push(
            header_button(
                format!("dfence-roll-{}", self.id),
                if rolled {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                },
                cx,
                move |view, window, cx| {
                    view.set_rolled(!rolled, window, cx);
                    cx.notify();
                },
            )
            .into_any_element(),
        );
        let menu_w = fence.w;
        buttons.push(
            header_button(
                format!("dfence-tabs-{}", self.id),
                Icon::Tabs,
                cx,
                move |view, _window, cx| {
                    view.context_menu = Some(ContextMenuState {
                        path: None,
                        is_dir: false,
                        fence_menu: true,
                        x: (menu_w - 228.0).max(4.0),
                        y: 36.0,
                    });
                    cx.notify();
                },
            )
            .into_any_element(),
        );
        buttons.push(
            header_button(
                format!("dfence-hide-{}", self.id),
                Icon::WinClose,
                cx,
                |view, _window, cx| view.hide_window(cx),
            )
            .into_any_element(),
        );

        let title_bar = div()
            .id(SharedString::from(format!("dfence-title-{}", self.id)))
            .h(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                    view.context_menu = None;
                    view.drag_op = None;
                    if ev.click_count >= 2 {
                        view.set_rolled(!rolled, window, cx);
                    } else if !locked {
                        let hwnd = if view.hwnd != 0 {
                            view.hwnd
                        } else {
                            window_hwnd(window).unwrap_or(0)
                        };
                        if hwnd != 0
                            && let (Some(cur), Some(rect)) =
                                (win::cursor_pos(), win::window_rect(hwnd))
                        {
                            view.drag_op = Some(WindowDragOp::Move {
                                hwnd,
                                start_cursor: cur,
                                start_left: rect.0,
                                start_top: rect.1,
                            });
                        }
                    }
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|view, ev: &MouseDownEvent, _window, cx| {
                    view.context_menu = Some(ContextMenuState {
                        path: None,
                        is_dir: false,
                        fence_menu: true,
                        x: ev.position.x.as_f32(),
                        y: ev.position.y.as_f32(),
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::white(0.95))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(fence.title.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child(format!("{}", self.items.len())),
            )
            .child(div().flex_1())
            .children(buttons);

        // ---- 分类标签 ----
        let cats = available_categories(&self.items);
        let active_cat = if cats.contains(&self.filter) {
            self.filter
        } else {
            FenceCategory::All
        };
        let tab_bar: Option<AnyElement> = if cats.len() > 1 && !rolled {
            let mut tabs = div()
                .h(px(30.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(14.))
                .px(px(12.))
                .border_b_1()
                .border_color(line);
            for cat in cats {
                let active = cat == active_cat;
                tabs = tabs.child(
                    div()
                        .id(SharedString::from(format!("dfence-tab-{}-{:?}", self.id, cat)))
                        .h_full()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active { accent } else { muted })
                        .border_b_1()
                        .border_color(if active {
                            accent
                        } else {
                            theme::white(0.0)
                        })
                        .hover(|s| s.text_color(theme::white(0.9)))
                        .child(category_label(cat))
                        .on_click(cx.listener(move |view, _: &ClickEvent, _window, cx| {
                            view.filter = cat;
                            view.context_menu = None;
                            cx.notify();
                        })),
                );
            }
            Some(tabs.into_any_element())
        } else {
            None
        };

        let visible: Vec<DesktopItem> = self
            .items
            .iter()
            .filter(|item| active_cat == FenceCategory::All || category_of(item) == active_cat)
            .cloned()
            .collect();

        // ---- 项目区域 ----
        let body: AnyElement = if rolled {
            div().into_any_element()
        } else if visible.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.5))
                .text_color(muted)
                .child(crate::i18n::t(if fence.kind == FenceKind::Smart {
                    "没有符合条件的项目"
                } else {
                    "空栅栏"
                }))
                .into_any_element()
        } else {
            let folder_nav = fence.kind == FenceKind::Folder;
            let list_mode = matches!(view_mode, DesktopViewMode::List | DesktopViewMode::Details);
            let container = div()
                .id(SharedString::from(format!("dfence-scroll-{}", self.id)))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(px(6.));
            if list_mode {
                let mut rows: Vec<AnyElement> = Vec::new();
                if view_mode == DesktopViewMode::Details {
                    rows.push(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .h(px(22.))
                            .px(px(8.))
                            .text_size(px(10.))
                            .text_color(theme::white(0.42))
                            .child(div().flex_1().child(crate::i18n::t("名称")))
                            .child(div().w(px(72.)).flex_shrink_0().child(crate::i18n::t("大小")))
                            .child(div().w(px(92.)).flex_shrink_0().child(crate::i18n::t("修改时间")))
                            .into_any_element(),
                    );
                }
                for (idx, item) in visible.iter().enumerate() {
                    let path = item.path.clone();
                    let is_dir_item = item.is_dir;
                    let selected = self.selected.contains(&item.path);
                    let icon_el = item_icon_el(&self.icons, item, 18., false);
                    let drag_paths: Vec<PathBuf> = if selected && self.selected.len() > 1 {
                        self.selected.iter().cloned().collect()
                    } else {
                        vec![path.clone()]
                    };
                    let drag = DesktopDrag {
                        paths: drag_paths,
                        source_fence: self.id,
                    };
                    let drag_runtime = self.runtime.clone();
                    let path_left = path.clone();
                    let path_right = path.clone();
                    let mut row = div()
                        .id(SharedString::from(format!("dfence-item-{}-{idx}", self.id)))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(28.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(selected, |d| d.bg(accent.opacity(0.20)))
                        .hover(|s| s.bg(theme::white(0.10)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                                let path = path_left.clone();
                                view.context_menu = None;
                                if view.edit.is_none() {
                                    view.focus.focus(window, cx);
                                }
                                if ev.click_count >= 2 {
                                    view.selected.clear();
                                    view.selected.insert(path.clone());
                                    if folder_nav && is_dir_item {
                                        view.navigate_folder(&path);
                                    } else {
                                        let _ = win::open_path(&path);
                                    }
                                } else if ev.modifiers.control || ev.modifiers.shift {
                                    if !view.selected.remove(&path) {
                                        view.selected.insert(path);
                                    }
                                } else {
                                    view.selected.clear();
                                    view.selected.insert(path);
                                }
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |view, ev: &MouseDownEvent, _window, cx| {
                                let path = path_right.clone();
                                if !view.selected.contains(&path) {
                                    view.selected.clear();
                                    view.selected.insert(path.clone());
                                }
                                view.context_menu = Some(ContextMenuState {
                                    path: Some(path),
                                    is_dir: is_dir_item,
                                    fence_menu: false,
                                    x: ev.position.x.as_f32(),
                                    y: ev.position.y.as_f32(),
                                });
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .on_drag(drag.clone(), move |drag, _, _, cx| {
                            if let Ok(mut rt) = drag_runtime.lock() {
                                rt.drag = Some(drag.clone());
                            }
                            cx.new(|_| DesktopDragGhost::new(drag))
                        })
                        .external_drag_payload::<DesktopDrag>(move |drag, _window, _cx| {
                            let entries: Vec<(PathBuf, bool)> = drag
                                .paths
                                .iter()
                                .map(|p| (p.clone(), p.is_dir()))
                                .collect();
                            Some(gpui_kit::ExternalDragPayload::Files(
                                gpui_kit::FileDragPaths::new(entries),
                            ))
                        })
                        .child(icon_el)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .text_color(theme::white(0.90))
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(item.name.clone()),
                        );
                    if view_mode == DesktopViewMode::Details {
                        row = row
                            .child(
                                div()
                                    .w(px(72.))
                                    .flex_shrink_0()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child(if item.is_dir {
                                        "—".to_string()
                                    } else {
                                        crate::large_text::format_size(item.size)
                                    }),
                            )
                            .child(
                                div()
                                    .w(px(92.))
                                    .flex_shrink_0()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child(format_item_time(item.modified)),
                            );
                    }
                    if folder_nav && is_dir_item {
                        let dest = path.clone();
                        row = row.on_drop(cx.listener(
                            move |view, drag: &DesktopDrag, _window, cx| {
                                view.drop_into_folder(drag, &dest);
                                cx.stop_propagation();
                                cx.notify();
                            },
                        ));
                    }
                    rows.push(row.into_any_element());
                }
                container.child(div().flex().flex_col().gap(px(1.)).children(rows)).into_any_element()
            } else {
                let icon_size = fence.effective_icon_size() as f32;
                let tile_w = icon_size + 22.0;
                let mut tiles: Vec<AnyElement> = Vec::new();
                for (idx, item) in visible.iter().enumerate() {
                    let path = item.path.clone();
                    let is_dir_item = item.is_dir;
                    let selected = self.selected.contains(&item.path);
                    let icon_el = item_icon_el(&self.icons, item, icon_size, true);
                    let drag_paths: Vec<PathBuf> = if selected && self.selected.len() > 1 {
                        self.selected.iter().cloned().collect()
                    } else {
                        vec![path.clone()]
                    };
                    let drag = DesktopDrag {
                        paths: drag_paths,
                        source_fence: self.id,
                    };
                    let drag_runtime = self.runtime.clone();
                    let path_left = path.clone();
                    let path_right = path.clone();
                    let mut tile = div()
                        .id(SharedString::from(format!("dfence-item-{}-{idx}", self.id)))
                        .w(px(tile_w))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.))
                        .p(px(6.))
                        .rounded(px(9.))
                        .cursor_pointer()
                        .when(selected, |d| d.bg(accent.opacity(0.20)))
                        .hover(|s| s.bg(theme::white(0.10)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                                let path = path_left.clone();
                                view.context_menu = None;
                                if view.edit.is_none() {
                                    view.focus.focus(window, cx);
                                }
                                if ev.click_count >= 2 {
                                    view.selected.clear();
                                    view.selected.insert(path.clone());
                                    if folder_nav && is_dir_item {
                                        view.navigate_folder(&path);
                                    } else {
                                        let _ = win::open_path(&path);
                                    }
                                } else if ev.modifiers.control || ev.modifiers.shift {
                                    if !view.selected.remove(&path) {
                                        view.selected.insert(path);
                                    }
                                } else {
                                    view.selected.clear();
                                    view.selected.insert(path);
                                }
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |view, ev: &MouseDownEvent, _window, cx| {
                                let path = path_right.clone();
                                if !view.selected.contains(&path) {
                                    view.selected.clear();
                                    view.selected.insert(path.clone());
                                }
                                view.context_menu = Some(ContextMenuState {
                                    path: Some(path),
                                    is_dir: is_dir_item,
                                    fence_menu: false,
                                    x: ev.position.x.as_f32(),
                                    y: ev.position.y.as_f32(),
                                });
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .on_drag(drag.clone(), move |drag, _, _, cx| {
                            if let Ok(mut rt) = drag_runtime.lock() {
                                rt.drag = Some(drag.clone());
                            }
                            cx.new(|_| DesktopDragGhost::new(drag))
                        })
                        .external_drag_payload::<DesktopDrag>(move |drag, _window, _cx| {
                            let entries: Vec<(PathBuf, bool)> = drag
                                .paths
                                .iter()
                                .map(|p| (p.clone(), p.is_dir()))
                                .collect();
                            Some(gpui_kit::ExternalDragPayload::Files(
                                gpui_kit::FileDragPaths::new(entries),
                            ))
                        })
                        .child(icon_el)
                        .child(
                            div()
                                .w_full()
                                .text_size(px(10.8))
                                .text_color(theme::white(0.88))
                                .text_center()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(item.name.clone()),
                        );
                    if folder_nav && is_dir_item {
                        let dest = path.clone();
                        tile = tile.on_drop(cx.listener(
                            move |view, drag: &DesktopDrag, _window, cx| {
                                view.drop_into_folder(drag, &dest);
                                cx.stop_propagation();
                                cx.notify();
                            },
                        ));
                    }
                    tiles.push(tile.into_any_element());
                }
                container
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(2.))
                            .children(tiles),
                    )
                    .into_any_element()
            }
        };

        // ---- 提示条 ----
        let notice_el: Option<AnyElement> = self
            .notice
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(4))
            .map(|(msg, _)| {
                div()
                    .px(px(12.))
                    .pb(px(4.))
                    .text_size(px(10.5))
                    .text_color(accent)
                    .child(msg.clone())
                    .into_any_element()
            });

        // ---- 右键菜单 ----
        let menu_overlay: Option<AnyElement> = self.context_menu.clone().map(|menu| {
            let mw = if menu.fence_menu { 224.0 } else { 172.0 };
            let mut rows: Vec<AnyElement> = Vec::new();
            if menu.fence_menu {
                let (in_group, others) = {
                    let rt = lock(&self.runtime);
                    let in_group = rt.config.fence(self.id).and_then(|f| f.tab_group).is_some();
                    let others: Vec<(u64, String)> = rt
                        .config
                        .fences
                        .iter()
                        .filter(|f| f.id != self.id)
                        .map(|f| (f.id, f.title.clone()))
                        .collect();
                    (in_group, others)
                };
                if in_group {
                    rows.push(
                        menu_button(
                            format!("dfence-menu-detach-{}", self.id),
                            crate::i18n::t("拆出为独立栅栏"),
                            cx,
                            move |view, _w, cx| {
                                {
                                    let mut rt = lock(&view.runtime);
                                    if rt.config.detach_tab(view.id) {
                                        let _ = store::save(&rt.config);
                                        rt.version += 1;
                                    }
                                }
                                view.context_menu = None;
                                view.set_notice("已拆出为独立栅栏".into());
                                cx.notify();
                            },
                        )
                        .into_any_element(),
                    );
                }
                for (oid, title) in others {
                    let short: String = title.chars().take(10).collect();
                    let label = format!("{}「{}」", crate::i18n::t("合并为标签页：与"), short);
                    rows.push(
                        menu_button(
                            format!("dfence-menu-merge-{}-{oid}", self.id),
                            &label,
                            cx,
                            move |view, _w, cx| {
                                {
                                    let mut rt = lock(&view.runtime);
                                    if rt.config.merge_tabs(view.id, oid) {
                                        if let Some(g) =
                                            rt.config.fence(view.id).and_then(|f| f.tab_group)
                                        {
                                            rt.active_tabs.insert(g, view.id);
                                        }
                                        let _ = store::save(&rt.config);
                                        rt.version += 1;
                                    }
                                }
                                view.context_menu = None;
                                view.set_notice("已合并为标签页，可在顶部标签切换".into());
                                cx.notify();
                            },
                        )
                        .into_any_element(),
                    );
                }
            } else {
            match menu.path.clone() {
                Some(path) => {
                    let selected_count = self.selected.len().max(1);
                    if selected_count <= 1 {
                        let open_path = path.clone();
                        rows.push(
                            menu_button(
                                format!("dfence-menu-open-{}", self.id),
                                crate::i18n::t("打开"),
                                cx,
                                move |view, _w, cx| {
                                    view.context_menu = None;
                                    let _ = win::open_path(&open_path);
                                    cx.notify();
                                },
                            )
                            .into_any_element(),
                        );
                        if menu.is_dir && fence.kind == FenceKind::Folder {
                            let enter_path = path.clone();
                            rows.push(
                                menu_button(
                                    format!("dfence-menu-enter-{}", self.id),
                                    crate::i18n::t("进入文件夹"),
                                    cx,
                                    move |view, _w, cx| {
                                        view.context_menu = None;
                                        view.navigate_folder(&enter_path);
                                        cx.notify();
                                    },
                                )
                                .into_any_element(),
                            );
                        }
                        let rename_path = path.clone();
                        rows.push(
                            menu_button(
                                format!("dfence-menu-rename-{}", self.id),
                                crate::i18n::t("重命名"),
                                cx,
                                move |view, window, cx| {
                                    view.context_menu = None;
                                    view.begin_rename(rename_path.clone(), window, cx);
                                },
                            )
                            .into_any_element(),
                        );
                    }
                    if selected_count <= 1 {
                        let reveal_path = path.clone();
                        rows.push(
                            menu_button(
                                format!("dfence-menu-reveal-{}", self.id),
                                crate::i18n::t("在资源管理器中显示"),
                                cx,
                                move |view, _w, cx| {
                                    view.context_menu = None;
                                    let _ = win::reveal_in_explorer(&reveal_path);
                                    cx.notify();
                                },
                            )
                            .into_any_element(),
                        );
                    }
                    if matches!(fence.kind, FenceKind::Virtual | FenceKind::Desktop) {
                        let back_paths: Vec<PathBuf> = self.selected.iter().cloned().collect();
                        let label = if selected_count > 1 {
                            format!("{}（{} 项）", crate::i18n::t("移回桌面"), selected_count)
                        } else {
                            crate::i18n::t("移回桌面").to_string()
                        };
                        rows.push(
                            menu_button(
                                format!("dfence-menu-back-{}", self.id),
                                &label,
                                cx,
                                move |view, _w, cx| {
                                    view.context_menu = None;
                                    for p in &back_paths {
                                        view.move_back_to_desktop(p);
                                    }
                                    cx.notify();
                                },
                            )
                            .into_any_element(),
                        );
                    }
                    let label = if selected_count > 1 {
                        format!(
                            "{}（{} 项）",
                            crate::i18n::t("删除到回收站"),
                            selected_count
                        )
                    } else {
                        crate::i18n::t("删除到回收站").to_string()
                    };
                    rows.push(
                        menu_button(
                            format!("dfence-menu-delete-{}", self.id),
                            &label,
                            cx,
                            move |view, _w, cx| {
                                view.context_menu = None;
                                view.delete_selected();
                                cx.notify();
                            },
                        )
                        .into_any_element(),
                    );
                }
                None => {
                    rows.push(
                        menu_button(
                            format!("dfence-menu-newfolder-{}", self.id),
                            crate::i18n::t("新建文件夹"),
                            cx,
                            move |view, window, cx| {
                                view.context_menu = None;
                                view.begin_new_folder(window, cx);
                            },
                        )
                        .into_any_element(),
                    );
                    rows.push(
                        menu_button(
                            format!("dfence-menu-refresh-{}", self.id),
                            crate::i18n::t("刷新"),
                            cx,
                            move |view, _w, cx| {
                                view.context_menu = None;
                                view.last_scan = Instant::now() - Duration::from_secs(2);
                                view.items.clear();
                                cx.notify();
                            },
                        )
                        .into_any_element(),
                    );
                    rows.push(
                        menu_button(
                            format!("dfence-menu-undo-{}", self.id),
                            crate::i18n::t("撤销上一步"),
                            cx,
                            move |view, _w, cx| {
                                view.context_menu = None;
                                view.undo_last();
                                cx.notify();
                            },
                        )
                        .into_any_element(),
                    );
                }
            }
            }
            let menu_h = if menu.fence_menu {
                rows.len() as f32 * 27.0 + 10.0
            } else if menu.path.is_some() {
                210.0
            } else {
                108.0
            };
            let win_h = if rolled { Fence::TITLE_HEIGHT } else { fence.h };
            let mx = menu.x.clamp(4.0, (fence.w - mw - 4.0).max(4.0));
            let my = menu.y.clamp(4.0, (win_h - menu_h - 4.0).max(4.0));
            div()
                .id(SharedString::from(format!("dfence-menu-backdrop-{}", self.id)))
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|view, _: &MouseDownEvent, _window, cx| {
                        view.context_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("dfence-menu-{}", self.id)))
                        .absolute()
                        .left(px(mx))
                        .top(px(my))
                        .w(px(mw))
                        .p(px(4.))
                        .rounded(px(9.))
                        .bg(theme::black(0.86))
                        .border_1()
                        .border_color(theme::white(0.18))
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(rows),
                )
                .into_any_element()
        });

        let fence_tab_group = fence.tab_group;
        let fence_tabs_bar: Option<AnyElement> = if group_tabs.len() > 1 {
            let mut row = div()
                .h(px(TABS_BAR_HEIGHT))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .border_b_1()
                .border_color(line);
            for (tid, title) in group_tabs {
                let active = tid == self.id;
                let drag_payload = TabDragPayload {
                    fence_id: tid,
                    source_window: self.window_key,
                    title: title.clone(),
                };
                let drag_runtime = self.runtime.clone();
                row = row.child(
                    div()
                        .id(SharedString::from(format!(
                            "dfence-ftab-{}-{tid}",
                            self.window_key
                        )))
                        .h_full()
                        .flex()
                        .items_center()
                        .px(px(2.))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            theme::white(0.95)
                        } else {
                            muted
                        })
                        .border_b_1()
                        .border_color(if active {
                            accent
                        } else {
                            theme::white(0.0)
                        })
                        .hover(|s| s.text_color(theme::white(0.9)))
                        .child(title)
                        .on_click(cx.listener(move |view, _: &ClickEvent, _window, cx| {
                            if let Some(g) = fence_tab_group {
                                view.switch_tab(g, tid, cx);
                            }
                        }))
                        .on_drag(drag_payload, move |payload, _, _, cx| {
                            if let Ok(mut rt) = drag_runtime.lock() {
                                rt.tab_drag = Some(payload.clone());
                            }
                            cx.new(|_| DesktopDragGhost::from_label(payload.title.clone()))
                        })
                        .on_drop(cx.listener(
                            move |view, payload: &TabDragPayload, _window, cx| {
                                if payload.source_window == view.window_key {
                                    view.reorder_tab(payload.fence_id, tid);
                                }
                                cx.stop_propagation();
                                cx.notify();
                            },
                        )),
                );
            }
            Some(row.into_any_element())
        } else {
            None
        };

        let edit_overlay: Option<AnyElement> = self.edit.as_ref().map(|edit| {
            let title = match &edit.kind {
                EditKind::Rename(_) => crate::i18n::t("重命名"),
                EditKind::NewFolder => crate::i18n::t("新建文件夹"),
            };
            let error_el = edit.error.clone().map(|e| {
                div()
                    .text_size(px(10.5))
                    .text_color(theme::hex(0xff8080))
                    .child(e)
                    .into_any_element()
            });
            div()
                .id(SharedString::from(format!(
                    "dfence-edit-backdrop-{}",
                    self.window_key
                )))
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .w(px(250.))
                        .p(px(12.))
                        .rounded(px(10.))
                        .bg(theme::black(0.92))
                        .border_1()
                        .border_color(theme::white(0.22))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::white(0.95))
                                .child(title),
                        )
                        .child(
                            Input::new(&self.edit_input)
                                .appearance(false)
                                .bordered(true)
                                .w_full()
                                .h(px(30.))
                                .px(px(8.))
                                .text_size(px(12.)),
                        )
                        .children(error_el)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().flex_1())
                                .child(menu_button(
                                    format!("dfence-edit-cancel-{}", self.window_key),
                                    crate::i18n::t("取消"),
                                    cx,
                                    |view, window, cx| view.cancel_edit(window, cx),
                                ))
                                .child(menu_button(
                                    format!("dfence-edit-ok-{}", self.window_key),
                                    crate::i18n::t("确定"),
                                    cx,
                                    |view, window, cx| view.confirm_edit(window, cx),
                                )),
                        ),
                )
                .into_any_element()
        });

        div()
            .id(SharedString::from(format!("dfence-root-{}", self.window_key)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(theme::black(bg_alpha))
            .overflow_hidden()
            .text_color(theme::white(0.92))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, ev: &KeyDownEvent, window, cx| {
                if view.handle_key(ev, window, cx) {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _: &MouseDownEvent, window, cx| {
                    if view.edit.is_none() {
                        view.focus.focus(window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|view, ev: &MouseDownEvent, _window, cx| {
                    if view.edit.is_none() {
                        view.selected.clear();
                        view.context_menu = Some(ContextMenuState {
                            path: None,
                            is_dir: false,
                            fence_menu: false,
                            x: ev.position.x.as_f32(),
                            y: ev.position.y.as_f32(),
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_drop(cx.listener(
                move |view, paths: &ExternalPaths, _window, cx| {
                    let list: Vec<PathBuf> = paths.paths().to_vec();
                    view.handle_external_drop(&list);
                    cx.notify();
                },
            ))
            .child(title_bar)
            .when_some(fence_tabs_bar, |d, t| d.child(t))
            .when_some(tab_bar, |d, t| d.child(t))
            .when_some(notice_el, |d, n| d.child(n))
            .child(body)
            .when_some(edit_overlay, |d, e| d.child(e))
            .when_some(menu_overlay, |d, m| d.child(m))
            .child(
                div()
                    .id(SharedString::from(format!(
                        "dfence-resize-{}",
                        self.window_key
                    )))
                    .absolute()
                    .right(px(2.))
                    .bottom(px(2.))
                    .w(px(14.))
                    .h(px(14.))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|view, _: &MouseDownEvent, _window, cx| {
                            let hwnd = view.hwnd;
                            if hwnd != 0
                                && let (Some(cur), Some(rect)) =
                                    (win::cursor_pos(), win::window_rect(hwnd))
                            {
                                view.drag_op = Some(WindowDragOp::Resize {
                                    hwnd,
                                    start_cursor: cur,
                                    start_w: rect.2 - rect.0,
                                    start_h: rect.3 - rect.1,
                                });
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }
}

fn header_button(
    id: String,
    icon: Icon,
    cx: &mut Context<FenceView>,
    on_click: impl Fn(&mut FenceView, &mut Window, &mut Context<FenceView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .w(px(24.))
        .h(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|s| s.bg(theme::white(0.14)))
        .child(assets::icon(icon, 13., theme::white(0.78)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
            on_click(view, window, cx);
        }))
}

fn menu_button(
    id: String,
    label: &str,
    cx: &mut Context<FenceView>,
    on_click: impl Fn(&mut FenceView, &mut Window, &mut Context<FenceView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .h(px(26.))
        .px(px(9.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .cursor_pointer()
        .text_size(px(11.5))
        .text_color(theme::white(0.9))
        .hover(|s| s.bg(theme::white(0.14)))
        .child(label.to_string())
        .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
            on_click(view, window, cx);
        }))
}

fn action_btn(id: String, label: &str, primary: bool) -> Stateful<Div> {
    let (bg, hover_bg, fg, border) = if primary {
        (
            theme::hex(0x1f883d),
            theme::hex(0x1a7f37),
            theme::hex(0xffffff),
            theme::hex(0x1f883d),
        )
    } else {
        (
            theme::panel_bg(),
            theme::card(),
            theme::ink(),
            theme::stroke(),
        )
    };
    div()
        .id(SharedString::from(id))
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(5.))
        .flex_shrink_0()
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .bg(bg)
        .hover(move |s| s.bg(hover_bg))
        .child(label.to_string())
}

fn format_layout_time(secs: u64) -> String {
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(secs as i64) else {
        return secs.to_string();
    };
    let t = time::OffsetDateTime::now_local()
        .map(|n| t.to_offset(n.offset()))
        .unwrap_or(t);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    )
}

fn card(title: &'static str, children: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(14.))
        .rounded(px(12.))
        .bg(theme::card())
        .border_1()
        .border_color(theme::stroke())
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink())
                .child(crate::i18n::t(title)),
        )
        .children(children)
        .into_any_element()
}

fn row(label: &'static str, controls: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_h(px(28.))
        .flex_wrap()
        .child(
            div()
                .text_size(px(11.5))
                .text_color(theme::ink2())
                .child(crate::i18n::t(label)),
        )
        .children(controls)
        .into_any_element()
}

impl Omall {
    pub fn render_desktop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.desktop.activate();
        let (config, item_count, active, icons_hidden, open_count, desktop_dir, hidden_all) = {
            let rt = lock(&self.desktop.runtime);
            (
                rt.config.clone(),
                rt.items.len(),
                rt.active,
                rt.icons_hidden,
                rt.open_fences.len(),
                rt.desktop_dir.clone(),
                rt.hidden_all,
            )
        };
        let notice = self.desktop.notice.clone();

        let accent = theme::accent();
        let ink2 = theme::ink2();

        // ---- 顶部工具栏 ----
        let title_input = self.desktop.new_title.clone();
        let add_virtual = action_btn("desktop-add-fence".into(), "新建栅栏", true).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                let raw = this.desktop.new_title.read(cx).value().trim().to_string();
                let area = app_work_area(cx);
                let mut rt = lock(&this.desktop.runtime);
                let id = rt.config.next_id();
                let title = if raw.is_empty() {
                    format!("栅栏 {id}")
                } else {
                    raw
                };
                let offset = ((id as f32) % 6.0) * 28.0;
                let fence = Fence {
                    id,
                    title,
                    kind: FenceKind::Virtual,
                    x: area.x + 60.0 + offset,
                    y: area.y + 60.0 + offset,
                    ..Default::default()
                };
                rt.config.add_fence(fence);
                let _ = store::save(&rt.config);
                rt.version += 1;
                drop(rt);
                this.desktop.new_title.update(cx, |st, cx| st.set_value("", window, cx));
                this.desktop.notice = Some("已创建栅栏".into());
                cx.notify();
            }),
        );
        let add_folder = action_btn("desktop-add-folder".into(), "新建文件夹门户", false)
            .on_click(cx.listener(|_this, _: &ClickEvent, window, cx| {
                crate::dialog::pick_folder(
                    window,
                    cx,
                    |dialog| dialog.set_title(crate::i18n::t("选择作为门户的文件夹")),
                    |picked, this, _window, cx| {
                        let Some(dir) = picked else {
                            return;
                        };
                        let area = app_work_area(cx);
                        let title = dir
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "文件夹".into());
                        let mut rt = lock(&this.desktop.runtime);
                        let id = rt.config.next_id();
                        let fence = Fence {
                            id,
                            title,
                            kind: FenceKind::Folder,
                            folder: Some(dir.to_string_lossy().to_string()),
                            x: area.x + 90.0,
                            y: area.y + 90.0,
                            ..Default::default()
                        };
                        rt.config.add_fence(fence);
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        this.desktop.notice = Some("已创建文件夹门户".into());
                        cx.notify();
                    },
                );
            }));
        let apply_rules_btn = action_btn("desktop-apply-rules".into(), "立即应用规则", false)
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                let mut rt = lock(&this.desktop.runtime);
                let items = rt.items.clone();
                let changed = rules::apply_rules(&mut rt.config, &items);
                let _ = store::save(&rt.config);
                rt.version += 1;
                drop(rt);
                this.desktop.notice = Some(format!("已应用规则：{changed} 项发生变化"));
                cx.notify();
            }));
        let snap_btn = action_btn("desktop-snapshot-save".into(), "保存布局快照", false)
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                let name = format!("布局 {}", store::now_secs());
                let rt = lock(&this.desktop.runtime);
                let res = store::save_snapshot_to(&store::dir(), &rt.config, &name);
                drop(rt);
                match res {
                    Ok(info) => {
                        this.desktop.refresh_meta();
                        this.desktop.notice = Some(format!("已保存快照：{}", info.name));
                    }
                    Err(e) => this.desktop.notice = Some(e),
                }
                cx.notify();
            }));
        let backup_btn = action_btn("desktop-backup-now".into(), "立即备份", false).on_click(
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                let rt = lock(&this.desktop.runtime);
                let res = store::daily_backup(&rt.config);
                drop(rt);
                match res {
                    Ok(Some(_)) => {
                        this.desktop.refresh_meta();
                        this.desktop.notice = Some("已生成今日备份".into());
                    }
                    Ok(None) => {
                        this.desktop.refresh_meta();
                        this.desktop.notice = Some("今日备份已存在".into());
                    }
                    Err(e) => this.desktop.notice = Some(e),
                }
                cx.notify();
            }),
        );
        let export_btn = action_btn("desktop-export".into(), "导出配置", false).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                let rt = lock(&this.desktop.runtime);
                let json = store::export_json(&rt.config);
                drop(rt);
                match json {
                    Ok(text) => crate::dialog::save_file(
                        window,
                        cx,
                        |dialog| {
                            dialog
                                .set_title(crate::i18n::t("导出桌面配置"))
                                .set_file_name("omall-desktop.json")
                        },
                        move |picked, this, _window, cx| {
                            let Some(path) = picked else {
                                return;
                            };
                            match std::fs::write(&path, &text) {
                                Ok(()) => {
                                    this.desktop.notice =
                                        Some(format!("桌面配置已导出：{}", path.display()))
                                }
                                Err(e) => this.desktop.notice = Some(format!("导出失败：{e}")),
                            }
                            cx.notify();
                        },
                    ),
                    Err(e) => this.desktop.notice = Some(e),
                }
            }),
        );
        let import_btn = action_btn("desktop-import".into(), "导入配置", false).on_click(
            cx.listener(|_this, _: &ClickEvent, window, cx| {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog
                            .set_title(crate::i18n::t("导入桌面配置"))
                            .add_filter("JSON", &["json"])
                    },
                    |picked, this, _window, cx| {
                        let Some(path) = picked else {
                            return;
                        };
                        let text = match std::fs::read_to_string(&path) {
                            Ok(t) => t,
                            Err(e) => {
                                this.desktop.notice = Some(format!("读取失败：{e}"));
                                cx.notify();
                                return;
                            }
                        };
                        match store::import_json(&text) {
                            Ok(mut cfg) => {
                                cfg.seeded = true;
                                let mut rt = lock(&this.desktop.runtime);
                                rt.config = cfg;
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                                drop(rt);
                                this.desktop.notice = Some("桌面配置已导入".into());
                            }
                            Err(e) => this.desktop.notice = Some(e),
                        }
                        cx.notify();
                    },
                );
            }),
        );

        let toolbar = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .flex_wrap()
            .child(
                div()
                    .w(px(220.))
                    .h(px(30.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(theme::stroke())
                    .bg(theme::window_bg())
                    .child(
                        Input::new(&title_input)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .text_size(px(11.5)),
                    ),
            )
            .child(add_virtual)
            .child(add_folder)
            .child(apply_rules_btn)
            .child(snap_btn)
            .child(backup_btn)
            .child(export_btn)
            .child(import_btn);

        // ---- 状态概览 ----
        let icon_vis = win::desktop_icons_visible();
        let status_text = format!(
            "{} · {} · Windows 桌面图标：{} · 桌面项 {} · 已打开栅栏 {}",
            if active { "运行中" } else { "未激活" },
            if icons_hidden { "图标已隐藏" } else { "图标显示中" },
            match icon_vis {
                Some(true) => "可见",
                Some(false) => "已隐藏",
                None => "未找到",
            },
            item_count,
            open_count
        );
        let show_toggle = action_btn(
            "desktop-toggle-show-fences".into(),
            if config.settings.show_fence_windows {
                "暂停显示桌面栅栏"
            } else {
                "显示桌面栅栏"
            },
            false,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            let mut rt = lock(&this.desktop.runtime);
            rt.config.settings.show_fence_windows = !rt.config.settings.show_fence_windows;
            let _ = store::save(&rt.config);
            rt.version += 1;
            drop(rt);
            cx.notify();
        }));
        let hide_all_btn = action_btn(
            "desktop-toggle-hide-all".into(),
            if hidden_all { "显示全部栅栏" } else { "隐藏全部栅栏" },
            false,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            let mut rt = lock(&this.desktop.runtime);
            rt.hidden_all = !rt.hidden_all;
            rt.version += 1;
            drop(rt);
            cx.notify();
        }));
        let auto_rules = action_btn(
            "desktop-toggle-auto-rules".into(),
            if config.settings.auto_apply_rules {
                "自动整理：开"
            } else {
                "自动整理：关"
            },
            false,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            let mut rt = lock(&this.desktop.runtime);
            rt.config.settings.auto_apply_rules = !rt.config.settings.auto_apply_rules;
            let _ = store::save(&rt.config);
            rt.version += 1;
            drop(rt);
            cx.notify();
        }));
        let status_card = card(
            "桌面整理状态",
            vec![
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_wrap()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(ink2)
                            .child(status_text),
                    )
                    .into_any_element(),
                row(
                    "桌面图标与显示",
                    vec![
                        show_toggle.into_any_element(),
                        hide_all_btn.into_any_element(),
                        auto_rules.into_any_element(),
                    ],
                ),
                row(
                    "桌面目录",
                    vec![div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .text_color(ink2)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(desktop_dir.display().to_string())
                        .into_any_element()],
                ),
            ],
        );

        // ---- 栅栏列表 ----
        let mut fence_rows: Vec<AnyElement> = Vec::new();
        for fence in &config.fences {
            let id = fence.id;
            let selected = self.desktop.selected_fence == Some(id);
            let mut controls: Vec<AnyElement> = Vec::new();
            controls.push(
                action_btn(
                    format!("desktop-fence-vis-{id}"),
                    if fence.visible { "隐藏" } else { "显示" },
                    false,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let mut rt = lock(&this.desktop.runtime);
                    if let Some(f) = rt.config.fence_mut(id) {
                        f.visible = !f.visible;
                    }
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    cx.notify();
                }))
                .into_any_element(),
            );
            controls.push(
                action_btn(
                    format!("desktop-fence-roll-{id}"),
                    if fence.rolled { "展开" } else { "收起" },
                    false,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let mut rt = lock(&this.desktop.runtime);
                    if let Some(f) = rt.config.fence_mut(id) {
                        f.rolled = !f.rolled;
                    }
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    cx.notify();
                }))
                .into_any_element(),
            );
            controls.push(
                action_btn(
                    format!("desktop-fence-lock-{id}"),
                    if fence.locked { "解锁" } else { "锁定" },
                    false,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let mut rt = lock(&this.desktop.runtime);
                    if let Some(f) = rt.config.fence_mut(id) {
                        f.locked = !f.locked;
                    }
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    cx.notify();
                }))
                .into_any_element(),
            );
            controls.push(
                action_btn(format!("desktop-fence-select-{id}"), "选项", selected)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.desktop.selected_fence = if this.desktop.selected_fence == Some(id) {
                            None
                        } else {
                            Some(id)
                        };
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            controls.push(
                action_btn(format!("desktop-fence-delete-{id}"), "删除", false)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let mut rt = lock(&this.desktop.runtime);
                        let removed = rt.config.remove_fence(id);
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        if removed {
                            this.desktop.selected_fence = None;
                            this.desktop.notice = Some("已删除栅栏".into());
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            fence_rows.push(
                div()
                    .id(SharedString::from(format!("desktop-fence-{id}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(34.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .bg(if selected {
                        accent.opacity(0.10)
                    } else {
                        theme::layer()
                    })
                    .border_1()
                    .border_color(if selected { accent.opacity(0.5) } else { theme::stroke() })
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(5.))
                            .bg(accent.opacity(0.14))
                            .text_size(px(10.5))
                            .text_color(accent)
                            .child(fence.kind.label()),
                    )
                    .child(
                        div()
                            .min_w(px(120.))
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(fence.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(ink2)
                            .child(format!("{}×{} @ {},{}", fence.w as i32, fence.h as i32, fence.x as i32, fence.y as i32)),
                    )
                    .when(fence.kind == FenceKind::Virtual, |d| {
                        d.child(
                            div()
                                .text_size(px(10.5))
                                .text_color(ink2)
                                .child(format!("{} 项", config.assignments.values().filter(|v| **v == id).count())),
                        )
                    })
                    .child(div().flex_1())
                    .children(controls)
                    .into_any_element(),
            );
        }
        if fence_rows.is_empty() {
            fence_rows.push(
                div()
                    .text_size(px(11.5))
                    .text_color(ink2)
                    .child(crate::i18n::t("暂无栅栏，点击上方「新建栅栏」开始整理桌面"))
                    .into_any_element(),
            );
        }

        // 选中栅栏的选项面板
        if let Some(id) = self.desktop.selected_fence {
            if let Some(fence) = config.fence(id).cloned() {
                let mut opts: Vec<AnyElement> = Vec::new();
                let mut view_btns: Vec<AnyElement> = Vec::new();
                for (mode, label) in [
                    (DesktopViewMode::Icons, "图标"),
                    (DesktopViewMode::List, "列表"),
                    (DesktopViewMode::Details, "详情"),
                ] {
                    let active_mode = fence.view == mode;
                    view_btns.push(
                        action_btn(format!("desktop-opt-view-{id}-{label}"), label, active_mode)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let mut rt = lock(&this.desktop.runtime);
                                if let Some(f) = rt.config.fence_mut(id) {
                                    f.view = mode;
                                }
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                                drop(rt);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                let mut size_btns: Vec<AnyElement> = Vec::new();
                for size in ICON_SIZE_PRESETS {
                    let active_size = fence.icon_size == *size;
                    size_btns.push(
                        action_btn(format!("desktop-opt-size-{id}-{size}"), &format!("{size}"), active_size)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let mut rt = lock(&this.desktop.runtime);
                                if let Some(f) = rt.config.fence_mut(id) {
                                    f.icon_size = *size;
                                }
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                                drop(rt);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                let mut opacity_btns: Vec<AnyElement> = Vec::new();
                for op in OPACITY_PRESETS {
                    let active_op = (fence.opacity - *op).abs() < 0.01;
                    opacity_btns.push(
                        action_btn(format!("desktop-opt-opacity-{id}-{op}"), &format!("{:.0}%", op * 100.0), active_op)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let mut rt = lock(&this.desktop.runtime);
                                if let Some(f) = rt.config.fence_mut(id) {
                                    f.opacity = *op;
                                }
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                                drop(rt);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                let mut sort_btns: Vec<AnyElement> = Vec::new();
                for s in [FenceSort::Name, FenceSort::Modified, FenceSort::Size, FenceSort::Kind] {
                    let active_sort = fence.sort == s;
                    sort_btns.push(
                        action_btn(format!("desktop-opt-sort-{id}-{}", s.label()), s.label(), active_sort)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let mut rt = lock(&this.desktop.runtime);
                                if let Some(f) = rt.config.fence_mut(id) {
                                    f.sort = s;
                                }
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                                drop(rt);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                opts.push(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink())
                        .child(format!("当前栅栏：{}（id {}）", fence.title, fence.id))
                        .into_any_element(),
                );
                opts.push(row("视图", view_btns));
                opts.push(row("图标大小", size_btns));
                opts.push(row("不透明度", opacity_btns));
                let mut size_preset_btns: Vec<AnyElement> = Vec::new();
                for (label, w, h) in [("小", 300.0f32, 340.0f32), ("中", 360.0, 420.0), ("大", 460.0, 560.0)] {
                    let active_size = (fence.w - w).abs() < 2.0 && (fence.h - h).abs() < 2.0;
                    size_preset_btns.push(
                        action_btn(format!("desktop-opt-size-preset-{id}-{label}"), label, active_size)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let mut rt = lock(&this.desktop.runtime);
                                if let Some(f) = rt.config.fence_mut(id) {
                                    f.w = w;
                                    f.h = h;
                                }
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                                drop(rt);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                opts.push(row("尺寸", size_preset_btns));
                let mut tab_btns: Vec<AnyElement> = Vec::new();
                if fence.tab_group.is_some() {
                    tab_btns.push(
                        action_btn(format!("desktop-opt-detach-{id}"), "拆出标签页", true)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let mut rt = lock(&this.desktop.runtime);
                                if rt.config.detach_tab(id) {
                                    let _ = store::save(&rt.config);
                                    rt.version += 1;
                                }
                                drop(rt);
                                this.desktop.notice = Some("已拆出标签页".into());
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                for other in config.fences.iter().filter(|f| f.id != id) {
                    let other_id = other.id;
                    let short: String = other.title.chars().take(8).collect();
                    let active_tab = fence.tab_group.is_some() && fence.tab_group == other.tab_group;
                    tab_btns.push(
                        action_btn(
                            format!("desktop-opt-merge-{id}-{other_id}"),
                            &format!("与「{short}」合并"),
                            active_tab,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let mut rt = lock(&this.desktop.runtime);
                            if rt.config.merge_tabs(id, other_id) {
                                if let Some(g) = rt.config.fence(id).and_then(|f| f.tab_group) {
                                    rt.active_tabs.insert(g, id);
                                }
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                            }
                            drop(rt);
                            this.desktop.notice = Some("已合并为标签页".into());
                            cx.notify();
                        }))
                        .into_any_element(),
                    );
                }
                if !tab_btns.is_empty() {
                    opts.push(row("标签页", tab_btns));
                }
                opts.push(row("排序", sort_btns));
                fence_rows.push(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .p(px(10.))
                        .rounded(px(10.))
                        .bg(theme::card())
                        .border_1()
                        .border_color(accent.opacity(0.4))
                        .children(opts)
                        .into_any_element(),
                );
            }
        }

        let fences_card = card("栅栏", fence_rows);

        // ---- 智能栅栏模板 ----
        let mut smart_btns: Vec<AnyElement> = Vec::new();
        for tpl in smart::TEMPLATES {
            let key = tpl.key;
            let name = tpl.name;
            smart_btns.push(
                action_btn(format!("desktop-smart-{key}"), name, false)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let area = app_work_area(cx);
                        let mut rt = lock(&this.desktop.runtime);
                        let id = rt.config.next_id();
                        let fence = Fence {
                            id,
                            title: name.to_string(),
                            kind: FenceKind::Smart,
                            smart: Some(smart::template_query(key)),
                            x: area.x + 120.0 + (id % 5) as f32 * 24.0,
                            y: area.y + 120.0,
                            ..Default::default()
                        };
                        rt.config.add_fence(fence);
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        this.desktop.notice = Some(format!("已创建智能栅栏：{name}"));
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let smart_card = card(
            "智能栅栏（保存的搜索）",
            vec![
                div()
                    .text_size(px(11.))
                    .text_color(ink2)
                    .child(crate::i18n::t(
                        "智能栅栏实时显示符合条件的桌面项（不移动文件）；点击模板立即创建：",
                    ))
                    .into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_wrap()
                    .children(smart_btns)
                    .into_any_element(),
            ],
        );

        // ---- 自动整理规则 ----
        let mut rule_children: Vec<AnyElement> = Vec::new();
        for rule in &config.rules {
            let id = rule.id;
            let target_title = config
                .fence(rule.target_fence)
                .map(|f| f.title.clone())
                .unwrap_or_else(|| "（目标已删除）".into());
            let cond = {
                let mut parts: Vec<String> = Vec::new();
                if !rule.ext.is_empty() {
                    parts.push(format!("扩展名 {}", rule.ext.join(" ")));
                }
                if !rule.kinds.is_empty() {
                    parts.push(format!("类型 {}", rule.kinds.join(" ")));
                }
                if !rule.name_contains.trim().is_empty() {
                    parts.push(format!("名称含「{}」", rule.name_contains));
                }
                if !rule.name_glob.trim().is_empty() {
                    parts.push(format!("通配 {}", rule.name_glob));
                }
                if let Some(d) = rule.modified_within_days {
                    parts.push(format!("近 {d} 天"));
                }
                if let Some(m) = rule.min_size_mb {
                    parts.push(format!("≥{m}MB"));
                }
                if let Some(m) = rule.max_size_mb {
                    parts.push(format!("≤{m}MB"));
                }
                parts.join(" · ")
            };
            rule_children.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(30.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .bg(theme::layer())
                    .border_1()
                    .border_color(theme::stroke())
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(rule.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(10.5))
                            .text_color(ink2)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(format!("→ {target_title} · {}", if cond.is_empty() { "无条件".to_string() } else { cond })),
                    )
                    .child(
                        action_btn(
                            format!("desktop-rule-toggle-{id}"),
                            if rule.enabled { "已启用" } else { "已停用" },
                            rule.enabled,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let mut rt = lock(&this.desktop.runtime);
                            if let Some(r) = rt.config.rules.iter_mut().find(|r| r.id == id) {
                                r.enabled = !r.enabled;
                            }
                            let _ = store::save(&rt.config);
                            rt.version += 1;
                            drop(rt);
                            cx.notify();
                        }))
                        .into_any_element(),
                    )
                    .child(
                        action_btn(format!("desktop-rule-del-{id}"), "删除", false)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let mut rt = lock(&this.desktop.runtime);
                                rt.config.remove_rule(id);
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                                drop(rt);
                                cx.notify();
                            }))
                            .into_any_element(),
                    )
                    .into_any_element(),
            );
        }
        if rule_children.is_empty() {
            rule_children.push(
                div()
                    .text_size(px(11.5))
                    .text_color(ink2)
                    .child(crate::i18n::t("暂无规则"))
                    .into_any_element(),
            );
        }
        let mut preset_btns: Vec<AnyElement> = Vec::new();
        for preset in rules::PRESETS {
            let preset_copy = *preset;
            preset_btns.push(
                action_btn(format!("desktop-rule-preset-{}", preset.key), &format!("+ {}", preset.name), false)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let mut rt = lock(&this.desktop.runtime);
                        let target = rt
                            .config
                            .fences
                            .iter()
                            .find(|f| f.kind == FenceKind::Virtual)
                            .map(|f| f.id);
                        let Some(target) = target else {
                            this.desktop.notice = Some("请先新建一个虚拟栅栏作为整理目标".into());
                            return;
                        };
                        let mut rule = rules::preset_rule(&preset_copy);
                        rule.target_fence = target;
                        rt.config.add_rule(rule);
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        this.desktop.notice = Some(format!("已添加规则预设：{}", preset_copy.name));
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        rule_children.push(
            div()
                .text_size(px(11.))
                .text_color(ink2)
                .child(crate::i18n::t("添加预设规则（目标为第一个虚拟栅栏）："))
                .into_any_element(),
        );
        rule_children.push(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_wrap()
                .children(preset_btns)
                .into_any_element(),
        );
        let rules_card = card("自动整理规则", rule_children);

        // ---- 快照与备份 ----
        let mut snap_children: Vec<AnyElement> = Vec::new();
        for snap in &self.desktop.snapshots {
            let id = snap.id.clone();
            snap_children.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(28.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .bg(theme::layer())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.5))
                            .text_color(theme::ink())
                            .child(format!("{} · {} 个栅栏", snap.name, snap.fence_count)),
                    )
                    .child(
                        action_btn(format!("desktop-snap-restore-{id}"), "恢复", false)
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _: &ClickEvent, _window, cx| {
                                    let mut rt = lock(&this.desktop.runtime);
                                    let res = store::restore_snapshot_to(&store::dir(), &mut rt.config, &id);
                                    match res {
                                        Ok(()) => {
                                            let _ = store::save(&rt.config);
                                            rt.version += 1;
                                            this.desktop.notice = Some("已恢复布局快照".into());
                                        }
                                        Err(e) => this.desktop.notice = Some(e),
                                    }
                                    cx.notify();
                                }
                            }))
                            .into_any_element(),
                    )
                    .child(
                        action_btn(format!("desktop-snap-del-{id}"), "删除", false)
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _: &ClickEvent, _window, cx| {
                                    if let Err(e) = store::delete_snapshot_from(&store::dir(), &id) {
                                        this.desktop.notice = Some(e);
                                    }
                                    this.desktop.refresh_meta();
                                    cx.notify();
                                }
                            }))
                            .into_any_element(),
                    )
                    .into_any_element(),
            );
        }
        if snap_children.is_empty() {
            snap_children.push(
                div()
                    .text_size(px(11.5))
                    .text_color(ink2)
                    .child(crate::i18n::t("暂无布局快照"))
                    .into_any_element(),
            );
        }
        if let Some(latest) = self.desktop.backups.first() {
            let path = latest.path.clone();
            snap_children.push(row(
                "最近备份",
                vec![
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .text_color(ink2)
                        .child(format!("{} · {}", latest.name, crate::large_text::format_size(latest.size)))
                        .into_any_element(),
                    action_btn("desktop-backup-restore".into(), "从该备份恢复", false)
                        .on_click(cx.listener({
                            let path = path.clone();
                            move |this, _: &ClickEvent, _window, cx| {
                                match store::restore_backup_file(Path::new(&path)) {
                                    Ok(mut cfg) => {
                                        cfg.seeded = true;
                                        let mut rt = lock(&this.desktop.runtime);
                                        rt.config = cfg;
                                        let _ = store::save(&rt.config);
                                        rt.version += 1;
                                        drop(rt);
                                        this.desktop.notice = Some("已从备份恢复桌面配置".into());
                                    }
                                    Err(e) => this.desktop.notice = Some(e),
                                }
                                cx.notify();
                            }
                        }))
                        .into_any_element(),
                ],
            ));
        }
        let snapshot_card = card("布局快照与备份", snap_children);

        // ---- 桌面图标排版（真实 Windows 桌面）----
        let pattern_input = self.desktop.icon_pattern.clone();
        let pattern_input_text = self.desktop.icon_pattern.clone();
        let grid_btn = action_btn("desktop-icons-grid".into(), "整理为网格", true).on_click(
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.desktop.run_icon_layout("整理图标网格", || {
                    crate::desktop::icons::apply_grid(&crate::desktop::icons::GridOptions::default())
                });
                cx.notify();
            }),
        );
        let restore_btn = action_btn("desktop-icons-restore".into(), "恢复上次布局", false)
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.desktop
                    .run_icon_layout("恢复桌面图标布局", crate::desktop::icons::restore_last_layout);
                cx.notify();
            }));
        let mut pattern_btns: Vec<AnyElement> = Vec::new();
        for (key, label) in [
            ("heart", "心形"),
            ("star", "星形"),
            ("circle", "圆形"),
            ("spiral", "螺旋"),
            ("wave", "波浪"),
        ] {
            pattern_btns.push(
                action_btn(format!("desktop-icons-pattern-{key}"), label, false)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let key = key.to_string();
                        this.desktop
                            .run_icon_layout(&format!("{label}图案排版"), move || {
                                crate::desktop::icons::apply_pattern(
                                    &crate::desktop::icons::PatternOptions {
                                        pattern: key,
                                        ..Default::default()
                                    },
                                )
                            });
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let text_pattern_btn = action_btn("desktop-icons-pattern-text".into(), "文字排版", false)
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                let text = pattern_input_text.read(cx).value().trim().to_string();
                this.desktop.run_icon_layout("文字图案排版", move || {
                    crate::desktop::icons::apply_pattern(&crate::desktop::icons::PatternOptions {
                        pattern: "text".into(),
                        text: Some(text),
                        ..Default::default()
                    })
                });
                cx.notify();
            }));
        let icon_hint = if hidden_all || icons_hidden {
            "当前真实桌面图标被栅栏隐藏，排版仍会写入桌面坐标，隐藏栅栏后即可看到结果。"
        } else {
            "对真实 Windows 桌面图标排版；若桌面开启了「自动排列图标」，请先在桌面右键 → 查看中取消勾选。排版前会自动备份原布局。若 360桌面助手等工具接管了桌面图标，请先退出后再排版。"
        };
        let mut icon_children = vec![
            div()
                .text_size(px(11.))
                .text_color(ink2)
                .child(crate::i18n::t(icon_hint))
                .into_any_element(),
            row(
                "网格 / 恢复",
                vec![grid_btn.into_any_element(), restore_btn.into_any_element()],
            ),
            row("图案", pattern_btns),
            row(
                "文字图案",
                vec![
                    div()
                        .w(px(200.))
                        .h(px(30.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(theme::stroke())
                        .bg(theme::window_bg())
                        .child(
                            Input::new(&pattern_input)
                                .appearance(false)
                                .bordered(false)
                                .w_full()
                                .text_size(px(11.5)),
                        )
                        .into_any_element(),
                    text_pattern_btn.into_any_element(),
                ],
            ),
        ];
        let history = crate::desktop::icons::list_history();
        if !history.is_empty() {
            icon_children.push(row(
                "历史备份",
                vec![
                    div()
                        .text_size(px(11.))
                        .text_color(ink2)
                        .child(format!("共 {} 份，可恢复到任意一份（保留最近 50 份）", history.len()))
                        .into_any_element(),
                ],
            ));
            for snap in history.into_iter().take(6) {
                let id = snap.id.clone();
                let desc = format!(
                    "{} · {} · {} 个图标",
                    format_layout_time(snap.created),
                    snap.label,
                    snap.count
                );
                icon_children.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .min_h(px(28.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(11.))
                                .text_color(ink2)
                                .child(desc),
                        )
                        .child(
                            action_btn(format!("desktop-icons-restore-snap-{}", snap.id), "恢复", false)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    let id = id.clone();
                                    this.desktop.run_icon_layout("恢复历史布局", move || {
                                        crate::desktop::icons::restore_snapshot(&id)
                                    });
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
            }
        }
        let icon_card = card("桌面图标排版", icon_children);

        let notice_el = notice.map(|n| {
            div()
                .text_size(px(11.5))
                .text_color(accent)
                .child(n)
                .into_any_element()
        });

        let content = div()
            .id("desktop-control-scroll")
            .size_full()
            .overflow_y_scroll()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(toolbar)
            .children(notice_el)
            .child(status_card)
            .child(fences_card)
            .child(smart_card)
            .child(rules_card)
            .child(icon_card)
            .child(snapshot_card)
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(ink2)
                    .child(crate::i18n::t(
                        "提示：桌面栅栏窗口可直接拖动标题栏移动、拖动边缘缩放、双击标题栏收起/展开；在设置 → 功能开关中关闭「桌面」会停止管理并恢复 Windows 桌面图标。",
                    )),
            );
        let _ = window;
        let _ = cx;
        content.into_any_element()
    }
}
