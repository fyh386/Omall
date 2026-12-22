//! Markdown 记事本：Obsidian 风格层级目录树 + Markdown 编辑 / 分栏预览，实时保存到本地 notes 目录。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::prefs::Prefs;
use crate::theme;
use crate::views::markdown::{MdFormat, apply_format_to};

const NOTES_SIDEBAR_W: f32 = 252.0;
const AUTOSAVE_DELAY: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NotesMode {
    Edit,
    Split,
    Preview,
}

impl NotesMode {
    pub fn label(self) -> &'static str {
        match self {
            NotesMode::Edit => crate::i18n::t("编辑"),
            NotesMode::Split => crate::i18n::t("分栏"),
            NotesMode::Preview => crate::i18n::t("预览"),
        }
    }
}

#[derive(Clone)]
pub struct NoteRow {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
}

#[derive(Clone)]
pub struct NotesDrag {
    pub paths: Vec<PathBuf>,
    pub name: String,
}

pub struct NotesDragGhost {
    label: String,
}

impl NotesDragGhost {
    fn new(drag: &NotesDrag) -> Self {
        Self {
            label: if drag.name.is_empty() {
                "笔记".into()
            } else {
                drag.name.clone()
            },
        }
    }
}

impl Render for NotesDragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(8.))
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::accent())
            .text_size(px(12.))
            .text_color(theme::ink())
            .child(self.label.clone())
    }
}

pub struct NotesState {
    pub root: PathBuf,
    pub selected: Option<PathBuf>,
    pub expanded: HashSet<PathBuf>,
    pub tree_rows: Vec<NoteRow>,
    pub editor: Entity<TextareaState>,
    pub rename_input: Entity<InputState>,
    pub mode: NotesMode,
    pub current_file: Option<PathBuf>,
    pub rename_target: Option<PathBuf>,
    pub delete_target: Option<PathBuf>,
    pub notice: Option<String>,
    pub external_drop_paths: Option<Vec<PathBuf>>,
    pub file_name: String,
    pub dirty: bool,
    dirty_at: Option<Instant>,
    cached_value: SharedString,
    text_rev: u64,
    preview_outline: Vec<(usize, u8, SharedString)>,
    outline_rev: u64,
    started: bool,
}

