use std::path::PathBuf;
use std::time::Instant;

use super::*;
use crate::assets::{self, Icon};

const SHOW_TYPE_MIN_WIDTH: f32 = 520.0;
const SHOW_MOD_MIN_WIDTH: f32 = 430.0;

fn icon_and_color(entry: &FileEntry) -> (Icon, Hsla) {
    if entry.is_drive {
        return (Icon::Drive, theme::accent());
    }
    if entry.is_dir {
        return (Icon::Files, theme::hex(0xd4a72c));
    }
    if crate::views::is_image_ext(&entry.ext) {
        return (Icon::Image, theme::hex(0xd946ef));
    }
    if crate::views::is_video_ext(&entry.ext) || crate::views::is_audio_ext(&entry.ext) {
        return (Icon::Media, theme::hex(0x7c3aed));
    }
    match entry.ext.as_str() {
        "md" | "markdown" | "mdown" | "mkd" => (Icon::Markdown, theme::hex(0x2563eb)),
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "xz" | "txz" | "zst" | "zstd" | "tzst"
        | "bz2" | "tbz2" | "iso" => (Icon::Archive, theme::hex(0xb45309)),
        "pdf" => (Icon::Read, theme::danger()),
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "wps" => {
            (Icon::Office, theme::hex(0x2563eb))
        }
        "exe" | "msi" | "bat" | "cmd" => (Icon::Chip, theme::hex(0x0284c7)),
        "torrent" | "m3u8" | "crdownload" => (Icon::Download, theme::hex(0x16a34a)),
        "js" | "tsx" | "jsx" | "json" | "html" | "css" => (Icon::File, theme::hex(0xca8a04)),
        "txt" | "log" | "xml" | "yaml" | "yml" | "toml" | "ini" | "csv" | "rs" | "py" | "c"
        | "cpp" | "h" | "java" | "go" | "sql" => (Icon::Text, theme::hex(0x475569)),
        _ => (Icon::File, theme::ink2()),
    }
}

pub(crate) fn file_icon(entry: &FileEntry, size: f32) -> AnyElement {
    let (icon, color) = icon_and_color(entry);
    div()
        .w(px(size + 4.))
        .h(px(size + 4.))
        .flex()
        .items_center()
        .justify_center()
        .child(assets::icon_raw(icon, size, color))
        .into_any_element()
}

