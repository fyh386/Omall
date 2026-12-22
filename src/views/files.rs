use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::files::{self, DriveInfo, FileEntry, NetworkPlace, RecycleItem, SortKey};
use crate::large_text;
use crate::prefs::Prefs;
use crate::theme;

mod conflict;
mod context_menu;
mod dnd;
pub(crate) mod preview;
mod render;
mod search_view;
mod sidebar;
mod status;
mod thumbs;
mod topbar;
pub(crate) mod views;

const SIDEBAR_W: f32 = 224.0;
const ROW_HEIGHT: f32 = 32.0;
const LIST_ROW_HEIGHT: f32 = 24.0;
const ICON_CELL_W: f32 = 104.0;
const ICON_CELL_H: f32 = 100.0;
const PHOTO_CELL_W: f32 = 150.0;
const PHOTO_CELL_H: f32 = 128.0;
const COLUMN_W: f32 = 190.0;
const PREVIEW_MIN_WIDTH: f32 = 280.0;
const PREVIEW_MAX_WIDTH: f32 = 760.0;
const VP_PAD: f32 = 4.0;
const DEFAULT_ROWS: usize = 30;
const MAX_ROWS: usize = 300;
const DOUBLE_CLICK_MS: u128 = 450;
const TREE_CHILD_LIMIT: usize = 120;
const COLUMN_ITEM_LIMIT: usize = 400;
const AUTO_REFRESH_INTERVAL: Duration = Duration::from_millis(2000);
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(180);
const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(120);
/// 大目录/网络目录批量返回条数，先显示已枚举条目再后台整理完整列表。
const DIR_BATCH_SIZE: usize = 256;
const DIRECT_PLACES_TTL: Duration = Duration::from_secs(5);
const BG_IMAGE_RECHECK: Duration = Duration::from_secs(2);
const UI_SCALE_MIN: f32 = 0.8;
const UI_SCALE_MAX: f32 = 2.0;
const UI_SCALE_STEP: f32 = 0.1;
pub(super) const CONTEXT_MENU_W: f32 = 224.0;
pub(super) const CONTEXT_MENU_MAX_H: f32 = 440.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    Details,
    List,
    Icons,
    Columns,
    Photos,
}

