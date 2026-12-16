use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::OneSoft;
use crate::archive::{self, ArchiveDoc, PreviewKind};
use crate::assets::{self, Icon};
use crate::theme;
use crate::views;

pub enum Preview {
    Empty,
    Text {
        name: String,
        text: String,
        truncated: bool,
    },
    Image {
        name: String,
        image: Arc<Image>,
        w: u32,
        h: u32,
    },
    Info {
        name: String,
        text: String,
    },
}

pub struct ArchiveState {
    pub path: Option<PathBuf>,
    pub file_name: String,
    pub doc: Option<ArchiveDoc>,
    pub error: Option<String>,
    pub selected: Option<usize>,
    pub preview: Preview,
    pub notice: Option<String>,
}

impl ArchiveState {
    pub fn new() -> Self {
        Self {
            path: None,
            file_name: "未打开压缩包".into(),
            doc: None,
            error: None,
            selected: None,
            preview: Preview::Empty,
            notice: None,
        }
    }

    pub fn open(&mut self, path: PathBuf) {
        self.path = Some(path.clone());
        self.file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "压缩包".into());
        self.doc = None;
        self.error = None;
        self.selected = None;
        self.preview = Preview::Empty;
        self.notice = None;
        match archive::list(&path) {
            Ok(doc) => {
                self.doc = Some(doc);
                self.select(0);
            }
            Err(e) => {
                self.error = Some(e);
            }
        }
    }

    pub fn select(&mut self, index: usize) {
        let Some(doc) = &self.doc else { return };
        let Some(entry) = doc.entries.get(index).cloned() else {
            return;
        };
        self.selected = Some(index);
        self.preview = self.build_preview(&entry);
    }

    fn build_preview(&self, entry: &archive::EntryInfo) -> Preview {
        if entry.is_dir {
            return Preview::Info {
                name: entry.name.clone(),
                text: "文件夹".into(),
            };
        }
        let Some(path) = &self.path else {
            return Preview::Empty;
        };
        match archive::preview_kind(&entry.name) {
            PreviewKind::Text => match archive::read_entry_capped(path, entry.index, archive::PREVIEW_TEXT_BYTES) {
                Ok(bytes) => {
                    let truncated = entry.size > bytes.len() as u64
                        || (entry.size == 0 && bytes.len() as u64 >= archive::PREVIEW_TEXT_BYTES);
                    Preview::Text {
                        name: entry.name.clone(),
                        text: String::from_utf8_lossy(&bytes).to_string(),
                        truncated,
                    }
                }
                Err(e) => Preview::Info {
                    name: entry.name.clone(),
                    text: format!("预览失败：{e}"),
                },
            },
            PreviewKind::Image => {
                if entry.size > archive::PREVIEW_IMAGE_BYTES {
                    return Preview::Info {
                        name: entry.name.clone(),
                        text: format!(
                            "图片较大（{}），解压后查看",
                            views::format_size(entry.size.min(usize::MAX as u64) as usize)
                        ),
                    };
                }
                match archive::read_entry_capped(path, entry.index, archive::PREVIEW_IMAGE_BYTES) {
                    Ok(bytes) => match image::load_from_memory(&bytes) {
                        Ok(img) => {
                            let (w, h) = (img.width(), img.height());
                            let shown = if w.max(h) > 1400 {
                                img.thumbnail(1400, 1400)
                            } else {
                                img
                            };
                            let png = crate::samples::encode_png(&shown);
                            Preview::Image {
                                name: entry.name.clone(),
                                image: Arc::new(Image::from_bytes(ImageFormat::Png, png)),
                                w,
                                h,
                            }
                        }
                        Err(e) => Preview::Info {
                            name: entry.name.clone(),
                            text: format!("图片解码失败：{e}"),
                        },
                    },
                    Err(e) => Preview::Info {
                        name: entry.name.clone(),
                        text: format!("预览失败：{e}"),
                    },
                }
            }
            PreviewKind::Other => Preview::Info {
                name: entry.name.clone(),
                text: format!(
                    "{} · 二进制文件，解压后查看",
                    views::format_size(entry.size.min(usize::MAX as u64) as usize)
                ),
            },
        }
    }
}

impl OneSoft {
    pub fn render_archive(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest = &self.manifests.archive;
        let style = manifest.style().clone();
        let fields = manifest.status_fields();
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let softer_bg = colors.softer;

        let notice = self.archive.notice.clone();
        let doc = self.archive.doc.clone();
        let error = self.archive.error.clone();
        let selected = self.archive.selected;

        let card = div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden();

        if let Some(e) = error {
            let inner = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .bg(paper)
                .child(assets::icon(Icon::Archive, 30., muted))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child("无法打开压缩包"),
                )
                .child(
                    div()
                        .max_w(px(520.))
                        .text_size(px(12.))
                        .line_height(relative(1.6))
                        .text_color(muted)
                        .child(e),
                );
            let status = fields_status(&fields, None, None, notice, line, toolbar_bg, muted, accent);
            return card.child(inner).child(status).into_any_element();
        }