pub(crate) fn large_file_icon(entry: &FileEntry, size: f32) -> AnyElement {
    let (icon, color) = icon_and_color(entry);
    div()
        .w(px(size + 14.))
        .h(px(size + 14.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px((size + 14.) * 0.24))
        .bg(color.opacity(0.12))
        .child(assets::icon_raw(icon, size, color))
        .into_any_element()
}

impl Omall {
    pub(super) fn file_row_icon(&mut self, entry: &FileEntry, size: f32) -> AnyElement {
        if crate::views::is_image_ext(&entry.ext)
            && let Some(handle) = self.files.image_thumb(&entry.path)
        {
            let box_size = size + 5.;
            return div()
                .w(px(box_size))
                .h(px(box_size))
                .flex_shrink_0()
                .rounded(px(3.))
                .overflow_hidden()
                .bg(theme::panel_bg())
                .child(img(handle).size_full().object_fit(ObjectFit::Cover))
                .into_any_element();
        }
        if crate::views::is_video_ext(&entry.ext)
            && let Some(handle) = self.files.video_thumb(&entry.path)
        {
            let box_size = size + 5.;
            return div()
                .w(px(box_size))
                .h(px(box_size))
                .flex_shrink_0()
                .rounded(px(3.))
                .overflow_hidden()
                .bg(theme::panel_bg())
                .child(img(handle).size_full().object_fit(ObjectFit::Cover))
                .into_any_element();
        }
        if !entry.is_dir
            && crate::files::has_embedded_icon(&entry.ext)
            && let Some(handle) = self.files.shell_icon(&entry.path)
        {
            return div()
                .w(px(size + 5.))
                .h(px(size + 5.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    img(handle)
                        .w(px(size))
                        .h(px(size))
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element();
        }
        file_icon(entry, size)
    }

    fn file_large_icon(&mut self, entry: &FileEntry, size: f32) -> AnyElement {
        if crate::views::is_image_ext(&entry.ext)
            && let Some(handle) = self.files.image_thumb(&entry.path)
        {
            let box_size = size + 14.;
            return div()
                .w(px(box_size))
                .h(px(box_size))
                .rounded(px(box_size * 0.24))
                .overflow_hidden()
                .bg(theme::panel_bg())
                .child(img(handle).size_full().object_fit(ObjectFit::Cover))
                .into_any_element();
        }
        if crate::views::is_video_ext(&entry.ext)
            && let Some(handle) = self.files.video_thumb(&entry.path)
        {
            let box_size = size + 14.;
            return div()
                .w(px(box_size))
                .h(px(box_size))
                .rounded(px(box_size * 0.24))
                .overflow_hidden()
                .bg(theme::panel_bg())
                .child(img(handle).size_full().object_fit(ObjectFit::Cover))
                .into_any_element();
        }
        if !entry.is_dir
            && crate::files::has_embedded_icon(&entry.ext)
            && let Some(handle) = self.files.shell_icon(&entry.path)
        {
            let box_size = size + 14.;
            return div()
                .w(px(box_size))
                .h(px(box_size))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(box_size * 0.24))
                .child(
                    img(handle)
                        .w(px(size))
                        .h(px(size))
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element();
        }
        large_file_icon(entry, size)
    }

    fn files_row_click(
        &mut self,
        pane_idx: usize,
        idx: usize,
        entry: &FileEntry,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ev.button != MouseButton::Left {
            return;
        }
        if self.files.active_pane_index() != pane_idx {
            self.files.activate_pane(pane_idx, window, cx);
        }
        let now = Instant::now();
        let is_double = ev.click_count >= 2
            || self.files.last_click.is_some_and(|(i, t)| {
                i == idx && now.duration_since(t).as_millis() < DOUBLE_CLICK_MS
            });
        if is_double {
            self.files.double_click_select(idx);
            self.open_files_entry(entry, window, cx);
        } else {
            self.files.last_click = Some((idx, now));
            self.files
                .click_select(idx, ev.modifiers.control, ev.modifiers.shift);
            self.files.focus.focus(window, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn files_row_right_click(
        &mut self,
        pane_idx: usize,
        idx: usize,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.files.active_pane_index() != pane_idx {
            self.files.activate_pane(pane_idx, window, cx);
        }
        if !self.files.active_pane().selected.contains(&idx) {
            self.files.click_select(idx, false, false);
        } else {
            self.files.active_pane_mut().cursor = Some(idx);
            self.files.refresh_preview();
        }
        let pos = match self.files.root_bounds.get() {
            Some((ox, oy, w, h)) => (
                (ev.position.x.as_f32() - ox)
                    .clamp(4.0, (w - super::CONTEXT_MENU_W - 8.0).max(4.0)),
                (ev.position.y.as_f32() - oy)
                    .clamp(4.0, (h - super::CONTEXT_MENU_MAX_H - 8.0).max(4.0)),
            ),
            None => (16.0, 16.0),
        };
        self.files.context_menu = Some(pos);
        self.files.focus.focus(window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn handle_files_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modal_blocks_pane_keys() {
            return true;
        }
        if self.files.conflict_dialog.is_some() {
            let handled = self.files.handle_conflict_key(ev);
            cx.notify();
            return handled;
        }
        if self.files.lock_dialog.is_some() {
            let handled = self.files.handle_lock_key(ev);
            cx.notify();
            return handled;
        }
        if self.files.assoc_dialog.is_some() {
            let handled = self.files.handle_assoc_key(ev);
            cx.notify();
            return handled;
        }
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control;
        let shift = ev.keystroke.modifiers.shift;
        let alt = ev.keystroke.modifiers.alt;
        if self.files.search_active() && !ctrl && !alt {
            let len = self.files.search_results.len();
            let handled = match key {
                "up" => {
                    self.files.search_selected = self.files.search_selected.saturating_sub(1);
                    true
                }
                "down" => {
                    if len > 0 {
                        self.files.search_selected = (self.files.search_selected + 1).min(len - 1);
                    }
                    true
                }
                "home" => {
                    self.files.search_selected = 0;
                    true
                }
                "end" => {
                    self.files.search_selected = len.saturating_sub(1);
                    true
                }
                "enter" => {
                    if let Some(hit) = self
                        .files
                        .search_results
                        .get(self.files.search_selected)
                        .cloned()
                    {
                        self.open_search_hit(&hit, window, cx);
                    }
                    true
                }
                _ => false,
            };
            if handled {
                cx.notify();
                return true;
            }
        }
        if ctrl && key == "f" {
            self.files
                .query_input
                .update(cx, |st, cx| st.focus(window, cx));
            return true;
        }
        if alt && key == "d" {
            self.files.begin_path_edit(window, cx);
            return true;
        }
        if ctrl && key == "r" {
            self.files.refresh();
            return true;
        }
        if ctrl && key == "d" {
            self.files.begin_delete();
            return true;
        }
        if ctrl && key == "space" {
            self.files.toggle_cursor_selection();
            return true;
        }
        if ctrl
            && matches!(
                key,
                "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown"
            )
        {
            let handled = self.files.nav_key(key, false, true);
            if handled {
                self.files.last_click = None;
                cx.notify();
            }
            return handled;
        }
        if ctrl && key == "enter" {
            let dirs: Vec<PathBuf> = self
                .files
                .selected_entries()
                .into_iter()
                .filter(|e| e.is_dir)
                .take(8)
                .map(|e| e.path)
                .collect();
            if dirs.is_empty() {
                self.files.notice = Some("请选择要打开的文件夹".into());
                return true;
            }
            for dir in dirs {
                self.files.open_dir_new_tab(dir, window, cx);
            }
            return true;
        }
        if alt && key == "enter" {
            self.files.open_entry_properties(window);
            return true;
        }
        if ctrl && shift {
            let mode = match key {
                "1" | "2" | "3" | "4" => Some(ViewMode::Icons),
                "5" => Some(ViewMode::List),
                "6" => Some(ViewMode::Details),
                "7" | "8" => Some(ViewMode::Columns),
                "9" => Some(ViewMode::Photos),
                _ => None,
            };
            if let Some(mode) = mode {
                self.files.set_view_mode(mode, cx);
                return true;
            }
        }
        if (shift && key == "f10") || key == "contextmenu" || key == "menu" {
            let pos = match self.files.root_bounds.get() {
                Some((_ox, _oy, w, h)) => (
                    (w * 0.35).clamp(4.0, (w - super::CONTEXT_MENU_W - 8.0).max(4.0)),
                    (h * 0.3).clamp(4.0, (h - super::CONTEXT_MENU_MAX_H - 8.0).max(4.0)),
                ),
                None => (16.0, 16.0),
            };
            self.files.context_menu = Some(pos);
            self.files.focus.focus(window, cx);
            return true;
        }
        if ctrl && key == "l" {
            self.files.begin_path_edit(window, cx);
            return true;
        }
        if ctrl && shift && (key == "n") {
            self.files.new_folder();
            return true;
        }
        if ctrl && shift && key == "c" {
            self.files.copy_selected_path();
            return true;
        }
        if ctrl && key == "c" {
            self.files.copy_selection(false);
            return true;
        }
        if ctrl && key == "x" {
            self.files.copy_selection(true);
            return true;
        }
        if ctrl && key == "v" {
            self.files.paste();
            return true;
        }
        if ctrl && key == "z" && !shift {
            self.files.undo();
            return true;
        }
        if (ctrl && key == "y") || (ctrl && shift && key == "z") {
            self.files.redo();
            return true;
        }
        if ctrl && key == "a" {
            self.files.select_all();
            return true;
        }
        if ctrl && key == "h" {
            self.files.toggle_hidden(cx);
            return true;
        }
        if ctrl && key == "t" {
            self.files.new_tab(window, cx);
            return true;
        }
        if ctrl && key == "w" {
            let idx = self.files.active_tab;
            self.files.close_tab(idx, window, cx);
            return true;
        }
        if ctrl && key == "tab" {
            self.files.next_tab(if shift { -1 } else { 1 }, window, cx);
            return true;
        }
        if ctrl && key == "pagedown" {
            self.files.next_tab(1, window, cx);
            return true;
        }
        if ctrl && key == "pageup" {
            self.files.next_tab(-1, window, cx);
            return true;
        }
        if alt && key == "left" {
            self.files.go_back(window, cx);
            return true;
        }
        if alt && key == "right" {
            self.files.go_forward(window, cx);
            return true;
        }
        if alt && key == "up" {
            self.files.go_up(window, cx);
            return true;
        }
        if ctrl {
            return false;
        }
        let handled = match key {
            "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown" => {
                self.files.nav_key(key, shift, ctrl)
            }
            "enter" => {
                if matches!(self.files.active_pane().location, Location::RecycleBin) {
                    if let Some(entry) = self.files.selected_entry() {
                        self.files.restore_recycle_entry(&entry);
                    }
                } else if let Some(entry) = self.files.selected_entry() {
                    self.open_files_entry(&entry, window, cx);
                }
                true
            }
            "backspace" => {
                self.files.go_up(window, cx);
                true
            }
            "delete" => {
                if shift {
                    self.files.begin_permanent_delete();
                } else {
                    self.files.begin_delete();
                }
                true
            }
            "f2" => {
                self.files.begin_rename(window, cx);
                true
            }
            "f5" => {
                self.files.refresh();
                true
            }
            "space" => {
                self.files.toggle_preview();
                true
            }
            "escape" => {
                let had_overlay = self.files.path_menu_open
                    || self.files.path_editing
                    || self.files.rename_target.is_some()
                    || !self.files.delete_targets.is_empty();
                self.files.path_menu_open = false;
                self.files.path_editing = false;
                self.files.cancel_rename();
                self.files.cancel_delete();
                if !had_overlay {
                    if !self.files.active_pane().query.is_empty() {
                        self.files.set_query(String::new());
                        self.files
                            .query_input
                            .update(cx, |st, cx| st.set_value("", window, cx));
                    } else {
                        self.files.clear_selection();
                    }
                }
                true
            }
            _ => false,
        };
        if handled {
            self.files.last_click = None;
            cx.notify();
        }
        handled
    }

    pub(super) fn render_files_pane(
        &mut self,
        pane_idx: usize,
        _active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = theme::card();
        let paper = theme::panel_bg();
        let bg_path = cx.global::<Prefs>().files_background_image.clone();
        let has_bg_image = bg_path.is_some_and(|path| self.files.background_image_state(&path).0);
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let view_mode = self.files.view_mode;
        let ui_scale = self.files.ui_scale();
        let split = self.files.has_split();

        let tab_i = self.files.active_tab;
        let (loc, entries_len, loading, error, sort, asc, top_row, h_col, is_recycle) = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            (
                pane.location.clone(),
                pane.entries.len(),
                pane.loading,
                pane.error.clone(),
                pane.sort,
                pane.asc,
                pane.top_row,
                pane.h_col,
                matches!(pane.location, Location::RecycleBin),
            )
        };

        let vp = self.files.viewport.get();
        let (vp_w, vp_h) = self.files.viewport_size();

        // 拆分视图下每个窗格自己的标题条
        let pane_header = if split {
            let title = loc.title();
            let is_act = self.files.active_pane_index() == pane_idx;
            Some(
                div()
                    .id(SharedString::from(format!("files-pane-header-{pane_idx}")))
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(10.))
                    .bg(if is_act { card } else { theme::window_bg() })
                    .border_b_1()
                    .border_color(line)
                    .cursor_pointer()
                    .child(assets::icon(
                        Icon::Files,
                        13.,
                        if is_act { accent } else { ink2 },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_caption())
                            .text_color(if is_act { ink } else { ink2 })
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(title),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.activate_pane(pane_idx, window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            )
        } else {
            None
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

        let scrolled = move |this: &mut Omall, delta_lines: f32| {
            let mode = this.files.view_mode;
            let (_, vp_h) = this.files.viewport_size();
            let row_h = this.files.row_height_for(mode);
            let page = super::rows_from_height(vp_h, row_h).max(1);
            let pane = &mut this.files.tabs[tab_i].panes[pane_idx];
            match mode {
                ViewMode::Details | ViewMode::Icons | ViewMode::Photos | ViewMode::Columns => {
                    let total = pane.scroll_accum + delta_lines;
                    let whole = total.trunc() as i64;
                    pane.scroll_accum = total - whole as f32;
                    if whole != 0 {
                        let new_top = (pane.top_row as i64 + whole).max(0) as usize;
                        let len = if mode == ViewMode::Photos {
                            pane.entries
                                .iter()
                                .filter(|e| {
                                    crate::views::is_image_ext(&e.ext)
                                        || crate::views::is_video_ext(&e.ext)
                                })
                                .count()
                        } else {
                            pane.entries.len()
                        };
                        let max_top = len.saturating_sub(page);
                        pane.top_row = new_top.min(max_top);
                    }
                }
                ViewMode::List => {
                    let total = pane.scroll_accum + delta_lines * 0.6;
                    let whole = total.trunc() as i64;
                    pane.scroll_accum = total - whole as f32;
                    if whole != 0 {
                        let rows = page.max(1);
                        let cols_total = pane.entries.len().div_ceil(rows);
                        let max_col = cols_total.saturating_sub(1);
                        pane.h_col = (pane.h_col as i64 + whole).clamp(0, max_col as i64) as usize;
                    }
                }
            }
        };

        // ---- 列头（详细信息 / 回收站）----
        let show_details = view_mode == ViewMode::Details || is_recycle;
        let show_type = vp_w >= SHOW_TYPE_MIN_WIDTH;
        let show_mod = vp_w >= SHOW_MOD_MIN_WIDTH;
        let modified_label = if is_recycle {
            "删除时间"
        } else {
            "修改时间"
        };
        let header_row = if show_details {
            let cols: Vec<(&str, Option<SortKey>, f32)> = vec![
                ("名称", Some(SortKey::Name), 0.0),
                (modified_label, Some(SortKey::Modified), 112.0 * ui_scale),
                ("类型", Some(SortKey::Kind), 140.0 * ui_scale),
                ("大小", Some(SortKey::Size), 86.0 * ui_scale),
            ];
            let mut cells: Vec<AnyElement> = Vec::new();
            for (label, key_opt, width) in cols {
                if width > 0.0 {
                    if label == "类型" && !show_type {
                        continue;
                    }
                    if label == modified_label && !show_mod {
                        continue;
                    }
                }
                let Some(key) = key_opt else {
                    continue;
                };
                let is_active_sort = !is_recycle && sort == key;
                let arrow = if is_active_sort {
                    if asc { " ▲" } else { " ▼" }
                } else {
                    ""
                };
                let mut cell = div()
                    .id(SharedString::from(format!("files-head-{pane_idx}-{label}")))
                    .h_full()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(theme::TEXT_CAPTION * ui_scale))
                    .font_weight(if is_active_sort {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if is_active_sort { ink } else { ink2 })
                    .hover(move |s| s.bg(soft))
                    .child(format!("{}{arrow}", crate::i18n::t(label)));
                if width > 0.0 {
                    cell = cell.w(px(width)).flex_shrink_0().pr(px(10. * ui_scale));
                } else {
                    cell = cell.flex_1().min_w_0().pl(px(10.));
                }
                if !is_recycle || key == SortKey::Name || key == SortKey::Modified {
                    cells.push(
                        cell.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            if this.files.active_pane_index() != pane_idx {
                                this.files.activate_pane(pane_idx, window, cx);
                            }
                            this.files.set_sort(key);
                            cx.notify();
                        }))
                        .into_any_element(),
                    );
                } else {
                    cells.push(cell.into_any_element());
                }
            }
            Some(
                div()
                    .h(px((34. * ui_scale).max(28.)))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .bg(theme::panel_bg())
                    .border_b_1()
                    .border_color(line)
                    .children(cells)
                    .into_any_element(),
            )
        } else {
            None
        };

        // ---- 内容 ----
        let empty_state = |msg: String, show_retry: bool, this_id: &'static str| -> AnyElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(theme::space_sm())
                .text_color(ink2)
                .child(assets::icon(Icon::Files, 32., ink2))
                .child(div().text_size(theme::text_label()).child(msg))
                .when(show_retry, |d| {
                    d.child(
                        div()
                            .id(this_id)
                            .h(px(30.))
                            .px(theme::space_md())
                            .flex()
                            .items_center()
                            .rounded(theme::radius_sm())
                            .cursor_pointer()
                            .bg(accent.opacity(0.14))
                            .text_size(theme::text_meta())
                            .text_color(accent)
                            .child(crate::i18n::t("重试"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.refresh();
                                cx.notify();
                            })),
                    )
                })
                .into_any_element()
        };

        let has_error = error.is_some();
        let list_inner: AnyElement = if let Some(err) = error {
            empty_state(err, true, "files-retry")
        } else if entries_len == 0 {
            let msg = if loading {
                crate::i18n::t("正在加载文件夹…").to_string()
            } else if is_recycle {
                crate::i18n::t("回收站为空").to_string()
            } else if !self.files.tabs[tab_i].panes[pane_idx]
                .query
                .trim()
                .is_empty()
            {
                crate::i18n::t("没有匹配搜索条件的项目").to_string()
            } else {
                crate::i18n::t("此文件夹为空").to_string()
            };
            empty_state(msg, false, "files-empty")
        } else {
            match view_mode {
                ViewMode::Details if !is_recycle => self.render_files_details(
                    tab_i, pane_idx, window, cx, vp_w, vp_h, show_type, show_mod,
                ),
                ViewMode::List if !is_recycle => {
                    self.render_files_list(tab_i, pane_idx, window, cx, vp_w, vp_h)
                }
                ViewMode::Icons if !is_recycle => {
                    self.render_files_icons(tab_i, pane_idx, window, cx, vp_w, vp_h)
                }
                ViewMode::Columns if !is_recycle => {
                    self.render_files_columns(tab_i, pane_idx, window, cx, vp_w, vp_h)
                }
                ViewMode::Photos if !is_recycle => {
                    self.render_files_photos(tab_i, pane_idx, window, cx, vp_w, vp_h)
                }
                _ => self.render_files_details(
                    tab_i, pane_idx, window, cx, vp_w, vp_h, show_type, show_mod,
                ),
            }
        };

        let rows_page = super::rows_from_height(
            vp_h,
            self.files.row_height_for(if is_recycle {
                ViewMode::Details
            } else {
                view_mode
            }),
        );
        let total_rows = if show_details {
            entries_len
        } else {
            match view_mode {
                ViewMode::Icons => {
                    let cols = ((vp_w - VP_PAD * 2.0) / (ICON_CELL_W * ui_scale))
                        .floor()
                        .max(1.0) as usize;
                    entries_len.div_ceil(cols)
                }
                ViewMode::Photos => {
                    let cols = ((vp_w - VP_PAD * 2.0) / (PHOTO_CELL_W * ui_scale))
                        .floor()
                        .max(1.0) as usize;
                    let imgs = self.files.tabs[tab_i].panes[pane_idx]
                        .entries
                        .iter()
                        .filter(|e| {
                            crate::views::is_image_ext(&e.ext) || crate::views::is_video_ext(&e.ext)
                        })
                        .count();
                    imgs.div_ceil(cols)
                }
                _ => entries_len,
            }
        };
        let scrollbar = if matches!(
            view_mode,
            ViewMode::Details | ViewMode::Icons | ViewMode::Photos
        ) && total_rows > rows_page
            && !has_error
            && !is_recycle
        {
            let view_h = vp.map(|b| b.3).unwrap_or(vp_h);
            let track_h = (view_h - 8.0).max(0.0);
            let frac = rows_page as f32 / total_rows.max(1) as f32;
            let thumb_h = (track_h * frac).clamp(24.0, track_h.max(24.0)).min(track_h);
            let max_top = total_rows.saturating_sub(rows_page);
            let ratio = if max_top > 0 {
                top_row.min(max_top) as f32 / max_top as f32
            } else {
                0.0
            };
            let thumb_top = ratio * (track_h - thumb_h).max(0.0);
            Some(
                div()
                    .id(SharedString::from(format!("files-scroll-{pane_idx}")))
                    .absolute()
                    .right(px(0.))
                    .top(px(0.))
                    .w(px(12.))
                    .h_full()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            if let Some((_, y, _, h)) = this.files.viewport.get()
                                && h > 1.0
                            {
                                let ratio = ((ev.position.y.as_f32() - y) / h).clamp(0.0, 1.0);
                                let (_, vp_h) = this.files.viewport_size();
                                let row_h = this.files.row_height_for(this.files.view_mode);
                                let page = super::rows_from_height(vp_h, row_h).max(1);
                                let pane = &mut this.files.tabs[tab_i].panes[pane_idx];
                                let max_top = total_rows.saturating_sub(page);
                                pane.top_row =
                                    ((ratio * max_top as f32).round() as usize).min(max_top);
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .absolute()
                            .right(px(3.))
                            .top(px(4.))
                            .w(px(6.))
                            .h(px(track_h))
                            .rounded_full()
                            .bg(line.opacity(0.6))
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(px(thumb_top))
                                    .w_full()
                                    .h(px(thumb_h))
                                    .rounded_full()
                                    .bg(accent.opacity(0.7)),
                            ),
                    )
                    .into_any_element(),
            )
        } else if matches!(view_mode, ViewMode::List) && !is_recycle {
            let rows =
                super::rows_from_height(vp_h, self.files.row_height_for(ViewMode::List)).max(1);
            let cols_total = entries_len.div_ceil(rows);
            let visible_cols = ((vp_w - VP_PAD * 2.0) / (COLUMN_W * ui_scale))
                .floor()
                .max(1.0) as usize;
            if cols_total > visible_cols {
                let frac = visible_cols as f32 / cols_total.max(1) as f32;
                let thumb_w = (vp_w * frac).clamp(24.0, vp_w);
                let max_col = cols_total.saturating_sub(visible_cols);
                let ratio = if max_col > 0 {
                    h_col.min(max_col) as f32 / max_col as f32
                } else {
                    0.0
                };
                Some(
                    div()
                        .absolute()
                        .left_0()
                        .bottom(px(0.))
                        .h(px(8.))
                        .w_full()
                        .child(
                            div()
                                .absolute()
                                .left(px(ratio * (vp_w - thumb_w).max(0.0)))
                                .top(px(2.))
                                .w(px(thumb_w))
                                .h(px(4.))
                                .rounded_full()
                                .bg(accent.opacity(0.5)),
                        )
                        .into_any_element(),
                )
            } else {
                None
            }
        } else {
            None
        };

        let list_inner_el = div()
            .size_full()
            .relative()
            .child(bounds_probe)
            .child(list_inner)
            .when_some(scrollbar, |d, sb| d.child(sb))
            .into_any_element();

        let focus = self.files.focus.clone();
        let viewport = div()
            .id(SharedString::from(format!("files-viewport-{pane_idx}")))
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .when(!has_bg_image, |d| d.bg(paper))
            .overflow_hidden()
            .track_focus(&focus)
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _window, cx| {
                if this.files.active_pane_index() != pane_idx {
                    this.files.activate_pane(pane_idx, _window, cx);
                }
                if ev.modifiers.control {
                    let delta = match ev.delta {
                        ScrollDelta::Lines(p) => p.y,
                        ScrollDelta::Pixels(p) => p.y.as_f32() / 48.0,
                        ScrollDelta::Pages(p) => p.y * 20.0,
                    };
                    if this.files.adjust_ui_scale(delta) {
                        this.files.notice = Some(format!(
                            "项目大小：{}%",
                            (this.files.ui_scale() * 100.0).round() as i32
                        ));
                        cx.notify();
                    }
                    return;
                }
                let lines = match ev.delta {
                    ScrollDelta::Lines(p) => -p.y,
                    ScrollDelta::Pixels(p) => -p.y.as_f32() / 28.0,
                    ScrollDelta::Pages(p) => -p.y * 20.0,
                };
                scrolled(this, lines);
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                if this.files.active_pane_index() != pane_idx {
                    this.files.activate_pane(pane_idx, window, cx);
                }
                if this.handle_files_key(ev, window, cx) {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.files.focus.focus(window, cx);
                    if !this.files.active_pane().selected.is_empty() {
                        this.files.clear_selection();
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    this.files.clear_selection();
                    let pos = match this.files.root_bounds.get() {
                        Some((ox, oy, w, h)) => (
                            (ev.position.x.as_f32() - ox)
                                .clamp(4.0, (w - super::CONTEXT_MENU_W - 8.0).max(4.0)),
                            (ev.position.y.as_f32() - oy)
                                .clamp(4.0, (h - super::CONTEXT_MENU_MAX_H - 8.0).max(4.0)),
                        ),
                        None => (16.0, 16.0),
                    };
                    this.files.context_menu = Some(pos);
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .on_drag_move(cx.listener(
                |this, e: &DragMoveEvent<super::dnd::FilesDrag>, _window, cx| {
                    this.files.clear_drag_hover(&e.event.modifiers);
                    cx.notify();
                },
            ))
            .on_drop(
                cx.listener(|this, drag: &super::dnd::FilesDrag, _window, cx| {
                    this.files.perform_drop_background(drag.clone());
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(list_inner_el);

        div()
            .id(SharedString::from(format!("files-pane-{pane_idx}")))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when_some(pane_header, |d, h| d.child(h))
            .when_some(header_row, |d, h| d.child(h))
            .child(viewport)
            .into_any_element()
    }

    fn render_files_details(
        &mut self,
        tab_i: usize,
        pane_idx: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
        _vp_w: f32,
        vp_h: f32,
        show_type: bool,
        show_mod: bool,
    ) -> AnyElement {
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let s = self.files.ui_scale();
        let row_h = (ROW_HEIGHT * s * crate::theme::density_scale()).round();
        let (total, top_row) = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            (pane.entries.len(), pane.top_row)
        };
        let rows = super::rows_from_height(vp_h, row_h);
        let max_top = total.saturating_sub(rows);
        let top = top_row.min(max_top);
        let end = (top + rows).min(total);
        let selected: Vec<bool> = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            (top..end).map(|i| pane.selected.contains(&i)).collect()
        };
        let mut row_els: Vec<AnyElement> = Vec::new();
        for (offset, i) in (top..end).enumerate() {
            let entry = {
                let pane = &self.files.tabs[tab_i].panes[pane_idx];
                pane.entries[i].clone()
            };
            let is_sel = selected[offset];
            let icon_el = self.file_row_icon(&entry, 15. * s);
            let modified = super::format_relative_time(entry.modified);
            let size_text = if entry.is_dir {
                String::new()
            } else {
                crate::large_text::format_size(entry.size)
            };
            let kind_text = entry.kind_text();
            let entry_for_click = entry.clone();
            let drag_payload = self.files.drag_for_row(tab_i, pane_idx, i);
            let drop_hi =
                entry.is_dir && self.files.drag_hover.as_deref() == Some(entry.path.as_path());
            row_els.push(
                super::dnd::with_item_drag(
                    div()
                        .id(SharedString::from(format!("files-row-{pane_idx}-{i}")))
                        .h(px(row_h))
                        .w_full()
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .cursor_pointer()
                        .when(is_sel, |d| d.bg(theme::accent_soft()))
                        .hover(move |s| s.bg(accent.opacity(0.05)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                this.files_row_click(pane_idx, i, &entry_for_click, ev, window, cx);
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                this.files_row_right_click(pane_idx, i, ev, window, cx);
                            }),
                        )
                        .child(
                            div()
                                .w(px(30.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon_el),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(theme::TEXT_BODY * s))
                                .text_color(ink)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(entry.name.clone()),
                        )
                        .when(show_mod, |d| {
                            d.child(
                                div()
                                    .w(px(112. * s))
                                    .flex_shrink_0()
                                    .pr(px(10. * s))
                                    .text_size(px(theme::TEXT_META * s))
                                    .text_color(ink2)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(modified),
                            )
                        })
                        .when(show_type, |d| {
                            d.child(
                                div()
                                    .w(px(140. * s))
                                    .flex_shrink_0()
                                    .pr(px(10. * s))
                                    .text_size(px(theme::TEXT_META * s))
                                    .text_color(ink2)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(kind_text),
                            )
                        })
                        .child(
                            div()
                                .w(px(86. * s))
                                .flex_shrink_0()
                                .pr(px(10. * s))
                                .flex()
                                .text_size(px(theme::TEXT_META * s))
                                .text_color(ink2)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(size_text),
                        ),
                    cx,
                    drag_payload,
                    entry.path.clone(),
                    entry.is_dir,
                    drop_hi,
                )
                .into_any_element(),
            );
        }
        div()
            .pt(px(VP_PAD))
            .pb(px(VP_PAD))
            .flex()
            .flex_col()
            .children(row_els)
            .into_any_element()
    }

    fn render_files_list(
        &mut self,
        tab_i: usize,
        pane_idx: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
        _vp_w: f32,
        vp_h: f32,
    ) -> AnyElement {
        let ink = theme::ink();
        let accent = theme::accent();
        let s = self.files.ui_scale();
        let list_row_h = (LIST_ROW_HEIGHT * s * crate::theme::density_scale()).round();
        let (total, h_col) = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            (pane.entries.len(), pane.h_col)
        };
        let rows = super::rows_from_height(vp_h, list_row_h);
        let col_w = (COLUMN_W * s).round();
        let cols_total = total.div_ceil(rows).max(1);
        let start_col = h_col.min(cols_total - 1);
        let base = start_col * rows;
        let entries: Vec<FileEntry> = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            pane.entries[base..total].to_vec()
        };
        let selected: Vec<bool> = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            (base..total).map(|i| pane.selected.contains(&i)).collect()
        };
        let mut cols: Vec<AnyElement> = Vec::new();
        for col in start_col..cols_total {
            let start = col * rows;
            let end = ((col + 1) * rows).min(total);
            if start >= end {
                break;
            }
            let mut items: Vec<AnyElement> = Vec::new();
            for i in start..end {
                let entry = entries[i - base].clone();
                let is_sel = selected[i - base];
                let icon_el = self.file_row_icon(&entry, 15. * s);
                let entry_click = entry.clone();
                let drag_payload = self.files.drag_for_row(tab_i, pane_idx, i);
                let drop_hi =
                    entry.is_dir && self.files.drag_hover.as_deref() == Some(entry.path.as_path());
                items.push(
                    super::dnd::with_item_drag(
                        div()
                            .id(SharedString::from(format!("files-list-{pane_idx}-{i}")))
                            .h(px(list_row_h))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(8. * s))
                            .px(px(8. * s))
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .when(is_sel, |d| d.bg(theme::accent_soft()))
                            .hover(move |s| s.bg(accent.opacity(0.05)))
                            .child(icon_el)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(theme::TEXT_LABEL * s))
                                    .text_color(ink)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(entry.name.clone()),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    this.files_row_click(pane_idx, i, &entry_click, ev, window, cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    this.files_row_right_click(pane_idx, i, ev, window, cx);
                                }),
                            ),
                        cx,
                        drag_payload,
                        entry.path.clone(),
                        entry.is_dir,
                        drop_hi,
                    )
                    .into_any_element(),
                );
            }
            cols.push(
                div()
                    .absolute()
                    .top(px(VP_PAD))
                    .left(px(VP_PAD + (col - start_col) as f32 * col_w))
                    .w(px(col_w - 6.))
                    .flex()
                    .flex_col()
                    .children(items)
                    .into_any_element(),
            );
        }
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .children(cols)
            .into_any_element()
    }

    fn render_files_icons(
        &mut self,
        tab_i: usize,
        pane_idx: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
        vp_w: f32,
        vp_h: f32,
    ) -> AnyElement {
        let ink = theme::ink();
        let accent = theme::accent();
        let s = self.files.ui_scale();
        let cell_w = (ICON_CELL_W * s).round();
        let cell_h = (ICON_CELL_H * s).round();
        let (total, top_row) = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            (pane.entries.len(), pane.top_row)
        };
        let cols = ((vp_w - VP_PAD * 2.0) / cell_w).floor().max(1.0) as usize;
        let rows_page = super::rows_from_height(vp_h, cell_h);
        let total_rows = total.div_ceil(cols);
        let max_top = total_rows.saturating_sub(rows_page);
        let top = top_row.min(max_top);
        let start = top * cols;
        let end = ((top + rows_page) * cols).min(total);
        let entries: Vec<FileEntry> = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            pane.entries[start..end].to_vec()
        };
        let selected: Vec<bool> = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            (start..end)
                .map(|idx| pane.selected.contains(&idx))
                .collect()
        };
        let mut row_els: Vec<AnyElement> = Vec::new();
        let mut i = start;
        while i < end {
            let row_end = (i + cols).min(end);
            let mut cells: Vec<AnyElement> = Vec::new();
            for idx in i..row_end {
                let entry = entries[idx - start].clone();
                let is_sel = selected[idx - start];
                let icon_el = self.file_large_icon(&entry, 36. * s);
                let entry_click = entry.clone();
                let drag_payload = self.files.drag_for_row(tab_i, pane_idx, idx);
                let drop_hi =
                    entry.is_dir && self.files.drag_hover.as_deref() == Some(entry.path.as_path());
                cells.push(
                    super::dnd::with_item_drag(
                        div()
                            .id(SharedString::from(format!("files-icon-{pane_idx}-{idx}")))
                            .w(px(cell_w))
                            .h(px(cell_h))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(5. * s))
                            .rounded(theme::radius_sm())
                            .cursor_pointer()
                            .when(is_sel, |d| d.bg(theme::accent_soft()))
                            .hover(move |s| s.bg(accent.opacity(0.05)))
                            .child(icon_el)
                            .child(
                                div()
                                    .max_w(px(cell_w - 12. * s))
                                    .text_size(px(theme::TEXT_LABEL * s))
                                    .line_height(relative(1.25))
                                    .text_color(ink)
                                    .text_center()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(entry.name.clone()),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    this.files_row_click(
                                        pane_idx,
                                        idx,
                                        &entry_click,
                                        ev,
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    this.files_row_right_click(pane_idx, idx, ev, window, cx);
                                }),
                            ),
                        cx,
                        drag_payload,
                        entry.path.clone(),
                        entry.is_dir,
                        drop_hi,
                    )
                    .into_any_element(),
                );
            }
            row_els.push(
                div()
                    .w_full()
                    .h(px(cell_h))
                    .flex()
                    .children(cells)
                    .into_any_element(),
            );
            i = row_end;
        }
        div()
            .size_full()
            .overflow_hidden()
            .pt(px(VP_PAD))
            .flex()
            .flex_col()
            .children(row_els)
            .into_any_element()
    }

    fn render_files_photos(
        &mut self,
        tab_i: usize,
        pane_idx: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
        vp_w: f32,
        vp_h: f32,
    ) -> AnyElement {
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let card = theme::panel_bg();
        let s = self.files.ui_scale();
        let cell_w = (PHOTO_CELL_W * s).round();
        let cell_h = (PHOTO_CELL_H * s).round();
        let (filtered, top_row) = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            let filtered = pane
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    crate::views::is_image_ext(&e.ext) || crate::views::is_video_ext(&e.ext)
                })
                .map(|(i, _)| i)
                .collect::<Vec<usize>>();
            (filtered, pane.top_row)
        };
        if filtered.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(theme::space_sm())
                .text_color(ink2)
                .child(assets::icon(Icon::ViewPhotos, 32., ink2))
                .child(
                    div()
                        .text_size(theme::text_label())
                        .child(crate::i18n::t("此文件夹没有图片或视频")),
                )
                .into_any_element();
        }
        let cols = ((vp_w - VP_PAD * 2.0) / cell_w).floor().max(1.0) as usize;
        let rows_page = super::rows_from_height(vp_h, cell_h);
        let total_rows = filtered.len().div_ceil(cols);
        let max_top = total_rows.saturating_sub(rows_page);
        let top = top_row.min(max_top);
        let start_item = top * cols;
        let end_item = ((top + rows_page) * cols).min(filtered.len());
        let visible: Vec<(usize, FileEntry, bool)> = {
            let pane = &self.files.tabs[tab_i].panes[pane_idx];
            (start_item..end_item)
                .map(|fi| {
                    let idx = filtered[fi];
                    (idx, pane.entries[idx].clone(), pane.selected.contains(&idx))
                })
                .collect()
        };
        let mut row_els: Vec<AnyElement> = Vec::new();
        let mut p = start_item;
        while p < end_item {
            let row_end = (p + cols).min(end_item);
            let mut cells: Vec<AnyElement> = Vec::new();
            for fi in p..row_end {
                let (idx, entry, is_sel) = {
                    let (idx, entry, is_sel) = &visible[fi - start_item];
                    (*idx, entry.clone(), *is_sel)
                };
                let thumb = if crate::views::is_image_ext(&entry.ext) {
                    self.files.image_thumb(&entry.path)
                } else if crate::views::is_video_ext(&entry.ext) {
                    self.files.video_thumb(&entry.path)
                } else {
                    None
                };
                let preview_el: AnyElement = match thumb {
                    Some(handle) => img(handle)
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .into_any_element(),
                    None => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(self.file_large_icon(&entry, 42. * s))
                        .into_any_element(),
                };
                let entry_click = entry.clone();
                let drag_payload = self.files.drag_for_row(tab_i, pane_idx, idx);
                let drop_hi =
                    entry.is_dir && self.files.drag_hover.as_deref() == Some(entry.path.as_path());
                cells.push(
                    super::dnd::with_item_drag(
                        div()
                            .id(SharedString::from(format!("files-photo-{pane_idx}-{idx}")))
                            .w(px(cell_w))
                            .h(px(cell_h))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(5. * s))
                            .p(px(6. * s))
                            .rounded(theme::radius_md())
                            .cursor_pointer()
                            .when(is_sel, |d| d.bg(theme::accent_soft()))
                            .hover(move |s| s.bg(accent.opacity(0.05)))
                            .child(
                                div()
                                    .w_full()
                                    .flex_1()
                                    .min_h_0()
                                    .rounded(theme::radius_sm())
                                    .overflow_hidden()
                                    .bg(card)
                                    .border_1()
                                    .border_color(line)
                                    .child(preview_el),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .text_size(px(theme::TEXT_MICRO * s))
                                    .text_color(ink)
                                    .text_center()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(entry.name.clone()),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    this.files_row_click(
                                        pane_idx,
                                        idx,
                                        &entry_click,
                                        ev,
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    this.files_row_right_click(pane_idx, idx, ev, window, cx);
                                }),
                            ),
                        cx,
                        drag_payload,
                        entry.path.clone(),
                        entry.is_dir,
                        drop_hi,
                    )
                    .into_any_element(),
                );
            }
            row_els.push(
                div()
                    .w_full()
                    .h(px(cell_h))
                    .flex()
                    .children(cells)
                    .into_any_element(),
            );
            p = row_end;
        }
        div()
            .size_full()
            .overflow_hidden()
            .p(px(VP_PAD))
            .flex()
            .flex_col()
            .children(row_els)
            .into_any_element()
    }

    fn render_files_columns(
        &mut self,
        tab_i: usize,
        pane_idx: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
        vp_w: f32,
        vp_h: f32,
    ) -> AnyElement {
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let s = self.files.ui_scale();
        let row_h = (ROW_HEIGHT * s * crate::theme::density_scale()).round();
        let current_dir = match self.files.tabs[tab_i].panes[pane_idx].location.clone() {
            Location::Dir(p) => p,
            _ => return div().into_any_element(),
        };
        let show_hidden = self.files.tabs[tab_i].panes[pane_idx].show_hidden;
        let mut chain: Vec<PathBuf> = current_dir.ancestors().map(|p| p.to_path_buf()).collect();
        chain.reverse();
        let col_w = (COLUMN_W * s).round();
        let visible_cols = ((vp_w - VP_PAD * 2.0) / col_w).floor().max(1.0) as usize;
        let start_col = chain.len().saturating_sub(visible_cols);
        let limit = ((vp_h - VP_PAD * 2.0) / row_h).ceil().max(1.0) as usize + 4;
        let mut cols_el: Vec<AnyElement> = Vec::new();
        for (ci, dir) in chain.iter().enumerate().skip(start_col) {
            let is_current = dir == &current_dir;
            let entries: Rc<Vec<FileEntry>> = if is_current {
                // 当前列每帧都要渲染，只复制视口可见行数，避免大目录整表深拷贝。
                let pane = &self.files.tabs[tab_i].panes[pane_idx];
                Rc::new(pane.entries.iter().take(limit).cloned().collect())
            } else if let Some(cached) = self.files.ensure_column_loaded(dir, show_hidden) {
                cached
            } else {
                cols_el.push(
                    div()
                        .id(SharedString::from(format!("files-column-{pane_idx}-{ci}")))
                        .w(px(col_w - 1.))
                        .h_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .border_r_1()
                        .border_color(line)
                        .text_size(px(theme::TEXT_LABEL * s))
                        .text_color(ink2)
                        .child(crate::i18n::t("正在加载…"))
                        .into_any_element(),
                );
                continue;
            };
            let mut rows: Vec<AnyElement> = Vec::new();
            for (ri, entry) in entries.iter().take(limit).enumerate() {
                let is_child_in_chain = chain.get(ci + 1).is_some_and(|next| next == &entry.path);
                let is_sel = is_current
                    && self.files.tabs[tab_i].panes[pane_idx]
                        .selected
                        .contains(&ri);
                let icon_el = self.file_row_icon(entry, 13. * s);
                let entry_click = entry.clone();
                let dir_for_click = entry.path.clone();
                let is_dir = entry.is_dir;
                let current_col = is_current;
                let drag_payload = if current_col {
                    Some(self.files.drag_for_row(tab_i, pane_idx, ri))
                } else {
                    None
                };
                let drop_hi = is_dir
                    && current_col
                    && self.files.drag_hover.as_deref() == Some(dir_for_click.as_path());
                rows.push(
                    super::dnd::with_item_drag(
                        div()
                            .id(SharedString::from(format!(
                                "files-col-{pane_idx}-{ci}-{ri}"
                            )))
                            .flex()
                            .items_center()
                            .gap(px(5. * s))
                            .h(px(row_h))
                            .px(px(6. * s))
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .when(is_sel || is_child_in_chain, |d| d.bg(accent.opacity(0.14)))
                            .hover(move |s| s.bg(soft))
                            .child(icon_el)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(theme::TEXT_LABEL * s))
                                    .text_color(ink)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(entry_click.name.clone()),
                            )
                            .when(is_dir, |d| {
                                d.child(assets::icon(Icon::ChevronRight, 10. * s, ink2))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener({
                                    let dir_for_click = dir_for_click.clone();
                                    move |this, ev: &MouseDownEvent, window, cx| {
                                        if !current_col {
                                            if ev.button == MouseButton::Left && is_dir {
                                                this.files.navigate_location(
                                                    Location::Dir(dir_for_click.clone()),
                                                    true,
                                                    window,
                                                    cx,
                                                );
                                            }
                                        } else {
                                            this.files_row_click(
                                                pane_idx,
                                                ri,
                                                &entry_click,
                                                ev,
                                                window,
                                                cx,
                                            );
                                        }
                                        cx.stop_propagation();
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    if current_col {
                                        this.files_row_right_click(pane_idx, ri, ev, window, cx);
                                    }
                                }),
                            ),
                        cx,
                        drag_payload.unwrap_or_else(|| super::dnd::FilesDrag {
                            paths: Vec::new(),
                            from_recycle: false,
                        }),
                        dir_for_click.clone(),
                        is_dir && current_col,
                        drop_hi,
                    )
                    .into_any_element(),
                );
            }
            cols_el.push(
                div()
                    .id(SharedString::from(format!("files-column-{pane_idx}-{ci}")))
                    .w(px(col_w - 1.))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .border_r_1()
                    .border_color(line)
                    .overflow_hidden()
                    .children(rows)
                    .into_any_element(),
            );
        }
        div()
            .size_full()
            .flex()
            .overflow_hidden()
            .children(cols_el)
            .into_any_element()
    }

    pub(super) fn render_files_home(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let card = theme::card();
        let soft = theme::hover_strong();
        let drives = self.files.drives.clone();
        let network_drives: Vec<DriveInfo> = drives
            .iter()
            .filter(|d| d.kind.is_network())
            .cloned()
            .collect();
        let network_places: Vec<NetworkPlace> = self
            .files
            .network_places
            .iter()
            .filter(|place| {
                let path = place.path.to_string_lossy();
                let path = path.trim_end_matches(['\\', '/']);
                !network_drives.iter().any(|d| {
                    d.unc
                        .as_deref()
                        .is_some_and(|u| u.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(path))
                })
            })
            .cloned()
            .collect();
        let local_drives: Vec<DriveInfo> = drives
            .iter()
            .filter(|d| !d.kind.is_network())
            .cloned()
            .collect();

        let mut direct_cards: Vec<AnyElement> = Vec::new();
        for (i, fav) in direct_places().into_iter().enumerate() {
            let Some(loc) = fav.location.clone() else {
                continue;
            };
            direct_cards.push(
                div()
                    .id(SharedString::from(format!("files-home-direct-{i}")))
                    .w(px(150.))
                    .h(px(96.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme::space_sm())
                    .rounded(theme::radius_md())
                    .bg(card)
                    .border_1()
                    .border_color(line)
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(fav.icon, 28., fav.color))
                    .child(
                        div()
                            .text_size(theme::text_ui())
                            .text_color(ink)
                            .child(crate::i18n::s(&fav.label)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.open_dir(loc.clone(), window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let mut drive_cards: Vec<AnyElement> = Vec::new();
        for d in local_drives {
            let ratio = d.used_ratio();
            let name = d.display_name();
            let free = d.free_label();
            let total = crate::files::format_capacity(d.total);
            let root = d.root.clone();
            let color = if ratio >= 0.9 {
                theme::danger()
            } else {
                accent
            };
            drive_cards.push(
                div()
                    .id(SharedString::from(format!("files-home-drive-{}", d.letter)))
                    .w(px(230.))
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .p(theme::space_md())
                    .rounded(theme::radius_md())
                    .bg(card)
                    .border_1()
                    .border_color(line)
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::space_sm())
                            .child(assets::icon(Icon::Drive, 18., ink2))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(theme::text_ui())
                                    .text_color(ink)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(name),
                            ),
                    )
                    .child(
                        div().w_full().h(px(4.)).rounded_full().bg(line).child(
                            div()
                                .w(px((206.0 * ratio).max(2.0)))
                                .h_full()
                                .rounded_full()
                                .bg(color),
                        ),
                    )
                    .child(
                        div()
                            .text_size(theme::text_micro())
                            .text_color(ink2)
                            .child(crate::i18n::disk_space(&free, &total)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.open_dir(root.clone(), window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let mut net_cards: Vec<AnyElement> = Vec::new();
        for d in network_drives {
            let root = d.root.clone();
            let name = d.display_name();
            let free = d.free_label();
            net_cards.push(
                div()
                    .id(SharedString::from(format!(
                        "files-home-netdrive-{}",
                        d.letter
                    )))
                    .w(px(230.))
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .p(theme::space_md())
                    .rounded(theme::radius_md())
                    .bg(card)
                    .border_1()
                    .border_color(line)
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Drive, 18., ink2))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(theme::text_ui())
                                    .text_color(ink)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_micro())
                                    .text_color(ink2)
                                    .child(free),
                            ),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.open_dir(root.clone(), window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let mut net_places: Vec<AnyElement> = Vec::new();
        for (i, place) in network_places.into_iter().enumerate() {
            let path = place.path.clone();
            net_places.push(
                div()
                    .id(SharedString::from(format!("files-home-netplace-{i}")))
                    .w(px(230.))
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .p(theme::space_md())
                    .rounded(theme::radius_md())
                    .bg(card)
                    .border_1()
                    .border_color(line)
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Network, 18., accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(theme::text_ui())
                                    .text_color(ink)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(crate::i18n::s(&place.label)),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_micro())
                                    .text_color(ink2)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(place.path.to_string_lossy().to_string()),
                            ),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.open_dir(path.clone(), window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let mut content: Vec<AnyElement> = Vec::new();
        content.push(
            div()
                .text_size(px(20.))
                .font_weight(FontWeight::BOLD)
                .text_color(ink)
                .child(crate::i18n::t("主页"))
                .into_any_element(),
        );
        content.push(
            div()
                .pt(px(6.))
                .text_size(theme::text_label())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(crate::i18n::t("直达"))
                .into_any_element(),
        );
        content.push(
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .children(direct_cards)
                .into_any_element(),
        );
        content.push(
            div()
                .pt(px(10.))
                .text_size(theme::text_label())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(crate::i18n::t("此电脑"))
                .into_any_element(),
        );
        content.push(
            div()
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .children(drive_cards)
                .into_any_element(),
        );
        content.push(
            div()
                .pt(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(assets::icon(Icon::Network, 14., ink2))
                .child(
                    div()
                        .text_size(theme::text_label())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("网络")),
                )
                .child(
                    div()
                        .id("files-home-net-refresh")
                        .w(px(22.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Refresh, 12., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.notice = Some("正在发现网络位置…".into());
                            this.files.refresh_network();
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id("files-home-net-add")
                        .w(px(22.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius_xs())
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
        if net_cards.is_empty() && net_places.is_empty() {
            content.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .text_size(theme::text_caption())
                    .text_color(ink2)
                    .child(crate::i18n::t("未发现网络位置"))
                    .child(
                        div()
                            .text_size(theme::text_micro())
                            .child(crate::i18n::t("映射驱动器或 Windows 网络位置会显示在这里")),
                    )
                    .into_any_element(),
            );
        } else {
            if !net_cards.is_empty() {
                content.push(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .children(net_cards)
                        .into_any_element(),
                );
            }
            if !net_places.is_empty() {
                content.push(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(ink2)
                        .child(crate::i18n::t("网络位置"))
                        .into_any_element(),
                );
                content.push(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .children(net_places)
                        .into_any_element(),
                );
            }
        }
        div()
            .id("files-home-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(26.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme::space_md())
                    .children(content),
            )
            .into_any_element()
    }
}