impl NotesState {
    pub fn new(window: &mut Window, cx: &mut Context<Omall>) -> Self {
        let editor = cx.new(|cx| TextareaState::new(window, cx));
        let rename_input = cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("新名称")));
        Self {
            root: Prefs::dir().join("notes"),
            selected: None,
            expanded: HashSet::new(),
            tree_rows: Vec::new(),
            editor,
            rename_input,
            mode: NotesMode::Split,
            current_file: None,
            rename_target: None,
            delete_target: None,
            notice: None,
            external_drop_paths: None,
            file_name: "记事本".into(),
            dirty: false,
            dirty_at: None,
            cached_value: SharedString::default(),
            text_rev: 0,
            preview_outline: Vec::new(),
            outline_rev: 0,
            started: false,
        }
    }

    pub fn ensure_started(&mut self, window: &mut Window, cx: &mut Context<Omall>) {
        if self.started {
            return;
        }
        self.started = true;
        let _ = std::fs::create_dir_all(&self.root);
        self.refresh_tree();
        let has_note = self.tree_rows.iter().any(|r| !r.is_dir);
        if !has_note {
            let welcome = self.root.join("欢迎使用记事本.md");
            let sample = "# 欢迎使用记事本\n\n- 左侧目录树支持新建笔记、新建文件夹、重命名与删除\n- 编辑内容会自动实时保存到本地\n- 顶部可切换编辑 / 分栏 / 预览模式\n\n> 数据保存在本地笔记目录，不会上传。\n";
            if std::fs::write(&welcome, sample).is_ok() {
                self.refresh_tree();
            }
        }
        if let Some(first) = self
            .tree_rows
            .iter()
            .find(|r| !r.is_dir)
            .map(|r| r.path.clone())
        {
            self.open_note(&first, window, cx);
        }
    }

    fn refresh_tree(&mut self) {
        let mut out = Vec::new();
        let expanded = &self.expanded;
        collect_tree(&self.root, 0, expanded, &mut out);
        self.tree_rows = out;
    }

    fn ensure_parent_expanded(&mut self, path: &Path) {
        let mut cur = path.parent();
        while let Some(dir) = cur {
            if dir == self.root || !dir.starts_with(&self.root) {
                break;
            }
            self.expanded.insert(dir.to_path_buf());
            cur = dir.parent();
        }
    }

    pub fn on_editor_change(&mut self, value: SharedString) {
        if self.current_file.is_none() || value == self.cached_value {
            return;
        }
        self.cached_value = value;
        self.text_rev = self.text_rev.wrapping_add(1);
        self.dirty = true;
        self.dirty_at = Some(Instant::now());
    }

    /// 轮询自动保存，返回是否需要刷新界面状态。
    pub fn poll(&mut self) -> bool {
        if self.dirty
            && self
                .dirty_at
                .is_some_and(|at| at.elapsed() >= AUTOSAVE_DELAY)
        {
            self.save_now();
            return true;
        }
        false
    }

    pub fn save_now(&mut self) -> bool {
        if !self.dirty {
            return false;
        }
        let Some(path) = self.current_file.clone() else {
            self.dirty = false;
            return false;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&path, self.cached_value.as_bytes()) {
            Ok(()) => {
                self.dirty = false;
                self.dirty_at = None;
                self.notice = None;
                true
            }
            Err(e) => {
                self.notice = Some(format!("保存失败：{e}"));
                // 写入失败保留 dirty 并刷新时间，下一轮自动保存继续重试。
                self.dirty = true;
                self.dirty_at = Some(Instant::now());
                true
            }
        }
    }

    pub fn open_note(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Omall>) {
        if !path.is_file() {
            self.notice = Some("笔记文件不存在".into());
            return;
        }
        self.save_now();
        let Ok(bytes) = std::fs::read(path) else {
            self.notice = Some("读取笔记失败".into());
            return;
        };
        let text = crate::encoding::decode_text(&bytes);
        self.cached_value = SharedString::from(text.clone());
        self.text_rev = self.text_rev.wrapping_add(1);
        self.dirty = false;
        self.dirty_at = None;
        self.editor
            .update(cx, |state, cx| state.set_value(text, window, cx));
        self.current_file = Some(path.to_path_buf());
        self.selected = Some(path.to_path_buf());
        self.file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "未命名.md".into());
        self.rename_target = None;
        self.delete_target = None;
        self.notice = None;
        self.ensure_parent_expanded(path);
        self.refresh_tree();
        self.editor.update(cx, |state, cx| state.focus(window, cx));
    }

    fn target_dir(&self) -> PathBuf {
        match &self.selected {
            Some(p) if p.is_dir() => p.clone(),
            Some(p) => p
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.root.clone()),
            None => self.root.clone(),
        }
    }

    fn unique_path(dir: &Path, base: &str, ext: &str) -> PathBuf {
        for i in 1..10_000 {
            let name = if i == 1 {
                format!("{base}{ext}")
            } else {
                format!("{base} {i}{ext}")
            };
            let p = dir.join(name);
            if !p.exists() {
                return p;
            }
        }
        dir.join(format!("{base}{ext}"))
    }

    pub fn new_note(&mut self, window: &mut Window, cx: &mut Context<Omall>) {
        self.save_now();
        let dir = self.target_dir();
        let _ = std::fs::create_dir_all(&dir);
        let path = Self::unique_path(&dir, "未命名", ".md");
        if let Err(e) = std::fs::write(&path, "# 未命名\n\n") {
            self.notice = Some(format!("新建笔记失败：{e}"));
            return;
        }
        self.ensure_parent_expanded(&path);
        self.open_note(&path, window, cx);
    }

    pub fn new_folder(&mut self) {
        self.save_now();
        let dir = self.target_dir();
        let _ = std::fs::create_dir_all(&dir);
        let path = Self::unique_path(&dir, "新建文件夹", "");
        match std::fs::create_dir(&path) {
            Ok(()) => {
                self.expanded.insert(dir);
                self.expanded.insert(path.clone());
                self.selected = Some(path);
                self.rename_target = None;
                self.delete_target = None;
                self.notice = None;
                self.refresh_tree();
            }
            Err(e) => self.notice = Some(format!("新建文件夹失败：{e}")),
        }
    }

    pub fn toggle_folder(&mut self, path: &Path) {
        if self.expanded.contains(path) {
            self.expanded.remove(path);
        } else {
            self.expanded.insert(path.to_path_buf());
        }
        self.selected = Some(path.to_path_buf());
        self.refresh_tree();
    }

    pub fn begin_rename(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Omall>) {
        self.save_now();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.rename_target = Some(path.to_path_buf());
        self.delete_target = None;
        self.rename_input
            .update(cx, |st, cx| st.set_value(&name, window, cx));
        self.rename_input.update(cx, |st, cx| st.focus(window, cx));
    }

    pub fn cancel_rename(&mut self) {
        self.rename_target = None;
    }

    pub fn confirm_rename(&mut self, cx: &App) {
        let Some(old) = self.rename_target.take() else {
            return;
        };
        let mut name = self.rename_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.notice = Some("名称不能为空".into());
            return;
        }
        if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            self.notice = Some("名称不能包含路径分隔符".into());
            return;
        }
        if old.is_file() {
            let lower = name.to_ascii_lowercase();
            if !lower.ends_with(".md") && !lower.ends_with(".markdown") {
                name.push_str(".md");
            }
        }
        let Some(parent) = old.parent() else {
            return;
        };
        let new_path = parent.join(&name);
        if new_path == old {
            return;
        }
        if new_path.exists() {
            self.notice = Some("目标名称已存在".into());
            return;
        }
        if let Err(e) = std::fs::rename(&old, &new_path) {
            self.notice = Some(format!("重命名失败：{e}"));
            return;
        }
        let rebase = |p: &Path| -> Option<PathBuf> {
            if p == old {
                Some(new_path.clone())
            } else {
                p.strip_prefix(&old).ok().map(|rest| new_path.join(rest))
            }
        };
        if let Some(p) = self.current_file.as_ref().and_then(|p| rebase(p)) {
            self.current_file = Some(p);
        }
        if let Some(p) = self.selected.as_ref().and_then(|p| rebase(p)) {
            self.selected = Some(p);
        }
        let expanded: HashSet<PathBuf> = self
            .expanded
            .iter()
            .map(|p| rebase(p).unwrap_or_else(|| p.clone()))
            .collect();
        self.expanded = expanded;
        self.refresh_tree();
        self.notice = None;
    }

    pub fn begin_delete(&mut self, path: &Path) {
        self.save_now();
        self.delete_target = Some(path.to_path_buf());
        self.rename_target = None;
    }

    pub fn cancel_delete(&mut self) {
        self.delete_target = None;
    }

    pub fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Omall>) {
        let Some(target) = self.delete_target.take() else {
            return;
        };
        let result = if target.is_dir() {
            std::fs::remove_dir_all(&target)
        } else {
            std::fs::remove_file(&target)
        };
        if let Err(e) = result {
            self.notice = Some(format!("删除失败：{e}"));
            return;
        }
        let is_current = self
            .current_file
            .as_ref()
            .is_some_and(|p| p == &target || p.starts_with(&target));
        if is_current {
            self.current_file = None;
            self.cached_value = SharedString::default();
            self.text_rev = self.text_rev.wrapping_add(1);
            self.preview_outline.clear();
            self.dirty = false;
            self.dirty_at = None;
            self.editor
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.file_name = "记事本".into();
        }
        self.expanded.retain(|p| p != &target && !p.starts_with(&target));
        if self
            .selected
            .as_ref()
            .is_some_and(|p| p == &target || p.starts_with(&target))
        {
            self.selected = None;
        }
        self.refresh_tree();
        self.notice = None;
    }

    fn copy_or_move(&self, src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
        std::fs::create_dir_all(dest_dir).map_err(|e| format!("创建目录失败：{e}"))?;
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "未命名".into());
        let mut target = dest_dir.join(&name);
        if target.exists() {
            let base = src
                .file_stem()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "未命名".into());
            let ext = src
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            for i in 2..10_000 {
                target = dest_dir.join(format!("{base} {i}{ext}"));
                if !target.exists() {
                    break;
                }
            }
        }
        if std::fs::rename(src, &target).is_ok() {
            return Ok(target);
        }
        if src.is_dir() {
            return Err("无法移动文件夹".into());
        }
        std::fs::copy(src, &target).map_err(|e| format!("移动文件失败：{e}"))?;
        let _ = std::fs::remove_file(src);
        Ok(target)
    }

    fn rebase_paths(&mut self, old: &Path, new: &Path) {
        let rebase = |p: &Path| -> Option<PathBuf> {
            if p == old {
                Some(new.to_path_buf())
            } else {
                p.strip_prefix(old).ok().map(|rest| new.join(rest))
            }
        };
        if let Some(p) = self.current_file.as_ref().and_then(|p| rebase(p)) {
            self.current_file = Some(p);
        }
        if let Some(p) = self.selected.as_ref().and_then(|p| rebase(p)) {
            self.selected = Some(p);
        }
        self.expanded = self
            .expanded
            .iter()
            .map(|p| rebase(p).unwrap_or_else(|| p.clone()))
            .collect();
    }

    pub fn move_into(&mut self, paths: &[PathBuf], dest: &Path) {
        if !dest.is_dir() {
            return;
        }
        self.save_now();
        let dest = dest.to_path_buf();
        let mut moved = false;
        for src in paths {
            if src == &dest || dest.starts_with(src) {
                continue;
            }
            if src.parent() == Some(dest.as_path()) {
                continue;
            }
            match self.copy_or_move(src, &dest) {
                Ok(new_path) => {
                    self.rebase_paths(src, &new_path);
                    moved = true;
                }
                Err(e) => {
                    self.notice = Some(e);
                }
            }
        }
        if moved {
            self.expanded.insert(dest.clone());
            self.selected = Some(dest);
            self.refresh_tree();
        }
    }

    pub fn import_external(&mut self, paths: Vec<PathBuf>) {
        self.save_now();
        let dest = self.target_dir();
        let mut imported = 0usize;
        for src in paths {
            let ext = src
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext != "md" && ext != "markdown" {
                continue;
            }
            match self.copy_or_move(&src, &dest) {
                Ok(_) => imported += 1,
                Err(e) => self.notice = Some(e),
            }
        }
        self.expanded.insert(dest.clone());
        self.selected = Some(dest);
        self.refresh_tree();
        if imported > 0 {
            self.notice = Some(format!("已导入 {imported} 篇 Markdown 笔记"));
        }
        self.external_drop_paths = None;
    }

    pub fn goto_line(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Omall>) {
        self.mode = NotesMode::Split;
        self.editor.update(cx, |state, cx| {
            let offset = offset.min(state.value().len());
            state.set_selected_range(offset..offset, cx);
            state.focus(window, cx);
        });
    }

    pub fn shutdown(&mut self, window: &mut Window, cx: &mut App) {
        self.save_now();
        self.editor
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.tree_rows.clear();
        self.preview_outline.clear();
        self.cached_value = SharedString::default();
        self.selected = None;
        self.current_file = None;
        self.rename_target = None;
        self.delete_target = None;
        self.notice = None;
        self.external_drop_paths = None;
        self.dirty = false;
        self.dirty_at = None;
        self.text_rev = self.text_rev.wrapping_add(1);
        self.outline_rev = self.outline_rev.wrapping_add(1);
        self.started = false;
    }

}

