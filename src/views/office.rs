use std::path::PathBuf;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::OneSoft;
use crate::assets::{self, Icon};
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

fn col_name(mut idx: usize) -> String {
    let mut chars = Vec::new();
    idx += 1;
    while idx > 0 {
        let rem = (idx - 1) % 26;
        chars.push((b'A' + rem as u8) as char);
        idx = (idx - 1) / 26;
    }
    chars.iter().rev().collect()
}

impl OneSoft {
    fn render_office_xlsx(&self, x: &XlsxPreview, colors: &theme::ContentColors) -> AnyElement {
        let page_bg = theme::layer();
        let ink = colors.ink;
        let muted = colors.muted;
        let line = colors.line;
        let toolbar_bg = colors.toolbar;
        let mut meta = format!("工作表：{}", if x.sheet_name.is_empty() { "Sheet1" } else { &x.sheet_name });
        if x.sheet_count > 1 {
            meta.push_str(&format!("（共 {} 个工作表）", x.sheet_count));
        }
        if x.rows.is_empty() {
            return div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().text_size(px(12.)).text_color(muted).child(meta))
                .child(
                    div()
                        .p(px(20.))
                        .rounded(px(8.))
                        .bg(page_bg)
                        .border_1()
                        .border_color(line)
                        .text_size(px(12.))
                        .text_color(muted)
                        .child("（空工作表）"),
                )
                .into_any_element();
        }
        let cols = x.rows.iter().map(Vec::len).max().unwrap_or(0);
        let cell_w = 132.0f32;
        let row_num_w = 44.0f32;
        let table_w = row_num_w + cols as f32 * cell_w;
        let mut row_els: Vec<AnyElement> = Vec::new();
        let mut header_cells: Vec<AnyElement> = vec![div()
            .w(px(row_num_w))
            .h(px(26.))
            .flex_shrink_0()
            .border_r_1()
            .border_b_1()
            .border_color(line)
            .bg(toolbar_bg)
            .into_any_element()];
        for c in 0..cols {
            header_cells.push(
                div()
                    .w(px(cell_w))
                    .h(px(26.))
                    .flex_shrink_0()
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .border_r_1()
                    .border_b_1()
                    .border_color(line)
                    .bg(toolbar_bg)
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(col_name(c))
                    .into_any_element(),
            );
        }
        row_els.push(
            div()
                .flex()
                .w(px(table_w))
                .children(header_cells)
                .into_any_element(),
        );
        for (ri, row) in x.rows.iter().enumerate() {
            let mut cells: Vec<AnyElement> = vec![div()
                .w(px(row_num_w))
                .h(px(26.))
                .flex_shrink_0()
                .pr(px(6.))
                .flex()
                .items_center()
                .justify_end()
                .border_r_1()
                .border_b_1()
                .border_color(line)
                .bg(toolbar_bg)
                .text_size(px(10.5))
                .text_color(muted)
                .child(format!("{}", ri + 1))
                .into_any_element()];
            for c in 0..cols {
                let text = row.get(c).cloned().unwrap_or_default();
                cells.push(
                    div()
                        .w(px(cell_w))
                        .h(px(26.))
                        .flex_shrink_0()
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .border_r_1()
                        .border_b_1()
                        .border_color(line)
                        .text_size(px(12.))
                        .text_color(ink)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(text)
                        .into_any_element(),
                );
            }
            row_els.push(
                div()
                    .flex()
                    .w(px(table_w))
                    .children(cells)
                    .into_any_element(),
            );
        }
        let mut head_parts = vec![meta];
        if x.truncated_rows || x.truncated_cols {
            head_parts.push("仅预览前 100 行 / 24 列".into());
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(head_parts.join(" · ")),
            )
            .child(
                div()
                    .id("office-xlsx-scroll-x")
                    .overflow_x_scroll()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(line)
                    .bg(page_bg)
                    .child(div().flex().flex_col().children(row_els)),
            )
            .into_any_element()
    }

    pub fn render_office(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest: &Manifest = &self.manifests.office;
        let style = manifest.style().clone();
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
                OfficeDoc::Docx(blocks) => div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(860.))
                            .p(px(28.))
                            .rounded(px(10.))
                            .bg(theme::layer())
                            .border_1()
                            .border_color(line)
                            .child(crate::views::files::preview::render_docx(
                                blocks, ink, muted, line, theme::layer(), scale,
                            )),
                    )
                    .into_any_element(),
                OfficeDoc::Xlsx(x) => self.render_office_xlsx(x, &colors),
                OfficeDoc::Pptx(p) => {
                    let page_bg = theme::layer();
                    let mut cards: Vec<AnyElement> = Vec::new();
                    if p.slides.is_empty() {
                        cards.push(
                            div()
                                .p(px(20.))
                                .rounded(px(8.))
                                .bg(page_bg)
                                .border_1()
                                .border_color(line)
                                .text_size(px(12.))
                                .text_color(muted)
                                .child("（演示文稿没有可预览的文本）")
                                .into_any_element(),
                        );
                    }
                    for (si, slide) in p.slides.iter().enumerate() {
                        let mut lines: Vec<AnyElement> = Vec::new();
                        if slide.is_empty() {
                            lines.push(
                                div()
                                    .text_size(px(12.))
                                    .text_color(muted)
                                    .child("（本页无文本）")
                                    .into_any_element(),
                            );
                        } else {
                            for (li, line_text) in slide.iter().enumerate() {
                                let size = if li == 0 { 18.0 * scale } else { 12.5 * scale };
                                lines.push(
                                    div()
                                        .text_size(px(size))
                                        .when(li == 0, |d| d.font_weight(FontWeight::BOLD))
                                        .line_height(relative(1.55))
                                        .text_color(ink)
                                        .child(line_text.clone())
                                        .into_any_element(),
                                );
                            }
                        }
                        cards.push(
                            div()
                                .w_full()
                                .max_w(px(760.))
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .p(px(22.))
                                .rounded(px(10.))
                                .bg(page_bg)
                                .border_1()
                                .border_color(line)
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(muted)
                                        .child(format!("幻灯片 {}", si + 1)),
                                )
                                .children(lines)
                                .into_any_element(),
                        );
                    }
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(16.))
                        .when(p.truncated, |d| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(muted)
                                    .child("仅预览前 80 页"),
                            )
                        })
                        .children(cards)
                        .into_any_element()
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