impl ViewMode {
    pub fn key(self) -> &'static str {
        match self {
            ViewMode::Details => "details",
            ViewMode::List => "list",
            ViewMode::Icons => "icons",
            ViewMode::Columns => "columns",
            ViewMode::Photos => "photos",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "details" => Some(ViewMode::Details),
            "list" => Some(ViewMode::List),
            "icons" => Some(ViewMode::Icons),
            "columns" => Some(ViewMode::Columns),
            "photos" => Some(ViewMode::Photos),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Details => crate::i18n::t("详细信息"),
            ViewMode::List => crate::i18n::t("列表"),
            ViewMode::Icons => crate::i18n::t("图标"),
            ViewMode::Columns => crate::i18n::t("分栏"),
            ViewMode::Photos => crate::i18n::t("照片"),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Location {
    Home,
    RecycleBin,
    Dir(PathBuf),
}

/// 文件管理目录导航事件（供全局动作历史记录）。
#[derive(Clone, Debug)]
pub struct FileNavEvent {
    pub tab: usize,
    pub pane: usize,
    pub from: Location,
    pub to: Location,
}

impl Location {
    pub fn title(&self) -> String {
        match self {
            Location::Home => "主页".into(),
            Location::RecycleBin => "回收站".into(),
            Location::Dir(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| p.to_string_lossy().to_string()),
        }
    }

    pub fn dir(&self) -> Option<&PathBuf> {
        match self {
            Location::Dir(p) => Some(p),
            _ => None,
        }
    }
}

fn encode_tab_location(location: &Location) -> String {
    match location {
        Location::Home => "::home".into(),
        Location::RecycleBin => "::recycle".into(),
        Location::Dir(p) => p.to_string_lossy().into_owned(),
    }
}

fn decode_tab_location(text: &str) -> Option<Location> {
    match text {
        "::home" => Some(Location::Home),
        "::recycle" => Some(Location::RecycleBin),
        _ if text.is_empty() => None,
        _ => {
            let path = PathBuf::from(text);
            path.is_absolute().then_some(Location::Dir(path))
        }
    }
}

#[derive(Clone)]
pub struct PlaceItem {
    pub label: String,
    pub location: Option<PathBuf>,
    pub icon: Icon,
    pub color: Hsla,
}

#[derive(Clone)]
struct DeleteTarget {
    name: String,
    path: PathBuf,
}

const UNDO_MAX: usize = 30;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryDir {
    Undo,
    Redo,
}

#[derive(Clone)]
enum HistoryEntry {
    Doable {
        id: u64,
        verb: String,
        actions: Vec<files::FileAction>,
    },
    Blocked {
        id: u64,
        verb: String,
    },
}

impl HistoryEntry {
    fn verb(&self) -> &str {
        match self {
            Self::Doable { verb, .. } | Self::Blocked { verb, .. } => verb,
        }
    }
}

#[derive(Clone)]
enum PendingAfterOp {
    SelectAndRename(PathBuf),
}

struct ConflictDialogState {
    scan: files::TransferScan,
    choices: Vec<files::ConflictChoice>,
    cursor: usize,
    take_effect: Instant,
}

impl ConflictDialogState {
    fn new(scan: files::TransferScan) -> Self {
        let choices = vec![files::ConflictChoice::KeepBoth; scan.conflicts.len()];
        Self {
            scan,
            choices,
            cursor: 0,
            take_effect: Instant::now(),
        }
    }
}

#[derive(Clone)]
struct DropAskState {
    paths: Vec<PathBuf>,
    dest: PathBuf,
    at: (f32, f32),
}

#[derive(Clone)]
struct PaneState {
    location: Location,
    back: Vec<Location>,
    forward: Vec<Location>,
    entries: Vec<FileEntry>,
    raw: Arc<Vec<FileEntry>>,
    selected: HashSet<usize>,
    cursor: Option<usize>,
    anchor: Option<usize>,
    sort: SortKey,
    asc: bool,
    show_hidden: bool,
    query: String,
    top_row: usize,
    h_col: usize,
    scroll_accum: f32,
    loading: bool,
    batch_started: bool,
    error: Option<String>,
}

impl PaneState {
    fn new(location: Location, show_hidden: bool) -> Self {
        Self {
            location,
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            raw: Arc::new(Vec::new()),
            selected: HashSet::new(),
            cursor: None,
            anchor: None,
            sort: SortKey::Name,
            asc: true,
            show_hidden,
            query: String::new(),
            top_row: 0,
            h_col: 0,
            scroll_accum: 0.0,
            loading: false,
            batch_started: false,
            error: None,
        }
    }
}

struct TabState {
    panes: Vec<PaneState>,
    active_pane: usize,
}

impl TabState {
    fn new(location: Location, show_hidden: bool) -> Self {
        Self {
            panes: vec![PaneState::new(location, show_hidden)],
            active_pane: 0,
        }
    }

    fn active(&self) -> &PaneState {
        &self.panes[self.active_pane]
    }

    fn active_mut(&mut self) -> &mut PaneState {
        &mut self.panes[self.active_pane]
    }
}

enum LoadMsg {
    Dir {
        token: u64,
        tab: usize,
        pane: usize,
        raw: Arc<Vec<FileEntry>>,
    },
    Recycle {
        token: u64,
        tab: usize,
        pane: usize,
        items: Vec<RecycleItem>,
    },
    Filtered {
        token: u64,
        tab: usize,
        pane: usize,
        entries: Vec<FileEntry>,
    },
    Error {
        token: u64,
        tab: usize,
        pane: usize,
        message: String,
    },
    DirBatch {
        token: u64,
        tab: usize,
        pane: usize,
        entries: Vec<FileEntry>,
    },
}

struct AutoDirMsg {
    token: u64,
    tab: usize,
    pane: usize,
    path: PathBuf,
    result: Result<Arc<Vec<FileEntry>>, String>,
}

struct TreeMsg {
    path: PathBuf,
    dirs: Vec<PathBuf>,
}

struct ColumnMsg {
    path: PathBuf,
    entries: Vec<FileEntry>,
}

pub fn clear_thumbnail_caches() {
    thumbs::request_clear_all();
}

pub struct FilesState {
    pub location: Option<PathBuf>,
    pub file_name: String,
    pub path_input: Entity<InputState>,
    pub query_input: Entity<InputState>,
    pub rename_input: Entity<InputState>,
    pub focus: FocusHandle,
    pub notice: Option<String>,
    tabs: Vec<TabState>,
    active_tab: usize,
    started: bool,
    pending: Option<Receiver<LoadMsg>>,
    auto_pending: Option<Receiver<AutoDirMsg>>,
    last_auto_refresh: Instant,
    dir_watch: crate::dir_watch::DirWatcher,
    watch_dirty: bool,
    op_pending: Option<Receiver<Result<String, String>>>,
    op_password_error: Option<String>,
    pending_blocked: Option<String>,
    pending_record: Option<HistoryEntry>,
    pending_history_op: Option<(HistoryDir, HistoryEntry)>,
    undo_entries: Vec<HistoryEntry>,
    redo_entries: Vec<HistoryEntry>,
    next_history_id: u64,
    transfer_scan_pending: Option<Receiver<Result<files::TransferScan, String>>>,
    conflict_dialog: Option<ConflictDialogState>,
    pending_after_op: Option<PendingAfterOp>,
    pending_rename: Option<PathBuf>,
    drag_hover: Option<PathBuf>,
    drag_special_hover: Option<String>,
    drag_keys: (bool, bool, bool),
    drop_ask: Option<DropAskState>,
    external_drop_paths: Option<Vec<PathBuf>>,
    search_scope: crate::search::SearchScope,
    pub(crate) search_results: Vec<crate::search::SearchHit>,
    search_pending: Option<Receiver<(u64, Vec<crate::search::SearchHit>)>>,
    search_cancel: Arc<AtomicBool>,
    search_running: bool,
    search_generation: u64,
    search_debounce_due: Option<Instant>,
    search_parsed: Option<(String, crate::search::ParsedQuery)>,
    pub(crate) search_selected: usize,
    op_pending_move: Option<Vec<PathBuf>>,
    generation: u64,
    view_mode: ViewMode,
    view_modes: HashMap<String, ViewMode>,
    preview_open: bool,
    preview_width: f32,
    preview_drag_origin: Option<(f32, f32)>,
    preview: preview::PreviewState,
    pending_image_release: Vec<Arc<Image>>,
    preview_pending: Option<Receiver<preview::PreviewMsg>>,
    preview_generation: u64,
    preview_debounce_due: Option<Instant>,
    image_thumbs: thumbs::ThumbCache,
    video_thumbs: thumbs::ThumbCache,
    file_icons: thumbs::ThumbCache,
    bg_image_cache: Option<(String, Arc<Image>)>,
    bg_image_checked_path: Option<String>,
    bg_image_checked: Instant,
    bg_image_valid: bool,
    drives: Vec<DriveInfo>,
    pub(super) network_places: Vec<NetworkPlace>,
    drives_pending: Option<Receiver<(Vec<DriveInfo>, Vec<NetworkPlace>)>>,
    drives_loaded: bool,
    recycle_lookup: HashMap<PathBuf, RecycleItem>,
    column_cache: HashMap<PathBuf, Rc<Vec<FileEntry>>>,
    column_pending: Vec<Receiver<ColumnMsg>>,
    column_loading: HashSet<PathBuf>,
    favorites: Vec<PlaceItem>,
    expanded: HashSet<PathBuf>,
    tree_children: HashMap<PathBuf, Vec<PathBuf>>,
    tree_loading: HashSet<PathBuf>,
    tree_pending: Vec<Receiver<TreeMsg>>,
    favorites_collapsed: bool,
    direct_collapsed: bool,
    clipboard_has_files: bool,
    last_clipboard_check: Instant,
    pub rename_target: Option<PathBuf>,
    pending_select: Option<PathBuf>,
    delete_targets: Vec<DeleteTarget>,
    delete_permanent: bool,
    ui_scale: f32,
    zoom_accum: f32,
    path_editing: bool,
    path_menu_open: bool,
    context_menu: Option<(f32, f32)>,
    root_bounds: Rc<Cell<Option<(f32, f32, f32, f32)>>>,
    viewport: Rc<Cell<Option<(f32, f32, f32, f32)>>>,
    last_viewport: Option<(f32, f32, f32, f32)>,
    last_click: Option<(usize, Instant)>,
    pub nav_events: Vec<FileNavEvent>,
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

fn default_location(prefs: &Prefs) -> Location {
    prefs
        .files_last_dir
        .as_ref()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(home_dir)
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .filter(|p| p.is_dir())
        })
        .map(Location::Dir)
        .unwrap_or(Location::Home)
}

thread_local! {
    static DIRECT_PLACES_CACHE: RefCell<Option<(Instant, Vec<PlaceItem>)>> = const { RefCell::new(None) };
}

pub fn direct_places() -> Vec<PlaceItem> {
    if let Some(cached) = DIRECT_PLACES_CACHE.with(|cell| {
        cell.borrow()
            .as_ref()
            .filter(|(at, _)| at.elapsed() < DIRECT_PLACES_TTL)
            .map(|(_, items)| items.clone())
    }) {
        return cached;
    }
    let Some(profile) = home_dir() else {
        return Vec::new();
    };
    let candidates: [(&str, &[&str], Icon, u32); 4] = [
        ("下载", &["Downloads", "下载"], Icon::Download, 0x16a34a),
        ("图片", &["Pictures", "图片"], Icon::Image, 0xd946ef),
        ("文档", &["Documents", "文档"], Icon::Text, 0x2563eb),
        ("桌面", &["Desktop", "桌面"], Icon::PreviewPane, 0x0284c7),
    ];
    let mut out = Vec::new();
    for (label, names, icon, color) in candidates {
        if let Some(dir) = names
            .iter()
            .map(|n| profile.join(n))
            .find(|p| p.is_dir())
        {
            out.push(PlaceItem {
                label: label.to_string(),
                location: Some(dir),
                icon,
                color: theme::hex(color),
            });
        }
    }
    DIRECT_PLACES_CACHE.with(|cell| *cell.borrow_mut() = Some((Instant::now(), out.clone())));
    out
}

fn favorite_place(path: PathBuf) -> PlaceItem {
    let label = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    let is_dir = path.is_dir();
    PlaceItem {
        label,
        location: Some(path),
        icon: if is_dir { Icon::Files } else { Icon::File },
        color: if is_dir { theme::accent() } else { theme::ink2() },
    }
}

/// 相对时间：今天 / 昨天 HH:MM、当年 M月D日、跨年 YYYY/M/D。
pub(crate) fn format_relative_time(t: Option<SystemTime>) -> String {
    let Some(t) = t else {
        return "—".into();
    };
    let odt: time::OffsetDateTime = t.into();
    let now = crate::history::cached_local_now().unwrap_or(odt);
    let local = odt.to_offset(now.offset());
    let diff = now.date().to_julian_day() - local.date().to_julian_day();
    if diff == 0 {
        crate::i18n::today_time(local.hour(), local.minute())
    } else if diff == 1 {
        crate::i18n::yesterday_time(local.hour(), local.minute())
    } else if local.year() == now.year() {
        crate::i18n::month_day(u8::from(local.month()), local.day())
    } else {
        format!(
            "{}/{}/{}",
            local.year(),
            u8::from(local.month()),
            local.day()
        )
    }
}

fn local_stamp() -> String {
    let now = time::OffsetDateTime::now_local()
        .unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    format!(
        "{:04}-{:02}-{:02} {:02}{:02}{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

impl FilesState {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Omall>,
        initial_dir: Option<PathBuf>,
    ) -> Self {
        let path_input = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("输入路径后回车")));
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("搜索 (Ctrl+F)")));
        let rename_input = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("新名称")));
        let prefs = cx.global::<Prefs>().clone();
        let location = initial_dir
            .clone()
            .and_then(|p| files::absolute(&p).ok())
            .filter(|p| p.is_dir())
            .map(Location::Dir)
            .unwrap_or_else(|| default_location(&prefs));
        let favorites: Vec<PlaceItem> = prefs
            .files_favorites
            .iter()
            .map(|p| favorite_place(PathBuf::from(p)))
            .collect();
        let show_hidden = prefs.files_show_hidden;
        let restored: Vec<TabState> = if initial_dir.is_none() {
            prefs
                .files_tabs
                .iter()
                .filter_map(|s| decode_tab_location(s))
                .map(|loc| TabState::new(loc, show_hidden))
                .collect()
        } else {
            Vec::new()
        };
        let (tabs, active_tab, active_location) = if restored.is_empty() {
            (vec![TabState::new(location.clone(), show_hidden)], 0, location)
        } else {
            let active = prefs.files_active_tab.min(restored.len() - 1);
            let loc = restored[active].active().location.clone();
            (restored, active, loc)
        };
        let file_name = active_location.title();
        let view_modes: HashMap<String, ViewMode> = prefs
            .files_view_modes
            .iter()
            .filter_map(|(k, v)| ViewMode::from_key(v).map(|m| (k.clone(), m)))
            .collect();
        let initial_key = encode_tab_location(&active_location);
        let initial_view = view_modes
            .get(&initial_key)
            .copied()
            .unwrap_or(ViewMode::Details);
        let mut state = Self {
            location: active_location.dir().cloned(),
            file_name,
            path_input,
            query_input,
            rename_input,
            focus: cx.focus_handle(),
            notice: None,
            tabs,
            active_tab,
            started: false,
            pending: None,
            auto_pending: None,
            last_auto_refresh: Instant::now(),
            dir_watch: crate::dir_watch::DirWatcher::new(),
            watch_dirty: false,
            op_pending: None,
            op_password_error: None,
            pending_blocked: None,
            pending_record: None,
            pending_history_op: None,
            undo_entries: Vec::new(),
            redo_entries: Vec::new(),
            next_history_id: 0,
            transfer_scan_pending: None,
            conflict_dialog: None,
            pending_after_op: None,
            pending_rename: None,
            drag_hover: None,
            drag_special_hover: None,
            drag_keys: (false, false, false),
            drop_ask: None,
            external_drop_paths: None,
            search_scope: crate::search::SearchScope::Current,
            search_results: Vec::new(),
            search_pending: None,
            search_cancel: Arc::new(AtomicBool::new(false)),
            search_running: false,
            search_generation: 0,
            search_debounce_due: None,
            search_parsed: None,
            search_selected: 0,
            op_pending_move: None,
            generation: 0,
            view_mode: initial_view,
            view_modes,
            preview_open: true,
            preview_width: prefs.files_preview_width(),
            preview_drag_origin: None,
            preview: preview::PreviewState::default(),
            pending_image_release: Vec::new(),
            preview_pending: None,
            preview_generation: 0,
            preview_debounce_due: None,
            image_thumbs: thumbs::ThumbCache::new(thumbs::CacheKind::ImageThumb),
            video_thumbs: thumbs::ThumbCache::new(thumbs::CacheKind::VideoThumb),
            file_icons: thumbs::ThumbCache::new(thumbs::CacheKind::ShellIcon),
            bg_image_cache: None,
            bg_image_checked_path: None,
            bg_image_checked: Instant::now(),
            bg_image_valid: false,
            drives: Vec::new(),
            network_places: Vec::new(),
            drives_pending: None,
            drives_loaded: false,
            recycle_lookup: HashMap::new(),
            column_cache: HashMap::new(),
            column_pending: Vec::new(),
            column_loading: HashSet::new(),
            favorites,
            expanded: HashSet::new(),
            tree_children: HashMap::new(),
            tree_loading: HashSet::new(),
            tree_pending: Vec::new(),
            favorites_collapsed: false,
            direct_collapsed: false,
            clipboard_has_files: files::clipboard_has_files(),
            last_clipboard_check: Instant::now(),
            rename_target: None,
            pending_select: None,
            delete_targets: Vec::new(),
            delete_permanent: false,
            ui_scale: 1.0,
            zoom_accum: 0.0,
            path_editing: false,
            path_menu_open: false,
            context_menu: None,
            root_bounds: Rc::new(Cell::new(None)),
            viewport: Rc::new(Cell::new(None)),
            last_viewport: None,
            last_click: None,
            nav_events: Vec::new(),
        };
        state.sync_inputs(window, cx);
        state
    }

    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
            || self.op_pending.is_some()
            || self.preview_pending.is_some()
            || self.preview_debounce_due.is_some()
            || self.search_running
            || self.search_debounce_due.is_some()
            || self.drives_pending.is_some()
            || !self.tree_pending.is_empty()
            || !self.column_pending.is_empty()
            || self.image_thumbs.is_pending()
            || self.video_thumbs.is_pending()
            || self.file_icons.is_pending()
    }

    pub(super) fn refresh_network(&mut self) {
        self.load_drives_async();
    }

    /// 首次进入文件管理时才加载驱动器与网络位置（启动期不起线程）。
    pub fn ensure_drives_loaded(&mut self) {
        if !self.drives_loaded {
            self.drives_loaded = true;
            self.load_drives_async();
        }
    }

    fn load_drives_async(&mut self) {
        if self.drives_pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.drives_pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-files-drives".into())
            .spawn(move || {
                let drives = files::list_drives_detailed();
                let places = files::list_network_places();
                let _ = tx.send((drives, places));
            });
    }

    /// 后台读取分栏视图的祖先目录；未命中缓存时返回 None 并在加载完成后由 poll 更新。
    pub(super) fn ensure_column_loaded(
        &mut self,
        dir: &Path,
        show_hidden: bool,
    ) -> Option<Rc<Vec<FileEntry>>> {
        if let Some(cached) = self.column_cache.get(dir) {
            return Some(cached.clone());
        }
        if !self.column_loading.contains(dir) {
            self.column_loading.insert(dir.to_path_buf());
            let (tx, rx) = mpsc::channel();
            self.column_pending.push(rx);
            let path = dir.to_path_buf();
            let _ = std::thread::Builder::new()
                .name("omall-files-column".into())
                .spawn(move || {
                    let mut entries =
                        files::list_dir(&path, show_hidden).unwrap_or_default();
                    entries.sort_by(|a, b| {
                        b.is_dir.cmp(&a.is_dir).then_with(|| {
                            a.name.to_lowercase().cmp(&b.name.to_lowercase())
                        })
                    });
                    entries.truncate(COLUMN_ITEM_LIMIT);
                    let _ = tx.send(ColumnMsg {
                        path,
                        entries,
                    });
                });
        }
        None
    }

    pub fn ensure_started(&mut self) {
        self.ensure_drives_loaded();
        if !self.started {
            self.started = true;
            if self.notice.is_none() {
                let journal = Prefs::dir().join(crate::file_copy::JOURNAL_FILE);
                self.notice = crate::file_copy::interrupted_notice(&journal);
            }
            self.load_active_pane(true);
        }
    }

    /// 切回文件管理标签：首次进入走正常加载，之后立即刷新当前目录。
    pub fn activate(&mut self) {
        if !self.started {
            self.ensure_started();
            return;
        }
        self.ensure_drives_loaded();
        self.last_auto_refresh = Instant::now();
        let is_network = self
            .active_pane()
            .location
            .dir()
            .is_some_and(|p| files::is_network_path(p));
        match self.active_pane().location {
            Location::Dir(_) if !is_network => self.trigger_auto_refresh(),
            _ => self.refresh(),
        }
    }

    /// 当前目录变化监听（ReadDirectoryChangesW）；事件触发后台刷新，监听不可用时回退固定间隔轮询。
    pub fn auto_refresh_if_due(&mut self, active: bool) {
        if !self.started {
            return;
        }
        let current_dir = if active {
            match &self.active_pane().location {
                Location::Dir(p) => Some(p.clone()),
                _ => None,
            }
        } else {
            None
        };
        if self.dir_watch.set_path(current_dir.as_deref()) {
            self.watch_dirty = false;
        }
        if !active {
            return;
        }
        if self.dir_watch.poll() {
            self.watch_dirty = true;
        }
        if self.watch_dirty
            && self.auto_pending.is_none()
            && self.pending.is_none()
            && self.op_pending.is_none()
        {
            self.watch_dirty = false;
            self.trigger_auto_refresh();
            return;
        }
        if self.dir_watch.is_active() {
            return;
        }
        // 网络位置大目录避免固定 2s 全量重扫，改由手动刷新/重新进入时批量刷新。
        if self
            .active_pane()
            .location
            .dir()
            .is_some_and(|p| files::is_network_path(p))
        {
            return;
        }
        // 监听不可用（权限 / 线程失败）回退固定间隔轮询
        if self.auto_pending.is_some() || self.pending.is_some() {
            return;
        }
        if self.last_auto_refresh.elapsed() < AUTO_REFRESH_INTERVAL {
            return;
        }
        if !matches!(self.active_pane().location, Location::Dir(_)) {
            self.last_auto_refresh = Instant::now();
            return;
        }
        self.trigger_auto_refresh();
    }

    fn trigger_auto_refresh(&mut self) {
        if self.auto_pending.is_some() || self.pending.is_some() || self.op_pending.is_some() {
            return;
        }
        let Location::Dir(path) = self.active_pane().location.clone() else {
            return;
        };
        let token = self.generation;
        let tab = self.active_tab;
        let pane = self.active_tab().active_pane;
        let (tx, rx) = mpsc::channel();
        self.auto_pending = Some(rx);
        self.last_auto_refresh = Instant::now();
        let list_path = path.clone();
        let _ = std::thread::Builder::new()
            .name("omall-files-auto".into())
            .spawn(move || {
                let result = files::list_dir(&list_path, true).map(Arc::new);
                let _ = tx.send(AutoDirMsg {
                    token,
                    tab,
                    pane,
                    path,
                    result,
                });
            });
    }

    fn active_tab(&self) -> &TabState {
        &self.tabs[self.active_tab]
    }

    fn active_tab_mut(&mut self) -> &mut TabState {
        let i = self.active_tab;
        &mut self.tabs[i]
    }

    fn active_pane(&self) -> &PaneState {
        self.active_tab().active()
    }

    fn active_pane_mut(&mut self) -> &mut PaneState {
        self.active_tab_mut().active_mut()
    }

    fn active_pane_index(&self) -> usize {
        self.active_tab().active_pane
    }

    fn preview_max_width(&self) -> f32 {
        let root_w = self
            .root_bounds
            .get()
            .map(|(_, _, w, _)| w)
            .unwrap_or(1280.0);
        (root_w - SIDEBAR_W - 320.0).clamp(PREVIEW_MIN_WIDTH, PREVIEW_MAX_WIDTH)
    }

    fn viewport_size(&self) -> (f32, f32) {
        match self.viewport.get() {
            Some((_, _, w, h)) => (w.max(1.0), h.max(1.0)),
            None => (700.0, 500.0),
        }
    }

    fn sync_mirror(&mut self) {
        let (loc, title) = {
            let pane = self.active_pane();
            (pane.location.dir().cloned(), pane.location.title())
        };
        self.location = loc;
        self.file_name = title;
    }

    pub(super) fn sync_inputs(&mut self, window: &mut Window, cx: &mut App) {
        self.sync_mirror();
        let path_text = self
            .active_pane()
            .location
            .dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let title = self.active_pane().location.title();
        let query = self.active_pane().query.clone();
        let placeholder = format!("搜索 \"{title}\" (Ctrl+F)");
        self.path_input
            .update(cx, |st, cx| st.set_value(path_text, window, cx));
        self.query_input.update(cx, |st, cx| {
            st.set_value(query, window, cx);
            st.set_placeholder(placeholder, window, cx);
        });
    }

    fn persist_dir(&self, cx: &mut App) {
        let mut prefs = cx.global::<Prefs>().clone();
        let mut changed = false;
        if let Some(dir) = self.active_pane().location.dir() {
            let text = dir.to_string_lossy().to_string();
            if prefs.files_last_dir.as_deref() != Some(text.as_str()) {
                prefs.files_last_dir = Some(text);
                changed = true;
            }
        }
        let tabs: Vec<String> = self
            .tabs
            .iter()
            .map(|t| encode_tab_location(&t.active().location))
            .collect();
        if prefs.files_tabs != tabs {
            prefs.files_tabs = tabs;
            changed = true;
        }
        if prefs.files_active_tab != self.active_tab {
            prefs.files_active_tab = self.active_tab;
            changed = true;
        }
        if changed {
            crate::settings::commit_prefs(cx, &prefs);
        }
    }

    fn load_active_pane(&mut self, clear: bool) {
        self.generation += 1;
        let token = self.generation;
        let tab_i = self.active_tab;
        let pane_i = self.active_tab().active_pane;
        let loc = self.tabs[tab_i].panes[pane_i].location.clone();
        {
            let pane = &mut self.tabs[tab_i].panes[pane_i];
            pane.loading = true;
            pane.batch_started = false;
            pane.error = None;
            if clear {
                pane.entries.clear();
                pane.raw = Arc::new(Vec::new());
                pane.selected.clear();
                pane.cursor = None;
                pane.anchor = None;
                pane.top_row = 0;
                pane.h_col = 0;
                pane.scroll_accum = 0.0;
                pane.error = None;
            }
        }
        self.sync_mirror();
        if matches!(loc, Location::Home) {
            self.tabs[tab_i].panes[pane_i].loading = false;
            self.pending = None;
            self.refresh_preview();
            return;
        }
        let (tx, rx) = mpsc::sync_channel::<LoadMsg>(6);
        self.pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-files-list".into())
            .spawn(move || {
                let msg = match loc {
                    Location::Dir(path) => {
                        let batch_tx = tx.clone();
                        match files::list_dir_batched(
                            &path,
                            true,
                            DIR_BATCH_SIZE,
                            move |entries| {
                                batch_tx
                                    .send(LoadMsg::DirBatch {
                                        token,
                                        tab: tab_i,
                                        pane: pane_i,
                                        entries,
                                    })
                                    .is_ok()
                            },
                        ) {
                            Ok(raw) => LoadMsg::Dir {
                                token,
                                tab: tab_i,
                                pane: pane_i,
                                raw: Arc::new(raw),
                            },
                            Err(message) => LoadMsg::Error {
                                token,
                                tab: tab_i,
                                pane: pane_i,
                                message,
                            },
                        }
                    }
                    Location::RecycleBin => LoadMsg::Recycle {
                        token,
                        tab: tab_i,
                        pane: pane_i,
                        items: files::list_recycle_bin(),
                    },
                    Location::Home => return,
                };
                let _ = tx.send(msg);
            });
    }

    fn spawn_filter(&mut self) {
        self.generation += 1;
        let token = self.generation;
        let tab_i = self.active_tab;
        let pane_i = self.active_tab().active_pane;
        let pane = &self.tabs[tab_i].panes[pane_i];
        let raw = pane.raw.clone();
        let query = pane.query.clone();
        let sort = pane.sort;
        let asc = pane.asc;
        let show_hidden = pane.show_hidden;
        self.tabs[tab_i].panes[pane_i].loading = true;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-files-filter".into())
            .spawn(move || {
                let entries = files::filter_sort(&raw, &query, sort, asc, show_hidden);
                let _ = tx.send(LoadMsg::Filtered {
                    token,
                    tab: tab_i,
                    pane: pane_i,
                    entries,
                });
            });
    }

    fn apply_filter(&mut self) {
        if !self.started {
            return;
        }
        if self.active_pane().loading && self.active_pane().raw.is_empty() {
            return;
        }
        self.spawn_filter();
    }

    pub fn spawn_op(&mut self, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.op_pending = Some(rx);
        self.notice = None;
        let _ = std::thread::Builder::new()
            .name("omall-files-op".into())
            .spawn(move || {
                let _ = tx.send(f());
            });
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if thumbs::take_clear_request() {
            self.image_thumbs.clear();
            self.video_thumbs.clear();
            self.file_icons.clear();
            changed = true;
        }
        if self.image_thumbs.poll() {
            changed = true;
        }
        if self.video_thumbs.poll() {
            changed = true;
        }
        if self.file_icons.poll() {
            changed = true;
        }
        if self.last_clipboard_check.elapsed() >= Duration::from_millis(800) {
            self.last_clipboard_check = Instant::now();
            let has = files::clipboard_has_files();
            if has != self.clipboard_has_files {
                self.clipboard_has_files = has;
                changed = true;
            }
        }
        if self.search_pending.is_none()
            && let Some(due) = self.search_debounce_due
            && Instant::now() >= due
        {
            self.start_search_now();
        }
        if let Some(rx) = &self.search_pending {
            match rx.try_recv() {
                Ok((token, hits)) => {
                    self.search_pending = None;
                    if token == self.search_generation {
                        self.search_running = false;
                        self.search_results = hits;
                        self.search_selected = self
                            .search_selected
                            .min(self.search_results.len().saturating_sub(1));
                        changed = true;
                    } else {
                        self.search_running = self.search_debounce_due.is_some();
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.search_pending = None;
                    self.search_running = self.search_debounce_due.is_some();
                    changed = true;
                }
            }
        }
        let auto_msg = self.auto_pending.as_ref().map(|rx| rx.try_recv());
        match auto_msg {
            Some(Ok(msg)) => {
                self.auto_pending = None;
                let same_target = msg.token == self.generation
                    && msg.tab < self.tabs.len()
                    && msg.pane < self.tabs[msg.tab].panes.len()
                    && self.tabs[msg.tab].active_pane == msg.pane
                    && self.tabs[msg.tab].panes[msg.pane].location.dir() == Some(&msg.path);
                if same_target
                    && let Ok(raw) = msg.result
                    && self.tabs[msg.tab].panes[msg.pane].raw.as_ref() != raw.as_ref()
                {
                    self.tabs[msg.tab].panes[msg.pane].raw = raw;
                    self.tabs[msg.tab].panes[msg.pane].loading = false;
                    self.column_cache.clear();
                    self.column_pending.clear();
                    self.column_loading.clear();
                    self.spawn_filter();
                    changed = true;
                }
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                self.auto_pending = None;
            }
            None => {}
        }
        loop {
            let msg = match self.pending.as_ref().map(|rx| rx.try_recv()) {
                Some(Ok(msg)) => msg,
                Some(Err(TryRecvError::Empty)) => break,
                Some(Err(TryRecvError::Disconnected)) => {
                    self.pending = None;
                    if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                        let idx = tab.active_pane.min(tab.panes.len().saturating_sub(1));
                        if let Some(pane) = tab.panes.get_mut(idx)
                            && pane.loading
                        {
                            pane.loading = false;
                            changed = true;
                        }
                    }
                    break;
                }
                None => break,
            };
            match msg {
                LoadMsg::DirBatch {
                    token,
                    tab,
                    pane,
                    entries,
                } => {
                    if token == self.generation
                        && tab < self.tabs.len()
                        && pane < self.tabs[tab].panes.len()
                    {
                        let p = &mut self.tabs[tab].panes[pane];
                        if p.loading {
                            if !p.batch_started {
                                p.batch_started = true;
                                p.entries.clear();
                                p.raw = Arc::new(Vec::new());
                                p.selected.clear();
                                p.cursor = None;
                                p.anchor = None;
                                p.top_row = 0;
                                p.h_col = 0;
                            }
                            p.entries.extend(entries);
                            changed = true;
                        }
                    }
                }
                LoadMsg::Dir {
                    token,
                    tab,
                    pane,
                    raw,
                } => {
                    if token == self.generation
                        && tab < self.tabs.len()
                        && pane < self.tabs[tab].panes.len()
                    {
                        self.pending = None;
                        let p = &mut self.tabs[tab].panes[pane];
                        p.raw = raw;
                        p.loading = false;
                        p.batch_started = false;
                        self.spawn_filter();
                        changed = true;
                    }
                }
                LoadMsg::Recycle {
                    token,
                    tab,
                    pane,
                    items,
                } => {
                if token == self.generation && tab < self.tabs.len() && pane < self.tabs[tab].panes.len() {
                    self.pending = None;
                    let mut lookup = HashMap::new();
                    let mut raw = Vec::with_capacity(items.len());
                    for it in items {
                        let ext = if it.is_dir {
                            String::new()
                        } else {
                            it.original_path
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("")
                                .to_ascii_lowercase()
                        };
                        lookup.insert(it.r_path.clone(), it.clone());
                        raw.push(FileEntry {
                            name: it.name.clone(),
                            path: it.r_path.clone(),
                            is_dir: it.is_dir,
                            is_drive: false,
                            size: it.size,
                            modified: it.deleted,
                            created: None,
                            ext,
                            hidden: false,
                            kind: it.kind.clone(),
                        });
                    }
                    self.recycle_lookup.extend(lookup);
                    self.tabs[tab].panes[pane].raw = Arc::new(raw);
                    self.tabs[tab].panes[pane].loading = false;
                    self.tabs[tab].panes[pane].batch_started = false;
                    self.spawn_filter();
                    changed = true;
                }
            }
                LoadMsg::Filtered {
                    token,
                    tab,
                    pane,
                    entries,
                } => {
                if token == self.generation && tab < self.tabs.len() && pane < self.tabs[tab].panes.len() {
                    self.pending = None;
                    let p = &mut self.tabs[tab].panes[pane];
                    let len = entries.len();
                    p.entries = entries;
                    p.loading = false;
                    p.batch_started = false;
                    p.error = None;
                    p.selected.retain(|&i| i < len);
                    if p.cursor.is_some_and(|c| c >= len) {
                        p.cursor = None;
                    }
                    if p.anchor.is_some_and(|a| a >= len) {
                        p.anchor = None;
                    }
                    let rows = self.rows_per_page();
                    self.clamp_top_for(tab, pane, rows);
                    if tab == self.active_tab
                        && pane == self.tabs[self.active_tab].active_pane
                        && let Some(want) = self.pending_select.take()
                    {
                        let want_key = want.to_string_lossy().to_lowercase();
                        let want_name = want
                            .file_name()
                            .map(|n| n.to_string_lossy().to_lowercase());
                        let found = {
                            let entries = &self.tabs[tab].panes[pane].entries;
                            entries
                                .iter()
                                .position(|e| {
                                    e.path.to_string_lossy().to_lowercase() == want_key
                                })
                                .or_else(|| {
                                    want_name.as_ref().and_then(|name| {
                                        entries
                                            .iter()
                                            .position(|e| e.name.to_lowercase() == *name)
                                    })
                                })
                        };
                        match found {
                            Some(idx) => {
                                let p = &mut self.tabs[tab].panes[pane];
                                p.selected.clear();
                                p.selected.insert(idx);
                                p.cursor = Some(idx);
                                p.anchor = Some(idx);
                                self.last_click = None;
                                self.ensure_selected_visible();
                            }
                            None => {
                                self.notice =
                                    Some(format!("未找到文件：{}", want.display()));
                            }
                        }
                    }
                    self.refresh_preview();
                    changed = true;
                }
            }
                LoadMsg::Error {
                    token,
                    tab,
                    pane,
                    message,
                } => {
                if token == self.generation && tab < self.tabs.len() && pane < self.tabs[tab].panes.len() {
                    self.pending = None;
                    let p = &mut self.tabs[tab].panes[pane];
                    p.loading = false;
                    p.batch_started = false;
                    p.error = Some(message);
                    p.entries.clear();
                    p.raw = Arc::new(Vec::new());
                    p.selected.clear();
                    p.cursor = None;
                    p.anchor = None;
                    changed = true;
                }
            }
            }
            if self.pending.is_none() {
                break;
            }
        }

        if let Some(rx) = &self.transfer_scan_pending {
            match rx.try_recv() {
                Ok(Ok(scan)) => {
                    self.transfer_scan_pending = None;
                    if scan.conflicts.is_empty() {
                        self.start_settled_transfer(scan, &[]);
                    } else {
                        self.notice = Some("存在同名项目，请选择处理方式".into());
                        self.conflict_dialog = Some(ConflictDialogState::new(scan));
                    }
                    changed = true;
                }
                Ok(Err(e)) => {
                    self.transfer_scan_pending = None;
                    self.notice = Some(format!("操作失败：{e}"));
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.transfer_scan_pending = None;
                    changed = true;
                }
            }
        }

        let op = self.op_pending.as_ref().map(|rx| rx.try_recv());
        match op {
            Some(Ok(Ok(msg))) => {
                self.op_pending = None;
                let mut notice = msg;
                if let Some(entry) = self.pending_record.take() {
                    self.push_history(entry);
                } else if let Some(verb) = self.pending_blocked.take() {
                    self.push_history(HistoryEntry::Blocked {
                        id: 0,
                        verb,
                    });
                }
                if let Some((dir, entry)) = self.pending_history_op.take() {
                    match dir {
                        HistoryDir::Undo => {
                            notice = format!("已撤销：{}", entry.verb());
                            self.redo_entries.push(entry);
                        }
                        HistoryDir::Redo => {
                            notice = format!("已重做：{}", entry.verb());
                            self.undo_entries.push(entry);
                        }
                    }
                }
                self.notice = Some(notice);
                if let Some(paths) = self.op_pending_move.take() {
                    files::finish_move_clipboard(&paths);
                    self.clipboard_has_files = files::clipboard_has_files();
                }
                if let Some(after) = self.pending_after_op.take() {
                    match after {
                        PendingAfterOp::SelectAndRename(path) => {
                            self.pending_select = Some(path.clone());
                            self.pending_rename = Some(path);
                        }
                    }
                }
                self.last_click = None;
                {
                    let pane = self.active_pane_mut();
                    pane.selected.clear();
                    pane.cursor = None;
                    pane.anchor = None;
                }
                self.load_active_pane(false);
                changed = true;
            }
            Some(Ok(Err(e))) => {
                self.op_pending = None;
                self.pending_record = None;
                self.pending_blocked = None;
                self.pending_after_op = None;
                if let Some((_, entry)) = self.pending_history_op.take() {
                    let verb = entry.verb().to_string();
                    self.push_history(HistoryEntry::Blocked { id: 0, verb });
                }
                self.op_pending_move = None;
                if crate::archive::is_password_error(&e) {
                    self.op_password_error = Some(e);
                    self.notice = Some("解压需要密码".into());
                } else {
                    self.notice = Some(format!("操作失败：{e}"));
                }
                changed = true;
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                self.op_pending = None;
                self.pending_record = None;
                self.pending_blocked = None;
                self.pending_after_op = None;
                if let Some((_, entry)) = self.pending_history_op.take() {
                    let verb = entry.verb().to_string();
                    self.push_history(HistoryEntry::Blocked { id: 0, verb });
                }
            }
            None => {}
        }

        if self.poll_preview() {
            changed = true;
        }

        if let Some(rx) = self.drives_pending.take() {
            match rx.try_recv() {
                Ok((drives, places)) => {
                    self.drives = drives;
                    self.network_places = places;
                    changed = true;
                }
                Err(TryRecvError::Empty) => self.drives_pending = Some(rx),
                Err(TryRecvError::Disconnected) => {}
            }
        }
        let pending_tree = std::mem::take(&mut self.tree_pending);
        for rx in pending_tree {
            match rx.try_recv() {
                Ok(msg) => {
                    self.tree_loading.remove(&msg.path);
                    self.tree_children.insert(msg.path, msg.dirs);
                    changed = true;
                }
                Err(TryRecvError::Empty) => self.tree_pending.push(rx),
                Err(TryRecvError::Disconnected) => {}
            }
        }
        let pending_col = std::mem::take(&mut self.column_pending);
        for rx in pending_col {
            match rx.try_recv() {
                Ok(msg) => {
                    self.column_loading.remove(&msg.path);
                    self.column_cache.insert(msg.path, Rc::new(msg.entries));
                    changed = true;
                }
                Err(TryRecvError::Empty) => self.column_pending.push(rx),
                Err(TryRecvError::Disconnected) => {}
            }
        }

        let vp = self.viewport.get();
        if vp != self.last_viewport {
            self.last_viewport = vp;
            changed = true;
        }
        changed
    }

    pub(super) fn ui_scale(&self) -> f32 {
        (self.ui_scale * crate::theme::ui_scale()).clamp(0.5, 3.5)
    }

    /// Ctrl+滚轮缩放列表项大小：按阈值累积滚轮增量，返回缩放比例是否变化。
    pub fn adjust_ui_scale(&mut self, delta: f32) -> bool {
        self.zoom_accum += delta;
        if self.zoom_accum.abs() < 1.0 {
            return false;
        }
        let steps = self.zoom_accum.trunc();
        self.zoom_accum -= steps;
        let next = (self.ui_scale + steps.signum() * UI_SCALE_STEP)
            .clamp(UI_SCALE_MIN, UI_SCALE_MAX);
        if (next - self.ui_scale).abs() < 0.001 {
            return false;
        }
        self.ui_scale = next;
        self.last_click = None;
        self.clamp_visible_after_zoom();
        true
    }

    fn clamp_visible_after_zoom(&mut self) {
        let rows = self.rows_per_page().max(1);
        let tab = self.active_tab;
        let pane = self.active_tab().active_pane;
        self.clamp_top_for(tab, pane, rows);
    }

    fn rows_per_page(&self) -> usize {
        let (_, h) = self.viewport_size();
        rows_from_height(h, self.row_height_for(self.view_mode))
    }

    fn clamp_top_for(&mut self, tab: usize, pane: usize, rows: usize) {
        let p = &mut self.tabs[tab].panes[pane];
        let total = p.entries.len();
        let max_top = total.saturating_sub(rows);
        if p.top_row > max_top {
            p.top_row = max_top;
        }
    }

    fn navigate_location(
        &mut self,
        location: Location,
        record_history: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.last_click = None;
        self.rename_target = None;
        self.pending_select = None;
        self.delete_targets.clear();
        self.path_editing = false;
        self.path_menu_open = false;
        self.context_menu = None;
        self.image_thumbs.clear();
        self.video_thumbs.clear();
        self.file_icons.clear();
        if matches!(location, Location::RecycleBin) {
            self.view_mode = ViewMode::Details;
        }
        let current = self.active_pane().location.clone();
        self.persist_view_mode(cx);
        if record_history && current != location {
            let nav_tab = self.active_tab;
            let nav_pane = self.active_pane_index();
            self.nav_events.push(FileNavEvent {
                tab: nav_tab,
                pane: nav_pane,
                from: current.clone(),
                to: location.clone(),
            });
            let pane = self.active_pane_mut();
            pane.back.push(current);
            if pane.back.len() > 100 {
                pane.back.remove(0);
            }
            pane.forward.clear();
        }
        let new_key = encode_tab_location(&location);
        let restored_view = self
            .view_modes
            .get(&new_key)
            .copied()
            .unwrap_or(ViewMode::Details);
        {
            let pane = self.active_pane_mut();
            pane.location = location;
            pane.query.clear();
        }
        self.cancel_search();
        self.view_mode = if matches!(self.active_pane().location, Location::RecycleBin) {
            ViewMode::Details
        } else {
            restored_view
        };
        self.sync_inputs(window, cx);
        self.persist_dir(cx);
        self.load_active_pane(true);
        self.refresh_preview();
    }

    pub fn open_dir(&mut self, path: PathBuf, window: &mut Window, cx: &mut App) {
        let Ok(abs) = files::absolute(&path) else {
            self.notice = Some("路径无效".into());
            return;
        };
        if !abs.is_dir() {
            self.notice = Some(format!("不是文件夹：{}", abs.display()));
            return;
        }
        self.navigate_location(Location::Dir(abs), true, window, cx);
    }

    pub fn open_home(&mut self, window: &mut Window, cx: &mut App) {
        self.navigate_location(Location::Home, true, window, cx);
    }

    pub fn open_recycle_bin(&mut self, window: &mut Window, cx: &mut App) {
        self.navigate_location(Location::RecycleBin, true, window, cx);
    }

    pub fn go_back(&mut self, window: &mut Window, cx: &mut App) {
        let Some(prev) = self.active_pane_mut().back.pop() else {
            return;
        };
        let cur = self.active_pane().location.clone();
        self.active_pane_mut().forward.push(cur);
        if self.active_pane().forward.len() > 100 {
            self.active_pane_mut().forward.remove(0);
        }
        self.navigate_location(prev, false, window, cx);
    }

    pub fn go_forward(&mut self, window: &mut Window, cx: &mut App) {
        let Some(next) = self.active_pane_mut().forward.pop() else {
            return;
        };
        let cur = self.active_pane().location.clone();
        self.active_pane_mut().back.push(cur);
        self.navigate_location(next, false, window, cx);
    }

    pub fn take_nav_events(&mut self) -> Vec<FileNavEvent> {
        std::mem::take(&mut self.nav_events)
    }

    /// 全局动作历史回退/重放目录步骤；不产生新的全局导航事件。
    pub fn restore_nav_dir(
        &mut self,
        tab: usize,
        pane_idx: usize,
        from: Location,
        to: Location,
        going_back: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if tab >= self.tabs.len() || pane_idx >= self.tabs[tab].panes.len() {
            return false;
        }
        let expected = if going_back { &to } else { &from };
        if &self.tabs[tab].panes[pane_idx].location != expected {
            return false;
        }
        self.active_tab = tab;
        self.tabs[tab].active_pane = pane_idx;
        {
            let pane = &mut self.tabs[tab].panes[pane_idx];
            if going_back {
                if pane.back.last() == Some(&from) {
                    pane.back.pop();
                }
                pane.forward.push(to.clone());
                if pane.forward.len() > 100 {
                    pane.forward.remove(0);
                }
            } else {
                if pane.forward.last() == Some(&to) {
                    pane.forward.pop();
                }
                pane.back.push(from.clone());
                if pane.back.len() > 100 {
                    pane.back.remove(0);
                }
            }
        }
        let target = if going_back { from } else { to };
        self.navigate_location(target, false, window, cx);
        true
    }

    pub fn go_up(&mut self, window: &mut Window, cx: &mut App) {
        let loc = self.active_pane().location.clone();
        let parent = match loc {
            Location::Dir(p) => match p.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => {
                    Some(Location::Dir(parent.to_path_buf()))
                }
                _ => Some(Location::Home),
            },
            _ => None,
        };
        let Some(parent) = parent else {
            return;
        };
        self.navigate_location(parent, true, window, cx);
    }

    pub fn navigate_from_input(&mut self, raw: &str, window: &mut Window, cx: &mut App) {
        let text = raw.trim().trim_matches('"');
        if text.is_empty() {
            self.notice = Some("请输入路径".into());
            return;
        }
        self.path_editing = false;
        if text == "此电脑" || text.eq_ignore_ascii_case("pc") || text == "主页" {
            self.open_home(window, cx);
            return;
        }
        if text == "回收站" {
            self.open_recycle_bin(window, cx);
            return;
        }
        let p = PathBuf::from(text);
        let p = if p.is_absolute() {
            p
        } else if let Some(loc) = self.active_pane().location.dir() {
            loc.join(p)
        } else {
            p
        };
        match files::absolute(&p) {
            Ok(abs) if abs.is_dir() => self.open_dir(abs, window, cx),
            Ok(abs) => self.notice = Some(format!("文件夹不存在：{}", abs.display())),
            Err(e) => self.notice = Some(e),
        }
    }

    /// 切换文件管理到目标路径所在文件夹并选中该文件/文件夹（下载完成后双击定位使用）。
    pub fn reveal_path(&mut self, path: &Path, window: &mut Window, cx: &mut App) -> bool {
        let target = files::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let dir = target.parent().map(|p| p.to_path_buf());
        let Some(dir) = dir.filter(|d| d.is_dir()) else {
            self.notice = Some(format!("文件夹不存在：{}", target.display()));
            return false;
        };
        let select_target = target.clone();
        self.navigate_location(Location::Dir(dir), true, window, cx);
        self.pending_select = Some(select_target);
        true
    }

    pub fn refresh(&mut self) {
        self.notice = None;
        if !self.started {
            self.started = true;
            self.load_active_pane(true);
        } else {
            self.load_drives_async();
            self.column_cache.clear();
            self.column_pending.clear();
            self.column_loading.clear();
            self.load_active_pane(false);
        }
    }

    pub fn set_sort(&mut self, key: SortKey) {
        {
            let pane = self.active_pane_mut();
            if pane.sort == key {
                pane.asc = !pane.asc;
            } else {
                pane.sort = key;
                pane.asc = true;
            }
            pane.top_row = 0;
        }
        self.last_click = None;
        self.notice = Some(format!(
            "排序：{} {}",
            key.label(),
            if self.active_pane().asc { "↑" } else { "↓" }
        ));
        self.apply_filter();
    }

    pub fn toggle_sort_direction(&mut self) {
        self.active_pane_mut().asc = !self.active_pane().asc;
        self.last_click = None;
        self.notice = Some(format!(
            "排序：{} {}",
            self.sort().label(),
            if self.active_pane().asc { "↑" } else { "↓" }
        ));
        self.apply_filter();
    }

    fn toggle_hidden(&mut self, cx: &mut App) {
        let show_hidden = !self.active_pane().show_hidden;
        self.active_pane_mut().show_hidden = show_hidden;
        self.last_click = None;
        self.apply_filter();
        let mut prefs = cx.global::<Prefs>().clone();
        if prefs.files_show_hidden != show_hidden {
            prefs.files_show_hidden = show_hidden;
            crate::settings::commit_prefs(cx, &prefs);
        }
    }

    /// 设置页修改「默认显示隐藏文件」后同步到所有窗格。
    pub fn sync_show_hidden(&mut self, show_hidden: bool) -> bool {
        let mut changed = false;
        let active_tab = self.active_tab;
        let active_pane = self.active_tab().active_pane;
        let mut active_changed = false;
        for (ti, tab) in self.tabs.iter_mut().enumerate() {
            for (pi, pane) in tab.panes.iter_mut().enumerate() {
                if pane.show_hidden != show_hidden {
                    pane.show_hidden = show_hidden;
                    changed = true;
                    if ti == active_tab && pi == active_pane {
                        active_changed = true;
                    }
                }
            }
        }
        if active_changed && self.started {
            self.apply_filter();
        }
        changed
    }

    /// 设置页修改「预览栏宽度」后同步到当前状态。
    pub fn sync_preview_width(&mut self, width: f32) -> bool {
        let width = width.clamp(PREVIEW_MIN_WIDTH, PREVIEW_MAX_WIDTH);
        if (self.preview_width - width).abs() > 0.5 {
            self.preview_width = width;
            true
        } else {
            false
        }
    }

    pub fn set_query(&mut self, q: String) {
        if self.active_pane().query == q {
            return;
        }
        self.active_pane_mut().query = q;
        self.active_pane_mut().top_row = 0;
        self.search_parsed = None;
        if self.search_active() {
            self.restart_search();
        } else {
            self.cancel_search();
            self.apply_filter();
        }
    }

    pub(crate) fn search_active(&self) -> bool {
        !self.active_pane().query.trim().is_empty()
            && matches!(self.active_pane().location, Location::Dir(_))
    }

    pub fn set_search_scope(&mut self, scope: crate::search::SearchScope) {
        if self.search_scope == scope {
            return;
        }
        self.search_scope = scope;
        if self.search_active() {
            self.restart_search();
        }
    }

    fn cancel_search(&mut self) {
        self.search_cancel.store(true, Ordering::Relaxed);
        self.search_generation = self.search_generation.wrapping_add(1);
        self.search_debounce_due = None;
        self.search_pending = None;
        self.search_running = false;
        self.search_results.clear();
        self.search_selected = 0;
    }

    /// 输入变化时取消旧搜索并延迟启动（防抖），查询解析结果同步失效。
    fn restart_search(&mut self) {
        self.search_cancel.store(true, Ordering::Relaxed);
        self.search_generation = self.search_generation.wrapping_add(1);
        self.search_pending = None;
        self.search_debounce_due = None;
        let q = self.active_pane().query.trim().to_string();
        if self.active_pane().location.dir().is_none() || q.is_empty() {
            self.cancel_search();
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = cancel;
        self.search_running = true;
        self.search_results.clear();
        self.search_selected = 0;
        self.search_debounce_due = Some(Instant::now() + SEARCH_DEBOUNCE);
    }

    /// 立即执行待启动的搜索（回车触发）。
    pub(crate) fn flush_search_debounce(&mut self) {
        if self.search_debounce_due.is_some() && self.search_pending.is_none() {
            self.start_search_now();
        }
    }

    fn start_search_now(&mut self) {
        self.search_debounce_due = None;
        let q = self.active_pane().query.trim().to_string();
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.cancel_search();
            return;
        };
        if q.is_empty() {
            self.cancel_search();
            return;
        }
        let scope = self.search_scope;
        let show_hidden = self.active_pane().show_hidden;
        let cancel = self.search_cancel.clone();
        let token = self.search_generation;
        let (tx, rx) = mpsc::channel();
        self.search_pending = Some(rx);
        self.search_running = true;
        let _ = std::thread::Builder::new()
            .name("omall-files-search".into())
            .spawn(move || {
                let hits = crate::search::search(scope, Some(&dir), &q, show_hidden, &cancel);
                if !cancel.load(Ordering::Relaxed) {
                    let _ = tx.send((token, hits));
                }
            });
    }

    /// 当前查询的解析结果（仅在查询变化时重新解析）。
    pub(super) fn parsed_query(&mut self) -> crate::search::ParsedQuery {
        let query = self.active_pane().query.clone();
        if self
            .search_parsed
            .as_ref()
            .is_none_or(|(q, _)| q != &query)
        {
            let parsed = crate::search::parse_query(&query);
            self.search_parsed = Some((query, parsed));
        }
        self.search_parsed
            .as_ref()
            .map(|(_, parsed)| parsed.clone())
            .unwrap_or_default()
    }


    fn set_view_mode(&mut self, mode: ViewMode, cx: &mut App) {
        if self.view_mode == mode {
            return;
        }
        if matches!(self.active_pane().location, Location::RecycleBin) {
            self.notice = Some("回收站仅支持详细信息视图".into());
            return;
        }
        self.view_mode = mode;
        self.active_pane_mut().top_row = 0;
        self.active_pane_mut().h_col = 0;
        self.last_click = None;
        self.notice = Some(format!("视图：{}", mode.label()));
        self.persist_view_mode(cx);
    }

    fn cycle_view_mode(&mut self, cx: &mut App) {
        let next = match self.view_mode {
            ViewMode::Details => ViewMode::List,
            ViewMode::List => ViewMode::Icons,
            ViewMode::Icons => ViewMode::Columns,
            ViewMode::Columns => ViewMode::Photos,
            ViewMode::Photos => ViewMode::Details,
        };
        self.set_view_mode(next, cx);
    }

    fn persist_view_mode(&mut self, cx: &mut App) {
        let key = encode_tab_location(&self.active_pane().location);
        if self.view_modes.get(&key) == Some(&self.view_mode) {
            return;
        }
        self.view_modes.insert(key, self.view_mode);
        let mut prefs = cx.global::<Prefs>().clone();
        prefs.files_view_modes = self
            .view_modes
            .iter()
            .map(|(k, v)| (k.clone(), v.key().to_string()))
            .collect();
        crate::settings::commit_prefs(cx, &prefs);
    }

    fn toggle_preview(&mut self) {
        self.preview_open = !self.preview_open;
        if !self.preview_open {
            self.preview_generation += 1;
            self.preview_pending = None;
            self.replace_preview(preview::PreviewData::None);
        }
        self.refresh_preview();
    }

    pub(super) fn selected_indices(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.active_pane().selected.iter().copied().collect();
        v.sort_unstable();
        v
    }

    pub(super) fn selected_entries(&self) -> Vec<FileEntry> {
        let pane = self.active_pane();
        self.selected_indices()
            .into_iter()
            .filter_map(|i| pane.entries.get(i).cloned())
            .collect()
    }

    pub(super) fn selected_count(&self) -> usize {
        self.active_pane().selected.len()
    }

    pub fn selected_entry(&self) -> Option<FileEntry> {
        let pane = self.active_pane();
        if let Some(i) = pane.cursor
            && pane.selected.contains(&i)
            && let Some(e) = pane.entries.get(i)
        {
            return Some(e.clone());
        }
        self.selected_indices()
            .first()
            .and_then(|i| pane.entries.get(*i).cloned())
    }

    fn clear_selection(&mut self) {
        let pane = self.active_pane_mut();
        pane.selected.clear();
        pane.cursor = None;
        pane.anchor = None;
        self.last_click = None;
        self.refresh_preview();
    }

    fn select_all(&mut self) {
        let len = self.active_pane().entries.len();
        let pane = self.active_pane_mut();
        pane.selected = (0..len).collect();
        pane.cursor = if len > 0 { Some(0) } else { None };
        pane.anchor = pane.cursor;
        self.refresh_preview();
    }

    /// 单机/双击选择：支持 Ctrl 多选与 Shift 连选。
    pub(super) fn click_select(&mut self, idx: usize, ctrl: bool, shift: bool) {
        let len = self.active_pane().entries.len();
        if len == 0 {
            return;
        }
        let idx = idx.min(len - 1);
        {
            let pane = self.active_pane_mut();
            if shift {
                let anchor = pane.anchor.or(pane.cursor).unwrap_or(idx);
                pane.selected.clear();
                let (a, b) = if anchor <= idx { (anchor, idx) } else { (idx, anchor) };
                for i in a..=b {
                    pane.selected.insert(i);
                }
                pane.cursor = Some(idx);
                pane.anchor = Some(anchor);
            } else if ctrl {
                if !pane.selected.remove(&idx) {
                    pane.selected.insert(idx);
                }
                pane.cursor = Some(idx);
                pane.anchor = Some(idx);
            } else {
                pane.selected.clear();
                pane.selected.insert(idx);
                pane.cursor = Some(idx);
                pane.anchor = Some(idx);
            }
        }
        self.refresh_preview();
    }

    pub(super) fn double_click_select(&mut self, idx: usize) {
        let len = self.active_pane().entries.len();
        if len == 0 {
            return;
        }
        let idx = idx.min(len - 1);
        {
            let pane = self.active_pane_mut();
            pane.selected.clear();
            pane.selected.insert(idx);
            pane.cursor = Some(idx);
            pane.anchor = Some(idx);
        }
        self.last_click = None;
        self.refresh_preview();
    }

    fn set_cursor(&mut self, idx: usize, extend: bool, move_only: bool) {
        let len = self.active_pane().entries.len();
        if len == 0 {
            return;
        }
        let idx = idx.min(len - 1);
        {
            let pane = self.active_pane_mut();
            if extend {
                let anchor = pane.anchor.or(pane.cursor).unwrap_or(idx);
                pane.selected.clear();
                let (a, b) = if anchor <= idx { (anchor, idx) } else { (idx, anchor) };
                for i in a..=b {
                    pane.selected.insert(i);
                }
                pane.anchor = Some(anchor);
                pane.cursor = Some(idx);
            } else if move_only {
                pane.cursor = Some(idx);
            } else {
                pane.selected.clear();
                pane.selected.insert(idx);
                pane.cursor = Some(idx);
                pane.anchor = Some(idx);
            }
        }
        self.ensure_selected_visible();
        self.refresh_preview();
    }

    fn ensure_selected_visible(&mut self) {
        let Some(idx) = self.active_pane().cursor else {
            return;
        };
        let mode = self.view_mode;
        let (vp_w, vp_h) = self.viewport_size();
        let rows_page = rows_from_height(vp_h, self.row_height_for(mode));
        match mode {
            ViewMode::Details | ViewMode::Columns => {
                let rows = rows_page.max(1);
                let pane = self.active_pane_mut();
                if idx < pane.top_row {
                    pane.top_row = idx;
                } else if idx >= pane.top_row + rows {
                    pane.top_row = idx + 1 - rows;
                }
            }
            ViewMode::Icons | ViewMode::Photos => {
                let cell_w = if mode == ViewMode::Icons {
                    ICON_CELL_W
                } else {
                    PHOTO_CELL_W
                } * self.ui_scale();
                let cols = ((vp_w - VP_PAD * 2.0) / cell_w).floor().max(1.0) as usize;
                let rows = rows_page.max(1);
                let row = idx / cols;
                let pane = self.active_pane_mut();
                if row < pane.top_row {
                    pane.top_row = row;
                } else if row >= pane.top_row + rows {
                    pane.top_row = row + 1 - rows;
                }
            }
            ViewMode::List => {
                let rows = rows_page.max(1);
                let col = idx / rows;
                let visible_cols =
                    ((vp_w - VP_PAD * 2.0) / (COLUMN_W * self.ui_scale())).floor().max(1.0) as usize;
                let pane = self.active_pane_mut();
                if col < pane.h_col {
                    pane.h_col = col;
                } else if col >= pane.h_col + visible_cols {
                    pane.h_col = col + 1 - visible_cols;
                }
            }
        }
    }

    /// 文件管理背景图：路径或复查周期变化时才重新 stat，解码结果按文件状态缓存。
    pub(super) fn background_image_state(&mut self, path: &str) -> (bool, Option<Arc<Image>>) {
        let need_check = self.bg_image_checked_path.as_deref() != Some(path)
            || self.bg_image_checked.elapsed() >= BG_IMAGE_RECHECK;
        if need_check {
            self.bg_image_checked_path = Some(path.to_string());
            self.bg_image_checked = Instant::now();
            let meta = std::fs::metadata(path).ok().filter(|m| m.is_file());
            self.bg_image_valid = meta.is_some();
            let Some(meta) = meta else {
                self.bg_image_cache = None;
                return (false, None);
            };
            let stamp = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let key = format!("{path}:{}:{stamp}", meta.len());
            if let Some((cached_key, image)) = &self.bg_image_cache
                && cached_key == &key
            {
                return (true, Some(image.clone()));
            }
            let Some(bytes) = std::fs::read(path).ok() else {
                self.bg_image_cache = None;
                return (true, None);
            };
            let Some((png, _, _)) =
                crate::views::decode_image_png(&bytes, crate::views::IMAGE_ASSET_MAX_SIDE)
            else {
                self.bg_image_cache = None;
                return (true, None);
            };
            let image = Arc::new(Image::from_bytes(ImageFormat::Png, png));
            self.bg_image_cache = Some((key, image.clone()));
            return (true, Some(image));
        }
        if !self.bg_image_valid {
            return (false, None);
        }
        (
            true,
            self.bg_image_cache.as_ref().map(|(_, image)| image.clone()),
        )
    }

    pub(super) fn row_height_for(&self, mode: ViewMode) -> f32 {
        let base = match mode {
            ViewMode::Details | ViewMode::Columns => ROW_HEIGHT,
            ViewMode::List => LIST_ROW_HEIGHT,
            ViewMode::Icons => ICON_CELL_H,
            ViewMode::Photos => PHOTO_CELL_H,
        };
        (base * self.ui_scale() * crate::theme::density_scale()).round()
    }

    fn nav_key(&mut self, key: &str, shift: bool, ctrl: bool) -> bool {
        let len = self.active_pane().entries.len();
        if len == 0 {
            return false;
        }
        let cur = self
            .active_pane()
            .cursor
            .or_else(|| self.selected_indices().first().copied())
            .unwrap_or(0);
        let (vp_w, vp_h) = self.viewport_size();
        let mode = self.view_mode;
        let page = rows_from_height(vp_h, self.row_height_for(mode)).max(1);
        let grid_cols = match mode {
            ViewMode::Icons => ((vp_w - VP_PAD * 2.0) / (ICON_CELL_W * self.ui_scale()))
                .floor()
                .max(1.0) as usize,
            ViewMode::Photos => ((vp_w - VP_PAD * 2.0) / (PHOTO_CELL_W * self.ui_scale()))
                .floor()
                .max(1.0) as usize,
            _ => 1,
        };
        let next = match key {
            "down" => match mode {
                ViewMode::Icons | ViewMode::Photos => cur + grid_cols,
                _ => cur + 1,
            },
            "up" => match mode {
                ViewMode::Icons | ViewMode::Photos => cur.saturating_sub(grid_cols),
                _ => cur.saturating_sub(1),
            },
            "right" => match mode {
                ViewMode::Icons | ViewMode::Photos => cur + 1,
                ViewMode::List => cur + page,
                _ => cur,
            },
            "left" => match mode {
                ViewMode::Icons | ViewMode::Photos => cur.saturating_sub(1),
                ViewMode::List => cur.saturating_sub(page),
                _ => cur,
            },
            "home" => 0,
            "end" => len - 1,
            "pageup" => cur.saturating_sub(page * grid_cols),
            "pagedown" => cur + page * grid_cols,
            _ => return false,
        };
        let next = next.min(len - 1);
        self.set_cursor(next, shift, ctrl);
        true
    }

    fn selected_targets(&self) -> Vec<DeleteTarget> {
        self.selected_entries()
            .into_iter()
            .filter(|e| !e.is_drive)
            .map(|e| DeleteTarget {
                name: e.name,
                path: e.path,
            })
            .collect()
    }

    pub fn new_folder(&mut self) {
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入一个文件夹".into());
            return;
        };
        let path = match files::plan_unique_folder(&dir, "新建文件夹") {
            Ok(p) => p,
            Err(e) => {
                self.notice = Some(e);
                return;
            }
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.pending_after_op = Some(PendingAfterOp::SelectAndRename(path.clone()));
        self.run_actions(
            "新建文件夹",
            format!("已新建文件夹：{name}"),
            vec![files::FileAction::CreateDir(path)],
            false,
        );
    }

    pub fn begin_rename(&mut self, window: &mut Window, cx: &mut App) {
        let Some(entry) = self.selected_entry() else {
            self.notice = Some("请先选择一个文件或文件夹".into());
            return;
        };
        if entry.is_drive {
            self.notice = Some("不能重命名磁盘".into());
            return;
        }
        if matches!(self.active_pane().location, Location::RecycleBin) {
            self.notice = Some("回收站项目不能重命名".into());
            return;
        }
        let name = entry.name.clone();
        self.delete_targets.clear();
        self.rename_target = Some(entry.path);
        let stem_len = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.len())
            .unwrap_or(name.len());
        self.rename_input.update(cx, |st, cx| {
            st.set_value(name, window, cx);
            st.set_selected_range(0..stem_len, cx);
        });
        self.rename_input.update(cx, |st, cx| st.focus(window, cx));
    }

    pub fn cancel_rename(&mut self) {
        self.rename_target = None;
    }

    pub fn confirm_rename(&mut self, cx: &App) {
        let Some(old) = self.rename_target.take() else {
            return;
        };
        let new_name = self.rename_input.read(cx).value().to_string();
        if new_name.trim().is_empty() {
            self.notice = Some("名称不能为空".into());
            return;
        }
        let old_name = old
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let action = match files::plan_rename(&old, &new_name) {
            Ok(Some(a)) => a,
            Ok(None) => {
                self.notice = Some("名称未变化".into());
                return;
            }
            Err(e) => {
                self.notice = Some(format!("重命名失败：{e}"));
                return;
            }
        };
        let new_display = new_name.trim().to_string();
        self.run_actions(
            "重命名",
            format!("已重命名：{old_name} → {new_display}"),
            vec![action],
            false,
        );
    }

    pub fn begin_delete(&mut self) {
        self.begin_delete_with(false);
    }

    pub fn begin_permanent_delete(&mut self) {
        self.begin_delete_with(true);
    }

    fn begin_delete_with(&mut self, permanent: bool) {
        let targets = self.selected_targets();
        if targets.is_empty() {
            self.notice = Some("请先选择要删除的文件或文件夹".into());
            return;
        }
        self.rename_target = None;
        self.delete_permanent = permanent;
        self.delete_targets = targets;
    }

    pub fn cancel_delete(&mut self) {
        self.delete_targets.clear();
        self.delete_permanent = false;
    }

    pub fn confirm_delete(&mut self) {
        if self.delete_targets.is_empty() {
            return;
        }
        let targets = std::mem::take(&mut self.delete_targets);
        let permanent = std::mem::take(&mut self.delete_permanent);
        let is_recycle = matches!(self.active_pane().location, Location::RecycleBin);
        self.pending_blocked = Some(if is_recycle || permanent {
            "永久删除".to_string()
        } else {
            "移到回收站".to_string()
        });
        if is_recycle {
            let items: Vec<RecycleItem> = targets
                .iter()
                .filter_map(|t| self.recycle_lookup.get(&t.path).cloned())
                .collect();
            self.spawn_op(move || {
                for it in &items {
                    files::delete_recycle_item(it)?;
                }
                Ok(format!("已永久删除 {} 项", items.len()))
            });
        } else if permanent {
            let paths: Vec<PathBuf> = targets.iter().map(|t| t.path.clone()).collect();
            let count = paths.len();
            self.spawn_op(move || {
                files::permanent_delete_many(&paths)?;
                Ok(format!("已永久删除 {count} 项"))
            });
        } else {
            let paths: Vec<PathBuf> = targets.iter().map(|t| t.path.clone()).collect();
            let count = paths.len();
            self.spawn_op(move || {
                files::move_many_to_recycle_bin(&paths)?;
                Ok(format!("已移入回收站 {count} 项"))
            });
        }
    }

    fn copy_selection(&mut self, cut: bool) {
        let entries: Vec<FileEntry> = self
            .selected_entries()
            .into_iter()
            .filter(|e| !e.is_drive)
            .collect();
        if entries.is_empty() {
            self.notice = Some("请先选择文件或文件夹".into());
            return;
        }
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let n = paths.len();
        match files::set_clipboard_files(&paths, cut) {
            Ok(()) => {
                self.clipboard_has_files = true;
                self.notice = Some(if cut {
                    format!("已剪切 {n} 项，按 Ctrl+V 粘贴到当前文件夹")
                } else {
                    format!("已复制 {n} 项，按 Ctrl+V 粘贴到当前文件夹")
                });
            }
            Err(e) => self.notice = Some(format!("写入系统剪贴板失败：{e}")),
        }
    }

    fn paste(&mut self) {
        let Some(dest) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入目标文件夹再粘贴".into());
            return;
        };
        if matches!(self.active_pane().location, Location::RecycleBin) {
            return;
        }
        match files::clipboard_files() {
            Ok(Some(clip)) => {
                self.begin_transfer(clip.paths, dest, clip.cut);
            }
            Ok(None) => {
                if let Ok(Some(text)) = files::clipboard_text()
                    && !text.trim().is_empty()
                {
                    self.op_pending_move = None;
                    let stamp = local_stamp();
                    let base = format!("粘贴 {stamp}.txt");
                    let bytes = text.into_bytes();
                    match files::plan_unique_file(&dest, &base) {
                        Ok(path) => {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            self.run_actions(
                                "粘贴文本",
                                format!("已粘贴为 {name}"),
                                vec![files::FileAction::CreateFile(path, bytes)],
                                false,
                            );
                        }
                        Err(e) => self.notice = Some(e),
                    }
                    return;
                }
                if let Ok(Some(png)) = files::clipboard_image_png() {
                    self.op_pending_move = None;
                    let stamp = local_stamp();
                    let base = format!("粘贴 {stamp}.png");
                    match files::plan_unique_file(&dest, &base) {
                        Ok(path) => {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            self.run_actions(
                                "粘贴图片",
                                format!("已粘贴为 {name}"),
                                vec![files::FileAction::CreateFile(path, png)],
                                false,
                            );
                        }
                        Err(e) => self.notice = Some(e),
                    }
                    return;
                }
                self.notice = Some("剪贴板为空，请先复制或剪切文件".into());
            }
            Err(e) => self.notice = Some(e),
        }
    }

    /// 后台扫描目标重名冲突（对照 Arke conflicts::scan），之后直接执行或打开逐项冲突对话框。
    fn begin_transfer(&mut self, paths: Vec<PathBuf>, dest: PathBuf, cut: bool) {
        if paths.is_empty() {
            self.notice = Some("没有可操作的项目".into());
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.transfer_scan_pending = Some(rx);
        self.notice = Some(if cut {
            "正在检查目标文件夹…".into()
        } else {
            "正在检查目标文件夹…".into()
        });
        let _ = std::thread::Builder::new()
            .name("omall-files-scan".into())
            .spawn(move || {
                let scan = files::scan_transfer(&paths, &dest, cut);
                let _ = tx.send(Ok(scan));
            });
    }

    fn start_settled_transfer(&mut self, scan: files::TransferScan, choices: &[files::ConflictChoice]) {
        let cut = scan.is_move;
        let sources = scan.sources.clone();
        let settled = files::settle_transfer(&scan, choices);
        if settled.actions.is_empty() {
            self.notice = Some(format!("已跳过 {} 项", settled.skipped));
            return;
        }
        let mut notice = format!(
            "已{} {} 项",
            if cut { "移动" } else { "复制" },
            settled.placed
        );
        if settled.skipped > 0 {
            notice.push_str(&format!("，跳过 {} 项", settled.skipped));
        }
        if settled.replaced > 0 {
            notice.push_str(&format!("，替换 {} 项", settled.replaced));
        }
        let verb = format!(
            "{} {} 项",
            if cut { "移动" } else { "复制" },
            settled.placed
        );
        self.op_pending_move = if cut { Some(sources) } else { None };
        // 含替换的操作无法恢复被覆盖文件，按不可撤销记录（与 Arke 未保留原件时一致）。
        self.run_actions(&verb, notice, settled.actions, settled.replaced > 0);
    }

    fn push_history(&mut self, mut entry: HistoryEntry) {
        self.next_history_id += 1;
        match &mut entry {
            HistoryEntry::Doable { id, .. } | HistoryEntry::Blocked { id, .. } => {
                *id = self.next_history_id;
            }
        }
        if matches!(entry, HistoryEntry::Doable { .. }) {
            self.redo_entries.clear();
        }
        self.undo_entries.push(entry);
        if self.undo_entries.len() > UNDO_MAX {
            self.undo_entries.remove(0);
        }
    }

    fn run_actions(
        &mut self,
        verb: &str,
        notice: String,
        actions: Vec<files::FileAction>,
        blocked: bool,
    ) {
        if actions.is_empty() {
            self.notice = Some(notice);
            return;
        }
        self.notice = Some(notice.clone());
        if blocked {
            self.pending_blocked = Some(verb.to_string());
        } else {
            self.pending_record = Some(HistoryEntry::Doable {
                id: 0,
                verb: verb.to_string(),
                actions: actions.clone(),
            });
        }
        self.spawn_op(move || {
            for a in &actions {
                a.apply(false)?;
            }
            Ok(notice)
        });
    }

    pub fn undo(&mut self) {
        let Some(entry) = self.undo_entries.pop() else {
            self.notice = Some("没有可撤销的操作".into());
            return;
        };
        let entry_verb = entry.verb().to_string();
        match entry {
            HistoryEntry::Blocked { .. } => {
                self.undo_entries.push(entry);
                self.notice = Some(format!("无法撤销：{entry_verb}"));
            }
            HistoryEntry::Doable { verb, actions, .. } => {
                self.notice = Some(format!("正在撤销：{verb}…"));
                let acts = actions.clone();
                let verb_msg = verb.clone();
                self.pending_history_op = Some((
                    HistoryDir::Undo,
                    HistoryEntry::Doable {
                        id: 0,
                        verb,
                        actions,
                    },
                ));
                self.spawn_op(move || {
                    for a in acts.iter().rev() {
                        a.apply(true)?;
                    }
                    Ok(verb_msg)
                });
            }
        }
    }

    pub fn redo(&mut self) {
        let Some(entry) = self.redo_entries.pop() else {
            self.notice = Some("没有可重做的操作".into());
            return;
        };
        let entry_verb = entry.verb().to_string();
        match entry {
            HistoryEntry::Blocked { .. } => {
                self.redo_entries.push(entry);
                self.notice = Some(format!("无法重做：{entry_verb}"));
            }
            HistoryEntry::Doable { verb, actions, .. } => {
                self.notice = Some(format!("正在重做：{verb}…"));
                let acts = actions.clone();
                let verb_msg = verb.clone();
                self.pending_history_op = Some((
                    HistoryDir::Redo,
                    HistoryEntry::Doable {
                        id: 0,
                        verb,
                        actions,
                    },
                ));
                self.spawn_op(move || {
                    for a in &acts {
                        a.apply(false)?;
                    }
                    Ok(verb_msg)
                });
            }
        }
    }

    pub fn handle_conflict_key(&mut self, ev: &KeyDownEvent) -> bool {
        if self.conflict_dialog.is_none() {
            return false;
        }
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control;
        let shift = ev.keystroke.modifiers.shift;
        match key {
            "up" => {
                if let Some(d) = &mut self.conflict_dialog {
                    d.cursor = d.cursor.saturating_sub(1);
                }
            }
            "down" => {
                if let Some(d) = &mut self.conflict_dialog {
                    d.cursor = (d.cursor + 1).min(d.choices.len().saturating_sub(1));
                }
            }
            "home" => {
                if let Some(d) = &mut self.conflict_dialog {
                    d.cursor = 0;
                }
            }
            "end" => {
                if let Some(d) = &mut self.conflict_dialog {
                    d.cursor = d.choices.len().saturating_sub(1);
                }
            }
            "left" if !ctrl => self.step_conflict_choice(false, shift),
            "right" if !ctrl => self.step_conflict_choice(true, shift),
            "1" | "2" | "3" => {
                let idx = match key {
                    "1" => 0,
                    "2" => 1,
                    _ => 2,
                };
                let choice = files::ConflictChoice::ALL[idx];
                if ctrl {
                    self.conflict_choose_all(choice);
                } else {
                    self.conflict_choose_at_cursor(choice);
                }
            }
            "enter" => self.conflict_go(),
            "escape" => {
                self.conflict_dialog = None;
                self.notice = Some("已取消".into());
            }
            _ => {}
        }
        true
    }

    fn step_conflict_choice(&mut self, forward: bool, _shift: bool) {
        let Some(d) = &self.conflict_dialog else {
            return;
        };
        let Some(conflict) = d.scan.conflicts.get(d.cursor) else {
            return;
        };
        let allowed: Vec<files::ConflictChoice> = files::ConflictChoice::ALL
            .into_iter()
            .filter(|c| conflict.allows(*c))
            .collect();
        let Some(now) = allowed.iter().position(|c| *c == d.choices[d.cursor]) else {
            return;
        };
        let next = if forward {
            (now + 1).min(allowed.len() - 1)
        } else {
            now.saturating_sub(1)
        };
        if let Some(choice) = allowed.get(next).copied() {
            self.conflict_choose_at_cursor(choice);
        }
    }

    pub fn conflict_choose_at_cursor(&mut self, choice: files::ConflictChoice) {
        let Some(d) = &mut self.conflict_dialog else {
            return;
        };
        let Some(conflict) = d.scan.conflicts.get(d.cursor) else {
            return;
        };
        if conflict.allows(choice) {
            d.choices[d.cursor] = choice;
            d.take_effect = Instant::now();
        }
    }

    pub fn conflict_choose_at(&mut self, ix: usize, choice: files::ConflictChoice) {
        let Some(d) = &mut self.conflict_dialog else {
            return;
        };
        let Some(conflict) = d.scan.conflicts.get(ix) else {
            return;
        };
        if conflict.allows(choice) {
            d.choices[ix] = choice;
            d.cursor = ix;
            d.take_effect = Instant::now();
        }
    }

    pub fn conflict_choose_all(&mut self, choice: files::ConflictChoice) {
        let Some(d) = &mut self.conflict_dialog else {
            return;
        };
        for (slot, conflict) in d.choices.iter_mut().zip(&d.scan.conflicts) {
            if conflict.allows(choice) {
                *slot = choice;
            }
        }
        d.take_effect = Instant::now();
    }

    pub fn conflict_go(&mut self) {
        let Some(d) = self.conflict_dialog.take() else {
            return;
        };
        self.start_settled_transfer(d.scan, &d.choices);
    }

    pub fn move_to_new_folder(&mut self) {
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入一个文件夹".into());
            return;
        };
        let targets: Vec<PathBuf> = self
            .selected_entries()
            .into_iter()
            .filter(|e| !e.is_drive)
            .map(|e| e.path)
            .collect();
        if targets.is_empty() {
            self.notice = Some("请先选择要移动的项目".into());
            return;
        }
        let folder = match files::plan_unique_folder(&dir, "新建文件夹") {
            Ok(p) => p,
            Err(e) => {
                self.notice = Some(e);
                return;
            }
        };
        let mut actions = vec![files::FileAction::CreateDir(folder.clone())];
        let mut count = 0usize;
        for src in targets {
            let Some(name) = src.file_name().map(|n| n.to_os_string()) else {
                continue;
            };
            actions.push(files::FileAction::Move {
                from: src,
                to: folder.join(name),
                overwrite: false,
                expected: None,
            });
            count += 1;
        }
        let fname = folder
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.pending_after_op = Some(PendingAfterOp::SelectAndRename(folder));
        self.run_actions(
            "移到新文件夹",
            format!("已移动 {count} 项到 {fname}"),
            actions,
            false,
        );
    }

    pub fn copy_move_to_other_pane(&mut self, cut: bool) {
        let tab = &self.tabs[self.active_tab];
        if tab.panes.len() < 2 {
            self.notice = Some("请先拆分窗格".into());
            return;
        }
        let cur = self.active_pane_index();
        let other = if cur == 0 { 1 } else { 0 };
        let Some(dest) = tab
            .panes
            .get(other)
            .and_then(|p| p.location.dir().cloned())
        else {
            self.notice = Some("另一个窗格不在本地文件夹".into());
            return;
        };
        let paths: Vec<PathBuf> = self
            .selected_entries()
            .into_iter()
            .filter(|e| !e.is_drive)
            .map(|e| e.path)
            .collect();
        self.begin_transfer(paths, dest, cut);
    }

    pub fn maybe_start_pending_rename(&mut self, window: &mut Window, cx: &mut Context<Omall>) {
        let Some(path) = self.pending_rename.clone() else {
            return;
        };
        if self.active_pane().loading {
            return;
        }
        self.pending_rename = None;
        let Some(idx) = self.active_pane().entries.iter().position(|e| e.path == path) else {
            return;
        };
        {
            let pane = self.active_pane_mut();
            pane.selected.clear();
            pane.selected.insert(idx);
            pane.cursor = Some(idx);
            pane.anchor = Some(idx);
        }
        self.begin_rename(window, cx);
    }

    fn copy_selected_path(&mut self) {
        let paths: Vec<String> = self
            .selected_entries()
            .into_iter()
            .map(|e| e.path.to_string_lossy().to_string())
            .collect();
        self.copy_path_text(paths, "路径");
    }

    /// 复制所选项目相对当前文件夹的路径（不在当前文件夹下的保留完整路径）。
    fn copy_relative_paths(&mut self) {
        let base = self.active_pane().location.dir().cloned();
        let paths: Vec<String> = self
            .selected_entries()
            .into_iter()
            .map(|e| match base.as_ref().and_then(|b| e.path.strip_prefix(b).ok()) {
                Some(rel) => rel.to_string_lossy().to_string(),
                None => e.path.to_string_lossy().to_string(),
            })
            .collect();
        self.copy_path_text(paths, "相对路径");
    }

    fn copy_path_text(&mut self, paths: Vec<String>, label: &str) {
        if paths.is_empty() {
            self.notice = Some("请先选择项目".into());
            return;
        }
        let text = paths.join("\n");
        match files::set_clipboard_text(&text) {
            Ok(()) => self.notice = Some(format!("已复制 {} 个{label}", paths.len())),
            Err(e) => self.notice = Some(e),
        }
    }

    pub fn new_text_file(&mut self) {
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入一个文件夹".into());
            return;
        };
        let path = match files::plan_unique_file(&dir, "新建文本文档.txt") {
            Ok(p) => p,
            Err(e) => {
                self.notice = Some(e);
                return;
            }
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.run_actions(
            "新建文本文档",
            format!("已新建文本文件：{name}"),
            vec![files::FileAction::CreateFile(path, Vec::new())],
            false,
        );
    }

    pub fn compress_selected_to_zip(&mut self) {
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入一个文件夹".into());
            return;
        };
        let sources: Vec<PathBuf> = self
            .selected_entries()
            .into_iter()
            .filter(|e| !e.is_drive)
            .map(|e| e.path)
            .collect();
        if sources.is_empty() {
            self.notice = Some("请先选择要压缩的项目".into());
            return;
        }
        let base = if sources.len() == 1 {
            format!(
                "{}.zip",
                sources[0]
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "archive".into())
            )
        } else {
            "压缩包.zip".to_string()
        };
        let out = match files::plan_unique_file(&dir, &base) {
            Ok(p) => p,
            Err(e) => {
                self.notice = Some(e);
                return;
            }
        };
        self.notice = Some(format!("正在压缩 {} 项…", sources.len()));
        self.pending_blocked = Some("压缩为 ZIP".into());
        self.spawn_op(move || {
            let sum = crate::archive::create_zip(&out, &sources, None)?;
            Ok(format!(
                "已创建压缩包（{} 个文件，{}）",
                sum.files,
                crate::views::format_size(sum.bytes.min(usize::MAX as u64) as usize)
            ))
        });
    }

    pub fn open_current_in_terminal(&mut self) {
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入一个文件夹".into());
            return;
        };
        match files::open_terminal(&dir) {
            Ok(()) => self.notice = Some("已在终端中打开当前文件夹".into()),
            Err(e) => self.notice = Some(e),
        }
    }

    pub fn reveal_selected_in_explorer(&mut self) {
        let Some(entry) = self.selected_entries().into_iter().next() else {
            self.notice = Some("请先选择一个项目".into());
            return;
        };
        if let Err(e) = files::reveal_in_explorer(&entry.path) {
            self.notice = Some(e);
        } else {
            self.notice = Some("已在资源管理器中显示".into());
        }
    }

    pub fn open_entry_properties(&mut self) {
        let Some(entry) = self.selected_entries().into_iter().next() else {
            self.notice = Some("请先选择一个项目".into());
            return;
        };
        match files::shell_execute_async("properties", entry.path.as_os_str()) {
            Ok(()) => self.notice = Some("已打开属性窗口".into()),
            Err(e) => self.notice = Some(e),
        }
    }

    pub fn open_selected_with_dialog(&mut self) {
        let Some(entry) = self.selected_entries().into_iter().next() else {
            self.notice = Some("请先选择一个项目".into());
            return;
        };
        if let Err(e) = files::open_with_dialog(&entry.path) {
            self.notice = Some(format!("打开“打开方式”失败：{e}"));
        } else {
            self.notice = Some("已打开“打开方式”对话框".into());
        }
    }

    pub fn restore_all_recycle(&mut self) {
        let items = files::list_recycle_bin();
        if items.is_empty() {
            self.notice = Some("回收站为空".into());
            return;
        }
        self.spawn_op(move || {
            let mut ok = 0usize;
            let mut first_err: Option<String> = None;
            for it in &items {
                match files::restore_recycle_item(it) {
                    Ok(_) => ok += 1,
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
            }
            match first_err {
                Some(e) => Err(format!("已还原 {ok} 项，其余失败：{e}")),
                None => Ok(format!("已还原全部 {ok} 项")),
            }
        });
    }

    pub fn empty_recycle_bin(&mut self) {
        let items = files::list_recycle_bin();
        if items.is_empty() {
            self.notice = Some("回收站为空".into());
            return;
        }
        self.spawn_op(move || {
            for it in &items {
                files::delete_recycle_item(it)?;
            }
            Ok(format!("已清空回收站（{} 项）", items.len()))
        });
    }

    fn save_favorites(&mut self, cx: &mut App) {
        let mut prefs = cx.global::<Prefs>().clone();
        prefs.files_favorites = self
            .favorites
            .iter()
            .filter_map(|f| f.location.as_ref())
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        crate::settings::commit_prefs(cx, &prefs);
    }

    pub(super) fn is_favorite(&self, path: &Path) -> bool {
        self.favorites
            .iter()
            .any(|f| f.location.as_deref() == Some(path))
    }

    pub(super) fn toggle_selected_favorites(&mut self, cx: &mut App) {
        let entries = self.selected_entries();
        let targets: Vec<PathBuf> = entries
            .iter()
            .filter(|e| !e.is_drive)
            .map(|e| e.path.clone())
            .collect();
        if targets.is_empty() {
            self.notice = Some("请先选择要收藏的项目".into());
            return;
        }
        let all_fav = targets.iter().all(|p| self.is_favorite(p));
        if all_fav {
            self.favorites
                .retain(|f| f.location.as_ref().is_some_and(|p| !targets.contains(p)));
            self.notice = Some(format!("已从收藏夹移除 {} 项", targets.len()));
        } else {
            let mut added = 0;
            for p in &targets {
                if !self.is_favorite(p) {
                    self.favorites.push(favorite_place(p.clone()));
                    added += 1;
                }
            }
            self.notice = Some(if added > 0 {
                format!("已加入收藏夹 {added} 项")
            } else {
                "所选项目已在收藏夹中".into()
            });
        }
        self.save_favorites(cx);
    }

    pub(super) fn remove_favorite(&mut self, path: &Path, cx: &mut App) {
        self.favorites
            .retain(|f| f.location.as_deref() != Some(path));
        self.save_favorites(cx);
    }

    fn restore_recycle_entry(&mut self, entry: &FileEntry) {
        let Some(item) = self.recycle_lookup.get(&entry.path).cloned() else {
            self.notice = Some("未找到回收站记录".into());
            return;
        };
        let name = entry.name.clone();
        self.spawn_op(move || {
            let dest = files::restore_recycle_item(&item)?;
            Ok(format!("已还原：{}", dest.display()))
                .map(|s| if name.is_empty() { s } else { s })
        });
    }

    fn toggle_tree(&mut self, path: &Path) {
        if self.expanded.contains(path) {
            self.expanded.remove(path);
            return;
        }
        if !self.tree_children.contains_key(path) && !self.tree_loading.contains(path) {
            self.tree_loading.insert(path.to_path_buf());
            let (tx, rx) = mpsc::channel();
            self.tree_pending.push(rx);
            let p = path.to_path_buf();
            let _ = std::thread::Builder::new()
                .name("omall-files-tree".into())
                .spawn(move || {
                    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&p)
                        .map(|rd| {
                            rd.flatten()
                                .filter(|e| {
                                    e.file_type().map(|t| t.is_dir()).unwrap_or(false)
                                })
                                .map(|e| e.path())
                                .collect()
                        })
                        .unwrap_or_default();
                    dirs.sort_by(|a, b| {
                        a.file_name()
                            .map(|n| n.to_string_lossy().to_lowercase())
                            .cmp(&b.file_name().map(|n| n.to_string_lossy().to_lowercase()))
                    });
                    dirs.truncate(TREE_CHILD_LIMIT);
                    let _ = tx.send(TreeMsg { path: p, dirs });
                });
        }
        self.expanded.insert(path.to_path_buf());
    }

    pub fn toggle_cursor_selection(&mut self) {
        let Some(idx) = self
            .active_pane()
            .cursor
            .or_else(|| self.active_pane().selected.iter().next().copied())
        else {
            return;
        };
        {
            let pane = self.active_pane_mut();
            if !pane.selected.remove(&idx) {
                pane.selected.insert(idx);
            }
            pane.anchor = Some(idx);
        }
        self.refresh_preview();
    }

    pub fn open_dir_new_tab(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Ok(abs) = files::absolute(&path) else {
            return false;
        };
        if !abs.is_dir() {
            return false;
        }
        let show_hidden = cx.global::<Prefs>().files_show_hidden;
        self.tabs.push(TabState::new(Location::Dir(abs), show_hidden));
        self.active_tab = self.tabs.len() - 1;
        self.sync_inputs(window, cx);
        self.load_active_pane(true);
        self.refresh_preview();
        self.persist_dir(cx);
        true
    }

    pub fn new_tab(&mut self, window: &mut Window, cx: &mut App) {
        let loc = self.active_pane().location.clone();
        let show_hidden = cx.global::<Prefs>().files_show_hidden;
        self.tabs.push(TabState::new(loc, show_hidden));
        self.active_tab = self.tabs.len() - 1;
        self.sync_inputs(window, cx);
        self.load_active_pane(false);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    fn duplicate_tab(&mut self, window: &mut Window, cx: &mut App) {
        let loc = self.active_pane().location.clone();
        let show_hidden = cx.global::<Prefs>().files_show_hidden;
        self.tabs.push(TabState::new(loc, show_hidden));
        self.active_tab = self.tabs.len() - 1;
        self.sync_inputs(window, cx);
        self.load_active_pane(true);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    fn close_tab(&mut self, idx: usize, window: &mut Window, cx: &mut App) {
        if self.tabs.len() <= 1 {
            self.notice = Some("至少保留一个标签页".into());
            return;
        }
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        } else if self.active_tab > idx {
            self.active_tab -= 1;
        }
        self.sync_inputs(window, cx);
        self.load_active_pane(false);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    fn switch_tab(&mut self, idx: usize, window: &mut Window, cx: &mut App) {
        if idx >= self.tabs.len() || idx == self.active_tab {
            return;
        }
        self.active_tab = idx;
        self.rename_target = None;
        self.delete_targets.clear();
        self.path_menu_open = false;
        self.sync_inputs(window, cx);
        self.load_active_pane(false);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    fn next_tab(&mut self, delta: isize, window: &mut Window, cx: &mut App) {
        if self.tabs.len() <= 1 {
            return;
        }
        let n = self.tabs.len() as isize;
        let next = (self.active_tab as isize + delta).rem_euclid(n) as usize;
        self.switch_tab(next, window, cx);
    }

    fn toggle_split(&mut self, window: &mut Window, cx: &mut App) {
        let show_hidden = cx.global::<Prefs>().files_show_hidden;
        let tab = self.active_tab_mut();
        if tab.panes.len() == 1 {
            let loc = tab.active().location.clone();
            tab.panes.push(PaneState::new(loc, show_hidden));
            tab.active_pane = 1;
        } else {
            tab.panes.truncate(1);
            tab.active_pane = 0;
        }
        self.sync_inputs(window, cx);
        self.load_active_pane(false);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    fn activate_pane(&mut self, pane_idx: usize, window: &mut Window, cx: &mut App) {
        let tab = self.active_tab_mut();
        if pane_idx >= tab.panes.len() || tab.active_pane == pane_idx {
            return;
        }
        tab.active_pane = pane_idx;
        self.last_click = None;
        self.path_editing = false;
        self.sync_inputs(window, cx);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    fn has_split(&self) -> bool {
        self.active_tab().panes.len() > 1
    }

    fn has_back(&self) -> bool {
        !self.active_pane().back.is_empty()
    }

    fn has_forward(&self) -> bool {
        !self.active_pane().forward.is_empty()
    }

    fn path_segments(&self) -> Vec<(String, Location)> {
        let loc = self.active_pane().location.clone();
        match loc {
            Location::Home => vec![("主页".into(), Location::Home)],
            Location::RecycleBin => vec![("回收站".into(), Location::RecycleBin)],
            Location::Dir(path) => {
                let mut chain: Vec<&Path> = path.ancestors().collect();
                chain.reverse();
                chain
                    .into_iter()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(|p| {
                        let name = if p.parent().is_none() {
                            p.to_string_lossy().to_string()
                        } else {
                            p.file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| p.to_string_lossy().to_string())
                        };
                        (name, Location::Dir(p.to_path_buf()))
                    })
                    .collect()
            }
        }
    }

    pub fn cancel_path_edit(&mut self) -> bool {
        if self.path_editing {
            self.path_editing = false;
            true
        } else {
            false
        }
    }

    fn begin_path_edit(&mut self, window: &mut Window, cx: &mut App) {
        let text = self
            .active_pane()
            .location
            .dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        self.path_editing = true;
        self.path_menu_open = false;
        self.path_input
            .update(cx, |st, cx| st.set_value(text, window, cx));
        self.path_input.update(cx, |st, cx| st.focus(window, cx));
    }
}

fn rows_from_height(h: f32, row_h: f32) -> usize {
    if h <= row_h {
        return DEFAULT_ROWS;
    }
    let usable = (h - VP_PAD * 2.0).max(row_h);
    ((usable / row_h).floor() as usize).clamp(1, MAX_ROWS)
}

impl FilesState {
    fn sort(&self) -> SortKey {
        self.active_pane().sort
    }
}

impl Omall {
    pub(super) fn omall_feature_for(&self, path: &Path, cx: &App) -> Option<&'static str> {
        self.resolve_file_feature(path, cx).map(|tab| tab.key())
    }

    pub(super) fn is_omall_managed(&self, path: &Path, cx: &App) -> bool {
        self.omall_feature_for(path, cx).is_some()
    }

    /// 文件管理里双击/回车：回收站项目还原；文件夹进入；omall 管理格式在当前窗口新增标签页；其他交给系统默认程序。
    pub(super) fn open_favorite_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if path.is_dir() {
            self.files.open_dir(path, window, cx);
            cx.notify();
            return;
        }
        if path.is_file() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if self.is_omall_managed(&path, cx) {
                self.route_path(path, window, cx);
                self.files.notice = Some(format!("已在标签页打开：{name}"));
            } else {
                match files::open_with_system(&path) {
                    Ok(()) => self.files.notice = Some(format!("已用系统默认程序打开：{name}")),
                    Err(e) => self.files.notice = Some(e),
                }
            }
            cx.notify();
        } else {
            self.files.notice = Some("收藏的路径不存在".into());
            cx.notify();
        }
    }

    pub fn open_files_entry(
        &mut self,
        entry: &FileEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.files.active_pane().location, Location::RecycleBin) {
            self.files.restore_recycle_entry(entry);
            cx.notify();
            return;
        }
        if entry.is_dir {
            self.files.open_dir(entry.path.clone(), window, cx);
            cx.notify();
            return;
        }
        if self.is_omall_managed(&entry.path, cx) {
            self.route_path(entry.path.clone(), window, cx);
            self.files.notice = Some(format!("已在标签页打开：{}", entry.name));
        } else {
            match files::open_with_system(&entry.path) {
                Ok(()) => self.files.notice = Some(format!("已用系统默认程序打开：{}", entry.name)),
                Err(e) => self.files.notice = Some(e),
            }
        }
        cx.notify();
    }


}