        let Some(doc) = doc else {
            let empty = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .bg(paper)
                .child(assets::icon(Icon::Archive, 34., muted))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child("打开或新建压缩包"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child("支持 zip / 7z / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / gz / xz / zst / bz2"),
                )
                .child(
                    div()
                        .id("archive-open-btn")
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
                        .child("打开压缩包")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.handle_command("archive.open", window, cx);
                        })),
                );
            let status = fields_status(&fields, None, None, notice, line, toolbar_bg, muted, accent);
            return card.child(empty).child(status).into_any_element();
        };

        // ---- 左侧文件列表 ----
        let mut rows: Vec<AnyElement> = Vec::new();
        for entry in &doc.entries {
            let is_sel = selected == Some(entry.index);
            let icon = if entry.is_dir {
                Icon::Store
            } else {
                match archive::preview_kind(&entry.name) {
                    PreviewKind::Image => Icon::Image,
                    PreviewKind::Text => Icon::Text,
                    PreviewKind::Other => Icon::Brand,
                }
            };
            let size_text = if entry.is_dir {
                String::new()
            } else if entry.size == 0 {
                entry
                    .compressed
                    .map(|c| views::format_size(c as usize))
                    .unwrap_or_default()
            } else {
                views::format_size(entry.size.min(usize::MAX as u64) as usize)
            };
            let idx = entry.index;
            rows.push(
                div()
                    .id(SharedString::from(format!("arc-row-{idx}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(30.))
                    .px(px(12.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(ink)
                    .when(is_sel, |d| d.bg(accent.opacity(0.14)))
                    .hover(move |s| s.bg(softer_bg))
                    .child(assets::icon(icon, 14., if is_sel { accent } else { muted }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(entry.name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(muted)
                            .child(size_text),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.archive.select(idx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let list = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(line)
            .child(
                div()
                    .h(px(30.))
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
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child(format!("{} 个条目", doc.entries.len())),
                    ),
            )
            .child(
                div()
                    .id("arc-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            );

        // ---- 右侧预览 ----
        let preview_body: AnyElement = match &self.archive.preview {
            Preview::Empty => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(muted)
                .child("选择左侧条目预览")
                .into_any_element(),
            Preview::Text {
                name,
                text,
                truncated,
            } => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(30.))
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
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(name.clone()),
                        )
                        .when(*truncated, |d| {
                            d.child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child("已截断预览"),
                            )
                        }),
                )
                .child(
                    div()
                        .id("arc-preview-text")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(px(14.))
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(12.))
                                .line_height(relative(1.65))
                                .text_color(ink)
                                .child(text.clone()),
                        ),
                )
                .into_any_element(),
            Preview::Image {
                name,
                image,
                w,
                h,
            } => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(30.))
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
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(muted)
                                .child(format!("{w} × {h}")),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .bg(theme::hex(0x0f1116))
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(px(12.))
                        .child(
                            img(image.clone())
                                .max_w_full()
                                .max_h_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                )
                .into_any_element(),
            Preview::Info { name, text } => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .px(px(12.))
                        .bg(toolbar_bg)
                        .border_b_1()
                        .border_color(line)
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(name.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .p(px(16.))
                        .child(assets::icon(Icon::Brand, 26., muted))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(muted)
                                .child(text.clone()),
                        ),
                )
                .into_any_element(),
        };

        let preview = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(preview_body);

        let split = div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(list)
            .child(preview);

        let status = fields_status(&fields, Some(&doc), selected, notice, line, toolbar_bg, muted, accent);
        card.child(split).child(status).into_any_element()
    }
}

fn fields_status(
    fields: &[String],
    doc: Option<&ArchiveDoc>,
    selected: Option<usize>,
    notice: Option<String>,
    line: Hsla,
    toolbar_bg: Hsla,
    muted: Hsla,
    accent: Hsla,
) -> AnyElement {
    let mut items: Vec<AnyElement> = Vec::new();
    for field in fields {
        let text = match field.as_str() {
            "format" => doc.map(|d| d.format.label().to_string()),
            "entries" => doc.map(|d| format!("{} 个条目", d.entries.len())),
            "size" => doc.map(|d| {
                if d.total_size > 0 {
                    views::format_size(d.total_size.min(usize::MAX as u64) as usize)
                } else {
                    "—".into()
                }
            }),
            "selected" => selected
                .and_then(|i| doc.and_then(|d| d.entries.get(i)))
                .map(|e| e.name.clone()),
            _ => None,
        };
        if let Some(t) = text {
            items.push(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(t)
                    .into_any_element(),
            );
        }
    }
    div()
        .h(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(16.))
        .px(px(14.))
        .bg(toolbar_bg)
        .border_t_1()
        .border_color(line)
        .children(items)
        .child(div().flex_1())
        .when_some(notice, |d, n| {
            d.child(
                div()
                    .text_size(px(11.5))
                    .text_color(accent)
                    .child(n),
            )
        })
        .into_any_element()
}
