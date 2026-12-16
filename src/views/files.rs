use std::cell::Cell;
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
use crate::files::{self, FileEntry, SortKey};
use crate::large_text;
use crate::prefs::Prefs;
use crate::theme;

const ROW_HEIGHT: f32 = 28.0;
const VP_PAD: f32 = 4.0;
const DEFAULT_ROWS: usize = 30;
const MAX_ROWS: usize = 300;
const DOUBLE_CLICK_MS: u128 = 450;

#[derive(Clone)]
pub struct PlaceItem {
    pub label: String,
    pub location: Option<PathBuf>,
    pub icon: Icon,
}

enum LoadMsg {
    Raw {
        token: u64,
        raw: Arc<Vec<FileEntry>>,
    },
    Filtered {
        token: u64,
        entries: Vec<FileEntry>,
    },
    Error {
        token: u64,
        message: String,
    },
}

pub struct FilesState {
    pub location: Option<PathBuf>,
    pub file_name: String,
    pub path_input: Entity<InputState>,
    pub query_input: Entity<InputState>,
    pub rename_input: Entity<InputState>,
    pub focus: FocusHandle,
    pub entries: Vec<FileEntry>,
    raw: Arc<Vec<FileEntry>>,
    started: bool,
    pending: Option<Receiver<LoadMsg>>,
    op_pending: Option<Receiver<Result<String, String>>>,
    generation: u64,
    pub loading: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub selected: Option<usize>,
    pub sort: SortKey,
    pub asc: bool,
    pub show_hidden: bool,
    pub query: String,
    back: Vec<Option<PathBuf>>,
    forward: Vec<Option<PathBuf>>,
    pub rename_target: Option<PathBuf>,
    pub delete_target: Option<FileEntry>,
    top_row: usize,
    scroll_accum: f32,
    viewport: Rc<Cell<Option<(f32, f32, f32, f32)>>>,
    last_viewport: Option<(f32, f32, f32, f32)>,
    last_click: Option<(usize, Instant)>,
    pub places: Vec<PlaceItem>,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
}

fn default_dir(prefs: &Prefs) -> Option<PathBuf> {
    prefs
        .files_last_dir
        .as_ref()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(home_dir)
}

fn location_title(location: &Option<PathBuf>) -> String {
    match location {
        Some(p) => p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| p.to_string_lossy().to_string()),
        None => "此电脑".into(),
    }
}

fn quick_places() -> Vec<PlaceItem> {
    let mut places = vec![PlaceItem {
        label: "此电脑".into(),
        location: None,
        icon: Icon::Files,
    }];
    let Some(profile) = home_dir() else {
        return places;
    };
    let add = |places: &mut Vec<PlaceItem>, label: &str, names: &[&str], icon: Icon| {
        if let Some(dir) = names
            .iter()
            .map(|n| profile.join(n))
            .find(|p| p.is_dir())
        {
            places.push(PlaceItem {
                label: label.to_string(),
                location: Some(dir),
                icon,
            });
        }
    };
    add(&mut places, "主文件夹", &["."], Icon::Files);
    add(&mut places, "桌面", &["Desktop", "桌面"], Icon::Files);
    add(
        &mut places,
        "下载",
        &["Downloads", "下载"],
        Icon::Download,
    );
    add(
        &mut places,
        "文档",
        &["Documents", "文档"],
        Icon::Text,
    );
    add(
        &mut places,
        "图片",
        &["Pictures", "图片"],
        Icon::Image,
    );
    add(&mut places, "音乐", &["Music", "音乐"], Icon::Media);
    add(&mut places, "视频", &["Videos", "视频"], Icon::Media);
    places
}

fn format_modified(t: Option<SystemTime>) -> String {
    let Some(t) = t else {
        return "—".into();
    };
    let odt: time::OffsetDateTime = t.into();
    let fmt = time::format_description::parse_borrowed::<2>("[year]-[month]-[day] [hour]:[minute]")
        .expect("valid time format");
    let offset = time::OffsetDateTime::now_local()
        .map(|n| n.offset())
        .unwrap_or(time::UtcOffset::UTC);
    odt.to_offset(offset).format(&fmt).unwrap_or_default()
}

