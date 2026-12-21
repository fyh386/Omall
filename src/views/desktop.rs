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
    /// 栅栏窗口句柄 -> 栅栏 id（跨窗口拖放命中目标）。
    pub fence_hwnds: HashMap<isize, u64>,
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
        }
    }
}

pub struct DesktopState {
    pub runtime: Arc<Mutex<DesktopRuntime>>,
    pub notice: Option<String>,
    pub file_name: String,
    pub selected_fence: Option<u64>,
    pub new_title: Entity<InputState>,
    pending_items: Option<std::sync::mpsc::Receiver<Option<Vec<DesktopItem>>>>,
    last_refresh: Instant,
    snapshots: Vec<store::SnapshotInfo>,
    backups: Vec<store::BackupInfo>,
}

impl DesktopState {
    pub fn new(window: &mut Window, cx: &mut Context<Omall>) -> Self {
        let new_title = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("新栅栏名称（留空自动命名）"))
        });
        Self {
            runtime: Arc::new(Mutex::new(DesktopRuntime::new())),
            notice: None,
            file_name: "桌面".into(),
            selected_fence: None,
            new_title,
            pending_items: None,
            last_refresh: Instant::now() - Duration::from_secs(5),
            snapshots: Vec::new(),
            backups: Vec::new(),
        }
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
            let any_visible_fence = rt.config.fences.iter().any(|f| f.visible);
            (
                rt.config.settings.hide_windows_icons
                    && rt.config.settings.show_fence_windows
                    && any_visible_fence,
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
        }

        // 2. 后台扫描桌面项并应用自动整理规则
        if self.pending_items.is_none() && self.last_refresh.elapsed() >= Duration::from_millis(DESKTOP_REFRESH_MS) {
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

        // 3. 按配置打开未显示的桌面栅栏窗口
        let to_open: Vec<Fence> = {
            let rt = lock(&self.runtime);
            if !rt.config.settings.show_fence_windows {
                Vec::new()
            } else {
                rt.config
                    .fences
                    .iter()
                    .filter(|f| f.visible && !rt.open_fences.contains(&f.id))
                    .cloned()
                    .collect()
            }
        };
        for fence in to_open {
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
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            };
            let fence_id = fence.id;
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| FenceView::new(window, cx, runtime, fence_id))
            });
            if opened.is_err() {
                self.notice = Some("打开桌面栅栏窗口失败".into());
            }
        }
        changed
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
            .filter(|item| !runtime.config.assignments.contains_key(&item.key()))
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
}

impl Default for TickOutcome {
    fn default() -> Self {
        Self {
            close: false,
            changed: false,
            resize: None,
        }
    }
}

/// 内部拖拽负载（栅栏之间、栅栏到桌面/文件夹）。
#[derive(Clone)]
pub struct DesktopDrag {
    pub paths: Vec<PathBuf>,
    pub source_fence: u64,
}

struct DesktopDragGhost {
    label: String,
}

