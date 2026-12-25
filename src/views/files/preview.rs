use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;

use super::*;
use crate::assets::{self, Icon};
use crate::docx::{self, Block, Span};
use crate::files;
use crate::large_text;
use crate::samples;

#[derive(Clone)]
pub enum PreviewData {
    None,
    Loading,
    Message(SharedString),
    Docx(Arc<Vec<Block>>),
    Text { text: SharedString, mono: bool },
    Image { handle: Arc<Image>, width: u32, height: u32 },
    Folder,
}

pub struct PreviewState {
    pub key: Option<PathBuf>,
    pub data: PreviewData,
}

impl Default for PreviewState {
    fn default() -> Self {
        Self {
            key: None,
            data: PreviewData::None,
        }
    }
}

pub enum PreviewMsg {
    Done {
        token: u64,
        key: PathBuf,
        data: PreviewLoaded,
    },
}

pub enum PreviewLoaded {
    Docx(Vec<Block>),
    Text { text: String, mono: bool },
    ImagePng { png: Vec<u8>, width: u32, height: u32 },
    Message(String),
    None,
}

fn load_preview_data(path: &Path) -> PreviewLoaded {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "docx" {
        return match docx::load(path) {
            Ok(blocks) => PreviewLoaded::Docx(blocks),
            Err(e) => PreviewLoaded::Message(e),
        };
    }
    if crate::views::is_image_ext(&ext) {
        return match crate::views::image::open_image_checked(path) {
            Ok(img) => {
                let (w0, h0) = (img.width(), img.height());
                let (max_w, max_h) = (720u32, 960u32);
                let thumb = if w0 > max_w || h0 > max_h {
                    img.resize(max_w, max_h, image::imageops::FilterType::Triangle)
                } else {
                    img
                };
                let (w, h) = (thumb.width(), thumb.height());
                PreviewLoaded::ImagePng {
                    png: samples::encode_png(&thumb),
                    width: w,
                    height: h,
                }
            }
            Err(e) => PreviewLoaded::Message(format!("无法预览图片：{e}")),
        };
    }
    if crate::views::is_text_preview_ext(&ext) {
        let Ok(file) = std::fs::File::open(path) else {
            return PreviewLoaded::Message("无法读取文件".into());
        };
        let mut bytes = Vec::new();
        let _ = file.take(80 * 1024).read_to_end(&mut bytes);
        let text = crate::encoding::decode_text(&bytes);
        return PreviewLoaded::Text {
            text,
            mono: crate::views::is_code_preview_ext(&ext),
        };
    }
    PreviewLoaded::None
}

#[derive(Clone)]
pub(super) struct PreviewResizeDrag;

struct PreviewResizeGhost;

impl Render for PreviewResizeGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_0()
    }
}

