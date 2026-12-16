use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Instant, SystemTime};

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::OneSoft;
use crate::assets::{self, Icon};
use crate::files::{self, DriveInfo, FileEntry, RecycleItem, SortKey};
use crate::large_text;
use crate::prefs::Prefs;
use crate::theme;

pub(crate) mod preview;
mod views;

const SIDEBAR_W: f32 = 224.0;
const ROW_HEIGHT: f32 = 32.0;
const LIST_ROW_HEIGHT: f32 = 24.0;
const ICON_CELL_W: f32 = 104.0;
const ICON_CELL_H: f32 = 100.0;
const PHOTO_CELL_W: f32 = 150.0;
const PHOTO_CELL_H: f32 = 128.0;
const COLUMN_W: f32 = 190.0;
const PREVIEW_WIDTH: f32 = 360.0;
const VP_PAD: f32 = 4.0;
const DEFAULT_ROWS: usize = 30;
const MAX_ROWS: usize = 300;
const DOUBLE_CLICK_MS: u128 = 450;
const TREE_CHILD_LIMIT: usize = 120;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    Details,
    List,
    Icons,
    Columns,
    Photos,
}

impl ViewMode {
    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Details => "详细信息",
            ViewMode::List => "列表",
            ViewMode::Icons => "图标",
            ViewMode::Columns => "分栏",
            ViewMode::Photos => "照片",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Location {
    Home,
    RecycleBin,
    Dir(PathBuf),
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

#[derive(Clone)]
pub struct PlaceItem {
    pub label: String,
    pub location: Option<PathBuf>,
    pub icon: Icon,
    pub color: Hsla,
}

#[derive(Clone)]
struct Clipboard {
    paths: Vec<PathBuf>,
    cut: bool,
}

#[derive(Clone)]
struct DeleteTarget {
    name: String,
    path: PathBuf,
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
}

struct TreeMsg {
    path: PathBuf,
    dirs: Vec<PathBuf>,
}

struct ColumnMsg {
    path: PathBuf,
    entries: Vec<FileEntry>,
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
    op_pending: Option<Receiver<Result<String, String>>>,
    op_clear_clipboard: bool,
    op_remove_shelf: Option<Vec<PathBuf>>,
    generation: u64,
    view_mode: ViewMode,
    preview_open: bool,
    preview: preview::PreviewState,
    preview_pending: Option<Receiver<preview::PreviewMsg>>,
    preview_generation: u64,
    drives: Vec<DriveInfo>,
    drives_pending: Option<Receiver<Vec<DriveInfo>>>,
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
    shelf_expanded: bool,
    shelf: Vec<PathBuf>,
    clipboard: Option<Clipboard>,
    pub rename_target: Option<PathBuf>,
    pending_select: Option<PathBuf>,
    delete_targets: Vec<DeleteTarget>,
    path_editing: bool,
    path_menu_open: bool,
    context_menu: Option<(f32, f32)>,
    root_bounds: Rc<Cell<Option<(f32, f32, f32, f32)>>>,
    viewport: Rc<Cell<Option<(f32, f32, f32, f32)>>>,
    last_viewport: Option<(f32, f32, f32, f32)>,
    last_click: Option<(usize, Instant)>,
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

pub fn favorites() -> Vec<PlaceItem> {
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
    out
}

/// 相对时间：今天 / 昨天 HH:MM、当年 M月D日、跨年 YYYY/M/D。
pub(super) fn format_relative_time(t: Option<SystemTime>) -> String {
    let Some(t) = t else {
        return "—".into();
    };
    let odt: time::OffsetDateTime = t.into();
    let now = time::OffsetDateTime::now_local().unwrap_or(odt);
    let local = odt.to_offset(now.offset());
    let diff = now.date().to_julian_day() - local.date().to_julian_day();
    if diff == 0 {
        format!("今天 {}:{:02}", local.hour(), local.minute())
    } else if diff == 1 {
        format!("昨天 {}:{:02}", local.hour(), local.minute())
    } else if local.year() == now.year() {
        format!("{}月{}日", u8::from(local.month()), local.day())
    } else {
        format!(
            "{}/{}/{}",
            local.year(),
            u8::from(local.month()),
            local.day()
        )
    }
}

fn is_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "jfif" | "tif" | "tiff"
    )
}

impl FilesState {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<OneSoft>,
        auto_start: bool,
        initial_dir: Option<PathBuf>,
    ) -> Self {
        let path_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入路径后回车"));
        let query_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索 (Ctrl+F)"));
        let rename_input = cx.new(|cx| InputState::new(window, cx).placeholder("新名称"));
        let prefs = cx.global::<Prefs>().clone();
        let location = initial_dir
            .and_then(|p| files::absolute(&p).ok())
            .filter(|p| p.is_dir())
            .map(Location::Dir)
            .unwrap_or_else(|| default_location(&prefs));
        let file_name = location.title();
        let shelf: Vec<PathBuf> = prefs.files_shelf.iter().map(PathBuf::from).collect();
        let favorites = favorites();
        let show_hidden = prefs.files_show_hidden;
        let mut state = Self {
            location: location.dir().cloned(),
            file_name,
            path_input,
            query_input,
            rename_input,
            focus: cx.focus_handle(),
            notice: None,
            tabs: vec![TabState::new(location, show_hidden)],
            active_tab: 0,
            started: false,
            pending: None,
            op_pending: None,
            op_clear_clipboard: false,
            op_remove_shelf: None,
            generation: 0,
            view_mode: ViewMode::Details,
            preview_open: true,
            preview: preview::PreviewState::default(),
            preview_pending: None,
            preview_generation: 0,
            drives: Vec::new(),
            drives_pending: None,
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
            shelf_expanded: false,
            shelf,
            clipboard: None,
            rename_target: None,
            pending_select: None,
            delete_targets: Vec::new(),
            path_editing: false,
            path_menu_open: false,
            context_menu: None,
            root_bounds: Rc::new(Cell::new(None)),
            viewport: Rc::new(Cell::new(None)),
            last_viewport: None,
            last_click: None,
        };
        state.sync_inputs(window, cx);
        state.load_drives_async();
        if auto_start {
            state.started = true;
            state.load_active_pane(true);
        }
        state
    }

    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
            || self.op_pending.is_some()
            || self.preview_pending.is_some()
            || self.drives_pending.is_some()
            || !self.tree_pending.is_empty()
            || !self.column_pending.is_empty()
    }

    fn load_drives_async(&mut self) {
        if self.drives_pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.drives_pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("onesoft-files-drives".into())
            .spawn(move || {
                let _ = tx.send(files::list_drives_detailed());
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
                .name("onesoft-files-column".into())
                .spawn(move || {
                    let mut entries =
                        files::list_dir(&path, show_hidden).unwrap_or_default();
                    entries.sort_by(|a, b| {
                        b.is_dir.cmp(&a.is_dir).then_with(|| {
                            a.name.to_lowercase().cmp(&b.name.to_lowercase())
                        })
                    });
                    entries.truncate(400);
                    let _ = tx.send(ColumnMsg {
                        path,
                        entries,
                    });
                });
        }
        None
    }

    pub fn ensure_started(&mut self) {
        if !self.started {
            self.started = true;
            self.load_active_pane(true);
        }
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
        let Some(dir) = self.active_pane().location.dir() else {
            return;
        };
        let text = dir.to_string_lossy().to_string();
        let mut prefs = cx.global::<Prefs>().clone();
        if prefs.files_last_dir.as_deref() != Some(text.as_str()) {
            prefs.files_last_dir = Some(text);
            prefs.save();
            cx.set_global(prefs);
        }
    }

    fn save_shelf(&mut self, cx: &mut App) {
        let mut prefs = cx.global::<Prefs>().clone();
        prefs.files_shelf = self
            .shelf
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        prefs.save();
        cx.set_global(prefs);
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
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("onesoft-files-list".into())
            .spawn(move || {
                let msg = match loc {
                    Location::Dir(path) => match files::list_dir(&path, true) {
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
                    },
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
            .name("onesoft-files-filter".into())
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
            .name("onesoft-files-op".into())
            .spawn(move || {
                let _ = tx.send(f());
            });
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let msg = self.pending.as_ref().map(|rx| rx.try_recv());
        match msg {
            Some(Ok(LoadMsg::Dir {
                token,
                tab,
                pane,
                raw,
            })) => {
                if token == self.generation && tab < self.tabs.len() && pane < self.tabs[tab].panes.len() {
                    self.pending = None;
                    self.tabs[tab].panes[pane].raw = raw;
                    self.tabs[tab].panes[pane].loading = false;
                    self.spawn_filter();
                    changed = true;
                }
            }
            Some(Ok(LoadMsg::Recycle {
                token,
                tab,
                pane,
                items,
            })) => {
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
                    self.spawn_filter();
                    changed = true;
                }
            }
            Some(Ok(LoadMsg::Filtered {
                token,
                tab,
                pane,
                entries,
            })) => {
                if token == self.generation && tab < self.tabs.len() && pane < self.tabs[tab].panes.len() {
                    self.pending = None;
                    let p = &mut self.tabs[tab].panes[pane];
                    let len = entries.len();
                    p.entries = entries;
                    p.loading = false;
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
            Some(Ok(LoadMsg::Error {
                token,
                tab,
                pane,
                message,
            })) => {
                if token == self.generation && tab < self.tabs.len() && pane < self.tabs[tab].panes.len() {
                    self.pending = None;
                    let p = &mut self.tabs[tab].panes[pane];
                    p.loading = false;
                    p.error = Some(message);
                    p.entries.clear();
                    p.raw = Arc::new(Vec::new());
                    p.selected.clear();
                    p.cursor = None;
                    p.anchor = None;
                    changed = true;
                }
            }
            Some(Err(TryRecvError::Empty)) => {}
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
            }
            None => {}
        }

        let op = self.op_pending.as_ref().map(|rx| rx.try_recv());
        match op {
            Some(Ok(Ok(msg))) => {
                self.op_pending = None;
                self.notice = Some(msg);
                if self.op_clear_clipboard {
                    self.clipboard = None;
                    self.op_clear_clipboard = false;
                }
                if let Some(paths) = self.op_remove_shelf.take() {
                    self.shelf.retain(|p| !paths.contains(p));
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
                self.op_clear_clipboard = false;
                self.op_remove_shelf = None;
                self.notice = Some(format!("操作失败：{e}"));
                changed = true;
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                self.op_pending = None;
            }
            None => {}
        }

        if self.poll_preview() {
            changed = true;
        }

        if let Some(rx) = self.drives_pending.take() {
            match rx.try_recv() {
                Ok(list) => {
                    self.drives = list;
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

    fn rows_per_page(&self) -> usize {
        let (_, h) = self.viewport_size();
        match self.view_mode {
            ViewMode::Details => rows_from_height(h, ROW_HEIGHT),
            ViewMode::Icons => rows_from_height(h, ICON_CELL_H),
            ViewMode::Photos => rows_from_height(h, PHOTO_CELL_H),
            ViewMode::List => rows_from_height(h, LIST_ROW_HEIGHT),
            ViewMode::Columns => rows_from_height(h, ROW_HEIGHT),
        }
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
        if matches!(location, Location::RecycleBin) {
            self.view_mode = ViewMode::Details;
        }
        let current = self.active_pane().location.clone();
        if record_history && current != location {
            let pane = self.active_pane_mut();
            pane.back.push(current);
            if pane.back.len() > 100 {
                pane.back.remove(0);
            }
            pane.forward.clear();
        }
        {
            let pane = self.active_pane_mut();
            pane.location = location;
            pane.query.clear();
        }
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
            prefs.save();
            cx.set_global(prefs);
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

    pub fn set_query(&mut self, q: String) {
        if self.active_pane().query == q {
            return;
        }
        self.active_pane_mut().query = q;
        self.active_pane_mut().top_row = 0;
        self.apply_filter();
    }

    fn set_view_mode(&mut self, mode: ViewMode) {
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
    }

    fn cycle_view_mode(&mut self) {
        let next = match self.view_mode {
            ViewMode::Details => ViewMode::List,
            ViewMode::List => ViewMode::Icons,
            ViewMode::Icons => ViewMode::Columns,
            ViewMode::Columns => ViewMode::Photos,
            ViewMode::Photos => ViewMode::Details,
        };
        self.set_view_mode(next);
    }

    fn toggle_preview(&mut self) {
        self.preview_open = !self.preview_open;
        if !self.preview_open {
            self.preview_generation += 1;
            self.preview_pending = None;
            self.preview.data = preview::PreviewData::None;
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
                let cell_w = if mode == ViewMode::Icons { ICON_CELL_W } else { PHOTO_CELL_W };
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
                let visible_cols = ((vp_w - VP_PAD * 2.0) / COLUMN_W).floor().max(1.0) as usize;
                let pane = self.active_pane_mut();
                if col < pane.h_col {
                    pane.h_col = col;
                } else if col >= pane.h_col + visible_cols {
                    pane.h_col = col + 1 - visible_cols;
                }
            }
        }
    }

    pub(super) fn row_height_for(&self, mode: ViewMode) -> f32 {
        match mode {
            ViewMode::Details | ViewMode::Columns => ROW_HEIGHT,
            ViewMode::List => LIST_ROW_HEIGHT,
            ViewMode::Icons => ICON_CELL_H,
            ViewMode::Photos => PHOTO_CELL_H,
        }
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
            ViewMode::Icons => ((vp_w - VP_PAD * 2.0) / ICON_CELL_W).floor().max(1.0) as usize,
            ViewMode::Photos => ((vp_w - VP_PAD * 2.0) / PHOTO_CELL_W).floor().max(1.0) as usize,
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
        self.spawn_op(move || {
            let p = files::create_folder(&dir, "新建文件夹")?;
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            Ok(format!("已新建文件夹：{name}"))
        });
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
        self.rename_input
            .update(cx, |st, cx| st.set_value(name, window, cx));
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
        self.spawn_op(move || {
            let p = files::rename_entry(&old, &new_name)?;
            let new_display = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            Ok(format!("已重命名：{old_name} → {new_display}"))
        });
    }

    pub fn begin_delete(&mut self) {
        let targets = self.selected_targets();
        if targets.is_empty() {
            self.notice = Some("请先选择要删除的文件或文件夹".into());
            return;
        }
        self.rename_target = None;
        self.delete_targets = targets;
    }

    pub fn cancel_delete(&mut self) {
        self.delete_targets.clear();
    }

    pub fn confirm_delete(&mut self) {
        if self.delete_targets.is_empty() {
            return;
        }
        let targets = std::mem::take(&mut self.delete_targets);
        let is_recycle = matches!(self.active_pane().location, Location::RecycleBin);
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
        self.clipboard = Some(Clipboard { paths, cut });
        self.notice = Some(if cut {
            format!("已剪切 {n} 项，按 Ctrl+V 粘贴到当前文件夹")
        } else {
            format!("已复制 {n} 项，按 Ctrl+V 粘贴到当前文件夹")
        });
    }

    fn paste(&mut self) {
        let Some(dest) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入目标文件夹再粘贴".into());
            return;
        };
        let Some(clip) = self.clipboard.clone() else {
            self.notice = Some("剪贴板为空，请先复制或剪切文件".into());
            return;
        };
        if matches!(self.active_pane().location, Location::RecycleBin) {
            return;
        }
        let paths = clip.paths.clone();
        let cut = clip.cut;
        let count = paths.len();
        self.op_clear_clipboard = cut;
        self.notice = Some(format!(
            "正在{} {count} 项…",
            if cut { "移动" } else { "复制" }
        ));
        self.spawn_op(move || {
            if cut {
                files::move_many(&paths, &dest)?;
                Ok(format!("已移动 {count} 项"))
            } else {
                files::copy_many(&paths, &dest)?;
                Ok(format!("已复制 {count} 项"))
            }
        });
    }

    fn copy_selected_path(&mut self) {
        let paths: Vec<String> = self
            .selected_entries()
            .into_iter()
            .map(|e| e.path.to_string_lossy().to_string())
            .collect();
        if paths.is_empty() {
            self.notice = Some("请先选择项目".into());
            return;
        }
        let text = paths.join("\n");
        match files::set_clipboard_text(&text) {
            Ok(()) => self.notice = Some(format!("已复制 {} 个路径", paths.len())),
            Err(e) => self.notice = Some(e),
        }
    }

    fn extract_archive_selected(&mut self) {
        let Some(entry) = self.selected_entry() else {
            self.notice = Some("请先选择一个压缩包".into());
            return;
        };
        let path = entry.path.clone();
        let name = entry.name.clone();
        let Some(dest) = rfd::FileDialog::new()
            .set_title("选择解压目标文件夹")
            .pick_folder()
        else {
            self.notice = Some("已取消解压".into());
            return;
        };
        self.notice = Some(format!("正在解压 {name} …"));
        self.spawn_op(move || {
            let sum = crate::archive::extract(&path, &dest)
                .map_err(|e| format!("解压失败：{e}"))?;
            let mut msg = format!("已解压 {} 个文件到 {}", sum.files, dest.display());
            if sum.skipped > 0 {
                msg.push_str(&format!("（跳过 {} 个特殊条目）", sum.skipped));
            }
            Ok(msg)
        });
    }

    fn add_to_shelf(&mut self, cx: &mut App) {
        let entries = self.selected_entries();
        if entries.is_empty() {
            self.notice = Some("请先选择要暂存的项目".into());
            return;
        }
        let mut added = 0;
        for e in &entries {
            if !e.is_drive && !self.shelf.contains(&e.path) {
                self.shelf.push(e.path.clone());
                added += 1;
            }
        }
        self.shelf_expanded = true;
        self.save_shelf(cx);
        self.notice = Some(if added > 0 {
            format!("已加入暂存架 {added} 项（共 {} 项）", self.shelf.len())
        } else {
            "所选项目已在暂存架中".into()
        });
    }

    fn remove_shelf_item(&mut self, path: &Path, cx: &mut App) {
        self.shelf.retain(|p| p != path);
        self.save_shelf(cx);
    }

    fn shelf_apply(&mut self, is_move: bool, cx: &mut App) {
        let Some(dest) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入目标文件夹".into());
            return;
        };
        let paths: Vec<PathBuf> = self
            .shelf
            .iter()
            .filter(|p| p.exists())
            .cloned()
            .collect();
        if paths.is_empty() {
            self.notice = Some("暂存架没有可用项目".into());
            return;
        }
        let count = paths.len();
        if is_move {
            self.op_remove_shelf = Some(paths.clone());
        }
        self.spawn_op(move || {
            if is_move {
                files::move_many(&paths, &dest)?;
                Ok(format!("已从暂存架移动 {count} 项到当前文件夹"))
            } else {
                files::copy_many(&paths, &dest)?;
                Ok(format!("已从暂存架复制 {count} 项到当前文件夹"))
            }
        });
        let _ = cx;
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
                .name("onesoft-files-tree".into())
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

    fn new_tab(&mut self, window: &mut Window, cx: &mut App) {
        let loc = self.active_pane().location.clone();
        let show_hidden = cx.global::<Prefs>().files_show_hidden;
        self.tabs.push(TabState::new(loc, show_hidden));
        self.active_tab = self.tabs.len() - 1;
        self.sync_inputs(window, cx);
        self.load_active_pane(false);
        self.refresh_preview();
    }

    fn duplicate_tab(&mut self, window: &mut Window, cx: &mut App) {
        let loc = self.active_pane().location.clone();
        let show_hidden = cx.global::<Prefs>().files_show_hidden;
        self.tabs.push(TabState::new(loc, show_hidden));
        self.active_tab = self.tabs.len() - 1;
        self.sync_inputs(window, cx);
        self.load_active_pane(true);
        self.refresh_preview();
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

impl OneSoft {
    pub(super) fn onesoft_feature_for(&self, path: &Path, cx: &App) -> Option<&'static str> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())?;
        if ext.is_empty() {
            return None;
        }
        let prefs = cx.global::<Prefs>();
        if let Some(rule) = prefs
            .assoc_rules
            .iter()
            .find(|r| r.ext.eq_ignore_ascii_case(&ext))
        {
            return match rule.feature.as_str() {
                "image" => Some("image"),
                "text" => Some("text"),
                "markdown" => Some("markdown"),
                "office" => Some("office"),
                "archive" => Some("archive"),
                "media" => Some("media"),
                "download" => Some("download"),
                _ => None,
            };
        }
        for (key, manifest) in [
            ("image", &self.manifests.image),
            ("text", &self.manifests.text),
            ("markdown", &self.manifests.markdown),
            ("office", &self.manifests.office),
            ("archive", &self.manifests.archive),
            ("media", &self.manifests.media),
            ("download", &self.manifests.download),
        ] {
            if manifest
                .file_bindings
                .iter()
                .any(|b| b.extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext)))
            {
                return Some(key);
            }
        }
        None
    }

    pub(super) fn is_onesoft_managed(&self, path: &Path, cx: &App) -> bool {
        self.onesoft_feature_for(path, cx).is_some()
    }

    /// 文件管理里双击/回车：回收站项目还原；文件夹进入；OneSoft 管理格式启动新进程窗口；其他交给系统默认程序。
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
        if self.is_onesoft_managed(&entry.path, cx) {
            match files::spawn_viewer_window(&entry.path) {
                Ok(pid) => {
                    self.files.notice = Some(format!("已在新窗口打开：{}（进程 {pid}）", entry.name))
                }
                Err(e) => self.files.notice = Some(e),
            }
        } else {
            match files::open_with_system(&entry.path) {
                Ok(()) => self.files.notice = Some(format!("已用系统默认程序打开：{}", entry.name)),
                Err(e) => self.files.notice = Some(e),
            }
        }
        cx.notify();
    }

    pub fn render_files(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let bg = theme::window_bg();
        let card = theme::card();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let soft = theme::hover_strong();

        let sidebar = self.render_files_sidebar(window, cx);
        let topbar = self.render_files_topbar(window, cx);
        let inline_bar = self.render_files_inline_bar(window, cx);

        let loc = self.files.active_pane().location.clone();
        let active_pane_idx = self.files.active_pane_index();
        let is_home = matches!(loc, Location::Home);
        let panes_area: AnyElement = if is_home {
            self.render_files_home(window, cx)
        } else {
            let pane_count = self.files.active_tab().panes.len();
            if pane_count > 1 {
                let mut els: Vec<AnyElement> = Vec::new();
                for pane_idx in 0..pane_count {
                    let active = pane_idx == active_pane_idx;
                    let pane = self.render_files_pane(pane_idx, active, window, cx);
                    els.push(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .when(pane_idx + 1 < pane_count, |d| d.border_r_1().border_color(line))
                            .child(pane)
                            .into_any_element(),
                    );
                }
                div().flex_1().min_w_0().h_full().flex().children(els).into_any_element()
            } else {
                self.render_files_pane(active_pane_idx, true, window, cx)
            }
        };

        let show_preview =
            self.files.preview_open && matches!(self.files.active_pane().location, Location::Dir(_));
        let preview_el = if show_preview {
            Some(self.render_files_preview(window, cx))
        } else {
            None
        };

        let content_row = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .child(panes_area)
            .when_some(preview_el, |d, p| d.child(p));

        let status_bar = self.render_files_status_bar();
        let path_menu = if self.files.path_menu_open {
            Some(self.render_files_path_menu(window, cx))
        } else {
            None
        };
        let context_menu = if self.files.context_menu.is_some() {
            Some(self.render_files_context_menu(cx))
        } else {
            None
        };
        let root_probe = {
            let cell = self.files.root_bounds.clone();
            canvas(
                |_, _, _| (),
                move |bounds, _, _, _| {
                    cell.set(Some((
                        bounds.origin.x.as_f32(),
                        bounds.origin.y.as_f32(),
                        bounds.size.width.as_f32(),
                        bounds.size.height.as_f32(),
                    )));
                },
            )
            .absolute()
            .left_0()
            .top_0()
            .size_full()
        };

        let _ = (card, ink, ink2, accent, soft);

        div()
            .size_full()
            .relative()
            .flex()
            .bg(bg)
            .text_color(ink)
            .font_family(theme::FONT_UI)
            .child(root_probe)
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .relative()
                    .bg(card)
                    .child(topbar)
                    .when_some(inline_bar, |d, bar| d.child(bar))
                    .child(content_row)
                    .child(status_bar)
                    .when_some(path_menu, |d, menu| d.child(menu)),
            )
            .when_some(context_menu, |d, menu| d.child(menu))
            .into_any_element()
    }

    fn render_files_sidebar(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bg = theme::window_bg();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let danger = theme::danger();

        let current_loc = self.files.active_pane().location.clone();
        let favorites = self.files.favorites.clone();
        let favorites_collapsed = self.files.favorites_collapsed;
        let drives = self.files.drives.clone();
        let network_drives: Vec<DriveInfo> = drives.iter().filter(|d| d.kind.is_network()).cloned().collect();
        let local_drives: Vec<DriveInfo> = drives.iter().filter(|d| !d.kind.is_network()).cloned().collect();
        let expanded = self.files.expanded.clone();
        let tree_children = self.files.tree_children.clone();
        let profile = home_dir();
        let profile_name = profile
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "用户".into());
        let shelf = self.files.shelf.clone();
        let shelf_expanded = self.files.shelf_expanded;
        let tabs: Vec<(String, bool)> = self
            .files
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| (t.active().location.title(), i == self.files.active_tab))
            .collect();
        let has_back = self.files.has_back();
        let has_forward = self.files.has_forward();

        // ---- 顶部导航区（类似 Arke 侧栏顶栏）----
        let nav_btn = |id: &'static str, icon: Icon, enabled: bool| {
            div()
                .id(id)
                .w(px(26.))
                .h(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .when(!enabled, |d| d.opacity(0.35))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(icon, 14., ink2))
        };
        let header = div()
            .h(px(36.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(1.))
            .px(px(8.))
            .child(assets::icon(Icon::Brand, 18., accent))
            .child(div().w(px(4.)))
            .child(nav_btn("files-back", Icon::Prev, has_back).on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    this.files.last_click = None;
                    this.files.go_back(window, cx);
                    cx.notify();
                },
            )))
            .child(nav_btn("files-forward", Icon::Next, has_forward).on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    this.files.last_click = None;
                    this.files.go_forward(window, cx);
                    cx.notify();
                },
            )))
            .child(nav_btn("files-refresh", Icon::Refresh, true).on_click(cx.listener(
                |this, _: &ClickEvent, _window, cx| {
                    this.files.refresh();
                    cx.notify();
                },
            )))
            .child(nav_btn("files-edit-path", Icon::Edit, true).on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    this.files.begin_path_edit(window, cx);
                    cx.notify();
                },
            )));

        // ---- 侧栏内容 ----
        let mut rows: Vec<AnyElement> = Vec::new();

        // 主页
        let home_active = matches!(current_loc, Location::Home);
        rows.push(
            div()
                .id("files-side-home")
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .px(px(10.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(home_active, |d| d.bg(soft))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(Icon::Home, 16., accent))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child("主页"),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.files.open_home(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        rows.push(div().h(px(1.)).bg(line).mx(px(4.)).into_any_element());

        // 收藏夹
        let mut fav_header_children: Vec<AnyElement> = vec![
            assets::icon(Icon::Pin, 13., ink2).into_any_element(),
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child("收藏夹")
                .into_any_element(),
        ];
        let _ = &mut fav_header_children;
        rows.push(
            div()
                .id("files-fav-header")
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(26.))
                .px(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(move |s| s.bg(soft))
                .children(fav_header_children)
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.favorites_collapsed = !this.files.favorites_collapsed;
                    cx.notify();
                }))
                .into_any_element(),
        );
        if !favorites_collapsed {
            let mut tiles: Vec<AnyElement> = Vec::new();
            for (i, fav) in favorites.iter().enumerate() {
                let is_sel = fav.location.as_ref().is_some_and(|p| current_loc.dir() == Some(p))
                    || fav
                        .location
                        .as_ref()
                        .is_some_and(|p| current_loc.dir().is_some_and(|cur| cur == p));
                let loc = fav.location.clone();
                let color = fav.color;
                tiles.push(
                    div()
                        .id(SharedString::from(format!("files-fav-{i}")))
                        .w(px(64.))
                        .h(px(60.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(4.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        .when(is_sel, |d| d.bg(theme::card()).border_1().border_color(line))
                        .hover(move |s| s.bg(bg))
                        .child(assets::icon(fav.icon, 22., color))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(if is_sel { ink } else { ink2 })
                                .child(fav.label.clone()),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            if let Some(p) = &loc {
                                this.files.open_dir(p.clone(), window, cx);
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .px(px(8.))
                    .pb(px(4.))
                    .children(tiles)
                    .into_any_element(),
            );
        }

        // 回收站
        let recycle_active = matches!(current_loc, Location::RecycleBin);
        rows.push(
            div()
                .id("files-side-recycle")
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .px(px(10.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(recycle_active, |d| d.bg(soft))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(Icon::Trash, 16., if recycle_active { danger } else { ink2 }))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(ink)
                        .child("回收站"),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.files.open_recycle_bin(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );

        // 暂存架
        rows.push(
            div()
                .id("files-side-shelf")
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .px(px(10.))
                .rounded(px(7.))
                .cursor_pointer()
                .hover(move |s| s.bg(soft))
                .child(assets::icon(Icon::Shelf, 15., ink2))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(ink)
                        .child(format!("暂存架{}", if shelf.is_empty() { String::new() } else { format!(" ({})", shelf.len()) })),
                )
                .child(assets::icon(
                    if shelf_expanded { Icon::ChevronDown } else { Icon::ChevronRight },
                    12.,
                    ink2,
                ))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.shelf_expanded = !this.files.shelf_expanded;
                    if this.files.shelf_expanded {
                        let existing: Vec<PathBuf> = this
                            .files
                            .shelf
                            .iter()
                            .filter(|p| p.exists())
                            .cloned()
                            .collect();
                        this.files.shelf = existing;
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );
        if shelf_expanded {
            let mut shelf_items: Vec<AnyElement> = Vec::new();
            if shelf.is_empty() {
                shelf_items.push(
                    div()
                        .px(px(12.))
                        .py(px(3.))
                        .text_size(px(11.))
                        .text_color(ink2)
                        .child("选中文件后按 Ctrl+Shift+A 加入暂存架")
                        .into_any_element(),
                );
            } else {
                for (i, p) in shelf.iter().enumerate() {
                    let path_rm = p.clone();
                    let label = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.to_string_lossy().to_string());
                    let missing = !p.exists();
                    shelf_items.push(
                        div()
                            .id(SharedString::from(format!("files-shelf-item-{i}")))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .h(px(26.))
                            .pl(px(12.))
                            .pr(px(4.))
                            .rounded(px(6.))
                            .hover(move |s| s.bg(soft))
                            .child(assets::icon(Icon::File, 13., if missing { ink2.opacity(0.5) } else { ink2 }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .text_color(if missing { ink2 } else { ink })
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(label),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("files-shelf-rm-{i}")))
                                    .w(px(18.))
                                    .h(px(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .text_size(px(12.))
                                    .text_color(ink2)
                                    .hover(move |s| s.bg(soft).text_color(ink))
                                    .child("×")
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                        this.files.remove_shelf_item(&path_rm, cx);
                                        cx.notify();
                                    })),
                            )
                            .into_any_element(),
                    );
                }
                shelf_items.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(10.))
                        .py(px(4.))
                        .child(
                            div()
                                .id("files-shelf-copy")
                                .flex()
                                .items_center()
                                .h(px(24.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .bg(soft)
                                .text_size(px(11.))
                                .text_color(ink)
                                .hover(move |s| s.bg(soft))
                                .child("复制到此处")
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.files.shelf_apply(false, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("files-shelf-move")
                                .flex()
                                .items_center()
                                .h(px(24.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .bg(soft)
                                .text_size(px(11.))
                                .text_color(ink)
                                .hover(move |s| s.bg(soft))
                                .child("移动到此处")
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.files.shelf_apply(true, cx);
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
            }
            rows.push(div().flex().flex_col().gap(px(1.)).children(shelf_items).into_any_element());
        }
        rows.push(div().h(px(1.)).bg(line).mx(px(4.)).into_any_element());

        // 此电脑
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(6.))
                .child(assets::icon(Icon::Drive, 13., ink2))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child("此电脑"),
                )
                .into_any_element(),
        );
        if let Some(home) = profile {
            let is_expanded = expanded.contains(&home);
            let is_sel = current_loc.dir() == Some(&home);
            let home_key = home.clone();
            rows.push(
                div()
                    .id("files-side-profile")
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .h(px(28.))
                    .pr(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(soft))
                    .hover(move |s| s.bg(soft))
                    .child(
                        div()
                            .id("files-side-profile-toggle")
                            .w(px(18.))
                            .h(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(assets::icon(
                                if is_expanded { Icon::ChevronDown } else { Icon::ChevronRight },
                                11.,
                                ink2,
                            ))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.files.toggle_tree(&home_key);
                                cx.stop_propagation();
                                cx.notify();
                            })),
                    )
                    .child(assets::icon(Icon::User, 14., accent))
                    .child(div().w(px(4.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.5))
                            .text_color(ink)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(profile_name.clone()),
                    )
                    .on_click(cx.listener({
                        let home_click = home.clone();
                        move |this, _: &ClickEvent, window, cx| {
                            this.files.open_dir(home_click.clone(), window, cx);
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
            if is_expanded {
                if let Some(children) = tree_children.get(&home) {
                    for (ci, child) in children.iter().enumerate() {
                        let p = child.clone();
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        let sel = current_loc.dir() == Some(&p);
                        rows.push(
                            div()
                                .id(SharedString::from(format!("files-tree-home-{ci}")))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .h(px(26.))
                                .pl(px(28.))
                                .pr(px(6.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .when(sel, |d| d.bg(soft))
                                .hover(move |s| s.bg(soft))
                                .child(assets::icon(Icon::Files, 13., theme::hex(0xd4a72c)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12.))
                                        .text_color(ink)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(name),
                                )
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.files.open_dir(p.clone(), window, cx);
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                    }
                } else {
                    rows.push(
                        div()
                            .h(px(26.))
                            .pl(px(28.))
                            .flex()
                            .items_center()
                            .text_size(px(11.))
                            .text_color(ink2)
                            .child("正在加载…")
                            .into_any_element(),
                    );
                }
            }
        }

        // 驱动器行（带容量条）
        let drive_rows = |drives: &[DriveInfo], prefix: &'static str| -> Vec<AnyElement> {
            drives
                .iter()
                .enumerate()
                .map(|(di, d)| {
                    let is_sel = current_loc.dir() == Some(&d.root);
                    let root = d.root.clone();
                    let is_expanded = expanded.contains(&d.root);
                    let ratio = d.used_ratio();
                    let name = d.display_name();
                    let free = d.free_label();
                    let bar_color = if ratio >= 0.9 { danger } else { accent };
                    let children = tree_children.get(&d.root).cloned().unwrap_or_default();
                    let children_loaded = tree_children.contains_key(&d.root);
                    let mut col: Vec<AnyElement> = Vec::new();
                    col.push(
                        div()
                            .id(SharedString::from(format!("files-drive-row-{prefix}-{di}")))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .h(px(40.))
                            .pr(px(6.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .when(is_sel, |d| d.bg(soft))
                            .hover(move |s| s.bg(soft))
                            .child(
                                div()
                                    .id(SharedString::from(format!("files-drive-toggle-{prefix}-{di}")))
                                    .w(px(18.))
                                    .h(px(30.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(assets::icon(
                                        if is_expanded { Icon::ChevronDown } else { Icon::ChevronRight },
                                        11.,
                                        ink2,
                                    ))
                                    .on_click(cx.listener({
                                        let key = d.root.clone();
                                        move |this, _: &ClickEvent, _window, cx| {
                                            this.files.toggle_tree(&key);
                                            cx.stop_propagation();
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(assets::icon(Icon::Drive, 15., ink2))
                            .child(div().w(px(6.)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(12.))
                                                    .text_color(ink)
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .whitespace_nowrap()
                                                    .child(name),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(ink2)
                                                    .flex_shrink_0()
                                                    .child(free),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(112.))
                                            .h(px(3.))
                                            .rounded_full()
                                            .bg(line)
                                            .child(
                                                div()
                                                    .w(px((112.0 * ratio).max(1.0)))
                                                    .h_full()
                                                    .rounded_full()
                                                    .bg(bar_color),
                                            ),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.files.open_dir(root.clone(), window, cx);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    if is_expanded {
                        if !children_loaded {
                            col.push(
                                div()
                                    .h(px(26.))
                                    .pl(px(28.))
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.))
                                    .text_color(ink2)
                                    .child("正在加载…")
                                    .into_any_element(),
                            );
                        }
                        for (ci, child) in children.iter().enumerate() {
                            let p = child.clone();
                            let cname = p
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            let sel = current_loc.dir() == Some(&p);
                            col.push(
                                div()
                                    .id(SharedString::from(format!("files-tree-drive-{prefix}-{di}-{ci}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .h(px(26.))
                                    .pl(px(28.))
                                    .pr(px(6.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .when(sel, |d| d.bg(soft))
                                    .hover(move |s| s.bg(soft))
                                    .child(assets::icon(Icon::Files, 13., theme::hex(0xd4a72c)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.))
                                            .text_color(ink)
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .whitespace_nowrap()
                                            .child(cname),
                                    )
                                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        this.files.open_dir(p.clone(), window, cx);
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            );
                        }
                    }
                    div().flex().flex_col().children(col).into_any_element()
                })
                .collect()
        };
        rows.extend(drive_rows(&local_drives, "local"));

        rows.push(div().h(px(1.)).bg(line).mx(px(4.)).into_any_element());
        // 网络
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(6.))
                .child(assets::icon(Icon::Network, 13., ink2))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child("网络"),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .id("files-side-net-add")
                        .w(px(20.))
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Plus, 12., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.notice = Some(
                                "在地址栏输入网络共享路径（如 \\\\server\\share）并回车打开".into(),
                            );
                            this.files.begin_path_edit(window, cx);
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        if network_drives.is_empty() {
            rows.push(
                div()
                    .px(px(10.))
                    .pb(px(4.))
                    .text_size(px(11.))
                    .text_color(ink2)
                    .child("暂无映射的网络驱动器")
                    .into_any_element(),
            );
        } else {
            rows.extend(drive_rows(&network_drives, "net"));
        }

        rows.push(div().h(px(1.)).bg(line).mx(px(4.)).into_any_element());

        // 标签页
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .h(px(26.))
                .px(px(6.))
                .child(assets::icon(Icon::Tabs, 13., ink2))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child("标签页"),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .id("files-new-tab")
                        .w(px(22.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Plus, 13., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.new_tab(window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id("files-duplicate-tab")
                        .w(px(22.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Copy, 13., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.duplicate_tab(window, cx);
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        for (ti, (title, active)) in tabs.into_iter().enumerate() {
            rows.push(
                div()
                    .id(SharedString::from(format!("files-tab-{ti}")))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(32.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(soft))
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Files, 14., theme::hex(0xd4a72c)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                            .text_color(ink)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(title),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("files-tab-close-{ti}")))
                            .w(px(18.))
                            .h(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(ink2)
                            .hover(move |s| s.bg(soft).text_color(ink))
                            .child("×")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.files.close_tab(ti, window, cx);
                                cx.stop_propagation();
                                cx.notify();
                            })),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.switch_tab(ti, window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        // 侧栏滚动 + 底部设置按钮
        div()
            .w(px(SIDEBAR_W))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(bg)
            .border_r_1()
            .border_color(line)
            .child(header)
            .child(
                div()
                    .id("files-sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .px(px(6.))
                    .pb(px(8.))
                    .children(rows),
            )
            .child(
                div()
                    .h(px(1.))
                    .bg(line),
            )
            .child(
                div()
                    .id("files-side-download")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(36.))
                    .px(px(14.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Download, 15., ink2))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(ink)
                            .child("文件下载"),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.menu_open = false;
                        this.active = crate::app::Tab::Download;
                        this.download.refresh();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("files-side-settings")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(38.))
                    .px(px(14.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Settings, 15., ink2))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(ink)
                            .child("设置"),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_settings(window, cx, crate::settings::SettingsTab::Layout);
                    })),
            )
            .into_any_element()
    }

    fn render_files_topbar(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = theme::card();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let layer = theme::layer();

        let loc = self.files.active_pane().location.clone();
        let can_up = !matches!(loc, Location::Home);
        let path_editing = self.files.path_editing;
        let segments = self.files.path_segments();
        let view_mode = self.files.view_mode;
        let preview_open = self.files.preview_open;
        let split = self.files.has_split();
        let is_recycle = matches!(loc, Location::RecycleBin);
        let selected_count = self.files.selected_count();
        let sort = self.files.sort();
        let asc = self.files.active_pane().asc;
        let has_clipboard = self.files.clipboard.is_some();
        let query_input = self.files.query_input.clone();
        let path_input = self.files.path_input.clone();

        let tool_btn = |id: SharedString, icon: Icon, active: bool, enabled: bool, danger: bool| {
            let fg = if !enabled {
                ink2.opacity(0.35)
            } else if danger {
                theme::danger()
            } else if active {
                accent
            } else {
                ink2
            };
            div()
                .id(id)
                .w(px(28.))
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .when(active, |d| d.bg(accent.opacity(0.14)))
                .when(!enabled, |d| d.opacity(0.45))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(icon, 15., fg))
        };

        // 路径栏
        let path_bar: AnyElement = if path_editing {
            div()
                .flex_1()
                .min_w_0()
                .h(px(30.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .bg(layer)
                .border_1()
                .border_color(line)
                .px(px(8.))
                .child(
                    Input::new(&path_input)
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .h(px(26.))
                        .px(px(2.))
                        .text_size(px(12.5)),
                )
                .into_any_element()
        } else {
            let mut crumbs: Vec<AnyElement> = Vec::new();
            crumbs.push(assets::icon(Icon::ChevronRight, 11., ink2).into_any_element());
            let n = segments.len();
            for (si, (label, seg_loc)) in segments.into_iter().enumerate() {
                let is_last = si + 1 == n;
                let loc_click = seg_loc.clone();
                crumbs.push(
                    div()
                        .id(SharedString::from(format!("files-crumb-{si}")))
                        .h(px(24.))
                        .px(px(5.))
                        .flex()
                        .items_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .when(is_last, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .text_color(if is_last { ink } else { ink2 })
                        .hover(move |s| s.bg(soft))
                        .child(label)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.files.navigate_location(loc_click.clone(), true, window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                crumbs.push(assets::icon(Icon::ChevronRight, 10., ink2.opacity(0.8)).into_any_element());
            }
            div()
                .id("files-path-bar")
                .flex_1()
                .min_w_0()
                .h(px(30.))
                .flex()
                .items_center()
                .gap(px(1.))
                .rounded(px(7.))
                .bg(layer)
                .px(px(4.))
                .overflow_hidden()
                .children(crumbs)
                .child(div().flex_1())
                .child(
                    div()
                        .id("files-path-menu-btn")
                        .w(px(22.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::ChevronDown, 12., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.path_menu_open = !this.files.path_menu_open;
                            cx.notify();
                        })),
                )
                .into_any_element()
        };

        // 搜索框
        let search_box = div()
            .w(px(196.))
            .flex_shrink_0()
            .h(px(30.))
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(8.))
            .rounded(px(7.))
            .bg(layer)
            .border_1()
            .border_color(line)
            .child(assets::icon(Icon::Search, 13., ink2))
            .child(
                Input::new(&query_input)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h(px(26.))
                    .text_size(px(12.)),
            );

        // 所选动作 / 文件夹动作
        let mut actions: Vec<AnyElement> = Vec::new();
        if selected_count > 0 {
            actions.push(
                tool_btn(
                    "files-act-open".into(),
                    if is_recycle { Icon::Up } else { Icon::ArrowRight },
                    false,
                    true,
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    if matches!(this.files.active_pane().location, Location::RecycleBin) {
                        if let Some(entry) = this.files.selected_entry() {
                            this.files.restore_recycle_entry(&entry);
                        }
                    } else if let Some(entry) = this.files.selected_entry() {
                        this.open_files_entry(&entry, window, cx);
                    }
                    cx.notify();
                }))
                .into_any_element(),
            );
            if !is_recycle {
                actions.push(
                    tool_btn("files-act-cut".into(), Icon::Cut, false, true, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.copy_selection(true);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                actions.push(
                    tool_btn("files-act-copy".into(), Icon::Copy, false, true, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.copy_selection(false);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                actions.push(
                    tool_btn("files-act-rename".into(), Icon::Edit, false, true, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.begin_rename(window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            actions.push(
                tool_btn("files-act-delete".into(), Icon::Trash, false, true, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.begin_delete();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else if !is_recycle {
            actions.push(
                tool_btn("files-act-paste".into(), Icon::Paste, false, has_clipboard, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.paste();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            actions.push(
                tool_btn("files-act-newfolder".into(), Icon::Plus, false, true, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.new_folder();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else {
            actions.push(
                tool_btn("files-act-refresh-recycle".into(), Icon::Refresh, false, true, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.refresh();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        // 视图切换
        let mut view_buttons: Vec<AnyElement> = Vec::new();
        for (mode, icon, id) in [
            (ViewMode::Details, Icon::ViewDetails, "files-view-details"),
            (ViewMode::List, Icon::ViewList, "files-view-list"),
            (ViewMode::Icons, Icon::ViewIcons, "files-view-icons"),
            (ViewMode::Columns, Icon::ViewColumns, "files-view-columns"),
            (ViewMode::Photos, Icon::ViewPhotos, "files-view-photos"),
        ] {
            let active = view_mode == mode;
            view_buttons.push(
                div()
                    .id(id)
                    .w(px(26.))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(card).border_1().border_color(line))
                    .when(!active, |d| d.hover(move |s| s.bg(soft)))
                    .child(assets::icon(icon, 14., if active { ink } else { ink2 }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.files.set_view_mode(mode);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let view_switcher = div()
            .flex()
            .items_center()
            .gap(px(1.))
            .h(px(28.))
            .px(px(2.))
            .rounded(px(7.))
            .bg(layer)
            .children(view_buttons)
            .child(
                div()
                    .id("files-view-more")
                    .w(px(20.))
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::ChevronDown, 11., ink2))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.cycle_view_mode();
                        cx.notify();
                    })),
            );

        let sort_btn = div()
            .flex()
            .items_center()
            .gap(px(1.))
            .child(
                tool_btn("files-sort".into(), Icon::Sort, false, true, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.toggle_sort_direction();
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("files-sort-next")
                    .w(px(16.))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .rounded(px(5.))
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::ChevronDown, 10., ink2))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let next = match sort {
                            SortKey::Name => SortKey::Modified,
                            SortKey::Modified => SortKey::Kind,
                            SortKey::Kind => SortKey::Size,
                            SortKey::Size => SortKey::Name,
                        };
                        this.files.set_sort(next);
                        cx.notify();
                    })),
            )
            .child(
                div().w(px(1.)).h(px(18.)).bg(line),
            );

        let preview_btn = tool_btn("files-preview".into(), Icon::PreviewPane, preview_open, true, false)
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.files.toggle_preview();
                cx.notify();
            }));
        let split_btn = tool_btn("files-split".into(), Icon::SplitPane, split, true, false)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.files.toggle_split(window, cx);
                cx.notify();
            }));

        let up_btn = tool_btn("files-up".into(), Icon::Up, false, can_up, false)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.files.last_click = None;
                this.files.go_up(window, cx);
                cx.notify();
            }));

        let _ = asc;

        div()
            .h(px(44.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(10.))
            .bg(card)
            .border_b_1()
            .border_color(line)
            .child(up_btn)
            .child(path_bar)
            .child(search_box)
            .child(div().w(px(4.)))
            .children(actions)
            .child(div().w(px(1.)).h(px(18.)).bg(line))
            .child(sort_btn)
            .child(view_switcher)
            .child(div().w(px(1.)).h(px(18.)).bg(line))
            .child(preview_btn)
            .child(split_btn)
            .into_any_element()
    }

    fn render_files_inline_bar(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let card = theme::card();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let accent = theme::accent();
        let danger = theme::danger();
        let rename_active = self.files.rename_target.is_some();
        if rename_active {
            return Some(
                div()
                    .h(px(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .bg(card)
                    .border_b_1()
                    .border_color(line)
                    .child(div().text_size(px(12.)).text_color(ink2).child("重命名为"))
                    .child(
                        div().w(px(260.)).child(
                            Input::new(&self.files.rename_input)
                                .appearance(false)
                                .bordered(true)
                                .w_full()
                                .h(px(28.))
                                .px(px(8.))
                                .text_size(px(12.)),
                        ),
                    )
                    .child(
                        div()
                            .id("files-rename-ok")
                            .h(px(28.))
                            .px(px(11.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .bg(accent.opacity(0.16))
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(accent)
                            .child("确定")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.confirm_rename(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("files-rename-cancel")
                            .h(px(28.))
                            .px(px(11.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .bg(soft)
                            .text_size(px(12.))
                            .text_color(ink2)
                            .child("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.cancel_rename();
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        if !self.files.delete_targets.is_empty() {
            let targets = &self.files.delete_targets;
            let is_recycle = matches!(self.files.active_pane().location, Location::RecycleBin);
            let msg = if targets.len() == 1 {
                if is_recycle {
                    format!("确定永久删除「{}」？此操作不可恢复", targets[0].name)
                } else {
                    format!("确定将「{}」移入回收站？", targets[0].name)
                }
            } else if is_recycle {
                format!("确定永久删除所选的 {} 项？此操作不可恢复", targets.len())
            } else {
                format!("确定将所选的 {} 项移入回收站？", targets.len())
            };
            return Some(
                div()
                    .h(px(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(12.))
                    .bg(danger.opacity(0.08))
                    .border_b_1()
                    .border_color(line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(ink)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(msg),
                    )
                    .child(
                        div()
                            .id("files-delete-ok")
                            .h(px(28.))
                            .px(px(11.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .bg(danger.opacity(0.16))
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(danger)
                            .child(if is_recycle { "永久删除" } else { "移入回收站" })
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.confirm_delete();
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("files-delete-cancel")
                            .h(px(28.))
                            .px(px(11.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .bg(soft)
                            .text_size(px(12.))
                            .text_color(ink2)
                            .child("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.cancel_delete();
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        None
    }

    fn render_files_status_bar(&self) -> AnyElement {
        let card = theme::card();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let pane = self.files.active_pane();
        let mut parts: Vec<String> = Vec::new();
        match &pane.location {
            Location::Home => parts.push("主页".into()),
            Location::RecycleBin => {
                parts.push(format!("回收站 · {} 个项目", pane.entries.len()));
            }
            Location::Dir(_) => {
                parts.push(format!("{} 个项目", pane.entries.len()));
                if !pane.show_hidden {
                    let hidden = pane.raw.iter().filter(|e| e.hidden).count();
                    if hidden > 0 {
                        parts.push(format!("另有 {hidden} 个隐藏项 (Ctrl+H 显示)"));
                    }
                }
            }
        }
        let selected = self.files.selected_entries();
        if !selected.is_empty() {
            let size: u64 = selected.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
            let mut line_text = format!("已选择 {} 个", selected.len());
            if size > 0 {
                line_text.push_str(&format!(" · {}", large_text::format_size(size)));
            }
            if selected.len() == 1 {
                let e = &selected[0];
                if let Some(m) = e.modified {
                    line_text.push_str(&format!(" · 修改于 {}", format_relative_time(Some(m))));
                }
                if let Some(c) = e.created {
                    line_text.push_str(&format!(" · 创建于 {}", format_relative_time(Some(c))));
                }
            }
            parts.push(line_text);
        }
        let notice = self.files.notice.clone();
        div()
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(14.))
            .px(px(14.))
            .bg(card)
            .border_t_1()
            .border_color(line)
            .children(parts.into_iter().map(|p| {
                div()
                    .text_size(px(11.5))
                    .text_color(ink2)
                    .whitespace_nowrap()
                    .child(p)
                    .into_any_element()
            }))
            .when_some(notice, |d, n| {
                d.child(div().flex_1()).child(
                    div()
                        .text_size(px(11.5))
                        .text_color(accent)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(n),
                )
            })
            .into_any_element()
    }

    fn render_files_context_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let card = theme::panel_bg();
        let ink = theme::ink();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let danger = theme::danger();
        let (mx, my) = self.files.context_menu.unwrap_or((16.0, 16.0));
        let entries = self.files.selected_entries();
        let single = if entries.len() == 1 {
            entries.first().cloned()
        } else {
            None
        };
        let is_recycle = matches!(self.files.active_pane().location, Location::RecycleBin);
        let feature = single
            .as_ref()
            .filter(|e| !e.is_dir)
            .and_then(|e| self.onesoft_feature_for(&e.path, cx));

        let item = |id: &'static str, label: String, is_danger: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .px(px(9.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(if is_danger { danger } else { ink })
                .hover(move |s| s.bg(soft))
                .child(label)
        };
        let separator = || div().h(px(1.)).bg(line).my(px(3.)).into_any_element();

        let mut rows: Vec<AnyElement> = Vec::new();
        if is_recycle {
            if let Some(entry) = &single {
                let e = entry.clone();
                rows.push(
                    item("files-ctx-recycle-restore", "还原".into(), false)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.restore_recycle_entry(&e);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                item("files-ctx-recycle-delete", "永久删除".into(), true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.begin_delete();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else {
            if let Some(entry) = &single {
                if entry.is_dir {
                    let e = entry.clone();
                    rows.push(
                        item("files-ctx-open-dir", "打开文件夹".into(), false)
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.files.context_menu = None;
                                this.files.open_dir(e.path.clone(), window, cx);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    rows.push(separator());
                } else {
                    if let Some(feat) = feature {
                        let label = match feat {
                            "image" | "office" => "使用 OneSoft 查看",
                            "text" | "markdown" => "使用 OneSoft 编辑",
                            "media" => "使用 OneSoft 播放",
                            "download" => "使用 OneSoft 下载",
                            _ => "使用 OneSoft 打开",
                        };
                        let e = entry.clone();
                        rows.push(
                            item("files-ctx-onesoft-open", label.into(), false)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.files.context_menu = None;
                                    match crate::files::spawn_viewer_window(&e.path) {
                                        Ok(pid) => {
                                            this.files.notice = Some(format!(
                                                "已使用 OneSoft 打开：{}（进程 {pid}）",
                                                e.name
                                            ))
                                        }
                                        Err(err) => this.files.notice = Some(err),
                                    }
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                        if feat == "archive" {
                            rows.push(
                                item("files-ctx-onesoft-extract", "使用 OneSoft 解压…".into(), false)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.files.context_menu = None;
                                        this.files.extract_archive_selected();
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            );
                        }
                    }
                    let e = entry.clone();
                    rows.push(
                        item("files-ctx-system-open", "用系统默认程序打开".into(), false)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.files.context_menu = None;
                                match crate::files::open_with_system(&e.path) {
                                    Ok(()) => {
                                        this.files.notice = Some(format!(
                                            "已用系统默认程序打开：{}",
                                            e.name
                                        ))
                                    }
                                    Err(err) => this.files.notice = Some(err),
                                }
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    rows.push(separator());
                }
            }
            let n = entries.len();
            rows.push(
                item(
                    "files-ctx-copy",
                    if n > 1 { format!("复制所选 {n} 项") } else { "复制".into() },
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.context_menu = None;
                    this.files.copy_selection(false);
                    cx.notify();
                }))
                .into_any_element(),
            );
            rows.push(
                item(
                    "files-ctx-cut",
                    if n > 1 { format!("剪切所选 {n} 项") } else { "剪切".into() },
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.context_menu = None;
                    this.files.copy_selection(true);
                    cx.notify();
                }))
                .into_any_element(),
            );
            if single.is_some() {
                rows.push(
                    item("files-ctx-rename", "重命名".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.context_menu = None;
                            this.files.begin_rename(window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                item("files-ctx-delete", "删除到回收站".into(), true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.begin_delete();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(separator());
            rows.push(
                item("files-ctx-copy-path", "复制路径".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.copy_selected_path();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(
                item("files-ctx-shelf", "加入暂存架".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.add_to_shelf(cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        div()
            .id("files-ctx-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.files.context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("files-ctx-menu")
                    .absolute()
                    .left(px(mx))
                    .top(px(my))
                    .w(px(224.))
                    .max_h(px(440.))
                    .overflow_y_scroll()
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

    fn render_files_path_menu(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = theme::card();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let mut items: Vec<(String, Location)> = Vec::new();
        for fav in &self.files.favorites {
            if let Some(p) = &fav.location {
                items.push((fav.label.clone(), Location::Dir(p.clone())));
            }
        }
        for d in &self.files.drives {
            items.push((d.display_name(), Location::Dir(d.root.clone())));
        }
        for loc in self.files.active_pane().back.iter().rev().take(8) {
            items.push((loc.title(), loc.clone()));
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, (label, loc)) in items.into_iter().enumerate() {
            rows.push(
                div()
                    .id(SharedString::from(format!("files-path-menu-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(ink)
                    .hover(move |s| s.bg(soft))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.navigate_location(loc.clone(), true, window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        div()
            .absolute()
            .top(px(42.))
            .left(px(56.))
            .w(px(280.))
            .max_h(px(380.))
            .id("files-path-menu")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(1.))
            .p(px(6.))
            .rounded(px(9.))
            .bg(card)
            .border_1()
            .border_color(line)
            .children(rows)
            .child(
                div()
                    .px(px(8.))
                    .pt(px(4.))
                    .text_size(px(10.5))
                    .text_color(ink2)
                    .child("收藏夹 · 此电脑 · 最近浏览"),
            )
            .into_any_element()
    }
}
