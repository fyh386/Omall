use std::path::PathBuf;

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use crate::app::OneSoft;
use crate::assets::{self, Icon};
use crate::samples;
use crate::theme;
use crate::views;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MdMode {
    Read,
    Edit,
}

pub struct MarkdownState {
    pub editor: Entity<TextareaState>,
    pub file_name: String,
    pub path: Option<PathBuf>,
    pub mode: MdMode,
    pub notice: Option<String>,
    pub scroll: ScrollHandle,
    pub selected_heading: Option<usize>,
}

impl MarkdownState {
    pub fn new(window: &mut Window, cx: &mut Context<OneSoft>) -> Self {
        let editor = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx);
            state.set_value(samples::SAMPLE_MARKDOWN, window, cx);
            state
        });
        Self {
            editor,
            file_name: "onesoft-readme.md".into(),
            path: None,
            mode: MdMode::Read,
            notice: None,
            scroll: ScrollHandle::new(),
            selected_heading: None,
        }
    }

    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut App) {
        let Ok(bytes) = std::fs::read(&path) else {
            self.notice = Some("读取失败".into());
            return;
        };
        let text = String::from_utf8_lossy(&bytes).to_string();
        self.editor
            .update(cx, |state, cx| state.set_value(text, window, cx));
        if let Some(name) = path.file_name() {
            self.file_name = name.to_string_lossy().to_string();
        }
        self.path = Some(path);
        self.mode = MdMode::Read;
        self.notice = None;
        self.selected_heading = None;
    }

    pub fn save(&mut self, cx: &mut App) {
        let text = self.editor.read(cx).value().to_string();
        let target = match &self.path {
            Some(path) => Some(path.clone()),
            None => rfd::FileDialog::new()
                .set_file_name(&self.file_name)
                .save_file(),
        };
        let Some(path) = target else {
            return;
        };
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
}

// ---------------- Markdown 解析 ----------------

#[derive(Clone)]
pub enum MdBlock {
    Heading { level: u8, text: String },
    Paragraph(String),
    Quote(String),
    Code { lang: String, text: String },
    List { ordered: bool, items: Vec<String> },
    Rule,
    Table { head: Vec<String>, rows: Vec<Vec<String>> },
}

#[derive(Clone)]
pub struct OutlineItem {
    pub block: usize,
    pub level: u8,
    pub text: String,
}

pub struct ParsedMd {
    pub blocks: Vec<MdBlock>,
    pub outline: Vec<OutlineItem>,
}

struct Builder {
    blocks: Vec<MdBlock>,
    buf: String,
    heading: Option<u8>,
    quote: usize,
    list: Option<(bool, Vec<String>)>,
    in_item: bool,
    code: Option<(String, String)>,
    table: Option<Vec<Vec<String>>>,
    cell: String,
    in_cell: bool,
}

impl Builder {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            buf: String::new(),
            heading: None,
            quote: 0,
            list: None,
            in_item: false,
            code: None,
            table: None,
            cell: String::new(),
            in_cell: false,
        }
    }

    fn push_text(&mut self, s: &str) {
        if let Some((_, code)) = &mut self.code {
            code.push_str(s);
            return;
        }
        if self.in_cell {
            self.cell.push_str(s);
            return;
        }
        if self.in_item {
            if let Some((_, items)) = &mut self.list {
                if let Some(last) = items.last_mut() {
                    last.push_str(s);
                    return;
                }
            }
        }
        self.buf.push_str(s);
    }

    fn finish(mut self) -> ParsedMd {
        if let Some((ordered, items)) = self.list.take() {
            let items: Vec<String> = items
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !items.is_empty() {
                self.blocks.push(MdBlock::List { ordered, items });
            }
        }
        let outline = self
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| match b {
                MdBlock::Heading { level, text } => Some(OutlineItem {
                    block: i,
                    level: *level,
                    text: text.clone(),
                }),
                _ => None,
            })
            .collect();
        ParsedMd {
            blocks: self.blocks,
            outline,
        }
    }
}