impl Omall {
    pub(super) fn render_files_preview_resizer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("files-preview-resizer")
            .w(px(5.))
            .h_full()
            .flex_shrink_0()
            .cursor(CursorStyle::ResizeColumn)
            .bg(theme::stroke())
            .hover(|s| s.bg(theme::accent().opacity(0.35)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    this.files.preview_drag_origin =
                        Some((ev.position.x.as_f32(), this.files.preview_width));
                    cx.stop_propagation();
                }),
            )
            .on_drag(PreviewResizeDrag, |_, _, _, cx| {
                cx.new(|_| PreviewResizeGhost)
            })
            .on_drag_move(
                cx.listener(|this, e: &DragMoveEvent<PreviewResizeDrag>, _window, cx| {
                    let Some((origin_x, origin_w)) = this.files.preview_drag_origin else {
                        return;
                    };
                    let max = this.files.preview_max_width();
                    let next = (origin_w - (e.event.position.x.as_f32() - origin_x))
                        .clamp(PREVIEW_MIN_WIDTH, max);
                    if (next - this.files.preview_width).abs() > 0.5 {
                        this.files.preview_width = next;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.files.preview_drag_origin = None;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.files.preview_drag_origin = None;
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}

impl FilesState {
    /// 替换预览内容，并把旧的图片预览句柄排入待释放队列。
    pub(super) fn replace_preview(&mut self, data: PreviewData) {
        let old = std::mem::replace(&mut self.preview.data, PreviewData::None);
        if let PreviewData::Image { handle, .. } = old {
            self.pending_image_release.push(handle);
        }
        self.preview.data = data;
    }

    pub(super) fn refresh_preview(&mut self) {
        if !self.preview_open || !matches!(self.active_pane().location, Location::Dir(_)) {
            if self.preview.key.is_some()
                || self.preview_pending.is_some()
                || self.preview_debounce_due.is_some()
            {
                self.preview_generation += 1;
                self.preview_pending = None;
                self.preview_debounce_due = None;
                self.preview.key = None;
                self.replace_preview(PreviewData::None);
            }
            return;
        }
        let pane = self.active_pane();
        let target = if pane.selected.len() == 1 {
            pane.selected
                .iter()
                .next()
                .and_then(|i| pane.entries.get(*i).cloned())
        } else {
            None
        };
        let key = target.as_ref().map(|e| e.path.clone());
        // 同一 key 已在待加载/加载/已展示时不重复起线程。
        if self.preview.key == key {
            return;
        }
        self.preview_generation += 1;
        self.preview_pending = None;
        self.preview_debounce_due = None;
        self.preview.key = key.clone();
        let Some(entry) = target else {
            self.replace_preview(PreviewData::None);
            return;
        };
        if entry.is_dir {
            self.replace_preview(PreviewData::Folder);
            return;
        }
        self.replace_preview(PreviewData::Loading);
        self.preview_debounce_due = Some(Instant::now() + PREVIEW_DEBOUNCE);
    }

    /// 防抖到期后启动预览加载线程；过期结果由 generation/token 丢弃。
    fn start_preview_load(&mut self) {
        self.preview_debounce_due = None;
        let Some(path) = self.preview.key.clone() else {
            return;
        };
        let token = self.preview_generation;
        let key_for_msg = path.clone();
        let (tx, rx) = mpsc::channel();
        self.preview_pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-files-preview".into())
            .spawn(move || {
                let data = load_preview_data(&path);
                let _ = tx.send(PreviewMsg::Done {
                    token,
                    key: key_for_msg,
                    data,
                });
            });
    }

    pub(super) fn poll_preview(&mut self) -> bool {
        if self.preview_pending.is_none()
            && let Some(due) = self.preview_debounce_due
            && Instant::now() >= due
        {
            self.start_preview_load();
        }
        let msg = self.preview_pending.as_ref().map(|rx| rx.try_recv());
        match msg {
            Some(Ok(PreviewMsg::Done { token, key, data })) => {
                self.preview_pending = None;
                if token != self.preview_generation {
                    return false;
                }
                if self.preview.key.as_deref() != Some(key.as_path()) {
                    return false;
                }
                let next = match data {
                    PreviewLoaded::Docx(blocks) => PreviewData::Docx(Arc::new(blocks)),
                    PreviewLoaded::Text { text, mono } => PreviewData::Text {
                        text: text.into(),
                        mono,
                    },
                    PreviewLoaded::ImagePng {
                        png,
                        width,
                        height,
                    } => PreviewData::Image {
                        handle: Arc::new(Image::from_bytes(ImageFormat::Png, png)),
                        width,
                        height,
                    },
                    PreviewLoaded::Message(m) => PreviewData::Message(m.into()),
                    PreviewLoaded::None => PreviewData::None,
                };
                self.replace_preview(next);
                true
            }
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => false,
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                self.preview_pending = None;
                if matches!(self.preview.data, PreviewData::Loading) {
                    self.replace_preview(PreviewData::Message("预览加载失败".into()));
                    true
                } else {
                    false
                }
            }
            None => false,
        }
    }
}

fn rich_text(spans: &[Span], size: f32, color: Hsla, family: SharedString) -> AnyElement {
    let mut full = String::new();
    let mut runs: Vec<TextRun> = Vec::new();
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        let mut font = gpui_kit::font(family.clone());
        if span.bold {
            font.weight = FontWeight::BOLD;
        }
        if span.italic {
            font.style = FontStyle::Italic;
        }
        let len = span.text.len();
        full.push_str(&span.text);
        runs.push(TextRun {
            len,
            font,
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    if full.is_empty() {
        return div().h(px(6.)).into_any_element();
    }
    div()
        .text_size(px(size))
        .text_color(color)
        .line_height(relative(1.65))
        .child(StyledText::new(SharedString::from(full)).with_runs(runs))
        .into_any_element()
}

pub(crate) fn render_docx(
    blocks: &[Block],
    ink: Hsla,
    ink2: Hsla,
    line: Hsla,
    card: Hsla,
    font_scale: f32,
) -> AnyElement {
    let family: SharedString = theme::ui_font_family().into();
    let mut els: Vec<AnyElement> = Vec::new();
    for block in blocks {
        match block {
            Block::Heading { level, spans } => {
                let (size, mt) = match level {
                    1 => (19.0, 5.0),
                    2 => (15.0, 4.0),
                    3 => (13.5, 3.0),
                    _ => (12.5, 2.0),
                };
                let mut full_spans = spans.clone();
                for s in &mut full_spans {
                    s.bold = true;
                }
                els.push(
                    div()
                        .pt(px(mt * font_scale))
                        .child(rich_text(&full_spans, size * font_scale, ink, family.clone()))
                        .into_any_element(),
                );
            }
            Block::Paragraph(spans) => {
                let has_text = spans.iter().any(|s| !s.text.trim().is_empty());
                if !has_text {
                    els.push(div().h(px(4.)).into_any_element());
                } else {
                    els.push(rich_text(spans, 12.5 * font_scale, ink, family.clone()));
                }
            }
            Block::ListItem { depth, spans } => {
                els.push(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(6.))
                        .pl(px(6. + *depth as f32 * 14.))
                        .child(
                            div()
                                .text_size(px(12.5 * font_scale))
                                .line_height(relative(1.65))
                                .text_color(ink2)
                                .child("•"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(rich_text(spans, 12.5 * font_scale, ink, family.clone())),
                        )
                        .into_any_element(),
                );
            }
            Block::Table(rows) => {
                let mut row_els: Vec<AnyElement> = Vec::new();
                let nrows = rows.len();
                for (ri, row) in rows.iter().enumerate() {
                    let mut cell_els: Vec<AnyElement> = Vec::new();
                    let ncols = row.len().max(1);
                    for (ci, cell) in row.iter().enumerate() {
                        cell_els.push(
                            div()
                                .flex_1()
                                .min_w_0()
                                .px(px(7.))
                                .py(px(5.))
                                .when(ci + 1 < ncols, |d| d.border_r_1().border_color(line))
                                .child(rich_text(cell, 11.0 * font_scale, ink2, family.clone()))
                                .into_any_element(),
                        );
                    }
                    row_els.push(
                        div()
                            .flex()
                            .items_stretch()
                            .when(ri + 1 < nrows, |d| d.border_b_1().border_color(line))
                            .children(cell_els)
                            .into_any_element(),
                    );
                }
                els.push(
                    div()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(line)
                        .bg(card)
                        .overflow_hidden()
                        .children(row_els)
                        .into_any_element(),
                );
            }
            Block::Image(img) => {
                let label = if img.alt.trim().is_empty() {
                    "[图片]".to_string()
                } else {
                    format!("[图片：{}]", img.alt.trim())
                };
                els.push(
                    div()
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .bg(card)
                        .border_1()
                        .border_color(line)
                        .text_size(px(11.5 * font_scale))
                        .text_color(ink2)
                        .child(label)
                        .into_any_element(),
                );
            }
        }
    }
    if els.is_empty() {
        return div()
            .text_size(px(12.))
            .text_color(ink2)
            .child(crate::i18n::t("空文档"))
            .into_any_element();
    }
    div()
        .p(px(14.))
        .rounded(px(8.))
        .bg(card)
        .border_1()
        .border_color(line)
        .flex()
        .flex_col()
        .gap(px(7.))
        .children(els)
        .into_any_element()
}

fn preview_icon_btn(
    id: SharedString,
    icon: Icon,
    color: Hsla,
    hover: Hsla,
) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(26.))
        .h(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(assets::icon(icon, 14., color))
}

impl Omall {
    pub(super) fn render_files_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let line = theme::stroke();
        let soft = theme::hover_strong();

        let selected_count = self.files.selected_count();
        let preview_icon_px = 17.0 * self.files.ui_scale();
        let selected_entry = if selected_count == 1 {
            self.files.selected_entry()
        } else {
            None
        };
        let data = self.files.preview.data.clone();
        let image_preview = matches!(&data, PreviewData::Image { .. });

        let body: AnyElement = if selected_count > 1 {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_color(ink2)
                .text_size(px(12.))
                .child(assets::icon(Icon::File, 28., ink2))
                .child(crate::i18n::selected_items(selected_count))
                .into_any_element()
        } else {
            match data {
                PreviewData::None => {
                    if selected_entry.is_some() {
                        div()
                            .p(px(14.))
                            .text_size(px(12.))
                            .text_color(ink2)
                            .child(crate::i18n::t("该文件类型暂无内嵌预览，按 Enter 或双击打开"))
                            .into_any_element()
                    } else {
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(12.))
                            .pb(px(28.))
                            .child(
                                div()
                                    .w(px(68.))
                                    .h(px(68.))
                                    .rounded(px(16.))
                                    .bg(theme::card())
                                    .border_1()
                                    .border_dashed()
                                    .border_color(theme::stroke_strong())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(assets::icon(Icon::File, 28., ink2)),
                            )
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ink)
                                    .child(crate::i18n::t("选择一个文件以预览")),
                            )
                            .child(
                                div()
                                    .max_w(px(210.))
                                    .text_size(px(12.))
                                    .line_height(relative(1.55))
                                    .text_color(ink2)
                                    .child(crate::i18n::t("单击选中文件，双击直接打开；也可以把文件拖到这里快速预览。")),
                            )
                            .into_any_element()
                    }
                }
                PreviewData::Loading => div()
                    .p(px(16.))
                    .text_size(px(12.))
                    .text_color(ink2)
                    .child(crate::i18n::t("正在生成预览…"))
                    .into_any_element(),
                PreviewData::Message(m) => div()
                    .p(px(16.))
                    .text_size(px(12.))
                    .text_color(ink2)
                    .child(m)
                    .into_any_element(),
                PreviewData::Folder => div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .py(px(34.))
                    .child(assets::icon(Icon::Files, 44., theme::hex(0xd4a72c)))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(ink2)
                            .child(crate::i18n::t("文件夹")),
                    )
                    .into_any_element(),
                PreviewData::Docx(blocks) => {
                    render_docx(blocks.as_slice(), ink, ink2, line, theme::panel_bg(), 1.0)
                }
                PreviewData::Text { text, mono } => div()
                    .p(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(line)
                    .bg(theme::panel_bg())
                    .text_size(px(12.))
                    .line_height(relative(1.55))
                    .text_color(ink)
                    .font_family(if mono { theme::FONT_MONO.to_string() } else { theme::ui_font_family() })
                    .child(text)
                    .into_any_element(),
                PreviewData::Image {
                    handle,
                    width,
                    height,
                } => {
                    let render = handle.clone().use_render_image(window, cx);
                    let img_w = width.max(1) as f32;
                    let img_h = height.max(1) as f32;
                    div()
                        .w_full()
                        .flex_1()
                        .min_h(px(160.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(line)
                        .bg(theme::panel_bg())
                        .overflow_hidden()
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, _, window, _cx| {
                                    let Some(render) = render.clone() else {
                                        return;
                                    };
                                    crate::views::paint_fitted_image(
                                        window, bounds, render, 0, img_w, img_h, 8.0, 1.0, 0.0,
                                        0.0, 4.0,
                                    );
                                },
                            )
                            .size_full(),
                        )
                        .into_any_element()
                }
            }
        };

        let info = if let Some(entry) = &selected_entry {
            let entry_click = entry.clone();
            let entry_copy = entry.clone();
            let entry_reveal = entry.clone();
            let type_text = entry.kind_text();
            let size_text = if entry.is_dir {
                "—".into()
            } else {
                large_text::format_size(entry.size)
            };
            let created_text = format_relative_time(entry.created);
            let modified_text = format_relative_time(entry.modified);
            let location_text = entry
                .path
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            let info_row = |icon: Icon, label: &'static str, value: String| -> AnyElement {
                div()
                    .flex()
                    .items_start()
                    .gap(px(7.))
                    .min_h(px(24.))
                    .child(
                        div()
                            .w(px(14.))
                            .h(px(20.))
                            .flex()
                            .items_center()
                            .child(assets::icon(icon, 12., ink2)),
                    )
                    .child(
                        div()
                            .w(px(58.))
                            .flex_shrink_0()
                            .text_size(px(11.5))
                            .text_color(ink2)
                            .child(crate::i18n::t(label)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.5))
                            .text_color(ink)
                            .child(value),
                    )
                    .into_any_element()
            };
            let actions = div()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(
                    preview_icon_btn(
                        "files-prev-open".into(),
                        Icon::Open,
                        ink2,
                        soft,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.open_files_entry(&entry_click, window, cx);
                        cx.notify();
                    })),
                )
                .child(
                    preview_icon_btn("files-prev-copy-path".into(), Icon::Link, ink2, soft)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let p = entry_copy.path.to_string_lossy().to_string();
                            this.files.notice = Some(match files::set_clipboard_text(&p) {
                                Ok(()) => "已复制文件路径".into(),
                                Err(e) => e,
                            });
                            cx.notify();
                        })),
                )
                .child(
                    preview_icon_btn("files-prev-reveal".into(), Icon::Files, ink2, soft)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            if let Err(e) = files::reveal_in_explorer(&entry_reveal.path) {
                                this.files.notice = Some(e);
                            }
                            cx.notify();
                        })),
                );
            Some(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(line)
                    .px(px(14.))
                    .pt(px(12.))
                    .pb(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_start()
                                    .gap(px(7.))
                                    .child(
                                        div()
                                            .pt(px(2.))
                                            .child(self.file_row_icon(entry, preview_icon_px)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .line_height(relative(1.45))
                                            .text_color(ink)
                                            .child(entry.name.clone()),
                                    ),
                            )
                            .child(actions),
                    )
                    .child(
                        div()
                            .pt(px(6.))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink2)
                            .child(crate::i18n::t("信息")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(info_row(Icon::File, "类型", type_text))
                            .child(info_row(Icon::Archive, "大小", size_text))
                            .child(info_row(Icon::Calendar, "创建日期", created_text))
                            .child(info_row(Icon::History, "修改日期", modified_text))
                            .child(info_row(Icon::Files, "位置", location_text)),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        let preview_width = self
            .files
            .preview_width
            .clamp(PREVIEW_MIN_WIDTH, self.files.preview_max_width());

        div()
            .w(px(preview_width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .border_l_1()
            .border_color(line)
            .child(
                div()
                    .id("files-preview-scroll")
                    .flex_1()
                    .min_h_0()
                    .when(image_preview, |d| d.flex().flex_col())
                    .when(!image_preview, |d| d.overflow_y_scroll())
                    .p(px(12.))
                    .child(body),
            )
            .when_some(info, |d, i| d.child(i))
            .into_any_element()
    }
}
