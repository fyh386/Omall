use std::path::PathBuf;

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::docx::{Block, Span};
use crate::manifest::Manifest;
use crate::office::{self, OfficeDoc, XlsxPreview};
use crate::prefs::Prefs;
use crate::theme;

pub struct OfficeState {
    pub path: Option<PathBuf>,
    pub file_name: String,
    pub format_label: String,
    pub size_label: String,
    pub doc: Option<OfficeDoc>,
    pub error: Option<String>,
    pub notice: Option<String>,
}

impl OfficeState {
    pub fn new() -> Self {
        Self {
            path: None,
            file_name: "未打开 Office 文件".into(),
            format_label: "—".into(),
            size_label: "—".into(),
            doc: None,
            error: None,
            notice: None,
        }
    }

    /// 丢弃已解析文档并释放状态（功能关闭或关闭最后一个 Office 标签时调用）。
    pub fn release(&mut self) {
        self.path = None;
        self.file_name = "未打开 Office 文件".into();
        self.format_label = "—".into();
        self.size_label = "—".into();
        self.doc = None;
        self.error = None;
        self.notice = None;
    }

    pub fn open(&mut self, path: PathBuf) {
        self.path = Some(path.clone());
        self.file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Office 文档".into());
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        self.format_label = office::format_label(&ext).to_string();
        self.size_label = std::fs::metadata(&path)
            .map(|m| crate::views::format_size(m.len().min(usize::MAX as u64) as usize))
            .unwrap_or_else(|_| "—".into());
        self.doc = None;
        self.error = None;
        self.notice = None;
        match office::load(&path) {
            Ok(doc) => self.doc = Some(doc),
            Err(e) => self.error = Some(e),
        }
    }
}