pub fn parse_markdown(src: &str) -> ParsedMd {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(src, opts);
    let mut b = Builder::new();

    for event in parser {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    b.buf.clear();
                    b.heading = Some(level as u8);
                }
                Tag::Paragraph => {}
                Tag::BlockQuote(_) => b.quote += 1,
                Tag::CodeBlock(kind) => {
                    let lang = match kind {
                        CodeBlockKind::Fenced(lang) => lang.to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    b.code = Some((lang, String::new()));
                }
                Tag::List(start) => {
                    b.list = Some((start.is_some(), Vec::new()));
                }
                Tag::Item => {
                    if let Some((_, items)) = &mut b.list {
                        items.push(String::new());
                    }
                    b.in_item = true;
                }
                Tag::Strong => b.push_text("**"),
                Tag::Emphasis => b.push_text("*"),
                Tag::Strikethrough => b.push_text("~~"),
                Tag::Table(_) => b.table = Some(Vec::new()),
                Tag::TableRow => {
                    if let Some(rows) = &mut b.table {
                        rows.push(Vec::new());
                    }
                }
                Tag::TableCell => {
                    b.cell.clear();
                    b.in_cell = true;
                }
                Tag::Link { .. } | Tag::Image { .. } => {}
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => {
                    let level = b.heading.take().unwrap_or(1);
                    let text = b.buf.trim().to_string();
                    b.buf.clear();
                    if !text.is_empty() {
                        b.blocks.push(MdBlock::Heading { level, text });
                    }
                }
                TagEnd::Paragraph => {
                    if !b.in_item {
                        let text = b.buf.trim().to_string();
                        b.buf.clear();
                        if !text.is_empty() {
                            if b.quote > 0 {
                                b.blocks.push(MdBlock::Quote(text));
                            } else {
                                b.blocks.push(MdBlock::Paragraph(text));
                            }
                        }
                    } else {
                        b.buf.clear();
                    }
                }
                TagEnd::BlockQuote(_) => b.quote = b.quote.saturating_sub(1),
                TagEnd::CodeBlock => {
                    if let Some((lang, text)) = b.code.take() {
                        b.blocks.push(MdBlock::Code {
                            lang,
                            text: text.trim_end().to_string(),
                        });
                    }
                }
                TagEnd::List(_) => {
                    if let Some((ordered, items)) = b.list.take() {
                        let items: Vec<String> = items
                            .into_iter()
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        if !items.is_empty() {
                            b.blocks.push(MdBlock::List { ordered, items });
                        }
                    }
                    b.in_item = false;
                }
                TagEnd::Item => b.in_item = false,
                TagEnd::Strong => b.push_text("**"),
                TagEnd::Emphasis => b.push_text("*"),
                TagEnd::Strikethrough => b.push_text("~~"),
                TagEnd::TableCell => {
                    b.in_cell = false;
                    let cell = b.cell.trim().to_string();
                    b.cell.clear();
                    if let Some(rows) = &mut b.table {
                        if let Some(row) = rows.last_mut() {
                            row.push(cell);
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some(mut rows) = b.table.take() {
                        if !rows.is_empty() {
                            let head = rows.remove(0);
                            b.blocks.push(MdBlock::Table { head, rows });
                        }
                    }
                }
                _ => {}
            },
            Event::Text(t) => b.push_text(&t),
            Event::Code(c) => b.push_text(&format!("`{c}`")),
            Event::SoftBreak => b.push_text(" "),
            Event::HardBreak => b.push_text(" "),
            Event::Rule => b.blocks.push(MdBlock::Rule),
            Event::TaskListMarker(checked) => {
                b.push_text(if checked { "[x] " } else { "[ ] " });
            }
            _ => {}
        }
    }
    b.finish()
}

// ---------------- 行内样式解析 ----------------