fn note_outline(md: &str) -> Vec<(usize, u8, SharedString)> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    for line in md.split_inclusive('\n') {
        let raw = line.trim_end_matches(['\r', '\n']);
        let trimmed = raw.trim_start();
        let level = trimmed.chars().take_while(|c| *c == '#').count();
        let after = trimmed[level..].chars().next();
        if level > 0
            && level <= 6
            && after.is_none_or(|c| c == ' ')
        {
            let text = trimmed[level..]
                .trim_start_matches([' ', '#'])
                .trim();
            if !text.is_empty() {
                out.push((offset, level as u8, SharedString::from(text)));
            }
        }
        offset += line.len();
    }
    out
}

fn collect_tree(dir: &Path, depth: usize, expanded: &HashSet<PathBuf>, out: &mut Vec<NoteRow>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<(PathBuf, String, bool)> = Vec::new();
    for ent in rd.flatten() {
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = ent.path();
        let name = ent.file_name().to_string_lossy().to_string();
        if ft.is_dir() {
            entries.push((path, name, true));
        } else if ft.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "md" || ext == "markdown" {
                entries.push((path, name, false));
            }
        }
    }
    entries.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    for (path, name, is_dir) in entries {
        let is_expanded = is_dir && expanded.contains(&path);
        out.push(NoteRow {
            path: path.clone(),
            name,
            depth,
            is_dir,
            expanded: is_expanded,
        });
        if is_expanded {
            collect_tree(&path, depth + 1, expanded, out);
        }
    }
}

