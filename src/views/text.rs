use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::large_text::{self, GotoExpr, LargeTextDoc};
use crate::prefs::Prefs;
use crate::samples;
use crate::theme;
use crate::views;

const ROW_HEIGHT: f32 = 22.0;
const VIEW_PAD_Y: f32 = 8.0;
const DEFAULT_VISIBLE_ROWS: usize = 40;
const MAX_VISIBLE_ROWS: usize = 400;

fn is_json_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
}

#[derive(Clone, Copy)]
enum JumpTarget {
    Line(u64),
    FromEnd(u64),
}

#[derive(Clone, Copy)]
struct PendingJump {
    target: JumpTarget,
    placed_line: u64,
    placed_offset: u64,
}

pub struct LargeView {
    pub doc: Arc<LargeTextDoc>,
    top_line: u64,
    top_offset: u64,
    pending: Option<PendingJump>,
    last_indexed: u64,
    last_done: bool,
    last_viewport: Option<(f32, f32, f32, f32)>,
    scroll_accum: f32,
}

impl LargeView {
    fn new(doc: Arc<LargeTextDoc>) -> Self {
        let last_indexed = doc.indexed_bytes();
        let last_done = doc.is_done();
        Self {
            doc,
            top_line: 0,
            top_offset: 0,
            pending: None,
            last_indexed,
            last_done,
            last_viewport: None,
            scroll_accum: 0.0,
        }
    }
}

impl Drop for LargeView {
    fn drop(&mut self) {
        self.doc.cancel();
    }
}

fn rows_from_viewport(cell: Option<(f32, f32, f32, f32)>, row_height: f32) -> usize {
    let row_height = row_height.max(8.0);
    let height = cell.map(|b| b.3).unwrap_or(0.0);
    if height <= row_height {
        return DEFAULT_VISIBLE_ROWS;
    }
    let usable = (height - VIEW_PAD_Y * 2.0).max(row_height);
    ((usable / row_height).floor() as usize).clamp(1, MAX_VISIBLE_ROWS)
}

fn digits(mut n: u64) -> usize {
    let mut count = 1;
    while n >= 10 {
        n /= 10;
        count += 1;
    }
    count
}

pub struct TextState {
    pub editor: Entity<TextareaState>,
    pub row_height: f32,
    cached_value: SharedString,
    cached_meta: views::TextMeta,
    pub goto_input: Entity<InputState>,
    pub large_focus: FocusHandle,
    pub file_name: String,
    pub path: Option<PathBuf>,
    pub notice: Option<String>,
    pub large: Option<LargeView>,
    viewport: Rc<Cell<Option<(f32, f32, f32, f32)>>>,
    sample_loaded: bool,
}

impl TextState {
    pub fn new(window: &mut Window, cx: &mut Context<Omall>) -> Self {
        let editor = cx.new(|cx| TextareaState::new(window, cx).searchable(true));
        let goto_input = cx.new(|cx| InputState::new(window, cx));
        let large_focus = cx.focus_handle();
        Self {
            editor,
            row_height: ROW_HEIGHT,
            cached_value: SharedString::default(),
            cached_meta: views::TextMeta::default(),
            goto_input,
            large_focus,
            file_name: "omall-notes.txt".into(),
            path: None,
            notice: None,
            large: None,
            viewport: Rc::new(Cell::new(None)),
            sample_loaded: false,
        }
    }