#[derive(Clone)]
pub struct InlineSeg {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

pub fn parse_inline(src: &str) -> Vec<InlineSeg> {
    let chars: Vec<char> = src.chars().collect();
    let mut segs: Vec<InlineSeg> = Vec::new();
    let mut cur = String::new();
    let mut bold = false;
    let mut italic = false;
    let mut code = false;
    let mut i = 0;

    let flush = |segs: &mut Vec<InlineSeg>, cur: &mut String, bold, italic, code| {
        if !cur.is_empty() {
            segs.push(InlineSeg {
                text: std::mem::take(cur),
                bold,
                italic,
                code,
            });
        }
    };

    while i < chars.len() {
        let ch = chars[i];
        if ch == '`' {
            flush(&mut segs, &mut cur, bold, italic, code);
            code = !code;
            i += 1;
            continue;
        }
        if ch == '*' && !code {
            if i + 1 < chars.len() && chars[i + 1] == '*' {
                flush(&mut segs, &mut cur, bold, italic, code);
                bold = !bold;
                i += 2;
                continue;
            }
            flush(&mut segs, &mut cur, bold, italic, code);
            italic = !italic;
            i += 1;
            continue;
        }
        cur.push(ch);
        i += 1;
    }
    flush(&mut segs, &mut cur, bold, italic, code);
    segs
}

#[allow(clippy::too_many_arguments)]
fn inline_row(
    text: &str,
    family: SharedString,
    size: f32,
    color: Hsla,
    mono: SharedString,
    code_bg: Hsla,
) -> AnyElement {
    let segs = parse_inline(text);
    let mut full = String::new();
    let mut runs: Vec<TextRun> = Vec::new();
    for seg in segs {
        if seg.text.is_empty() {
            continue;
        }
        let mut font = gpui_kit::font(if seg.code {
            mono.clone()
        } else {
            family.clone()
        });
        if seg.bold {
            font.weight = FontWeight::BOLD;
        }
        if seg.italic {
            font.style = FontStyle::Italic;
        }
        let len = seg.text.len();
        full.push_str(&seg.text);
        runs.push(TextRun {
            len,
            font,
            color,
            background_color: seg.code.then_some(code_bg),
            underline: None,
            strikethrough: None,
        });
    }
    div()
        .text_size(px(size))
        .text_color(color)
        .child(StyledText::new(SharedString::from(full)).with_runs(runs))
        .into_any_element()
}

fn command_icon(id: &str) -> Icon {
    match id {
        "md.open" => Icon::Open,
        "md.save" => Icon::Save,
        "md.toggle" => Icon::Edit,
        _ => Icon::Open,
    }
}

impl OneSoft {
    pub fn render_markdown(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest = &self.manifests.markdown;
        let style = manifest.style().clone();
        let commands = manifest.toolbar_commands("viewer.toolbar");
        let fields = manifest.status_fields();
        let sidebar_width = manifest
            .layout_prop("split", "sidebar_width")
            .and_then(|v| v.as_f64())
            .unwrap_or(220.) as f32;
        let tab_labels: Vec<String> = manifest
            .layout_prop("tabs", "tabs")
            .and_then(|v| {
                v.as_array().map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
            })
            .unwrap_or_else(|| vec!["阅读".into(), "编辑".into()]);

        let paper = theme::parse_hex(&style.paper, theme::hex(0xfaf7f0));
        let toolbar_bg = theme::parse_hex(&style.toolbar, theme::hex(0xf3eee3));
        let ink = theme::parse_hex(&style.ink, theme::hex(0x26231d));
        let muted = theme::parse_hex(&style.muted, theme::hex(0x8c8475));
        let accent = theme::parse_hex(&style.accent, theme::hex(0xb45309));
        let line = theme::parse_hex(&style.line, theme::hex(0xe6dfd1));
        let serif: SharedString = style
            .preview_font
            .clone()
            .unwrap_or_else(|| theme::FONT_SERIF.to_string())
            .into();
        let mono: SharedString = style
            .editor_font
            .clone()
            .unwrap_or_else(|| theme::FONT_MONO.to_string())
            .into();
        let code_bg = theme::black(0.055);

        let file_name = self.md.file_name.clone();
        let notice = self.md.notice.clone();
        let mode = self.md.mode;
        let value = self.md.editor.read(cx).value().to_string();
        let pos = self.md.editor.read(cx).cursor_position();
        let meta = views::compute_meta(&value, Some((pos.line, pos.character)));
        let parsed = parse_markdown(&value);
        let scroll_handle = self.md.scroll.clone();

        // ---- toolbar ----
        let mut buttons: Vec<AnyElement> = Vec::new();
        for cmd in commands.iter().filter(|c| c.id != "md.toggle") {
            let icon = command_icon(&cmd.id);
            let label = cmd.title.clone();
            let is_open = cmd.id == "md.open";
            let fg = if is_open { accent } else { ink };
            let cmd_id = cmd.id.clone();
            let btn = div()
                .id(SharedString::from(format!("md-tb-{}", cmd.id)))
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .px(px(10.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .when(is_open, |d| d.bg(accent.opacity(0.1)))
                .hover(move |s| s.bg(theme::black(0.05)))
                .child(assets::icon(icon, 15., fg))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    match cmd_id.as_str() {
                        "md.open" => {
                            let picked = rfd::FileDialog::new()
                                .add_filter("Markdown", &["md", "markdown", "mdown", "mkd", "txt"])
                                .pick_file();
                            if let Some(path) = picked {
                                this.md.open(path, window, cx);
                                cx.notify();
                            }
                        }
                        "md.save" => {
                            this.md.save(cx);
                            cx.notify();
                        }
                        _ => {}
                    }
                }));
            buttons.push(btn.into_any_element());
        }