fn icon_for_entry(e: &FileEntry) -> Icon {
    if e.is_drive || e.is_dir {
        return Icon::Files;
    }
    match e.ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "pdf" | "ico" | "svg" => Icon::Image,
        "md" | "markdown" | "mdown" | "mkd" => Icon::Markdown,
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "xz" | "txz" | "zst" | "zstd" | "tzst"
        | "bz2" | "tbz2" | "iso" => Icon::Archive,
        "mp4" | "m4v" | "mkv" | "mov" | "avi" | "wmv" | "flv" | "webm" | "ts" | "m2ts"
        | "mp3" | "flac" | "wav" | "aac" | "m4a" | "ogg" | "opus" | "wma" => Icon::Media,
        "torrent" | "m3u8" => Icon::Download,
        "txt" | "log" | "json" | "xml" | "yaml" | "yml" | "toml" | "ini" | "csv" | "js"
        | "rs" | "py" | "c" | "cpp" | "h" | "java" | "go" | "html" | "css" | "sql" => {
            Icon::Text
        }
        _ => Icon::File,
    }
}

fn rows_from_viewport(cell: Option<(f32, f32, f32, f32)>) -> usize {
    let h = cell.map(|b| b.3).unwrap_or(0.0);
    if h <= ROW_HEIGHT {
        return DEFAULT_ROWS;
    }
    let usable = (h - VP_PAD * 2.0).max(ROW_HEIGHT);
    ((usable / ROW_HEIGHT).floor() as usize).clamp(1, MAX_ROWS)
}