fn notes_button(id: &'static str, label: &'static str, enabled: bool, primary: bool) -> Stateful<Div> {
    let (bg, hover_bg, fg, border) = if !enabled {
        (
            theme::card(),
            theme::card(),
            theme::ink2().opacity(0.45),
            theme::stroke(),
        )
    } else if primary {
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
        .id(id)
        .h(px(26.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .bg(bg)
        .when(enabled, move |d| d.hover(move |s| s.bg(hover_bg)))
        .child(crate::i18n::t(label))
}

impl Omall {
    pub fn render_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.notes.ensure_started(window, cx);
        let preview_text = self.notes.cached_value.clone();

        let prefs = cx.global::<Prefs>().clone();
        let show_outline = prefs.notes_show_outline;
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let card = theme::card();
        let bg = theme::window_bg();
        let soft = theme::hover_strong();
        let rows = self.notes.tree_rows.clone();
        let selected = self.notes.selected.clone();
        let current_file = self.notes.current_file.clone();
        let rename_target = self.notes.rename_target.clone();
        let delete_target = self.notes.delete_target.clone();
        let mode = self.notes.mode;
        let notice = self.notes.notice.clone();
        let dirty = self.notes.dirty;
        let file_name = self.notes.file_name.clone();
        let has_selected = selected.is_some();
        let rename_input = self.notes.rename_input.clone();

        // ---- 左侧目录树 ----
        let mut tree: Vec<AnyElement> = Vec::new();
        for row in &rows {
            let path = row.path.clone();
            let label = row.name.clone();
            let is_sel = selected.as_deref() == Some(path.as_path());
            let is_dir = row.is_dir;
            let depth = row.depth;
            let expanded = row.expanded;
            let mut item = div()
                .id(SharedString::from(format!("note-row-{}", path.display())))
                .w_full()
                .h(px(28.))
                .flex()
                .items_center()
                .gap(px(5.))
                .pl(px(6. + depth as f32 * 14.))
                .pr(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(is_sel, |d| d.bg(accent.opacity(0.08)))
                .hover(move |s| s.bg(soft))
                .when(is_dir, |d| {
                    d.child(assets::icon(
                        if expanded {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        11.,
                        ink2,
                    ))
                })
                .child(assets::icon(
                    if is_dir {
                        Icon::Files
                    } else {
                        Icon::Markdown
                    },
                    14.,
                    if is_sel { accent } else { ink2 },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(ink)
                        .when(is_sel, |d| d.font_weight(FontWeight::MEDIUM))
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(label.clone()),
                );
            let drag = NotesDrag {
                paths: vec![path.clone()],
                name: label.clone(),
            };
            item = item.on_drag(drag, |drag, _, _, cx| {
                cx.new(|_| NotesDragGhost::new(drag))
            });
            if is_dir {
                let drop_dir = path.clone();
                item = item.on_drop(cx.listener(move |this, drag: &NotesDrag, _window, cx| {
                    this.notes.move_into(&drag.paths, &drop_dir);
                    cx.stop_propagation();
                    cx.notify();
                }));
                item = item.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.notes.toggle_folder(&path);
                    cx.notify();
                }));
            } else {
                item = item.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.notes.open_note(&path, window, cx);
                    cx.notify();
                }));
            }
            tree.push(item.into_any_element());
        }
        if tree.is_empty() {
            tree.push(
                div()
                    .p(px(12.))
                    .text_size(px(12.))
                    .text_color(ink2)
                    .child(crate::i18n::t("还没有笔记，点击「新建笔记」开始"))
                    .into_any_element(),
            );
        }

        let mut sidebar = div()
            .w(px(NOTES_SIDEBAR_W))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(bg)
            .border_r_1()
            .border_color(line)
            .child(
                div()
                    .h(px(40.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .border_b_1()
                    .border_color(line)
                    .child(assets::icon(Icon::Markdown, 16., accent))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(crate::i18n::t("记事本")),
                    ),
            )
            .child(
                div()
                    .px(px(8.))
                    .py(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .flex_wrap()
                    .border_b_1()
                    .border_color(line)
                    .child(
                        notes_button("notes-new-note", "新建笔记", true, true).on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.notes.new_note(window, cx);
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        notes_button("notes-new-folder", "新建文件夹", true, false).on_click(
                            cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.notes.new_folder();
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        notes_button("notes-rename", "重命名", has_selected, false).on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                if let Some(p) = this.notes.selected.clone() {
                                    this.notes.begin_rename(&p, window, cx);
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                    .child(
                        notes_button("notes-delete", "删除", has_selected, false).on_click(
                            cx.listener(|this, _: &ClickEvent, _window, cx| {
                                if let Some(p) = this.notes.selected.clone() {
                                    this.notes.begin_delete(&p);
                                    cx.notify();
                                }
                            }),
                        ),
                    ),
            );
        if rename_target.is_some() {
            sidebar = sidebar.child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .border_b_1()
                    .border_color(line)
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&rename_input)
                                .appearance(false)
                                .bordered(true)
                                .w_full()
                                .h(px(26.))
                                .px(px(6.))
                                .text_size(px(11.5)),
                        ),
                    )
                    .child(
                        div()
                            .id("notes-rename-ok")
                            .h(px(26.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(accent)
                            .bg(accent.opacity(0.14))
                            .child(crate::i18n::t("确定"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.notes.confirm_rename(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("notes-rename-cancel")
                            .h(px(26.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(ink2)
                            .bg(soft)
                            .child(crate::i18n::t("取消"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.notes.cancel_rename();
                                cx.notify();
                            })),
                    ),
            );
        }
        if let Some(target) = &delete_target {
            let name = target
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| target.to_string_lossy().to_string());
            sidebar = sidebar.child(
                div()
                    .px(px(9.))
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .border_b_1()
                    .border_color(line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.))
                            .text_color(ink)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(format!("删除「{name}」？")),
                    )
                    .child(
                        div()
                            .id("notes-delete-ok")
                            .h(px(24.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(theme::hex(0xffffff))
                            .bg(theme::danger())
                            .child(crate::i18n::t("删除"))
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.notes.confirm_delete(window, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("notes-delete-cancel")
                            .h(px(24.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(ink2)
                            .bg(soft)
                            .child(crate::i18n::t("取消"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.notes.cancel_delete();
                                cx.notify();
                            })),
                    ),
            );
        }
        sidebar = sidebar.child(
            div()
                .id("notes-tree-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(px(4.))
                .py(px(6.))
                .on_drop(cx.listener(|this, drag: &NotesDrag, _window, cx| {
                    let root = this.notes.root.clone();
                    this.notes.move_into(&drag.paths, &root);
                    cx.stop_propagation();
                    cx.notify();
                }))
                .children(tree),
        );

        // ---- 右侧主区域 ----
        let render_editor = || -> AnyElement {
            div()
                .size_full()
                .bg(card)
                .overflow_hidden()
                .child(
                    Textarea::new(&self.notes.editor)
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .h_full()
                        .px(px(26.))
                        .py(px(20.))
                        .font_family(theme::ui_font_family())
                        .text_size(px((theme::ui_font_size() + 0.5).max(13.5)))
                        .line_height(relative(1.75))
                        .text_color(ink),
                )
                .into_any_element()
        };
        let render_preview = |scroll_id: &'static str, md_id: &'static str| -> AnyElement {
            let mut style = TextViewStyle::default();
            style.heading_base_font_size = px(16.);
            style.is_dark = theme::is_dark();
            div()
                .id(scroll_id)
                .size_full()
                .overflow_y_scroll()
                .bg(card)
                .px(px(30.))
                .py(px(24.))
                .child(
                    div()
                        .w_full()
                        .max_w(px(820.))
                        .mx_auto()
                        .child(
                            TextView::markdown(md_id, preview_text.clone())
                                .selectable(true)
                                .style(style)
                                .w_full(),
                        ),
                )
                .into_any_element()
        };
        let content: AnyElement = if current_file.is_none() {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .bg(card)
                .child(assets::icon(Icon::Markdown, 38., ink2.opacity(0.6)))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child(crate::i18n::t("选择或新建一篇 Markdown 笔记")),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(ink2)
                        .child(crate::i18n::t("左侧目录树可新建笔记、文件夹、重命名与删除")),
                )
                .into_any_element()
        } else {
            match mode {
                NotesMode::Edit => render_editor(),
                NotesMode::Preview => render_preview("notes-preview-scroll", "notes-preview"),
                NotesMode::Split => div()
                    .size_full()
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .border_r_1()
                            .border_color(line)
                            .child(render_editor()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(render_preview(
                                "notes-preview-scroll-split",
                                "notes-preview-split",
                            )),
                    )
                    .into_any_element(),
            }
        };

        let formats: Vec<(&'static str, &'static str, MdFormat)> = vec![
            ("notes-fmt-h", "H", MdFormat::Heading),
            ("notes-fmt-b", "B", MdFormat::Bold),
            ("notes-fmt-i", "I", MdFormat::Italic),
            ("notes-fmt-s", "S", MdFormat::Strike),
            ("notes-fmt-code", "`代码`", MdFormat::Code),
            ("notes-fmt-codeblock", "```", MdFormat::CodeBlock),
            ("notes-fmt-quote", "引用", MdFormat::Quote),
            ("notes-fmt-bullet", "• 列表", MdFormat::Bullet),
            ("notes-fmt-ordered", "1. 列表", MdFormat::Ordered),
            ("notes-fmt-link", "链接", MdFormat::Link),
            ("notes-fmt-image", "图片", MdFormat::Image),
            ("notes-fmt-table", "表格", MdFormat::Table),
            ("notes-fmt-rule", "分隔线", MdFormat::Rule),
        ];
        let mut format_buttons: Vec<AnyElement> = Vec::new();
        for (id, label, fmt) in formats {
            format_buttons.push(
                div()
                    .id(id)
                    .h(px(24.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(ink)
                    .hover(move |s| s.bg(soft))
                    .child(crate::i18n::s(label))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        apply_format_to(&this.notes.editor, fmt, window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let outline_visible = show_outline && current_file.is_some();
        if outline_visible && self.notes.outline_rev != self.notes.text_rev {
            self.notes.preview_outline = note_outline(&self.notes.cached_value);
            self.notes.outline_rev = self.notes.text_rev;
        }
        let mut outline_rows: Vec<AnyElement> = Vec::new();
        if outline_visible {
            for &(offset, level, ref text) in &self.notes.preview_outline {
                let text = text.clone();
                outline_rows.push(
                    div()
                        .id(SharedString::from(format!("notes-outline-{offset}")))
                        .w_full()
                        .min_h(px(24.))
                        .flex()
                        .items_center()
                        .px(px(8.))
                        .pl(px(8. + (level.saturating_sub(1)) as f32 * 10.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .text_size(px(if level <= 2 { 12. } else { 11. }))
                        .text_color(if level <= 2 { ink } else { ink2 })
                        .hover(move |s| s.bg(soft))
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(text)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.notes.goto_line(offset, window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
        }

        let mut mode_buttons: Vec<AnyElement> = Vec::new();
        for m in [NotesMode::Edit, NotesMode::Split, NotesMode::Preview] {
            let active = mode == m;
            mode_buttons.push(
                div()
                    .id(SharedString::from(format!("notes-mode-{}", m.label())))
                    .h(px(24.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .text_color(if active { accent } else { ink2 })
                    .when(active, |d| {
                        d.bg(accent.opacity(0.14))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .hover(move |s| s.bg(soft))
                    .child(m.label())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.notes.mode = m;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let main_pane = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(40.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .bg(bg)
                    .border_b_1()
                    .border_color(line)
                    .child(assets::icon(Icon::Markdown, 15., accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(if current_file.is_some() {
                                file_name.clone()
                            } else {
                                crate::i18n::t("记事本").to_string()
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .children(mode_buttons),
                    )
                    .child(
                        div()
                            .id("notes-outline-toggle")
                            .h(px(24.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(if show_outline { accent } else { ink2 })
                            .when(show_outline, |d| d.bg(accent.opacity(0.14)))
                            .hover(move |s| s.bg(soft))
                            .child(crate::i18n::t("目录"))
                            .on_click(cx.listener(|_this, _: &ClickEvent, _window, cx| {
                                let mut p = cx.global::<Prefs>().clone();
                                p.notes_show_outline = !p.notes_show_outline;
                                crate::settings::commit_prefs(cx, &p);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(if dirty { accent } else { ink2 })
                            .child(if current_file.is_none() {
                                "".to_string()
                            } else if dirty {
                                crate::i18n::t("保存中…").to_string()
                            } else {
                                crate::i18n::t("已实时保存").to_string()
                            }),
                    ),
            )
            .when(current_file.is_some() && mode != NotesMode::Preview, |d| {
                d.child(
                    div()
                        .h(px(34.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(1.))
                        .px(px(10.))
                        .bg(bg)
                        .border_b_1()
                        .border_color(line)
                        .overflow_hidden()
                        .children(format_buttons),
                )
            })
            .child(div().flex_1().min_h_0().child(content));

        let outline_pane: Option<AnyElement> = show_outline.then(|| {
            div()
                .w(px(210.))
                .h_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .bg(bg)
                .border_l_1()
                .border_color(line)
                .child(
                    div()
                        .h(px(40.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .border_b_1()
                        .border_color(line)
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink2)
                        .child(crate::i18n::t("目录")),
                )
                .child(
                    div()
                        .id("notes-outline-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .px(px(5.))
                        .py(px(6.))
                        .children(outline_rows),
                )
                .into_any_element()
        });

        let drop_entity = cx.entity();
        let drop_probe = canvas(
            |_, _, _| (),
            move |_, _, window, _cx| {
                let entity = drop_entity.clone();
                window.on_mouse_event(move |event: &FileDropEvent, phase, _window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    match event {
                        FileDropEvent::Entered { paths, .. } => {
                            let ps = paths.paths().to_vec();
                            let _ = entity.update(cx, |this: &mut Omall, cx| {
                                this.notes.external_drop_paths = Some(ps);
                                cx.notify();
                            });
                        }
                        FileDropEvent::Submit { .. } => {
                            let _ = entity.update(cx, |this: &mut Omall, cx| {
                                if let Some(paths) = this.notes.external_drop_paths.take() {
                                    this.notes.import_external(paths);
                                    cx.notify();
                                }
                            });
                        }
                        FileDropEvent::Exited | FileDropEvent::Ended => {
                            let _ = entity.update(cx, |this: &mut Omall, cx| {
                                if this.notes.external_drop_paths.take().is_some() {
                                    cx.notify();
                                }
                            });
                        }
                        FileDropEvent::Pending { .. } => {}
                    }
                });
            },
        )
        .absolute()
        .left_0()
        .top_0()
        .size_full();

        let mut root = div()
            .size_full()
            .flex()
            .bg(bg)
            .text_color(ink)
            .font_family(theme::ui_font_family())
            .child(drop_probe)
            .child(sidebar)
            .child(main_pane)
            .when_some(outline_pane, |d, p| d.child(p));
        if let Some(paths) = &self.notes.external_drop_paths {
            let hint = if paths.len() == 1 {
                "松开鼠标导入 Markdown 笔记".to_string()
            } else {
                format!("松开鼠标导入 {} 个文件", paths.len())
            };
            root = root.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(accent.opacity(0.10))
                    .child(
                        div()
                            .px(px(18.))
                            .py(px(12.))
                            .rounded(px(10.))
                            .bg(card)
                            .border_1()
                            .border_color(accent)
                            .text_size(px(13.))
                            .text_color(ink)
                            .child(hint),
                    ),
            );
        }
        if let Some(msg) = notice {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(12.))
                    .right(px(16.))
                    .px(px(12.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(card)
                    .border_1()
                    .border_color(line)
                    .text_size(px(11.5))
                    .text_color(accent)
                    .child(msg),
            );
        }
        root.into_any_element()
    }
}