        let toolbar = div()
            .h(px(46.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(14.))
            .bg(toolbar_bg)
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(assets::icon(Icon::Markdown, 16., accent))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(file_name),
                    )
                    .child(
                        div()
                            .px(px(7.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(theme::black(0.05))
                            .text_size(px(11.))
                            .text_color(muted)
                            .child("Markdown"),
                    ),
            )
            .child(div().flex_1())
            .when_some(notice, |d, n| {
                d.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(accent)
                        .mr(px(6.))
                        .child(n),
                )
            })
            .children(buttons);

        // ---- outline sidebar ----
        let mut outline_rows: Vec<AnyElement> = Vec::new();
        if parsed.outline.is_empty() {
            outline_rows.push(
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .text_color(muted)
                    .child("暂无标题")
                    .into_any_element(),
            );
        }
        for (i, item) in parsed.outline.iter().enumerate() {
            let indent = (item.level.saturating_sub(1) as f32) * 12.;
            let selected = self.md.selected_heading == Some(i);
            let block = item.block;
            let sh = scroll_handle.clone();
            outline_rows.push(
                div()
                    .id(SharedString::from(format!("md-outline-{i}")))
                    .w_full()
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .pl(px(12. + indent))
                    .pr(px(10.))
                    .rounded(px(6.))
                    .overflow_hidden()
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(if selected { accent } else { ink })
                    .when(selected, |d| d.bg(theme::black(0.05)))
                    .hover(move |s| s.bg(theme::black(0.04)))
                    .child(
                        div()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(item.text.clone()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.md.selected_heading = Some(i);
                        sh.scroll_to_item(block);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let sidebar = div()
            .w(px(sidebar_width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(toolbar_bg)
            .border_r_1()
            .border_color(line)
            .child(
                div()
                    .px(px(14.))
                    .pt(px(12.))
                    .pb(px(8.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child("大纲"),
            )
            .child(
                div()
                    .id("md-outline-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(6.))
                    .pb(px(10.))
                    .children(outline_rows),
            );

        // ---- segmented read/edit tabs ----
        let mut tab_els: Vec<AnyElement> = Vec::new();
        for (i, label) in tab_labels.iter().enumerate() {
            let is_read = i == 0;
            let active = (is_read && mode == MdMode::Read) || (!is_read && mode == MdMode::Edit);
            let icon = if is_read { Icon::Read } else { Icon::Edit };
            let target = if is_read { MdMode::Read } else { MdMode::Edit };
            tab_els.push(
                div()
                    .id(SharedString::from(format!("md-tab-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(26.))
                    .px(px(11.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if active { ink } else { muted })
                    .when(active, |d| d.bg(theme::hex(0xffffff)).border_1().border_color(line))
                    .when(!active, |d| d.hover(|s| s.text_color(theme::hex(0x4a4438))))
                    .child(assets::icon(icon, 13., if active { accent } else { muted }))
                    .child(label.clone())
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.md.mode = target;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let tabs_row = div()
            .h(px(42.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .px(px(18.))
            .bg(paper)
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded(px(8.))
                    .bg(theme::black(0.05))
                    .children(tab_els),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(if mode == MdMode::Read {
                        "衬线阅读预览"
                    } else {
                        "Markdown 源码编辑"
                    }),
            );

        // ---- content ----
        let content: AnyElement = if mode == MdMode::Read {
            let mut children: Vec<AnyElement> = Vec::new();
            let body_size = 15.0f32;
            for block in &parsed.blocks {
                let el = match block {
                    MdBlock::Heading { level, text } => {
                        let (size, top) = match level {
                            1 => (28.0, 4.0),
                            2 => (22.0, 18.0),
                            3 => (18.0, 14.0),
                            4 => (16.0, 10.0),
                            _ => (15.0, 8.0),
                        };
                        div()
                            .w_full()
                            .max_w(px(780.))
                            .mx_auto()
                            .mt(px(top))
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .line_height(relative(1.35))
                                    .child(inline_row(
                                        text,
                                        serif.clone(),
                                        size,
                                        ink,
                                        mono.clone(),
                                        code_bg,
                                    )),
                            )
                            .into_any_element()
                    }
                    MdBlock::Paragraph(text) => div()
                        .w_full()
                        .max_w(px(780.))
                        .mx_auto()
                        .line_height(relative(1.85))
                        .child(inline_row(
                            text,
                            serif.clone(),
                            body_size,
                            ink,
                            mono.clone(),
                            code_bg,
                        ))
                        .into_any_element(),
                    MdBlock::Quote(text) => div()
                        .w_full()
                        .max_w(px(780.))
                        .mx_auto()
                        .flex()
                        .gap(px(12.))
                        .child(
                            div()
                                .w(px(3.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(accent.opacity(0.45)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .line_height(relative(1.8))
                                .child(inline_row(
                                    text,
                                    serif.clone(),
                                    body_size,
                                    muted,
                                    mono.clone(),
                                    code_bg,
                                )),
                        )
                        .into_any_element(),
                    MdBlock::Code { lang, text } => div()
                        .w_full()
                        .max_w(px(780.))
                        .mx_auto()
                        .rounded(px(8.))
                        .bg(code_bg)
                        .px(px(14.))
                        .py(px(11.))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .when(!lang.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child(lang.clone()),
                            )
                        })
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_size(px(12.5))
                                .line_height(relative(1.65))
                                .text_color(ink)
                                .child(text.clone()),
                        )
                        .into_any_element(),
                    MdBlock::List { ordered, items } => {
                        let mut rows: Vec<AnyElement> = Vec::new();
                        for (i, item) in items.iter().enumerate() {
                            let bullet = if *ordered {
                                format!("{}.", i + 1)
                            } else {
                                "•".to_string()
                            };
                            rows.push(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .w(px(20.))
                                            .flex_shrink_0()
                                            .text_size(px(14.))
                                            .text_color(muted)
                                            .child(bullet),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .line_height(relative(1.8))
                                            .child(inline_row(
                                                item,
                                                serif.clone(),
                                                body_size,
                                                ink,
                                                mono.clone(),
                                                code_bg,
                                            )),
                                    )
                                    .into_any_element(),
                            );
                        }
                        div()
                            .w_full()
                            .max_w(px(780.))
                            .mx_auto()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .pl(px(6.))
                            .children(rows)
                            .into_any_element()
                    }
                    MdBlock::Rule => div()
                        .w_full()
                        .max_w(px(780.))
                        .mx_auto()
                        .my(px(6.))
                        .h(px(1.))
                        .bg(line)
                        .into_any_element(),
                    MdBlock::Table { head, rows } => {
                        let mut table_rows: Vec<AnyElement> = Vec::new();
                        let render_row = |cells: &[String], is_head: bool| -> AnyElement {
                            let mut row = div()
                                .flex()
                                .w_full()
                                .border_b_1()
                                .border_color(line)
                                .when(is_head, |d| d.bg(theme::black(0.035)));
                            for c in cells {
                                row = row.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .px(px(10.))
                                        .py(px(6.))
                                        .child(inline_row(
                                            c,
                                            serif.clone(),
                                            13.5,
                                            ink,
                                            mono.clone(),
                                            code_bg,
                                        )),
                                );
                            }
                            row.into_any_element()
                        };
                        table_rows.push(render_row(head, true));
                        for r in rows {
                            table_rows.push(render_row(r, false));
                        }
                        div()
                            .w_full()
                            .max_w(px(780.))
                            .mx_auto()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(line)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .children(table_rows)
                            .into_any_element()
                    }
                };
                children.push(el);
            }

            div()
                .id("md-preview-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll_handle)
                .px(px(40.))
                .py(px(26.))
                .bg(paper)
                .children(children)
                .into_any_element()
        } else {
            div()
                .size_full()
                .bg(paper)
                .overflow_hidden()
                .child(
                    Textarea::new(&self.md.editor)
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .h_full()
                        .px(px(26.))
                        .py(px(18.))
                        .font_family(mono.clone())
                        .text_size(px(13.5))
                        .line_height(relative(1.7))
                        .text_color(ink),
                )
                .into_any_element()
        };

        let main_col = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(tabs_row)
            .child(div().flex_1().min_h_0().child(content));

        // ---- status bar ----
        let field_text = |field: &str| -> Option<String> {
            match field {
                "cursor" => Some(format!("行 {}，列 {}", meta.line, meta.col)),
                "lines" => Some(format!("共 {} 行", meta.lines)),
                "chars" => Some(format!("{} 字符", meta.chars)),
                "words" => Some(format!("{} 词", meta.words)),
                "encoding" => Some("UTF-8".into()),
                "mode" => Some(
                    if mode == MdMode::Read {
                        "阅读模式"
                    } else {
                        "编辑模式"
                    }
                    .into(),
                ),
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
            .children(status_items);

        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden()
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(sidebar)
                    .child(main_col),
            )
            .child(status_bar)
            .into_any_element()
    }
}
