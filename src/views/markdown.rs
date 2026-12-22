use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use crate::app::Omall;
use crate::prefs::Prefs;
use crate::assets::{self, Icon};
use crate::samples;
use crate::theme;
use crate::views;

const SPLIT_MIN_RATIO: f32 = 0.2;
const SPLIT_MAX_RATIO: f32 = 0.8;

fn split_ratio_for_drag(origin_ratio: f32, delta_x: f32, width: f32) -> f32 {
    (origin_ratio + delta_x / width.max(1.0)).clamp(SPLIT_MIN_RATIO, SPLIT_MAX_RATIO)
}

#[derive(Clone)]
struct MdSplitResizeDrag;

struct MdSplitResizeGhost;

impl Render for MdSplitResizeGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_0()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MdMode {
    Read,
    Edit,
    Split,
}

#[derive(Clone, Copy)]
pub enum MdFormat {
    Heading,
    Bold,
    Italic,
    Strike,
    Code,
    CodeBlock,
    Quote,
    Bullet,
    Ordered,
    Link,
    Image,
    Table,
    Rule,
}

fn prefix_lines(text: &str, ordered: bool) -> String {
    text.split('\n')
        .enumerate()
        .map(|(i, line)| {
            if ordered {
                format!("{}. {}", i + 1, line)
            } else {
                format!("- {}", line)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub struct MarkdownState {
    pub editor: Entity<TextareaState>,
    pub file_name: String,
    pub path: Option<PathBuf>,
    pub mode: MdMode,
    pub split_ratio: f32,
    split_drag_origin: Option<(f32, f32)>,
    split_width: Rc<Cell<f32>>,
    pub notice: Option<String>,
    pub scroll: ScrollHandle,
    pub selected_heading: Option<usize>,
    cached_value: SharedString,
    cached_meta: views::TextMeta,
    cached_parsed: Rc<ParsedMd>,
    image_cache: views::ImageAssetCache,
    image_handles_parsed: Option<Rc<ParsedMd>>,
    image_handles_base: Option<PathBuf>,
    image_handles: Rc<HashMap<String, Option<Arc<Image>>>>,
    sample_loaded: bool,
}

impl MarkdownState {
    pub fn new(window: &mut Window, cx: &mut Context<Omall>) -> Self {
        let editor = cx.new(|cx| TextareaState::new(window, cx).searchable(true));
        Self {
            editor,
            file_name: "omall-readme.md".into(),
            path: None,
            mode: MdMode::Read,
            split_ratio: 0.5,
            split_drag_origin: None,
            split_width: Rc::new(Cell::new(0.0)),
            notice: None,
            scroll: ScrollHandle::new(),
            selected_heading: None,
            cached_value: SharedString::default(),
            cached_meta: views::TextMeta::default(),
            cached_parsed: Rc::new(ParsedMd {
                blocks: Vec::new(),
                outline: Vec::new(),
            }),
            image_cache: views::ImageAssetCache::new(),
            image_handles_parsed: None,
            image_handles_base: None,
            image_handles: Rc::new(HashMap::new()),
            sample_loaded: false,
        }
    }

    /// 关闭功能时释放解析与图片缓存，并清空当前文件状态。
    pub fn release(&mut self, window: &mut Window, cx: &mut App) {
        self.path = None;
        self.notice = None;
        self.selected_heading = None;
        self.sample_loaded = false;
        self.editor
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.cached_value = SharedString::default();
        self.cached_meta = views::TextMeta::default();
        self.cached_parsed = Rc::new(ParsedMd {
            blocks: Vec::new(),
            outline: Vec::new(),
        });
        self.image_cache.release_all(cx);
        self.image_handles_parsed = None;
        self.image_handles_base = None;
        self.image_handles = Rc::new(HashMap::new());
    }

    /// 首次进入 Markdown 视图且未打开文件时才载入示例文档，避免启动期解析示例内容。
    pub fn ensure_sample(&mut self, window: &mut Window, cx: &mut Context<Omall>) {
        if self.sample_loaded {
            return;
        }
        self.sample_loaded = true;
        if self.path.is_none() && self.editor.read(cx).value().is_empty() {
            self.editor.update(cx, |state, cx| {
                state.set_value(samples::SAMPLE_MARKDOWN, window, cx)
            });
        }
    }

    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut App) {
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let threshold = cx
            .global::<Prefs>()
            .text_large_threshold_kb
            .max(1) as u64
            * 1024;
        if size >= threshold {
            self.notice = Some(format!(
                "文件较大（{}），Markdown 视图已限制加载；请使用文本查看器的大文件只读模式打开",
                views::format_size(size.min(usize::MAX as u64) as usize)
            ));
            return;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            self.notice = Some("读取失败".into());
            return;
        };
        let text = crate::encoding::decode_text(&bytes);
        self.editor
            .update(cx, |state, cx| state.set_value(text, window, cx));
        if let Some(name) = path.file_name() {
            self.file_name = name.to_string_lossy().to_string();
        }
        self.path = Some(path);
        self.image_cache.clear();
        self.image_handles_parsed = None;
        self.image_handles_base = None;
        self.image_handles = Rc::new(HashMap::new());
        let prefs = cx.global::<Prefs>();
        self.mode = if prefs.markdown_default_split {
            MdMode::Split
        } else if prefs.markdown_default_edit {
            MdMode::Edit
        } else {
            MdMode::Read
        };
        self.notice = None;
        self.selected_heading = None;
    }

    pub fn save(&mut self, cx: &mut App) {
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

    pub fn apply_format(&mut self, fmt: MdFormat, window: &mut Window, cx: &mut App) {
        apply_format_to(&self.editor, fmt, window, cx);
    }
}

/// 将 Markdown 格式插入到任意编辑器（Markdown 视图与记事本共用）。
pub fn apply_format_to(
    editor: &Entity<TextareaState>,
    fmt: MdFormat,
    window: &mut Window,
    cx: &mut App,
) {
    editor.update(cx, |state, cx| {
            let range = state.selected_range();
            let selected = state.selected_text().to_string();
            let has_sel = !selected.is_empty();
            let (text, inner): (String, Option<(usize, usize)>) = match fmt {
                MdFormat::Heading => {
                    if has_sel {
                        let body = selected
                            .split('\n')
                            .map(|line| format!("## {line}"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        (body, None)
                    } else {
                        let body = "## 标题".to_string();
                        let start = 3;
                        let end = start + "标题".len();
                        (body, Some((start, end)))
                    }
                }
                MdFormat::Bold => {
                    if has_sel {
                        let body = format!("**{selected}**");
                        let start = 2;
                        let end = start + selected.len();
                        (body, Some((start, end)))
                    } else {
                        let body = "**粗体**".to_string();
                        let start = 2;
                        let end = start + "粗体".len();
                        (body, Some((start, end)))
                    }
                }
                MdFormat::Italic => {
                    if has_sel {
                        let body = format!("*{selected}*");
                        let start = 1;
                        let end = start + selected.len();
                        (body, Some((start, end)))
                    } else {
                        let body = "*斜体*".to_string();
                        let start = 1;
                        let end = start + "斜体".len();
                        (body, Some((start, end)))
                    }
                }
                MdFormat::Strike => {
                    if has_sel {
                        let body = format!("~~{selected}~~");
                        let start = 2;
                        let end = start + selected.len();
                        (body, Some((start, end)))
                    } else {
                        let body = "~~删除线~~".to_string();
                        let start = 2;
                        let end = start + "删除线".len();
                        (body, Some((start, end)))
                    }
                }
                MdFormat::Code => {
                    if has_sel {
                        let body = format!("`{selected}`");
                        let start = 1;
                        let end = start + selected.len();
                        (body, Some((start, end)))
                    } else {
                        let body = "`代码`".to_string();
                        let start = 1;
                        let end = start + "代码".len();
                        (body, Some((start, end)))
                    }
                }
                MdFormat::CodeBlock => {
                    if has_sel {
                        (format!("```\n{selected}\n```"), None)
                    } else {
                        let body = "```\n代码\n```".to_string();
                        let start = 4;
                        let end = start + "代码".len();
                        (body, Some((start, end)))
                    }
                }
                MdFormat::Quote => {
                    if has_sel {
                        let body = selected
                            .split('\n')
                            .map(|line| format!("> {line}"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        (body, None)
                    } else {
                        let body = "> 引用".to_string();
                        let start = 2;
                        let end = start + "引用".len();
                        (body, Some((start, end)))
                    }
                }
                MdFormat::Bullet => {
                    if has_sel {
                        (prefix_lines(&selected, false), None)
                    } else {
                        let body = "- 列表项".to_string();
                        let start = 2;
                        let end = start + "列表项".len();
                        (body, Some((start, end)))
                    }
                }
                MdFormat::Ordered => {
                    if has_sel {
                        (prefix_lines(&selected, true), None)
                    } else {
                        let body = "1. 列表项".to_string();
                        let start = 3;
                        let end = start + "列表项".len();
                        (body, Some((start, end)))
                    }
                }
                MdFormat::Link => {
                    let body = if has_sel {
                        format!("[{selected}](url)")
                    } else {
                        "[链接文字](url)".to_string()
                    };
                    let start = body.find("(url)").map(|i| i + 1).unwrap_or(0);
                    let end = start + 3;
                    (body, Some((start, end)))
                }
                MdFormat::Image => {
                    let body = if has_sel {
                        format!("![{selected}](url)")
                    } else {
                        "![图片描述](url)".to_string()
                    };
                    let start = body.find("(url)").map(|i| i + 1).unwrap_or(0);
                    let end = start + 3;
                    (body, Some((start, end)))
                }
                MdFormat::Table => {
                    let body = "| 列1 | 列2 |\n| --- | --- |\n| 内容 | 内容 |".to_string();
                    let start = 2;
                    let end = start + "列1".len();
                    (body, Some((start, end)))
                }
                MdFormat::Rule => ("\n---\n".to_string(), None),
            };
            state.replace(text, window, cx);
            if let Some((a, b)) = inner {
                let start = range.start + a;
                let end = range.start + b;
                state.set_selected_range(start..end, cx);
            }
            state.focus(window, cx);
    });
}

// ---------------- Markdown 解析 ----------------

const MD_IMG_OPEN: char = '\u{1e}';
const MD_IMG_MID: char = '\u{1f}';
const MD_IMG_CLOSE: char = '\u{1d}';

fn image_marker(alt: &str, src: &str) -> String {
    let alt = alt.replace([MD_IMG_OPEN, MD_IMG_MID, MD_IMG_CLOSE], " ");
    format!("{MD_IMG_OPEN}{alt}{MD_IMG_MID}{src}{MD_IMG_CLOSE}")
}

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
    image: Option<(String, String)>,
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
            image: None,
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
        if let Some((_, alt)) = b.image.as_mut() {
            if let Event::Text(text) = &event {
                alt.push_str(text);
            }
            if matches!(event, Event::End(TagEnd::Image)) {
                let (src, alt) = b.image.take().unwrap_or_default();
                b.push_text(&image_marker(&alt, &src));
            }
            continue;
        }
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
                Tag::Image { dest_url, .. } => {
                    b.image = Some((dest_url.to_string(), String::new()));
                }
                Tag::Link { .. } => {}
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
            Event::Html(html) => {
                let pieces = html_pieces(&html);
                if b.in_item || b.in_cell || b.code.is_some() {
                    push_html_pieces_inline(&mut b, pieces);
                } else {
                    push_html_blocks(&mut b, pieces);
                }
            }
            Event::InlineHtml(html) => {
                push_html_pieces_inline(&mut b, html_pieces(&html));
            }
            Event::Rule => b.blocks.push(MdBlock::Rule),
            Event::TaskListMarker(checked) => {
                b.push_text(if checked { "[x] " } else { "[ ] " });
            }
            _ => {}
        }
    }
    b.finish()
}

enum HtmlPiece {
    Text(String),
    Image { alt: String, src: String },
    Break,
}

fn is_html_block_tag(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "center"
            | "dd"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "ul"
    )
}

fn decode_html_entities(src: &str) -> String {
    if !src.contains('&') {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let ch = src[i..].chars().next().unwrap();
        if ch != '&' {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let Some(semi) = src[i..].find(';') else {
            out.push('&');
            i += 1;
            continue;
        };
        let ent = &src[i + 1..i + semi];
        let decoded = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(c) = decoded {
            out.push(c);
            i += semi + 1;
        } else {
            out.push('&');
            i += 1;
        }
    }
    out
}

fn html_attr(tag_inner: &str, want: &str) -> Option<String> {
    let bytes = tag_inner.as_bytes();
    let mut i = 0;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'/' {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let ks = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
            && bytes[i] != b'>'
        {
            i += 1;
        }
        let key = tag_inner[ks..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            if key == want {
                return Some(String::new());
            }
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        let val = if quote == b'"' || quote == b'\'' {
            i += 1;
            let vs = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let v = &tag_inner[vs..i.min(tag_inner.len())];
            if i < bytes.len() {
                i += 1;
            }
            v
        } else {
            let vs = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            &tag_inner[vs..i]
        };
        if key == want {
            return Some(decode_html_entities(val));
        }
    }
    None
}

fn flush_html_text(raw: &str, pieces: &mut Vec<HtmlPiece>) {
    if raw.is_empty() {
        return;
    }
    let decoded = decode_html_entities(raw);
    let leading = decoded.chars().next().is_some_and(char::is_whitespace);
    let trailing = decoded.chars().last().is_some_and(char::is_whitespace);
    let mut core = String::new();
    let mut ws = false;
    for ch in decoded.chars() {
        if ch.is_whitespace() {
            ws = true;
            continue;
        }
        if ws && !core.is_empty() {
            core.push(' ');
        }
        ws = false;
        core.push(ch);
    }
    if core.is_empty() {
        return;
    }
    let mut out = String::new();
    if leading {
        out.push(' ');
    }
    out.push_str(&core);
    if trailing {
        out.push(' ');
    }
    pieces.push(HtmlPiece::Text(out));
}

fn html_pieces(html: &str) -> Vec<HtmlPiece> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if html[i..].starts_with("<!--") {
            flush_html_text(&text, &mut pieces);
            text.clear();
            i = html[i + 4..]
                .find("-->")
                .map(|p| i + 4 + p + 3)
                .unwrap_or(bytes.len());
            continue;
        }
        if bytes[i] != b'<' {
            let ch = html[i..].chars().next().unwrap();
            text.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let mut j = i + 1;
        let mut quote = None;
        while j < bytes.len() {
            let b = bytes[j];
            match quote {
                Some(q) if b == q => quote = None,
                None if b == b'"' || b == b'\'' => quote = Some(b),
                None if b == b'>' => break,
                _ => {}
            }
            j += 1;
        }
        if j >= bytes.len() {
            let ch = html[i..].chars().next().unwrap();
            text.push(ch);
            i += ch.len_utf8();
            continue;
        }
        flush_html_text(&text, &mut pieces);
        text.clear();
        let inner = html[i + 1..j].trim();
        i = j + 1;
        if inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }
        let closing = inner.starts_with('/');
        let body = inner.trim_start_matches('/').trim_start();
        let name_end = body
            .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .unwrap_or(body.len());
        let name = body[..name_end].to_ascii_lowercase();
        if !closing && (name == "script" || name == "style") {
            let close = format!("</{name}");
            let lower = html[i..].to_ascii_lowercase();
            if let Some(pos) = lower.find(&close) {
                let after = i + pos + close.len();
                i = html[after..]
                    .find('>')
                    .map(|p| after + p + 1)
                    .unwrap_or(bytes.len());
            } else {
                i = bytes.len();
            }
            continue;
        }
        if name == "img" && !closing {
            let src = html_attr(body, "src").unwrap_or_default();
            let alt = html_attr(body, "alt").unwrap_or_default();
            if !src.trim().is_empty() {
                pieces.push(HtmlPiece::Image {
                    alt,
                    src: src.trim().to_string(),
                });
            }
        } else if name == "br" || (is_html_block_tag(&name) && !closing) || (closing && is_html_block_tag(&name)) {
            pieces.push(HtmlPiece::Break);
        }
    }
    flush_html_text(&text, &mut pieces);
    pieces
}

fn push_html_pieces_inline(b: &mut Builder, pieces: Vec<HtmlPiece>) {
    for piece in pieces {
        match piece {
            HtmlPiece::Text(t) => b.push_text(&t),
            HtmlPiece::Image { alt, src } => b.push_text(&image_marker(&alt, &src)),
            HtmlPiece::Break => b.push_text(" "),
        }
    }
}

fn push_html_blocks(b: &mut Builder, pieces: Vec<HtmlPiece>) {
    let mut text = String::new();
    let flush = |b: &mut Builder, text: &mut String| {
        let t = text.trim().to_string();
        text.clear();
        if !t.is_empty() {
            if b.quote > 0 {
                b.blocks.push(MdBlock::Quote(t));
            } else {
                b.blocks.push(MdBlock::Paragraph(t));
            }
        }
    };
    for piece in pieces {
        match piece {
            HtmlPiece::Text(t) => text.push_str(&t),
            HtmlPiece::Image { alt, src } => {
                flush(b, &mut text);
                let marker = image_marker(&alt, &src);
                if b.quote > 0 {
                    b.blocks.push(MdBlock::Quote(marker));
                } else {
                    b.blocks.push(MdBlock::Paragraph(marker));
                }
            }
            HtmlPiece::Break => flush(b, &mut text),
        }
    }
    flush(b, &mut text);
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

enum MdPiece {
    Text(String),
    Image { alt: String, src: String },
}

fn split_md_images(text: &str) -> Vec<MdPiece> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find(MD_IMG_OPEN) {
        if open > 0 {
            pieces.push(MdPiece::Text(rest[..open].to_string()));
        }
        let after_open = &rest[open + MD_IMG_OPEN.len_utf8()..];
        let Some(mid) = after_open.find(MD_IMG_MID) else {
            pieces.push(MdPiece::Text(rest[open..].to_string()));
            return pieces;
        };
        let after_mid = &after_open[mid + MD_IMG_MID.len_utf8()..];
        let Some(close) = after_mid.find(MD_IMG_CLOSE) else {
            pieces.push(MdPiece::Text(rest[open..].to_string()));
            return pieces;
        };
        pieces.push(MdPiece::Image {
            alt: after_open[..mid].to_string(),
            src: after_mid[..close].to_string(),
        });
        rest = &after_mid[close + MD_IMG_CLOSE.len_utf8()..];
    }
    if !rest.is_empty() {
        pieces.push(MdPiece::Text(rest.to_string()));
    }
    pieces
}

fn each_block_text(block: &MdBlock, f: &mut impl FnMut(&str)) {
    match block {
        MdBlock::Heading { text, .. } | MdBlock::Paragraph(text) | MdBlock::Quote(text) => {
            f(text);
        }
        MdBlock::List { items, .. } => {
            for item in items {
                f(item);
            }
        }
        MdBlock::Table { head, rows } => {
            for cell in head {
                f(cell);
            }
            for row in rows {
                for cell in row {
                    f(cell);
                }
            }
        }
        MdBlock::Code { .. } | MdBlock::Rule => {}
    }
}

fn collect_md_image_srcs(parsed: &ParsedMd) -> Vec<String> {
    let mut out = Vec::new();
    for block in &parsed.blocks {
        each_block_text(block, &mut |text| {
            for piece in split_md_images(text) {
                if let MdPiece::Image { src, .. } = piece
                    && !out.contains(&src)
                {
                    out.push(src);
                }
            }
        });
    }
    out
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let v = val(b)? as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

fn resolve_md_image(
    src: &str,
    base_dir: Option<&Path>,
    cache: &mut views::ImageAssetCache,
) -> Option<Arc<Image>> {
    let src = src.trim();
    if src.is_empty() {
        return None;
    }
    let lower = src.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//") {
        return None;
    }
    if lower.starts_with("data:") {
        let body = &src["data:".len()..];
        let (meta, data) = body.split_once(',')?;
        if !meta.to_ascii_lowercase().contains(";base64") {
            return None;
        }
        let key = format!("data:{:016x}", fnv1a64(src.as_bytes()));
        return cache.get_or_load(&key, views::IMAGE_ASSET_MAX_SIDE, || {
            decode_base64(data.trim())
        });
    }
    let decoded = percent_encoding::percent_decode_str(src)
        .decode_utf8_lossy()
        .to_string();
    let path = if lower.starts_with("file://") {
        url::Url::parse(src).ok()?.to_file_path().ok()?
    } else {
        PathBuf::from(decoded)
    };
    let resolved = if path.is_absolute() {
        path
    } else {
        base_dir?.join(path)
    };
    cache.get_or_load_path(&resolved, views::IMAGE_ASSET_MAX_SIDE)
}

fn render_md_image(
    src: &str,
    alt: &str,
    images: &HashMap<String, Option<Arc<Image>>>,
    color: Hsla,
    code_bg: Hsla,
) -> AnyElement {
    match images.get(src).cloned().flatten() {
        Some(handle) => div()
            .w_full()
            .flex()
            .justify_center()
            .my(px(4.))
            .child(
                img(handle)
                    .max_w_full()
                    .max_h(px(560.))
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element(),
        None => {
            let lower = src.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                return div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .my(px(4.))
                    .child(
                        img(ImageSource::from(src.to_string()))
                            .max_w_full()
                            .max_h(px(560.))
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element();
            }
            let alt = alt.trim();
            let label = if alt.is_empty() {
                format!("图片无法加载：{src}")
            } else {
                format!("图片无法加载：{alt}（{src}）")
            };
            div()
                .self_start()
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .bg(code_bg)
                .text_size(px(12.))
                .text_color(color.opacity(0.7))
                .child(label)
                .into_any_element()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_rich_text(
    text: &str,
    family: SharedString,
    size: f32,
    color: Hsla,
    mono: SharedString,
    code_bg: Hsla,
    images: &HashMap<String, Option<Arc<Image>>>,
) -> AnyElement {
    let pieces = split_md_images(text);
    if !pieces
        .iter()
        .any(|p| matches!(p, MdPiece::Image { .. }))
    {
        return inline_row(text, family, size, color, mono, code_bg);
    }
    let mut children: Vec<AnyElement> = Vec::new();
    for piece in pieces {
        match piece {
            MdPiece::Text(part) => {
                let part = part.trim();
                if !part.is_empty() {
                    children.push(inline_row(
                        part,
                        family.clone(),
                        size,
                        color,
                        mono.clone(),
                        code_bg,
                    ));
                }
            }
            MdPiece::Image { alt, src } => {
                children.push(render_md_image(&src, &alt, images, color, code_bg));
            }
        }
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(children)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        MdPiece, SPLIT_MAX_RATIO, SPLIT_MIN_RATIO, collect_md_image_srcs, decode_base64,
        each_block_text, parse_markdown, split_md_images, split_ratio_for_drag,
    };

    #[test]
    fn parses_markdown_image_into_pieces() {
        let parsed = parse_markdown("# 标题\n\n前文 ![示意图](img/demo.png) 后文\n\n![独占](<C:/pic/a b.png>)\n");
        let mut texts = Vec::new();
        for block in &parsed.blocks {
            each_block_text(block, &mut |t| texts.push(t.to_string()));
        }
        assert!(texts.iter().any(|t| t.contains("示意图") && t.contains("img/demo.png")));
        let mut pieces = Vec::new();
        for text in &texts {
            for piece in split_md_images(text) {
                if let MdPiece::Image { alt, src } = piece {
                    pieces.push((alt, src));
                }
            }
        }
        assert!(pieces.contains(&("示意图".to_string(), "img/demo.png".to_string())));
        assert!(pieces.contains(&("独占".to_string(), "C:/pic/a b.png".to_string())));
    }

    #[test]
    fn decodes_base64_data_url_payloads() {
        assert_eq!(decode_base64("aGVsbG8="), Some(b"hello".to_vec()));
        assert_eq!(decode_base64("5Lit5paH"), Some("中文".as_bytes().to_vec()));
        assert!(decode_base64("@@@").is_none());
    }

    #[test]
    fn parses_html_images_and_text_in_project_readme() {
        let parsed = parse_markdown(include_str!("../../README.md"));
        let srcs = collect_md_image_srcs(&parsed);
        assert!(
            srcs.iter().any(|s| {
                s == "assets/screenshots/hero-flow.gif" || s == "assets/screenshots/hero.webp"
            }),
            "README HTML img 未解析：{srcs:?}"
        );
        assert!(srcs.iter().any(|s| s == "assets/omall-icon-256.png"));
        assert!(srcs.iter().any(|s| s.starts_with("https://img.shields.io/")));
        assert!(srcs.iter().any(|s| s == "assets/screenshots/office.webp"));

        let mut texts = Vec::new();
        for block in &parsed.blocks {
            each_block_text(block, &mut |t| texts.push(t.to_string()));
        }
        let all = texts.join("\n");
        assert!(all.contains("作者：@fangyihang"));
        assert!(all.contains("全程使用 deepseek-flash 制作"));
        assert!(all.contains("文件管理") && all.contains("图像查看"));
    }

    #[test]
    fn decodes_readme_local_image_files() {
        assert!(
            crate::views::decode_image_png(include_bytes!("../../assets/omall-icon-256.png"), 96)
                .is_some()
        );
        assert!(
            crate::views::decode_image_png(
                include_bytes!("../../assets/screenshots/hero.webp"),
                128
            )
            .is_some()
        );
    }
    #[test]
    fn split_ratio_drag_is_clamped() {
        assert!((split_ratio_for_drag(0.5, 100.0, 1000.0) - 0.6).abs() < 0.0001);
        assert_eq!(split_ratio_for_drag(0.5, -1000.0, 1000.0), SPLIT_MIN_RATIO);
        assert_eq!(split_ratio_for_drag(0.5, 1000.0, 1000.0), SPLIT_MAX_RATIO);
    }
}

impl Omall {
    pub(crate) fn open_markdown_find(
        &mut self,
        replace: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.md.mode == MdMode::Read {
            self.md.mode = MdMode::Split;
        }
        self.md
            .editor
            .update(cx, |state, cx| state.open_search(replace, cx));
        cx.notify();
    }

    pub fn render_markdown(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.md.ensure_sample(window, cx);
        let manifest = &self.manifests.markdown;
        let prefs = cx.global::<Prefs>().clone();
        let style = prefs.style_for("markdown", manifest.style());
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
            .unwrap_or_else(|| vec!["阅读".into(), "编辑".into(), "分栏".into()]);

        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let serif: SharedString = style
            .preview_font
            .clone()
            .unwrap_or_else(|| theme::FONT_SERIF.to_string())
            .into();
        let text_style = prefs.effective_text_style(style.editor_font.as_deref());
        let _letter_spacing = text_style.letter_spacing;
        let mono: SharedString = text_style.font_family.clone().into();
        let code_bg = colors.code_bg;
        let soft_bg = colors.soft;
        let softer_bg = colors.softer;
        let active_tab_bg = colors.active_tab;
        let hover_text = colors.hover_text;

        let notice = self.md.notice.clone();
        let mode = self.md.mode;
        let value = self.md.editor.read(cx).value();
        let pos = self.md.editor.read(cx).cursor_position();
        if self.md.cached_value != value {
            self.md.cached_meta = views::compute_meta(&value, None);
            self.md.cached_parsed = Rc::new(parse_markdown(&value));
            self.md.cached_value = value;
        }
        let meta = views::TextMeta {
            line: pos.line as usize + 1,
            col: pos.character as usize + 1,
            ..self.md.cached_meta
        };
        let parsed = self.md.cached_parsed.clone();
        let scroll_handle = self.md.scroll.clone();
        let base_dir = self
            .md
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf);
        let parsed_changed = self
            .md
            .image_handles_parsed
            .as_ref()
            .is_none_or(|p| !Rc::ptr_eq(p, &parsed));
        if parsed_changed || self.md.image_handles_base != base_dir {
            let mut handles: HashMap<String, Option<Arc<Image>>> = HashMap::new();
            for src in collect_md_image_srcs(&parsed) {
                let handle = resolve_md_image(&src, base_dir.as_deref(), &mut self.md.image_cache);
                handles.insert(src, handle);
            }
            self.md.image_handles = Rc::new(handles);
            self.md.image_handles_parsed = Some(parsed.clone());
            self.md.image_handles_base = base_dir;
        }
        let image_handles = self.md.image_handles.clone();

        // ---- outline sidebar ----
        let mut outline_rows: Vec<AnyElement> = Vec::new();
        if parsed.outline.is_empty() {
            outline_rows.push(
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(crate::i18n::t("暂无标题"))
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
                    .when(selected, |d| d.bg(soft_bg))
                    .hover(move |s| s.bg(softer_bg))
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
                    .child(crate::i18n::t("大纲")),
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

        // ---- segmented read/edit/split tabs ----
        let mut tab_els: Vec<AnyElement> = Vec::new();
        let tab_modes = [MdMode::Read, MdMode::Edit, MdMode::Split];
        for (i, label) in tab_labels.iter().enumerate() {
            let target = tab_modes.get(i).copied().unwrap_or(MdMode::Read);
            let active = mode == target;
            let icon = match target {
                MdMode::Read => Icon::Read,
                MdMode::Edit => Icon::Edit,
                MdMode::Split => Icon::SplitPane,
            };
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
                    .when(active, |d| d.bg(active_tab_bg).border_1().border_color(line))
                    .when(!active, |d| d.hover(move |s| s.text_color(hover_text)))
                    .child(assets::icon(icon, 13., if active { accent } else { muted }))
                    .child(crate::i18n::s(label))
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
                    .bg(soft_bg)
                    .children(tab_els),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(match mode {
                        MdMode::Read => "衬线阅读预览",
                        MdMode::Edit => "Markdown 源码编辑",
                        MdMode::Split => "编辑与实时预览同屏",
                    }),
            );

        // ---- content ----
        let render_preview = |scroll: ScrollHandle| -> AnyElement {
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
                                    .child(render_rich_text(
                                        text,
                                        serif.clone(),
                                        size,
                                        ink,
                                        mono.clone(),
                                        code_bg,
                                        &image_handles,
                                    )),
                            )
                            .into_any_element()
                    }
                    MdBlock::Paragraph(text) => div()
                        .w_full()
                        .max_w(px(780.))
                        .mx_auto()
                        .line_height(relative(1.85))
                        .child(render_rich_text(
                            text,
                            serif.clone(),
                            body_size,
                            ink,
                            mono.clone(),
                            code_bg,
                            &image_handles,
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
                                .child(render_rich_text(
                                    text,
                                    serif.clone(),
                                    body_size,
                                    muted,
                                    mono.clone(),
                                    code_bg,
                                    &image_handles,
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
                                            .child(render_rich_text(
                                                item,
                                                serif.clone(),
                                                body_size,
                                                ink,
                                                mono.clone(),
                                                code_bg,
                                                &image_handles,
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
                                .when(is_head, |d| d.bg(softer_bg));
                            for c in cells {
                                row = row.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .px(px(10.))
                                        .py(px(6.))
                                        .child(render_rich_text(
                                            c,
                                            serif.clone(),
                                            13.5,
                                            ink,
                                            mono.clone(),
                                            code_bg,
                                            &image_handles,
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
                .track_scroll(&scroll)
                .px(px(40.))
                .py(px(26.))
                .bg(paper)
                .children(children)
                .into_any_element()
        };
        let render_editor = || -> AnyElement {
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
                        .text_size(px(text_style.font_size))
                        .line_height(relative(text_style.line_height))
                        .text_color(ink),
                )
                .into_any_element()
        };
        let content: AnyElement = match mode {
            MdMode::Read => render_preview(scroll_handle.clone()),
            MdMode::Edit => render_editor(),
            MdMode::Split => {
                let ratio = self
                    .md
                    .split_ratio
                    .clamp(SPLIT_MIN_RATIO, SPLIT_MAX_RATIO);
                let width_cell = self.md.split_width.clone();
                let resizer = div()
                    .id("markdown-split-resizer")
                    .w(px(5.))
                    .h_full()
                    .flex_shrink_0()
                    .cursor(CursorStyle::ResizeColumn)
                    .bg(line)
                    .hover(move |s| s.bg(accent.opacity(0.45)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                            this.md.split_drag_origin =
                                Some((ev.position.x.as_f32(), this.md.split_ratio));
                            cx.stop_propagation();
                        }),
                    )
                    .on_drag(MdSplitResizeDrag, |_, _, _, cx| {
                        cx.new(|_| MdSplitResizeGhost)
                    })
                    .on_drag_move(
                        cx.listener(|this, e: &DragMoveEvent<MdSplitResizeDrag>, _window, cx| {
                            let Some((origin_x, origin_ratio)) = this.md.split_drag_origin else {
                                return;
                            };
                            let width = this.md.split_width.get().max(1.0);
                            let next = split_ratio_for_drag(
                                origin_ratio,
                                e.event.position.x.as_f32() - origin_x,
                                width,
                            );
                            if (next - this.md.split_ratio).abs() > 0.0005 {
                                this.md.split_ratio = next;
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.md.split_drag_origin = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.md.split_drag_origin = None;
                            cx.notify();
                        }),
                    );
                div()
                    .size_full()
                    .relative()
                    .flex()
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, _, _| {
                                width_cell.set(bounds.size.width.as_f32());
                            },
                        )
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full(),
                    )
                    .child(
                        div()
                            .w(relative(ratio))
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(render_editor()),
                    )
                    .child(resizer)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(render_preview(scroll_handle.clone())),
                    )
                    .into_any_element()
            }
        };

        let format_toolbar: Option<AnyElement> = if mode == MdMode::Read {
            None
        } else {
            let buttons: Vec<(&'static str, &'static str, MdFormat)> = vec![
                ("md-fmt-heading", "H", MdFormat::Heading),
                ("md-fmt-bold", "B", MdFormat::Bold),
                ("md-fmt-italic", "I", MdFormat::Italic),
                ("md-fmt-strike", "S", MdFormat::Strike),
                ("md-fmt-code", "`代码`", MdFormat::Code),
                ("md-fmt-codeblock", "```代码块```", MdFormat::CodeBlock),
                ("md-fmt-quote", "引用", MdFormat::Quote),
                ("md-fmt-bullet", "• 列表", MdFormat::Bullet),
                ("md-fmt-ordered", "1. 列表", MdFormat::Ordered),
                ("md-fmt-link", "链接", MdFormat::Link),
                ("md-fmt-image", "图片", MdFormat::Image),
                ("md-fmt-table", "表格", MdFormat::Table),
                ("md-fmt-rule", "分隔线", MdFormat::Rule),
            ];
            let mut els: Vec<AnyElement> = Vec::new();
            for (id, label, fmt) in buttons {
                els.push(
                    div()
                        .id(id)
                        .h(px(26.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .hover(move |s| s.bg(softer_bg))
                        .child(crate::i18n::s(label))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.md.apply_format(fmt, window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            Some(
                div()
                    .h(px(36.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .px(px(12.))
                    .bg(toolbar_bg)
                    .border_b_1()
                    .border_color(line)
                    .children(els)
                    .into_any_element(),
            )
        };

        let main_col = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(tabs_row)
            .when_some(format_toolbar, |d, t| d.child(t))
            .child(div().flex_1().min_h_0().child(content));

        // ---- status bar ----
        let field_text = |field: &str| -> Option<String> {
            match field {
                "cursor" => Some(crate::i18n::cursor_label(meta.line, meta.col)),
                "lines" => Some(crate::i18n::line_count(meta.lines)),
                "chars" => Some(crate::i18n::char_count(meta.chars)),
                "words" => Some(crate::i18n::word_count(meta.words)),
                "encoding" => Some("UTF-8".into()),
                "mode" => Some(
                    match mode {
                        MdMode::Read => crate::i18n::t("阅读模式"),
                        MdMode::Edit => crate::i18n::t("编辑模式"),
                        MdMode::Split => crate::i18n::t("分栏模式"),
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
            .children(status_items)
            .when_some(notice, |d, n| {
                d.child(div().flex_1()).child(
                    div()
                        .text_size(px(11.5))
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
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(sidebar)
                    .child(main_col),
            )
            .child(status_bar)
            .capture_any_mouse_down(cx.listener(
                |this, ev: &MouseDownEvent, _window, cx| {
                    this.begin_view_context_menu(ev, cx);
                },
            ))
            .into_any_element()
    }

}