    /// 关闭文本标签/功能时释放编辑器文本、大文件索引与缓存。
    pub fn release(&mut self, window: &mut Window, cx: &mut App) {
        self.large.take();
        self.path = None;
        self.notice = None;
        self.cached_value = SharedString::default();
        self.cached_meta = views::TextMeta::default();
        self.sample_loaded = false;
        self.editor
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.goto_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// 首次进入文本视图且未打开文件时才载入示例文本，避免启动期做示例排版。
    pub fn ensure_sample(&mut self, window: &mut Window, cx: &mut Context<Omall>) {
        if self.sample_loaded {
            return;
        }
        self.sample_loaded = true;
        if self.path.is_none() && self.editor.read(cx).value().is_empty() {
            self.editor.update(cx, |state, cx| {
                state.set_value(samples::SAMPLE_TEXT, window, cx)
            });
        }
    }

    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut App) {
        crate::startup::mark("text.open.begin");
        self.notice = None;
        let size = std::fs::metadata(&path).map(|m| m.len()).ok().unwrap_or(0);
        let json = is_json_path(&path);
        let threshold_kb = {
            let prefs = cx.global::<Prefs>();
            if json {
                prefs.json_large_threshold_kb.max(1)
            } else {
                prefs.text_large_threshold_kb.max(1)
            }
        };
        let threshold = threshold_kb as u64 * 1024;
        if size >= threshold {
            match LargeTextDoc::open(&path) {
                Ok(doc) => {
                    self.large.take();
                    self.large = Some(LargeView::new(doc));
                    if let Some(name) = path.file_name() {
                        self.file_name = name.to_string_lossy().to_string();
                    }
                    self.path = Some(path);
                    self.editor
                        .update(cx, |state, cx| state.set_value("", window, cx));
                    self.notice = Some(if json {
                        format!(
                            "JSON 大文件只读模式（超过 {threshold_kb} KB）：只渲染可见行，后台正在建立行索引"
                        )
                    } else {
                        "大文件只读模式：只渲染可见行，后台正在建立行索引".into()
                    });
                    return;
                }
                Err(e) => {
                    self.notice = Some(format!("读取失败：{e}"));
                    return;
                }
            }
        }
        let Ok(bytes) = std::fs::read(&path) else {
            self.notice = Some("读取失败".into());
            return;
        };
        crate::startup::mark("text.open.read_done");
        let text = crate::encoding::decode_text(&bytes);
        crate::startup::mark("text.open.decoded");
        self.large.take();
        self.editor
            .update(cx, |state, cx| state.set_value(text, window, cx));
        crate::startup::mark("text.open.editor_set");
        if let Some(name) = path.file_name() {
            self.file_name = name.to_string_lossy().to_string();
        }
        self.path = Some(path);
    }

    pub fn is_json(&self) -> bool {
        self.path.as_deref().is_some_and(is_json_path)
    }

    /// 格式化当前可编辑 JSON：保留键顺序与转义，2 空格缩进；成功时写回原文件并刷新编辑器。
    pub fn format_json(&mut self, window: &mut Window, cx: &mut App) {
        if self.large.is_some() {
            self.notice = Some("大文件只读模式：无法格式化 JSON".into());
            return;
        }
        if !self.is_json() {
            self.notice = Some("当前文件不是 JSON".into());
            return;
        }
        let raw = self.editor.read(cx).value().to_string();
        match crate::json_format::format_json_text(&raw) {
            Ok(formatted) => {
                self.editor.update(cx, |state, cx| {
                    state.set_value(formatted.clone(), window, cx)
                });
                self.cached_value = SharedString::default();
                let mut save_error = None;
                if let Some(path) = self.path.clone()
                    && let Err(e) = std::fs::write(&path, formatted.as_bytes())
                {
                    save_error = Some(e.to_string());
                }
                self.notice = Some(match save_error {
                    Some(e) => format!("JSON 已格式化，但保存失败：{e}"),
                    None => "JSON 已格式化并保存".into(),
                });
            }
            Err(e) => self.notice = Some(format!("JSON 格式化失败：{e}")),
        }
    }