impl DesktopDragGhost {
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
    path: PathBuf,
    is_dir: bool,
    x: f32,
    y: f32,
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

fn item_icon_el(
    icons: &HashMap<PathBuf, Option<Arc<Image>>>,
    item: &DesktopItem,
    size: f32,
) -> AnyElement {
    if let Some(Some(handle)) = icons.get(&item.path) {
        return img(handle.clone())
            .w(px(size))
            .h(px(size))
            .object_fit(ObjectFit::Contain)
            .into_any_element();
    }
    div()
        .w(px(size))
        .h(px(size))
        .flex()
        .items_center()
        .justify_center()
        .child(assets::icon(
            if item.is_dir { Icon::Files } else { Icon::File },
            size * 0.78,
            theme::white(0.72),
        ))
        .into_any_element()
}

struct FenceView {
    runtime: Arc<Mutex<DesktopRuntime>>,
    id: u64,
    hwnd: isize,
    items: Vec<DesktopItem>,
    icons: HashMap<PathBuf, Option<Arc<Image>>>,
    icon_tx: Option<std::sync::mpsc::Sender<PathBuf>>,
    icon_rx: Option<std::sync::mpsc::Receiver<(PathBuf, Option<Vec<u8>>)>>,
    selected: Option<PathBuf>,
    context_menu: Option<ContextMenuState>,
    filter: FenceCategory,
    notice: Option<(String, Instant)>,
    styled: bool,
    last_scan: Instant,
    last_bounds_save: Instant,
    last_rolled: Option<bool>,
    last_size: (f32, f32),
    _task: Task<()>,
}

impl FenceView {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        runtime: Arc<Mutex<DesktopRuntime>>,
        id: u64,
    ) -> Self {
        let hwnd = window_hwnd(window).unwrap_or(0);
        let (items, rolled, fence_size) = {
            let mut rt = lock(&runtime);
            rt.open_fences.insert(id);
            if hwnd != 0 {
                rt.fence_hwnds.insert(hwnd, id);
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
                    .timer(Duration::from_millis(320))
                    .await;
                let bounds = cx.update(|window, _| window.bounds()).ok();
                let outcome = match this.update(cx, |view, cx| view.tick(cx, bounds)) {
                    Ok(o) => o,
                    Err(_) => break,
                };
                if let Some((w, h)) = outcome.resize {
                    let _ = cx.update(|window, _| window.resize(size(px(w), px(h))));
                }
                if outcome.close {
                    let _ = cx.update(|window, _| window.remove_window());
                    break;
                }
            }
        });
        Self {
            runtime,
            id,
            hwnd,
            items,
            icons: HashMap::new(),
            icon_tx: None,
            icon_rx: None,
            selected: None,
            context_menu: None,
            filter: FenceCategory::All,
            notice: None,
            styled: false,
            last_scan: Instant::now(),
            last_bounds_save: Instant::now() - Duration::from_secs(2),
            last_rolled: rolled,
            last_size: fence_size,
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
        let (ptx, prx) = std::sync::mpsc::channel::<PathBuf>();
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
                while let Ok(path) = prx.recv() {
                    let png = crate::files::shell_icon_png(&path);
                    if mtx.send((path, png)).is_err() {
                        break;
                    }
                }
            });
    }

    fn request_icon(&mut self, path: &Path) {
        if self.icons.contains_key(path) {
            return;
        }
        self.ensure_icon_worker();
        self.icons.insert(path.to_path_buf(), None);
        if let Some(tx) = &self.icon_tx {
            let _ = tx.send(path.to_path_buf());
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
        window.resize(size(px(w), px(h)));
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
        let changed = rt.config.assignments.remove(&key).is_some();
        if changed {
            let _ = store::save(&rt.config);
            rt.version += 1;
        }
        drop(rt);
        if changed {
            self.set_notice("已移回桌面".into());
        }
    }

    fn remove_to_recycle(&mut self, path: &Path) {
        match win::recycle(&[path.to_path_buf()]) {
            Ok(()) => {
                {
                    let mut rt = lock(&self.runtime);
                    rt.config.assignments.remove(&path_key(path));
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                }
                self.set_notice("已移到回收站".into());
            }
            Err(e) => self.set_notice(format!("删除失败：{e}")),
        }
    }

    fn drop_into_folder(&mut self, drag: &DesktopDrag, folder: &Path) {
        let mut rt = lock(&self.runtime);
        rt.drag = None;
        let mut notice = None;
        let mut changed = false;
        for path in &drag.paths {
            match ops::move_into_dir(path, folder) {
                Ok(newp) => {
                    rt.config.assignments.remove(&path_key(path));
                    rt.config.assignments.remove(&path_key(&newp));
                    changed = true;
                }
                Err(e) => notice = Some(e),
            }
        }
        if changed {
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
        match fence.kind {
            FenceKind::Folder => {
                if let Some(folder) = fence.folder.as_deref() {
                    for p in paths {
                        match ops::move_into_dir(p, Path::new(folder)) {
                            Ok(_) => changed = true,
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
                            rt.config.assignments.insert(path_key(&newp), fence.id);
                            changed = true;
                        }
                        Err(e) => notice = Some(e),
                    }
                }
            }
            FenceKind::Desktop => {
                for p in paths {
                    match ops::move_into_dir(p, &desktop_dir) {
                        Ok(newp) => {
                            rt.config.assignments.remove(&path_key(&newp));
                            changed = true;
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
            let _ = store::save(&rt.config);
            rt.version += 1;
        }
        drop(rt);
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
        for path in &drag.paths {
            match target_fence.as_ref() {
                Some(tf) => match tf.kind {
                    FenceKind::Virtual => {
                        if matches!(src_kind, FenceKind::Folder | FenceKind::Smart) {
                            match ops::move_into_dir(path, &desktop_dir) {
                                Ok(newp) => {
                                    rt.config.assignments.insert(path_key(&newp), tf.id);
                                    changed = true;
                                }
                                Err(e) => notice = Some(e),
                            }
                        } else if rt
                            .config
                            .assignments
                            .insert(path_key(path), tf.id)
                            .as_ref()
                            != Some(&tf.id)
                        {
                            changed = true;
                        }
                    }
                    FenceKind::Desktop => {
                        if src_kind == FenceKind::Folder {
                            match ops::move_into_dir(path, &desktop_dir) {
                                Ok(_) => changed = true,
                                Err(e) => notice = Some(e),
                            }
                        } else if rt.config.assignments.remove(&path_key(path)).is_some() {
                            changed = true;
                        }
                    }
                    FenceKind::Folder => {
                        if let Some(folder) = tf.folder.as_deref() {
                            match ops::move_into_dir(path, Path::new(folder)) {
                                Ok(newp) => {
                                    rt.config.assignments.remove(&path_key(path));
                                    rt.config.assignments.remove(&path_key(&newp));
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
                        if rt.config.assignments.remove(&path_key(path)).is_some() {
                            changed = true;
                        }
                    } else if src_kind == FenceKind::Folder {
                        match ops::move_into_dir(path, &desktop_dir) {
                            Ok(newp) => {
                                rt.config.assignments.remove(&path_key(&newp));
                                changed = true;
                            }
                            Err(e) => notice = Some(e),
                        }
                    }
                }
            }
        }
        if changed {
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
        let (fence, scan_due) = {
            let rt = lock(&self.runtime);
            if !rt.active || !rt.config.settings.show_fence_windows {
                return TickOutcome {
                    close: true,
                    ..outcome
                };
            }
            let Some(fence) = rt.config.fence(self.id).cloned() else {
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
            (fence, scan_due)
        };

        if scan_due {
            self.last_scan = Instant::now();
        }
        let fresh_items = {
            let rt = lock(&self.runtime);
            fence_items(&fence, &rt)
        };
        if fresh_items != self.items {
            self.items = fresh_items;
            outcome.changed = true;
        }
        let missing_icons: Vec<PathBuf> = self
            .items
            .iter()
            .filter(|item| !self.icons.contains_key(&item.path))
            .map(|item| item.path.clone())
            .collect();
        for path in missing_icons {
            self.request_icon(&path);
            outcome.changed = true;
        }

        // 跨栅栏窗口拖拽：GPUI 内部拖拽只在源窗口内分发，释放时用光标命中的顶层窗口解析目标栅栏。
        let active_drag = lock(&self.runtime).drag.clone();
        if let Some(drag) = active_drag {
            let released = !cx.has_active_drag() || !win::left_button_down();
            if released {
                let target = win::cursor_pos().and_then(|(x, y)| {
                    let h = win::window_at_point(x, y);
                    lock(&self.runtime).fence_hwnds.get(&h).copied()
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
            rt.open_fences.remove(&self.id);
            if self.hwnd != 0 && rt.fence_hwnds.get(&self.hwnd) == Some(&self.id) {
                rt.fence_hwnds.remove(&self.hwnd);
            }
        }
    }
}

impl Render for FenceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.styled
            && let Some(hwnd) = window_hwnd(window)
        {
            win::apply_fence_window_style(hwnd);
            self.styled = true;
            self.hwnd = hwnd;
            lock(&self.runtime).fence_hwnds.insert(hwnd, self.id);
        }
        let fence = {
            let rt = lock(&self.runtime);
            rt.config.fence(self.id).cloned()
        };
        let Some(fence) = fence else {
            return div().size_full().into_any_element();
        };
        let accent = fence_accent(&fence);
        let muted = theme::white(0.55);
        let line = theme::white(0.13);
        let bg_alpha = (fence.opacity * 0.56).clamp(0.28, 0.72);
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
                    if ev.click_count >= 2 {
                        view.set_rolled(!rolled, window, cx);
                    } else if !locked {
                        window.start_window_move();
                    }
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
                    let selected = self.selected.as_deref() == Some(item.path.as_path());
                    let icon_el = item_icon_el(&self.icons, item, 18.);
                    let drag = DesktopDrag {
                        paths: vec![path.clone()],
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
                            cx.listener(move |view, ev: &MouseDownEvent, _window, cx| {
                                let path = path_left.clone();
                                view.context_menu = None;
                                view.selected = Some(path.clone());
                                if ev.click_count >= 2 {
                                    if folder_nav && is_dir_item {
                                        view.navigate_folder(&path);
                                    } else {
                                        let _ = win::open_path(&path);
                                    }
                                }
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |view, ev: &MouseDownEvent, _window, cx| {
                                let path = path_right.clone();
                                view.selected = Some(path.clone());
                                view.context_menu = Some(ContextMenuState {
                                    path: path.clone(),
                                    is_dir: is_dir_item,
                                    x: ev.position.x.as_f32(),
                                    y: ev.position.y.as_f32(),
                                });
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
                    let selected = self.selected.as_deref() == Some(item.path.as_path());
                    let icon_el = item_icon_el(&self.icons, item, icon_size);
                    let drag = DesktopDrag {
                        paths: vec![path.clone()],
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
                            cx.listener(move |view, ev: &MouseDownEvent, _window, cx| {
                                let path = path_left.clone();
                                view.context_menu = None;
                                view.selected = Some(path.clone());
                                if ev.click_count >= 2 {
                                    if folder_nav && is_dir_item {
                                        view.navigate_folder(&path);
                                    } else {
                                        let _ = win::open_path(&path);
                                    }
                                }
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |view, ev: &MouseDownEvent, _window, cx| {
                                let path = path_right.clone();
                                view.selected = Some(path.clone());
                                view.context_menu = Some(ContextMenuState {
                                    path: path.clone(),
                                    is_dir: is_dir_item,
                                    x: ev.position.x.as_f32(),
                                    y: ev.position.y.as_f32(),
                                });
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
            let mw = 152.0;
            let menu_h = 128.0;
            let win_h = if rolled { Fence::TITLE_HEIGHT } else { fence.h };
            let mx = menu.x.clamp(4.0, (fence.w - mw - 4.0).max(4.0));
            let my = menu.y.clamp(4.0, (win_h - menu_h - 4.0).max(4.0));
            let mut rows: Vec<AnyElement> = Vec::new();
            let open_path = menu.path.clone();
            rows.push(
                menu_button(
                    format!("dfence-menu-open-{}", self.id),
                    "打开",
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
                let enter_path = menu.path.clone();
                rows.push(
                    menu_button(
                        format!("dfence-menu-enter-{}", self.id),
                        "进入文件夹",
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
            let reveal_path = menu.path.clone();
            rows.push(
                menu_button(
                    format!("dfence-menu-reveal-{}", self.id),
                    "在资源管理器中显示",
                    cx,
                    move |view, _w, cx| {
                        view.context_menu = None;
                        let _ = win::reveal_in_explorer(&reveal_path);
                        cx.notify();
                    },
                )
                .into_any_element(),
            );
            if matches!(fence.kind, FenceKind::Virtual | FenceKind::Desktop) {
                let back_path = menu.path.clone();
                rows.push(
                    menu_button(
                        format!("dfence-menu-back-{}", self.id),
                        "移回桌面",
                        cx,
                        move |view, _w, cx| {
                            view.context_menu = None;
                            view.move_back_to_desktop(&back_path);
                            cx.notify();
                        },
                    )
                    .into_any_element(),
                );
            }
            let delete_path = menu.path.clone();
            rows.push(
                menu_button(
                    format!("dfence-menu-delete-{}", self.id),
                    "删除到回收站",
                    cx,
                    move |view, _w, cx| {
                        view.context_menu = None;
                        view.remove_to_recycle(&delete_path);
                        cx.notify();
                    },
                )
                .into_any_element(),
            );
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

        div()
            .id(SharedString::from(format!("dfence-root-{}", self.id)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(theme::black(bg_alpha))
            .border_1()
            .border_color(theme::white(0.16))
            .overflow_hidden()
            .text_color(theme::white(0.92))
            .on_drop(cx.listener(
                move |view, paths: &ExternalPaths, _window, cx| {
                    let list: Vec<PathBuf> = paths.paths().to_vec();
                    view.handle_external_drop(&list);
                    cx.notify();
                },
            ))
            .child(title_bar)
            .when_some(tab_bar, |d, t| d.child(t))
            .when_some(notice_el, |d, n| d.child(n))
            .child(body)
            .when_some(menu_overlay, |d, m| d.child(m))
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
    label: &'static str,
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
        .child(crate::i18n::t(label))
        .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
            on_click(view, window, cx);
        }))
}

fn action_btn(id: String, label: &str, primary: bool) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(5.))
        .flex_shrink_0()
        .rounded(px(7.))
        .cursor_pointer()
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if primary { theme::accent() } else { theme::ink() })
        .bg(if primary {
            theme::accent().opacity(0.14)
        } else {
            theme::hover_strong()
        })
        .hover(move |s| {
            if primary {
                s.bg(theme::accent().opacity(0.22))
            } else {
                s.bg(theme::stroke())
            }
        })
        .child(label.to_string())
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
        let (config, item_count, active, icons_hidden, open_count, desktop_dir) = {
            let rt = lock(&self.desktop.runtime);
            (
                rt.config.clone(),
                rt.items.len(),
                rt.active,
                rt.icons_hidden,
                rt.open_fences.len(),
                rt.desktop_dir.clone(),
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
        let fix_icons = action_btn("desktop-fix-icons".into(), "修复桌面图标", false).on_click(
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                win::force_show_desktop_icons();
                {
                    let mut rt = lock(&this.desktop.runtime);
                    rt.icons_hidden = false;
                    rt.config.settings.hide_windows_icons = false;
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                }
                this.desktop.notice = Some("已恢复显示 Windows 桌面图标".into());
                cx.notify();
            }),
        );
        let hide_toggle = action_btn(
            "desktop-toggle-hide-icons".into(),
            if config.settings.hide_windows_icons {
                "显示 Windows 桌面图标"
            } else {
                "隐藏 Windows 桌面图标"
            },
            false,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            let mut rt = lock(&this.desktop.runtime);
            rt.config.settings.hide_windows_icons = !rt.config.settings.hide_windows_icons;
            let _ = store::save(&rt.config);
            rt.version += 1;
            drop(rt);
            cx.notify();
        }));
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
            "桌面管理状态",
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
                        hide_toggle.into_any_element(),
                        fix_icons.into_any_element(),
                        show_toggle.into_any_element(),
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