impl FilesState {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<OneSoft>,
        auto_start: bool,
        initial_dir: Option<PathBuf>,
    ) -> Self {
        let path_input = cx.new(|cx| InputState::new(window, cx));
        let query_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("筛选当前文件夹（输入名称关键字）")
        });
        let rename_input = cx.new(|cx| InputState::new(window, cx).placeholder("新名称"));
        let prefs = cx.global::<Prefs>().clone();
        let location = initial_dir
            .and_then(|p| files::absolute(&p).ok())
            .filter(|p| p.is_dir())
            .or_else(|| default_dir(&prefs));
        let file_name = location_title(&location);
        let path_text = location
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        path_input.update(cx, |st, cx| st.set_value(path_text, window, cx));
        let mut state = Self {
            location,
            file_name,
            path_input,
            query_input,
            rename_input,
            focus: cx.focus_handle(),
            entries: Vec::new(),
            raw: Arc::new(Vec::new()),
            started: false,
            pending: None,
            op_pending: None,
            generation: 0,
            loading: false,
            error: None,
            notice: None,
            selected: None,
            sort: SortKey::Name,
            asc: true,
            show_hidden: false,
            query: String::new(),
            back: Vec::new(),
            forward: Vec::new(),
            rename_target: None,
            delete_target: None,
            top_row: 0,
            scroll_accum: 0.0,
            viewport: Rc::new(Cell::new(None)),
            last_viewport: None,
            last_click: None,
            places: quick_places(),
        };
        if auto_start {
            state.spawn_listing(true);
        }
        state
    }

    pub fn ensure_started(&mut self) {
        if !self.started {
            self.spawn_listing(true);
        }
    }

    fn rows(&self) -> usize {
        rows_from_viewport(self.viewport.get())
    }

    fn clamp_top(&mut self, rows: usize) {
        let max_top = self.entries.len().saturating_sub(rows);
        if self.top_row > max_top {
            self.top_row = max_top;
        }
    }

    fn spawn_listing(&mut self, clear: bool) {
        self.generation += 1;
        let token = self.generation;
        self.started = true;
        self.loading = true;
        self.error = None;
        if clear {
            self.entries.clear();
            self.raw = Arc::new(Vec::new());
            self.selected = None;
            self.top_row = 0;
            self.scroll_accum = 0.0;
            self.last_click = None;
        }
        let loc = self.location.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("onesoft-files-list".into())
            .spawn(move || {
                let res = match &loc {
                    Some(p) => files::list_dir(p, true),
                    None => Ok(files::list_drives()),
                };
                let msg = match res {
                    Ok(raw) => LoadMsg::Raw {
                        token,
                        raw: Arc::new(raw),
                    },
                    Err(message) => LoadMsg::Error { token, message },
                };
                let _ = tx.send(msg);
            });
    }

    fn spawn_filter(&mut self) {
        self.generation += 1;
        let token = self.generation;
        self.loading = true;
        let raw = self.raw.clone();
        let query = self.query.clone();
        let sort = self.sort;
        let asc = self.asc;
        let show_hidden = self.show_hidden;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("onesoft-files-filter".into())
            .spawn(move || {
                let entries = files::filter_sort(&raw, &query, sort, asc, show_hidden);
                let _ = tx.send(LoadMsg::Filtered { token, entries });
            });
    }

    fn apply_filter(&mut self) {
        if !self.started {
            return;
        }
        if self.raw.is_empty() && self.loading {
            return;
        }
        self.spawn_filter();
    }

    fn spawn_op(&mut self, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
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
            Some(Ok(LoadMsg::Raw { token, raw })) => {
                if token == self.generation {
                    self.pending = None;
                    self.raw = raw;
                    self.spawn_filter();
                    changed = true;
                }
            }
            Some(Ok(LoadMsg::Filtered { token, entries })) => {
                if token == self.generation {
                    self.pending = None;
                    self.entries = entries;
                    self.loading = false;
                    if let Some(sel) = self.selected
                        && sel >= self.entries.len()
                    {
                        self.selected = None;
                    }
                    let rows = self.rows();
                    self.clamp_top(rows);
                    changed = true;
                }
            }
            Some(Ok(LoadMsg::Error { token, message })) => {
                if token == self.generation {
                    self.pending = None;
                    self.loading = false;
                    self.error = Some(message);
                    self.entries.clear();
                    self.raw = Arc::new(Vec::new());
                    self.selected = None;
                    changed = true;
                }
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                self.pending = None;
                if self.loading {
                    self.loading = false;
                    changed = true;
                }
            }
            None => {}
        }
        let op = self.op_pending.as_ref().map(|rx| rx.try_recv());
        match op {
            Some(Ok(Ok(msg))) => {
                self.op_pending = None;
                self.notice = Some(msg);
                self.spawn_listing(false);
                changed = true;
            }
            Some(Ok(Err(e))) => {
                self.op_pending = None;
                self.notice = Some(format!("操作失败：{e}"));
                changed = true;
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                self.op_pending = None;
            }
            None => {}
        }
        let vp = self.viewport.get();
        if vp != self.last_viewport {
            self.last_viewport = vp;
            changed = true;
        }
        changed
    }

    fn persist_dir(&self, cx: &mut App) {
        if let Some(p) = &self.location {
            let text = p.to_string_lossy().to_string();
            let mut prefs = cx.global::<Prefs>().clone();
            if prefs.files_last_dir.as_deref() != Some(text.as_str()) {
                prefs.files_last_dir = Some(text);
                prefs.save();
                cx.set_global(prefs);
            }
        }
    }

    fn set_location(
        &mut self,
        location: Option<PathBuf>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.location = location;
        self.file_name = location_title(&self.location);
        let text = self
            .location
            .as_ref()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        self.path_input
            .update(cx, |st, cx| st.set_value(text, window, cx));
        self.query.clear();
        self.query_input
            .update(cx, |st, cx| st.set_value("", window, cx));
        self.rename_target = None;
        self.delete_target = None;
        self.selected = None;
        self.notice = None;
        self.error = None;
        self.top_row = 0;
        self.scroll_accum = 0.0;
        self.last_click = None;
        self.persist_dir(cx);
        self.spawn_listing(true);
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
        let same = self.location.as_ref() == Some(&abs);
        if !same {
            self.back.push(self.location.clone());
            if self.back.len() > 100 {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        self.set_location(Some(abs), window, cx);
    }

    pub fn open_this_pc(&mut self, window: &mut Window, cx: &mut App) {
        if self.location.is_none() {
            self.set_location(None, window, cx);
            return;
        }
        self.back.push(self.location.clone());
        if self.back.len() > 100 {
            self.back.remove(0);
        }
        self.forward.clear();
        self.set_location(None, window, cx);
    }

    pub fn go_back(&mut self, window: &mut Window, cx: &mut App) {
        let Some(prev) = self.back.pop() else {
            return;
        };
        self.forward.push(self.location.clone());
        if self.forward.len() > 100 {
            self.forward.remove(0);
        }
        self.set_location(prev, window, cx);
    }

    pub fn go_forward(&mut self, window: &mut Window, cx: &mut App) {
        let Some(next) = self.forward.pop() else {
            return;
        };
        self.back.push(self.location.clone());
        if self.back.len() > 100 {
            self.back.remove(0);
        }
        self.set_location(next, window, cx);
    }

    pub fn go_up(&mut self, window: &mut Window, cx: &mut App) {
        let Some(cur) = self.location.clone() else {
            return;
        };
        let parent = cur.parent().map(PathBuf::from);
        self.back.push(Some(cur));
        if self.back.len() > 100 {
            self.back.remove(0);
        }
        self.forward.clear();
        self.set_location(parent, window, cx);
    }

    pub fn navigate_from_input(&mut self, raw: &str, window: &mut Window, cx: &mut App) {
        let text = raw.trim().trim_matches('"');
        if text.is_empty() {
            self.notice = Some("请输入路径".into());
            return;
        }
        if text == "此电脑" || text.eq_ignore_ascii_case("pc") {
            self.open_this_pc(window, cx);
            return;
        }
        let p = PathBuf::from(text);
        let p = if p.is_absolute() {
            p
        } else if let Some(loc) = &self.location {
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

    pub fn refresh(&mut self) {
        self.notice = None;
        if !self.started {
            self.spawn_listing(true);
        } else {
            self.spawn_listing(false);
        }
    }

    pub fn set_sort(&mut self, key: SortKey) {
        if self.sort == key {
            self.asc = !self.asc;
        } else {
            self.sort = key;
            self.asc = true;
        }
        self.last_click = None;
        self.apply_filter();
    }

    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.last_click = None;
        self.apply_filter();
    }

    pub fn set_query(&mut self, q: String) {
        if self.query == q {
            return;
        }
        self.query = q;
        self.apply_filter();
    }

    pub fn selected_entry(&self) -> Option<FileEntry> {
        self.selected
            .and_then(|i| self.entries.get(i))
            .cloned()
    }

    pub fn new_folder(&mut self) {
        let Some(dir) = self.location.clone() else {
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
        let name = entry.name.clone();
        self.delete_target = None;
        self.rename_target = Some(entry.path);
        self.rename_input
            .update(cx, |st, cx| st.set_value(name, window, cx));
        self.rename_input
            .update(cx, |st, cx| st.focus(window, cx));
    }

    pub fn cancel_rename(&mut self) {
        self.rename_target = None;
    }

    pub fn confirm_rename(&mut self, cx: &App) {
        let Some(old) = self.rename_target.take() else {
            return;
        };
        let new_name = self.rename_input.read(cx).value().to_string();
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
        let Some(entry) = self.selected_entry() else {
            self.notice = Some("请先选择一个文件或文件夹".into());
            return;
        };
        if entry.is_drive {
            self.notice = Some("不能删除磁盘".into());
            return;
        }
        self.rename_target = None;
        self.delete_target = Some(entry);
    }

    pub fn cancel_delete(&mut self) {
        self.delete_target = None;
    }

    pub fn confirm_delete(&mut self) {
        let Some(entry) = self.delete_target.take() else {
            return;
        };
        let path = entry.path.clone();
        let name = entry.name.clone();
        self.spawn_op(move || {
            files::move_to_recycle_bin(&path)?;
            Ok(format!("已移入回收站：{name}"))
        });
    }

    fn scroll_by_lines(&mut self, delta_lines_down: f32) {
        let total = self.scroll_accum + delta_lines_down;
        let whole = total.trunc() as i64;
        self.scroll_accum = total - whole as f32;
        if whole == 0 {
            return;
        }
        let rows = self.rows();
        let max_top = self.entries.len().saturating_sub(rows);
        let new_top = if whole > 0 {
            (self.top_row as i64 + whole).min(max_top as i64)
        } else {
            (self.top_row as i64 + whole).max(0)
        };
        self.top_row = new_top as usize;
    }

    fn scroll_to_ratio(&mut self, ratio: f32) {
        let rows = self.rows();
        let max_top = self.entries.len().saturating_sub(rows);
        self.top_row = ((ratio.clamp(0.0, 1.0) * max_top as f32).round() as usize).min(max_top);
    }

    fn select_index(&mut self, idx: usize, rows: usize) {
        if self.entries.is_empty() {
            self.selected = None;
            return;
        }
        let idx = idx.min(self.entries.len() - 1);
        self.selected = Some(idx);
        if idx < self.top_row {
            self.top_row = idx;
        } else if idx >= self.top_row + rows {
            self.top_row = idx + 1 - rows;
        }
        self.clamp_top(rows);
    }
}

impl OneSoft {
    fn is_onesoft_managed(&self, path: &Path, cx: &App) -> bool {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        let ext = ext.to_ascii_lowercase();
        if ext.is_empty() {
            return false;
        }
        let prefs = cx.global::<Prefs>();
        if prefs
            .assoc_rules
            .iter()
            .any(|r| r.ext.eq_ignore_ascii_case(&ext))
        {
            return true;
        }
        for manifest in [
            &self.manifests.image,
            &self.manifests.text,
            &self.manifests.markdown,
            &self.manifests.archive,
            &self.manifests.media,
            &self.manifests.download,
        ] {
            if manifest
                .file_bindings
                .iter()
                .any(|b| b.extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext)))
            {
                return true;
            }
        }
        false
    }

    /// 文件管理里双击/回车：文件夹进入；OneSoft 管理格式启动新进程窗口；其他交给系统默认程序。
    pub fn open_files_entry(
        &mut self,
        entry: &FileEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                Ok(()) => {
                    self.files.notice = Some(format!("已用系统默认程序打开：{}", entry.name))
                }
                Err(e) => self.files.notice = Some(e),
            }
        }
        cx.notify();
    }

    pub fn render_files(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest = &self.manifests.files;
        let style = manifest.style().clone();
        let fields = manifest.status_fields();
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let soft = colors.soft;
        let danger = theme::danger();

        let vp = self.files.viewport.get();
        let rows = rows_from_viewport(vp);
        let total = self.files.entries.len();
        let max_top = total.saturating_sub(rows);
        let top = self.files.top_row.min(max_top);
        self.files.top_row = top;
        let selected = self.files.selected;
        let loading = self.files.loading;
        let error = self.files.error.clone();
        let notice = self.files.notice.clone();
        let query = self.files.query.clone();
        let show_hidden = self.files.show_hidden;
        let sort = self.files.sort;
        let asc = self.files.asc;
        let has_back = !self.files.back.is_empty();
        let has_forward = !self.files.forward.is_empty();
        let can_up = self.files.location.is_some();
        let places = self.files.places.clone();
        let current_loc = self.files.location.clone();
        let rename_active = self.files.rename_target.is_some();
        let delete_target = self.files.delete_target.clone();

        let icon_btn = |id: &'static str, icon: Icon, enabled: bool| {
            div()
                .id(id)
                .w(px(30.))
                .h(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .cursor_pointer()
                .when(!enabled, |d| d.opacity(0.32))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(icon, 15., ink))
        };
        let back_btn = icon_btn("files-back", Icon::Prev, has_back).on_click(cx.listener(
            |this, _: &ClickEvent, window, cx| {
                this.files.last_click = None;
                this.files.go_back(window, cx);
                cx.notify();
            },
        ));
        let fwd_btn = icon_btn("files-forward", Icon::Next, has_forward).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                this.files.last_click = None;
                this.files.go_forward(window, cx);
                cx.notify();
            }),
        );
        let up_btn = icon_btn("files-up", Icon::Up, can_up).on_click(cx.listener(
            |this, _: &ClickEvent, window, cx| {
                this.files.last_click = None;
                this.files.go_up(window, cx);
                cx.notify();
            },
        ));
        let refresh_btn = icon_btn("files-refresh", Icon::Refresh, true).on_click(
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.files.refresh();
                cx.notify();
            }),
        );
        let hidden_btn = div()
            .id("files-toggle-hidden")
            .h(px(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .rounded(px(7.))
            .cursor_pointer()
            .border_1()
            .border_color(if show_hidden { accent.opacity(0.4) } else { line })
            .bg(if show_hidden {
                accent.opacity(0.12)
            } else {
                soft
            })
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if show_hidden { accent } else { muted })
            .hover(|s| s.bg(accent.opacity(0.10)))
            .child("隐藏文件")
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.files.toggle_hidden();
                cx.notify();
            }));

        let nav_bar = div()
            .h(px(42.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(10.))
            .bg(toolbar_bg)
            .border_b_1()
            .border_color(line)
            .child(back_btn)
            .child(fwd_btn)
            .child(up_btn)
            .child(refresh_btn)
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.files.path_input)
                        .appearance(false)
                        .bordered(true)
                        .w_full()
                        .h(px(30.))
                        .px(px(9.))
                        .text_size(px(12.)),
                ),
            )
            .child(hidden_btn)
            .child(
                div().w(px(190.)).child(
                    Input::new(&self.files.query_input)
                        .appearance(false)
                        .bordered(true)
                        .w_full()
                        .h(px(30.))
                        .px(px(9.))
                        .text_size(px(12.)),
                ),
            );

        // ---- 侧边栏 ----
        let mut side_rows: Vec<AnyElement> = Vec::new();
        for (i, place) in places.iter().enumerate() {
            let is_sel = current_loc == place.location;
            let loc = place.location.clone();
            side_rows.push(
                div()
                    .id(SharedString::from(format!("files-place-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(30.))
                    .px(px(9.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(accent.opacity(0.14)))
                    .hover(move |s| s.bg(accent.opacity(0.10)))
                    .child(assets::icon(
                        place.icon,
                        15.,
                        if is_sel { accent } else { muted },
                    ))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(if is_sel {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if is_sel { ink } else { ink })
                            .child(place.label.clone()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.last_click = None;
                        match &loc {
                            Some(p) => this.files.open_dir(p.clone(), window, cx),
                            None => this.files.open_this_pc(window, cx),
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let sidebar = div()
            .w(px(168.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(8.))
            .bg(toolbar_bg)
            .border_r_1()
            .border_color(line)
            .children(side_rows);

        // ---- 列头 ----
        let mut head_cells: Vec<AnyElement> = Vec::new();
        let cols: [(SortKey, &'static str, Option<f32>); 4] = [
            (SortKey::Name, "名称", None),
            (SortKey::Modified, "修改时间", Some(138.)),
            (SortKey::Size, "大小", Some(88.)),
            (SortKey::Kind, "类型", Some(76.)),
        ];
        for (key, label, width) in cols {
            let active = sort == key;
            let arrow = if active {
                if asc { " ▲" } else { " ▼" }
            } else {
                ""
            };
            let mut cell = div()
                .id(SharedString::from(format!("files-col-{}", key.label())))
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
                .text_color(if active { ink } else { muted })
                .hover(move |s| s.bg(soft))
                .child(format!("{label}{arrow}"));
            if let Some(w) = width {
                cell = cell.w(px(w)).flex_shrink_0().justify_end().pr(px(8.));
            } else {
                cell = cell.flex_1().min_w_0().pl(px(8.));
            }
            head_cells.push(
                cell.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.files.set_sort(key);
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        let header_row = div()
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(toolbar_bg)
            .border_b_1()
            .border_color(line)
            .children(head_cells);

        // ---- 行 ----
        let mut row_els: Vec<AnyElement> = Vec::new();
        let end = (top + rows).min(total);
        for i in top..end {
            let Some(entry) = self.files.entries.get(i).cloned() else {
                continue;
            };
            let is_sel = selected == Some(i);
            let icon = icon_for_entry(&entry);
            let modified = format_modified(entry.modified);
            let size_text = if entry.is_dir {
                String::new()
            } else {
                large_text::format_size(entry.size)
            };
            let kind_text = entry.kind_text();
            let row = div()
                .id(SharedString::from(format!("files-row-{i}")))
                .h(px(ROW_HEIGHT))
                .w_full()
                .flex()
                .items_center()
                .flex_shrink_0()
                .cursor_pointer()
                .when(is_sel, |d| d.bg(accent.opacity(0.15)))
                .hover(move |s| s.bg(accent.opacity(0.09)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        let now = Instant::now();
                        let is_double = ev.click_count >= 2
                            || this.files.last_click.is_some_and(|(idx, t)| {
                                idx == i
                                    && now.duration_since(t).as_millis() < DOUBLE_CLICK_MS
                            });
                        if is_double {
                            this.files.last_click = None;
                            if let Some(entry) = this.files.entries.get(i).cloned() {
                                this.open_files_entry(&entry, window, cx);
                            }
                        } else {
                            this.files.last_click = Some((i, now));
                            this.files.selected = Some(i);
                            this.files.focus.focus(window, cx);
                            cx.notify();
                        }
                    }),
                )
                .child(
                    div()
                        .w(px(24.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(
                            icon,
                            15.,
                            if entry.is_dir { accent } else { muted },
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .pr(px(8.))
                        .text_size(px(12.5))
                        .text_color(ink)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(entry.name.clone()),
                )
                .child(
                    div()
                        .w(px(138.))
                        .flex_shrink_0()
                        .pr(px(8.))
                        .flex()
                        .justify_end()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(modified),
                )
                .child(
                    div()
                        .w(px(88.))
                        .flex_shrink_0()
                        .pr(px(8.))
                        .flex()
                        .justify_end()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(size_text),
                )
                .child(
                    div()
                        .w(px(76.))
                        .flex_shrink_0()
                        .pr(px(8.))
                        .flex()
                        .justify_end()
                        .text_size(px(11.))
                        .text_color(muted)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(kind_text),
                );
            row_els.push(row.into_any_element());
        }

        let has_error = error.is_some();
        let list_inner: AnyElement = if let Some(err) = error {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(assets::icon(Icon::Files, 32., muted))
                .child(
                    div()
                        .max_w(px(460.))
                        .text_size(px(12.5))
                        .text_color(ink)
                        .child(err),
                )
                .child(
                    div()
                        .id("files-retry")
                        .h(px(30.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .bg(accent.opacity(0.14))
                        .text_size(px(12.))
                        .text_color(accent)
                        .child("重试")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.refresh();
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else if total == 0 {
            let msg = if loading {
                "正在加载文件夹…"
            } else if self.files.location.is_none() {
                "没有找到可用的磁盘"
            } else if !query.trim().is_empty() {
                "没有匹配筛选条件的项目"
            } else {
                "此文件夹为空"
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_color(muted)
                .child(assets::icon(Icon::Files, 32., muted))
                .child(div().text_size(px(13.)).child(msg))
                .into_any_element()
        } else {
            div()
                .pt(px(VP_PAD))
                .pb(px(VP_PAD))
                .flex()
                .flex_col()
                .children(row_els)
                .into_any_element()
        };

        let scrollbar = if total > rows && !has_error {
            let view_h = vp.map(|b| b.3).unwrap_or(0.0);
            let track_h = (view_h - 8.0).max(0.0);
            let frac = rows as f32 / total.max(1) as f32;
            let thumb_h = (track_h * frac).clamp(24.0, track_h.max(24.0)).min(track_h);
            let ratio = if max_top > 0 {
                top as f32 / max_top as f32
            } else {
                0.0
            };
            let thumb_top = ratio * (track_h - thumb_h).max(0.0);
            let scrollbar = div()
                .id("files-scrollbar")
                .absolute()
                .right(px(0.))
                .top(px(0.))
                .w(px(14.))
                .h_full()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                        if let Some((_, y, _, h)) = this.files.viewport.get() && h > 1.0 {
                            let ratio = ((ev.position.y.as_f32() - y) / h).clamp(0.0, 1.0);
                            this.files.scroll_to_ratio(ratio);
                            cx.notify();
                        }
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(4.))
                        .top(px(4.))
                        .w(px(6.))
                        .h(px(track_h))
                        .rounded_full()
                        .bg(line.opacity(0.6))
                        .when(thumb_h > 0.0, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(px(thumb_top))
                                    .w_full()
                                    .h(px(thumb_h))
                                    .rounded_full()
                                    .bg(accent.opacity(0.7)),
                            )
                        }),
                );
            scrollbar.into_any_element()
        } else {
            div().into_any_element()
        };

        let bounds_probe = {
            let cell = self.files.viewport.clone();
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

        let viewport = div()
            .id("files-viewport")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(paper)
            .overflow_hidden()
            .track_focus(&self.files.focus)
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _window, cx| {
                let delta_lines_down = match ev.delta {
                    ScrollDelta::Lines(p) => -p.y,
                    ScrollDelta::Pixels(p) => -p.y.as_f32() / ROW_HEIGHT,
                };
                this.files.scroll_by_lines(delta_lines_down);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let rows = this.files.rows();
                let key = ev.keystroke.key.as_str();
                let handled = match key {
                    "up" => {
                        let next = this
                            .files
                            .selected
                            .map(|s| s.saturating_sub(1))
                            .unwrap_or(0);
                        this.files.select_index(next, rows);
                        true
                    }
                    "down" => {
                        let next = this
                            .files
                            .selected
                            .map(|s| s + 1)
                            .unwrap_or(0);
                        this.files.select_index(next, rows);
                        true
                    }
                    "home" => {
                        this.files.top_row = 0;
                        this.files.select_index(0, rows);
                        true
                    }
                    "end" => {
                        let last = this.files.entries.len().saturating_sub(1);
                        this.files.select_index(last, rows);
                        true
                    }
                    "pageup" => {
                        let cur = this.files.selected.unwrap_or(0);
                        this.files.select_index(cur.saturating_sub(rows), rows);
                        true
                    }
                    "pagedown" => {
                        let cur = this.files.selected.unwrap_or(0);
                        this.files.select_index(cur + rows, rows);
                        true
                    }
                    "enter" => {
                        if let Some(entry) = this.files.selected_entry() {
                            this.open_files_entry(&entry, window, cx);
                        }
                        true
                    }
                    "backspace" => {
                        this.files.go_up(window, cx);
                        true
                    }
                    "delete" => {
                        this.files.begin_delete();
                        true
                    }
                    "f2" => {
                        this.files.begin_rename(window, cx);
                        true
                    }
                    "f5" => {
                        this.files.refresh();
                        true
                    }
                    "escape" => {
                        this.files.cancel_rename();
                        this.files.cancel_delete();
                        true
                    }
                    _ => false,
                };
                if handled {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.files.focus.focus(window, cx);
                }),
            )
            .child(bounds_probe)
            .child(list_inner)
            .child(scrollbar);

        // ---- 重命名 / 删除确认条 ----
        let mut inline_bar: Option<AnyElement> = None;
        if rename_active {
            inline_bar = Some(
                div()
                    .h(px(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .bg(toolbar_bg)
                    .border_b_1()
                    .border_color(line)
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(muted)
                            .child("重命名为"),
                    )
                    .child(
                        div().w(px(240.)).child(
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
                            .text_color(muted)
                            .child("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.cancel_rename();
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        } else if let Some(entry) = &delete_target {
            inline_bar = Some(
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
                            .child(format!("确定将「{}」移入回收站？", entry.name)),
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
                            .child("移入回收站")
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
                            .text_color(muted)
                            .child("取消")
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.cancel_delete();
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }

        // ---- 状态栏 ----
        let selected_text = match self.files.selected_entry() {
            Some(e) => {
                if e.is_dir || e.is_drive {
                    format!("已选择：{}（{}）", e.name, e.kind_text())
                } else {
                    format!(
                        "已选择：{}（{}）",
                        e.name,
                        large_text::format_size(e.size)
                    )
                }
            }
            None => "未选择".into(),
        };
        let field_text = |field: &str| -> Option<String> {
            match field {
                "items" => Some(if loading && total == 0 {
                    "加载中…".into()
                } else {
                    format!("{total} 项")
                }),
                "selected" => Some(selected_text.clone()),
                "sort" => Some(format!(
                    "排序：{}{}",
                    sort.label(),
                    if asc { " ↑" } else { " ↓" }
                )),
                "hidden" => Some(format!(
                    "隐藏文件：{}",
                    if show_hidden { "显示" } else { "隐藏" }
                )),
                _ => None,
            }
        };
        let status_items: Vec<AnyElement> = fields
            .iter()
            .filter_map(|f| field_text(f))
            .map(|v| {
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(v)
                    .into_any_element()
            })
            .collect();
        let status_bar = div()
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(14.))
            .bg(toolbar_bg)
            .border_t_1()
            .border_color(line)
            .children(status_items)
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
            });

        let main_col = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header_row)
            .when_some(inline_bar, |d, bar| d.child(bar))
            .child(viewport);

        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden()
            .child(nav_bar)
            .child(div().flex_1().min_h_0().flex().child(sidebar).child(main_col))
            .child(status_bar)
            .into_any_element()
    }
}