    pub fn save(&mut self, cx: &mut App) {
        if self.large.is_some() {
            self.notice = Some("大文件为只读预览模式，已禁用编辑与保存".into());
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        let text = self.editor.read(cx).value().to_string();
        self.write_to(path, text);
    }

    pub fn write_to(&mut self, path: std::path::PathBuf, text: String) {
        match std::fs::write(&path, text.as_bytes()) {
            Ok(()) => {
                if let Some(name) = path.file_name() {
                    self.file_name = name.to_string_lossy().to_string();
                }
                self.path = Some(path);
                self.notice = Some("已保存".into());
            }
            Err(_) => self.notice = Some("保存失败".into()),
        }
    }

    fn large_rows(&self) -> usize {
        rows_from_viewport(self.viewport.get(), self.row_height)
    }

    pub fn is_indexing(&self) -> bool {
        self.large
            .as_ref()
            .is_some_and(|lv| !lv.last_done || lv.pending.is_some())
    }

    /// 轮询后台索引进度、视口尺寸变化以及待精确化的跳转；有变化返回 true。
    pub fn poll_large(&mut self) -> bool {
        let viewport = self.viewport.get();
        let row_height = self.row_height;
        let Some(lv) = self.large.as_mut() else {
            return false;
        };
        if lv.last_done && lv.pending.is_none() && viewport == lv.last_viewport {
            return false;
        }
        let mut changed = false;
        let idx = lv.doc.indexed_bytes();
        let done = lv.doc.is_done();
        if idx != lv.last_indexed || done != lv.last_done {
            lv.last_indexed = idx;
            lv.last_done = done;
            changed = true;
        }
        if viewport != lv.last_viewport {
            lv.last_viewport = viewport;
            changed = true;
        }
        if let Some(p) = lv.pending {
            if lv.top_line != p.placed_line || lv.top_offset != p.placed_offset {
                lv.pending = None;
            } else {
                let doc = lv.doc.clone();
                let resolved = match p.target {
                    JumpTarget::Line(t) => {
                        if let Some(total) = doc.total_lines() {
                            let last = total.saturating_sub(1);
                            let max_top = if last > 0 && doc.line_start(last).0 >= doc.len {
                                last - 1
                            } else {
                                last
                            };
                            Some(t.min(max_top))
                        } else if t <= doc.indexed_newlines() {
                            Some(t)
                        } else {
                            None
                        }
                    }
                    JumpTarget::FromEnd(back) => doc
                        .total_lines()
                        .map(|total| total.saturating_sub(1).saturating_sub(back)),
                };
                if let Some(target) = resolved {
                    let rows = rows_from_viewport(viewport, row_height);
                    let desired_top = match p.target {
                        JumpTarget::FromEnd(0) => {
                            target.saturating_sub(rows.saturating_sub(1) as u64)
                        }
                        _ => target,
                    };
                    let (off, _) = doc.line_start(desired_top);
                    lv.top_line = desired_top;
                    lv.top_offset = off;
                    lv.pending = None;
                    lv.scroll_accum = 0.0;
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn scroll_large_lines(&mut self, delta: i64) {
        let Some(lv) = self.large.as_mut() else {
            return;
        };
        if delta == 0 {
            return;
        }
        let new_line = if delta > 0 {
            lv.top_line.saturating_add(delta as u64)
        } else {
            lv.top_line.saturating_sub(delta.unsigned_abs())
        };
        let target = lv.doc.clamp_line(new_line);
        if target == lv.top_line {
            return;
        }
        let (off, exact) = lv.doc.line_start(target);
        lv.top_line = target;
        lv.top_offset = off;
        lv.pending = if exact {
            None
        } else {
            Some(PendingJump {
                target: JumpTarget::Line(target),
                placed_line: target,
                placed_offset: off,
            })
        };
    }

    pub fn scroll_large_lines_f(&mut self, delta_lines_down: f32) {
        let whole = if let Some(lv) = self.large.as_mut() {
            let total = lv.scroll_accum + delta_lines_down;
            let whole = total.trunc() as i64;
            lv.scroll_accum = total - whole as f32;
            whole
        } else {
            return;
        };
        if whole != 0 {
            self.scroll_large_lines(whole);
        }
    }

    fn jump_expr(&mut self, expr: GotoExpr) -> Option<(u64, u64)> {
        if let GotoExpr::Percent(p) = expr
            && p >= 99.9
        {
            return self.jump_expr(GotoExpr::EndFrom(0));
        }
        let rows = self.large_rows();
        let lv = self.large.as_mut()?;
        let doc = lv.doc.clone();
        let cur_top = lv.top_line;
        let len = doc.len;
        let (top_line, target_line, offset, pending) = match expr {
            GotoExpr::Line(n) => {
                let target = doc.clamp_line(n.saturating_sub(1));
                let (off, exact) = doc.line_start(target);
                let pending = if exact {
                    None
                } else {
                    Some(PendingJump {
                        target: JumpTarget::Line(target),
                        placed_line: target,
                        placed_offset: off,
                    })
                };
                (target, target, off, pending)
            }
            GotoExpr::Relative(d) => {
                let target = if d >= 0 {
                    cur_top.saturating_add(d as u64)
                } else {
                    cur_top.saturating_sub(d.unsigned_abs())
                };
                let target = doc.clamp_line(target);
                let (off, exact) = doc.line_start(target);
                let pending = if exact {
                    None
                } else {
                    Some(PendingJump {
                        target: JumpTarget::Line(target),
                        placed_line: target,
                        placed_offset: off,
                    })
                };
                (target, target, off, pending)
            }
            GotoExpr::Percent(p) => {
                let ratio = (p / 100.0).clamp(0.0, 1.0) as f64;
                let raw_off = (ratio * len as f64) as u64;
                let line = doc.line_of_offset(raw_off.min(len)).0;
                let target = doc.clamp_line(line);
                let (off, exact) = doc.line_start(target);
                let pending = if exact {
                    None
                } else {
                    Some(PendingJump {
                        target: JumpTarget::Line(target),
                        placed_line: target,
                        placed_offset: off,
                    })
                };
                (target, target, off, pending)
            }
            GotoExpr::EndFrom(back) => {
                if let Some(total) = doc.total_lines() {
                    let target = total.saturating_sub(1).saturating_sub(back);
                    let top = if back == 0 {
                        target.saturating_sub(rows.saturating_sub(1) as u64)
                    } else {
                        target
                    };
                    let (off, exact) = doc.line_start(top);
                    let pending = if exact {
                        None
                    } else {
                        Some(PendingJump {
                            target: if back == 0 {
                                JumpTarget::FromEnd(back)
                            } else {
                                JumpTarget::Line(target)
                            },
                            placed_line: top,
                            placed_offset: off,
                        })
                    };
                    (top, target, off, pending)
                } else {
                    let est_last = doc.line_of_offset(len).0;
                    let target = est_last.saturating_sub(back);
                    let top = if back == 0 {
                        target.saturating_sub(rows.saturating_sub(1) as u64)
                    } else {
                        target
                    };
                    let (off, _) = doc.line_start(top);
                    (
                        top,
                        target,
                        off,
                        Some(PendingJump {
                            target: JumpTarget::FromEnd(back),
                            placed_line: top,
                            placed_offset: off,
                        }),
                    )
                }
            }
        };
        lv.top_line = top_line;
        lv.top_offset = offset;
        lv.pending = pending;
        lv.scroll_accum = 0.0;
        Some((top_line, target_line))
    }

    pub fn apply_expr(&mut self, expr: GotoExpr) {
        match self.jump_expr(expr) {
            Some((_, target)) => self.notice = Some(format!("已跳转到第 {} 行", target + 1)),
            None => self.notice = Some("请先打开大文件".into()),
        }
    }

    pub fn apply_goto(&mut self, cx: &mut App) {
        let raw = self.goto_input.read(cx).value().to_string();
        match large_text::parse_goto(&raw) {
            Some(expr) => self.apply_expr(expr),
            None => {
                self.notice = Some(
                    "跳转格式：行号（1234）/ 相对（+100、-100）/ 百分比（50%）/ 末尾（$）".into(),
                )
            }
        }
    }
}

impl Omall {
    pub(crate) fn open_text_find(
        &mut self,
        replace: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.text.large.is_some() {
            self.text.notice = Some(crate::i18n::t("大文件只读模式暂不支持查找").into());
            cx.notify();
            return;
        }
        self.text
            .editor
            .update(cx, |state, cx| state.open_search(replace, cx));
        cx.notify();
    }

    pub fn render_text(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        static FIRST_TEXT_RENDER: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        static FIRST_TEXT_RENDER_DONE: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !FIRST_TEXT_RENDER.swap(true, std::sync::atomic::Ordering::Relaxed)
            && crate::startup::enabled()
        {
            crate::startup::mark("render.text.begin");
        }
        if self.text.large.is_some() {
            return self.render_large_text(window, cx);
        }
        self.text.ensure_sample(window, cx);
        let manifest = &self.manifests.text;
        let prefs = cx.global::<Prefs>().clone();
        let style = prefs.style_for("text", manifest.style());
        let fields = manifest.status_fields();
        let text_style = prefs.effective_text_style(style.editor_font.as_deref());
        let _letter_spacing = text_style.letter_spacing;
        let editor_family = text_style.font_family.clone();

        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;

        let notice = self.text.notice.clone();
        let value = self.text.editor.read(cx).value();
        let pos = self.text.editor.read(cx).cursor_position();
        if self.text.cached_value != value {
            self.text.cached_meta = views::compute_meta(&value, None);
            self.text.cached_value = value;
        }
        let meta = views::TextMeta {
            line: pos.line as usize + 1,
            col: pos.character as usize + 1,
            ..self.text.cached_meta
        };

        let editor = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(paper)
            .overflow_hidden()
            .child(
                Textarea::new(&self.text.editor)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h_full()
                    .px(px(22.))
                    .py(px(18.))
                    .font_family(editor_family)
                    .text_size(px(text_style.font_size))
                    .line_height(relative(text_style.line_height))
                    .text_color(ink),
            );

        let field_text = |field: &str| -> Option<String> {
            match field {
                "cursor" => Some(crate::i18n::cursor_label(meta.line, meta.col)),
                "lines" => Some(crate::i18n::line_count(meta.lines)),
                "chars" => Some(crate::i18n::char_count(meta.chars)),
                "words" => Some(crate::i18n::word_count(meta.words)),
                "encoding" => Some("UTF-8".into()),
                "syntax" => Some(crate::i18n::t("纯文本").into()),
                _ => None,
            }
        };
        let status_items: Vec<AnyElement> = fields
            .iter()
            .filter_map(|f| field_text(f))
            .map(|v| {
                div()
                    .text_size(theme::text_meta())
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
            .gap(theme::space_lg())
            .px(px(14.))
            .bg(toolbar_bg)
            .border_t_1()
            .border_color(line)
            .children(status_items)
            .when_some(notice, |d, n| {
                d.child(div().flex_1()).child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(accent)
                        .child(n),
                )
            });

        let out = div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden()
            .child(editor)
            .child(status_bar)
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                this.begin_view_context_menu(ev, cx);
            }))
            .into_any_element();
        if !FIRST_TEXT_RENDER_DONE.swap(true, std::sync::atomic::Ordering::Relaxed)
            && crate::startup::enabled()
        {
            crate::startup::mark("render.text.end");
        }
        out
    }

    pub fn render_large_text(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let manifest = &self.manifests.text;
        let prefs = cx.global::<Prefs>().clone();
        let style = prefs.style_for("text", manifest.style());
        let fields = manifest.status_fields();
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let text_style = prefs.effective_text_style(style.editor_font.as_deref());
        let _letter_spacing = text_style.letter_spacing;
        let editor_family = text_style.font_family.clone();
        let row_height = (text_style.font_size * text_style.line_height).max(14.0);
        self.text.row_height = row_height;

        let notice = self.text.notice.clone();
        let Some((doc, top_line, top_offset)) = self
            .text
            .large
            .as_ref()
            .map(|lv| (lv.doc.clone(), lv.top_line, lv.top_offset))
        else {
            return div().into_any_element();
        };

        let total_lines = doc.total_lines();
        let vp = self.text.viewport.get();
        let rows = rows_from_viewport(vp, row_height);
        let visible = doc.read_lines(top_line, top_offset, rows);
        let gutter_digits = match total_lines {
            Some(total) => digits(total.max(1)),
            None => digits(top_line.saturating_add(rows as u64).max(1000)),
        };
        let gutter_font = (11.5 * text_style.font_size / 13.5).clamp(9.0, 16.0);
        let gutter_w = (gutter_digits as f32 * gutter_font * 0.72 + 14.0).clamp(46.0, 160.0);

        let mut row_els: Vec<AnyElement> = Vec::with_capacity(visible.len());
        for row in &visible {
            row_els.push(
                div()
                    .h(px(row_height))
                    .w_full()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .child(
                        div()
                            .w(px(gutter_w))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .pr(px(10.))
                            .text_size(px(gutter_font))
                            .text_color(muted.opacity(0.75))
                            .child(format!("{}", row.line_no + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(text_style.font_size))
                            .line_height(px(row_height))
                            .text_color(if row.truncated { muted } else { ink })
                            .child(row.text.clone()),
                    )
                    .into_any_element(),
            );
        }
        if row_els.is_empty() {
            row_els.push(
                div()
                    .px(theme::space_lg())
                    .py(px(10.))
                    .text_size(theme::text_ui())
                    .text_color(muted)
                    .child(crate::i18n::t("（空文件）"))
                    .into_any_element(),
            );
        }

        // ---- 跳转栏 ----
        let quick_btn = |id: &'static str,
                         label: &'static str,
                         expr: GotoExpr,
                         cx: &mut Context<Omall>|
         -> AnyElement {
            div()
                .id(id)
                .h(px(28.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(theme::radius_xs())
                .border_1()
                .border_color(theme::stroke())
                .cursor_pointer()
                .text_size(theme::text_meta())
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink())
                .bg(theme::panel_bg())
                .hover(move |s| s.bg(theme::card()))
                .child(crate::i18n::t(label))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.text.apply_expr(expr);
                    cx.notify();
                }))
                .into_any_element()
        };
        let jump_btn = div()
            .id("large-goto-btn")
            .h(px(30.))
            .px(theme::space_md())
            .flex()
            .items_center()
            .rounded(theme::radius_xs())
            .cursor_pointer()
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::hex(0xffffff))
            .bg(theme::success())
            .hover(move |s| s.bg(theme::success_press()))
            .child(crate::i18n::t("跳转"))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.text.apply_goto(cx);
                cx.notify();
            }));
        let jump_bar = div()
            .h(px(42.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(7.))
            .px(px(14.))
            .bg(toolbar_bg)
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .text_size(theme::text_ui())
                    .text_color(muted)
                    .child(crate::i18n::t("跳转到")),
            )
            .child(
                div().w(px(190.)).child(
                    Input::new(&self.text.goto_input)
                        .appearance(false)
                        .bordered(true)
                        .h(px(30.))
                        .px(theme::space_sm())
                        .text_size(theme::text_ui()),
                ),
            )
            .child(jump_btn)
            .child(quick_btn("large-goto-first", "首行", GotoExpr::Line(1), cx))
            .child(quick_btn(
                "large-goto-mid",
                "中间",
                GotoExpr::Percent(50.0),
                cx,
            ))
            .child(quick_btn(
                "large-goto-end",
                "末行",
                GotoExpr::EndFrom(0),
                cx,
            ))
            .child(div().flex_1())
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(muted)
                    .child(crate::i18n::t("行号 / +100 / -100 / 50% / $")),
            );

        // ---- 虚拟滚动视口 + 滚动条 ----
        let view_h = vp.map(|b| b.3).unwrap_or(0.0);
        let track_h = (view_h - 12.0).max(0.0);
        let byte_ratio = if doc.len > 0 {
            (top_offset as f64 / doc.len as f64).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let thumb_h = match total_lines {
            Some(total) => {
                let frac = (rows as f32 / total.max(1) as f32).clamp(0.0, 1.0);
                let h = (view_h * frac).clamp(28.0, (view_h * 0.8).max(28.0));
                h.min(track_h)
            }
            None => 40.0_f32.min(track_h),
        };
        let thumb_top = byte_ratio * (track_h - thumb_h).max(0.0);
        let scrollbar = div()
            .id("large-scrollbar")
            .absolute()
            .right(px(0.))
            .top(px(0.))
            .w(px(14.))
            .h_full()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    if let Some((_, y, _, h)) = this.text.viewport.get()
                        && h > 1.0
                    {
                        let ratio = ((ev.position.y.as_f32() - y) / h).clamp(0.0, 0.999);
                        this.text.apply_expr(GotoExpr::Percent(ratio * 100.0));
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .absolute()
                    .right(px(4.))
                    .top(px(6.))
                    .w(px(6.))
                    .h(px(track_h))
                    .rounded_full()
                    .bg(line.opacity(0.65))
                    .when(thumb_h > 0.0, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(thumb_top))
                                .w_full()
                                .h(px(thumb_h))
                                .rounded_full()
                                .bg(accent.opacity(0.75)),
                        )
                    }),
            );
        let bounds_probe = {
            let cell = self.text.viewport.clone();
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
            .id("large-text-viewport")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(paper)
            .overflow_hidden()
            .font_family(editor_family)
            .track_focus(&self.text.large_focus)
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _window, cx| {
                let delta_lines_down = match ev.delta {
                    ScrollDelta::Lines(p) => -p.y,
                    ScrollDelta::Pixels(p) => -p.y.as_f32() / this.text.row_height.max(8.0),
                    ScrollDelta::Pages(p) => -p.y * 20.0,
                };
                this.text.scroll_large_lines_f(delta_lines_down);
                cx.notify();
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                let rows = this.text.large_rows() as i64;
                let handled = match ev.keystroke.key.as_str() {
                    "pageup" => {
                        this.text.scroll_large_lines(-rows);
                        true
                    }
                    "pagedown" => {
                        this.text.scroll_large_lines(rows);
                        true
                    }
                    "home" => {
                        this.text.apply_expr(GotoExpr::Line(1));
                        true
                    }
                    "end" => {
                        this.text.apply_expr(GotoExpr::EndFrom(0));
                        true
                    }
                    "up" => {
                        this.text.scroll_large_lines(-1);
                        true
                    }
                    "down" => {
                        this.text.scroll_large_lines(1);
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
                    this.text.large_focus.focus(window, cx);
                }),
            )
            .child(bounds_probe)
            .child(
                div()
                    .pt(px(VIEW_PAD_Y))
                    .pb(px(VIEW_PAD_Y))
                    .flex()
                    .flex_col()
                    .children(row_els),
            )
            .child(scrollbar);

        // ---- 状态栏 ----
        let pct = (doc.progress() * 100.0).round() as i32;
        let indexed_lines = doc.indexed_newlines() + 1;
        let field_text = |field: &str| -> Option<String> {
            match field {
                "cursor" => Some(crate::i18n::top_line((top_line + 1) as usize)),
                "lines" => Some(match total_lines {
                    Some(total) => crate::i18n::line_count(total as usize),
                    None => crate::i18n::index_progress(pct, indexed_lines as usize),
                }),
                "chars" => Some(crate::i18n::size_label(&large_text::format_size(doc.len))),
                "encoding" => Some("UTF-8".into()),
                "syntax" => Some(crate::i18n::t("大文件只读").into()),
                _ => None,
            }
        };
        let status_items: Vec<AnyElement> = fields
            .iter()
            .filter_map(|f| field_text(f))
            .map(|v| {
                div()
                    .text_size(theme::text_meta())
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
            .gap(theme::space_lg())
            .px(px(14.))
            .bg(toolbar_bg)
            .border_t_1()
            .border_color(line)
            .children(status_items)
            .when_some(notice, |d, n| {
                d.child(div().flex_1()).child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(accent)
                        .child(n),
                )
            });

        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden()
            .child(jump_bar)
            .child(viewport)
            .child(status_bar)
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                this.begin_view_context_menu(ev, cx);
            }))
            .into_any_element()
    }
}