fn escape_md(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '\\' | '*' | '_' | '`' | '[' | ']' | '#' | '<' | '>' | '|' => {
                out.push('\\');
                out.push(ch);
            }
            '\r' => {}
            '\n' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

fn spans_md(spans: &[Span]) -> String {
    let mut out = String::new();
    for span in spans {
        let text = escape_md(&span.text);
        if text.is_empty() {
            continue;
        }
        if span.bold && span.italic {
            out.push_str("***");
            out.push_str(&text);
            out.push_str("***");
        } else if span.bold {
            out.push_str("**");
            out.push_str(&text);
            out.push_str("**");
        } else if span.italic {
            out.push('*');
            out.push_str(&text);
            out.push('*');
        } else {
            out.push_str(&text);
        }
    }
    out
}

fn table_row(cells: &[String]) -> String {
    let mut line = String::from("|");
    for cell in cells {
        line.push(' ');
        line.push_str(cell);
        line.push_str(" |");
    }
    line.push('\n');
    line
}

fn docx_markdown(blocks: &[Block]) -> String {
    let mut md = String::new();
    for block in blocks {
        match block {
            Block::Heading { level, spans } => {
                let hashes = "#".repeat((*level).clamp(1, 6) as usize);
                md.push_str(&hashes);
                md.push(' ');
                md.push_str(&spans_md(spans));
                md.push_str("\n\n");
            }
            Block::Paragraph(spans) => {
                let text = spans_md(spans);
                if !text.trim().is_empty() {
                    md.push_str(&text);
                    md.push_str("\n\n");
                }
            }
            Block::ListItem { depth, spans } => {
                for _ in 0..*depth {
                    md.push_str("  ");
                }
                md.push_str("- ");
                md.push_str(&spans_md(spans));
                md.push('\n');
            }
            Block::Table(rows) => {
                if rows.is_empty() {
                    continue;
                }
                let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                if cols == 0 {
                    continue;
                }
                let cells = |row: &Vec<Vec<Span>>| -> Vec<String> {
                    (0..cols)
                        .map(|i| row.get(i).map(|s| spans_md(s)).unwrap_or_default())
                        .collect()
                };
                md.push_str(&table_row(&cells(&rows[0])));
                let sep: Vec<String> = (0..cols).map(|_| "---".to_string()).collect();
                md.push_str(&table_row(&sep));
                for row in rows.iter().skip(1) {
                    md.push_str(&table_row(&cells(row)));
                }
                md.push('\n');
            }
        }
    }
    if md.trim().is_empty() {
        "（空文档）".to_string()
    } else {
        md
    }
}

fn xlsx_markdown(x: &XlsxPreview) -> String {
    let mut md = format!(
        "## {}\n\n",
        if x.sheet_name.is_empty() {
            "Sheet1"
        } else {
            &x.sheet_name
        }
    );
    if x.sheet_count > 1 {
        md.push_str(&format!(
            "> 共 {} 个工作表，仅预览第一个\n\n",
            x.sheet_count
        ));
    }
    if x.truncated_rows || x.truncated_cols {
        md.push_str("> 仅预览前 100 行 / 24 列\n\n");
    }
    if x.rows.is_empty() {
        md.push_str("（空工作表）");
        return md;
    }
    let cols = x.rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut header: Vec<String> = vec!["#".to_string()];
    for i in 0..cols {
        header.push(((b'A' + (i % 26) as u8) as char).to_string());
    }
    md.push_str(&table_row(&header));
    let sep: Vec<String> = (0..=cols).map(|_| "---".to_string()).collect();
    md.push_str(&table_row(&sep));
    for (ri, row) in x.rows.iter().enumerate() {
        let mut cells: Vec<String> = vec![format!("{}", ri + 1)];
        for ci in 0..cols {
            cells.push(row.get(ci).map(|v| escape_md(v)).unwrap_or_default());
        }
        md.push_str(&table_row(&cells));
    }
    md
}

fn pptx_markdown(slides: &[Vec<String>], truncated: bool) -> String {
    let mut md = String::new();
    if slides.is_empty() {
        return "（演示文稿没有可预览的文本）".to_string();
    }
    for (si, slide) in slides.iter().enumerate() {
        md.push_str(&format!("## 幻灯片 {}\n\n", si + 1));
        if slide.is_empty() {
            md.push_str("（本页无文本）\n\n");
            continue;
        }
        for (li, line) in slide.iter().enumerate() {
            if li == 0 {
                md.push_str("### ");
                md.push_str(&escape_md(line));
                md.push_str("\n\n");
            } else {
                md.push_str(&escape_md(line));
                md.push_str("\n\n");
            }
        }
    }
    if truncated {
        md.push_str("> 仅预览前 80 页\n");
    }
    md
}

fn office_markdown_view(md: String, scale: f32, colors: &theme::ContentColors) -> AnyElement {
    let mut text_style = TextViewStyle::default();
    text_style.heading_base_font_size = px(15. * scale);
    text_style.is_dark = colors.is_dark;
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(
            div()
                .w_full()
                .max_w(px(1040.))
                .p(px(26.))
                .rounded(px(10.))
                .bg(colors.layer)
                .border_1()
                .border_color(colors.stroke)
                .overflow_x_scrollbar()
                .child(
                    TextView::markdown("office-markdown", md)
                        .selectable(true)
                        .style(text_style)
                        .w_full(),
                ),
        )
        .into_any_element()
}

impl Omall {
    pub fn render_office(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest: &Manifest = &self.manifests.office;
        let style = cx.global::<Prefs>().style_for("office", manifest.style());
        let fields = manifest.status_fields();
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;

        let scale = (cx.global::<Prefs>().office_font_scale_percent as f32 / 100.0).clamp(0.8, 1.3);
        let notice = self.office.notice.clone();
        let error = self.office.error.clone();

        let card = div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden();

        let body: AnyElement = if let Some(err) = error {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .bg(paper)
                .child(assets::icon(Icon::Office, 32., muted))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child("无法预览该 Office 文件"),
                )
                .child(
                    div()
                        .max_w(px(520.))
                        .text_size(px(12.))
                        .line_height(relative(1.6))
                        .text_color(muted)
                        .child(err),
                )
                .into_any_element()
        } else if let Some(doc) = &self.office.doc {
            let content: AnyElement = match doc {
                OfficeDoc::Docx(blocks) => {
                    office_markdown_view(docx_markdown(blocks), scale, &colors)
                }
                OfficeDoc::Xlsx(x) => office_markdown_view(xlsx_markdown(x), scale, &colors),
                OfficeDoc::Pptx(p) => {
                    office_markdown_view(pptx_markdown(&p.slides, p.truncated), scale, &colors)
                }
                OfficeDoc::Legacy(msg) => div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .child(assets::icon(Icon::Office, 34., muted))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child("旧版 Office 格式"),
                    )
                    .child(
                        div()
                            .max_w(px(520.))
                            .text_size(px(12.))
                            .line_height(relative(1.6))
                            .text_color(muted)
                            .child(msg.clone()),
                    )
                    .into_any_element(),
            };
            let pad = if matches!(doc, OfficeDoc::Xlsx(_)) { 18.0 } else { 24.0 };
            div()
                .id("office-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(px(pad))
                .child(content)
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .bg(paper)
                .child(assets::icon(Icon::Office, 34., muted))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child("打开 Office 文件"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child("支持 DOCX / XLSX / PPTX 内嵌预览；DOC / XLS / PPT 可点击工具栏「编辑」用系统 Office 打开"),
                )
                .child(
                    div()
                        .id("office-open-btn")
                        .mt(px(6.))
                        .h(px(32.))
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .bg(accent.opacity(0.14))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(accent)
                        .hover(|s| s.bg(accent.opacity(0.22)))
                        .child("打开 Office 文件")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.handle_command("office.open", window, cx);
                        })),
                )
                .into_any_element()
        };

        let field_text = |field: &str| -> Option<String> {
            match field {
                "format" => Some(self.office.format_label.clone()),
                "size" => Some(self.office.size_label.clone()),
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
        let status = div()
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
            .child(div().flex_1())
            .when_some(notice, |d, n| {
                d.child(div().text_size(px(11.5)).text_color(accent).child(n))
            });

        card.child(body).child(status).into_any_element()
    }
}
