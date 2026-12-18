use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Omall, Tab};
use crate::theme;

#[derive(Clone)]
pub enum PrintPreviewBody {
    Text(String),
    Image {
        image: Arc<Image>,
        width: f32,
        height: f32,
    },
}

#[derive(Clone)]
pub struct PrintPreview {
    pub title: String,
    pub body: PrintPreviewBody,
    pub file_path: Option<PathBuf>,
    pub fallback_text: Option<String>,
}

fn send_to_printer(preview: &PrintPreview) -> Result<(), String> {
    if let Some(path) = preview.file_path.as_deref() {
        return crate::files::shell_execute_async("print", path.as_os_str());
    }
    let Some(text) = preview.fallback_text.as_deref() else {
        return Err(crate::i18n::t("当前内容不可打印").to_string());
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "omall-print-{}-{stamp}.txt",
        std::process::id()
    ));
    std::fs::write(&path, text.as_bytes()).map_err(|e| format!("写入打印临时文件失败：{e}"))?;
    crate::files::shell_execute_async("print", path.as_os_str())
}

impl Omall {
    fn current_print_preview(&self, cx: &App) -> PrintPreview {
        match self.active {
            Tab::Text => {
                let title = self.text.file_name.clone();
                if self.text.large.is_some() {
                    PrintPreview {
                        title: title.clone(),
                        body: PrintPreviewBody::Text(crate::i18n::t(
                            "大文件只读模式：打印将调用系统默认打印程序",
                        )
                        .to_string()),
                        file_path: self.text.path.clone(),
                        fallback_text: None,
                    }
                } else {
                    let text = self.text.editor.read(cx).value().to_string();
                    PrintPreview {
                        title,
                        body: PrintPreviewBody::Text(text.clone()),
                        file_path: None,
                        fallback_text: Some(text),
                    }
                }
            }
            Tab::Markdown => {
                let text = self.md.editor.read(cx).value().to_string();
                PrintPreview {
                    title: self.md.file_name.clone(),
                    body: PrintPreviewBody::Text(text.clone()),
                    file_path: None,
                    fallback_text: Some(text),
                }
            }
            Tab::Office => {
                let title = self.office.file_name.clone();
                let text = match &self.office.doc {
                    Some(crate::office::OfficeDoc::Converted(doc)) => doc.markdown.clone(),
                    Some(crate::office::OfficeDoc::Legacy(msg)) => msg.clone(),
                    None => crate::i18n::t("尚未打开 Office 文件").to_string(),
                };
                PrintPreview {
                    title,
                    body: PrintPreviewBody::Text(text.clone()),
                    file_path: self.office.path.clone(),
                    fallback_text: Some(text),
                }
            }
            Tab::Image => {
                let current = self.image.current();
                PrintPreview {
                    title: current.name.clone(),
                    body: PrintPreviewBody::Image {
                        image: current.handle.clone(),
                        width: current.width.max(1) as f32,
                        height: current.height.max(1) as f32,
                    },
                    file_path: current
                        .source_path
                        .clone()
                        .or_else(|| self.image.path.clone()),
                    fallback_text: None,
                }
            }
            _ => PrintPreview {
                title: self.active.manifest(&self.manifests).name.clone(),
                body: PrintPreviewBody::Text(String::new()),
                file_path: None,
                fallback_text: Some(String::new()),
            },
        }
    }

    fn set_print_notice(&mut self, result: Result<(), String>) {
        let msg = match result {
            Ok(()) => crate::i18n::t("已发送到系统打印").to_string(),
            Err(err) => format!("{}：{err}", crate::i18n::t("打印失败")),
        };
        match self.active {
            Tab::Text => self.text.notice = Some(msg),
            Tab::Markdown => self.md.notice = Some(msg),
            Tab::Office => self.office.notice = Some(msg),
            Tab::Image => self.image.notice = Some(msg),
            _ => {}
        }
    }

    pub(crate) fn begin_view_context_menu(
        &mut self,
        ev: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        if ev.button != MouseButton::Right {
            return;
        }
        self.view_context_menu = Some((
            ev.position.x.as_f32(),
            ev.position.y.as_f32(),
        ));
        self.print_preview = None;
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn open_print_preview(&mut self, cx: &mut Context<Self>) {
        self.view_context_menu = None;
        self.print_preview = Some(self.current_print_preview(cx));
        cx.notify();
    }

    pub(crate) fn print_current(&mut self, cx: &mut Context<Self>) {
        self.view_context_menu = None;
        let preview = self.current_print_preview(cx);
        let result = send_to_printer(&preview);
        self.set_print_notice(result);
        cx.notify();
    }

    fn print_preview_now(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.print_preview.clone() else {
            return;
        };
        let result = send_to_printer(&preview);
        self.print_preview = None;
        self.set_print_notice(result);
        cx.notify();
    }

    pub(crate) fn render_view_context_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !matches!(self.active, Tab::Text | Tab::Markdown | Tab::Office) {
            return None;
        }
        let (mx, my) = self.view_context_menu?;
        let size = window.bounds().size;
        let left = mx.clamp(4.0, (size.width.as_f32() - 200.0).max(4.0));
        let top = my.clamp(4.0, (size.height.as_f32() - 96.0).max(4.0));
        let ink = theme::ink();
        let soft = theme::hover_strong();
        let row = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .h(px(30.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(ink)
                .hover(move |s| s.bg(soft))
                .child(crate::i18n::t(label))
        };
        let menu = div()
            .id("view-print-context-menu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(200.))
            .p(px(5.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .rounded(px(9.))
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::stroke())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                row("view-ctx-print-preview", "打印预览").on_click(cx.listener(
                    |this, _: &ClickEvent, _window, cx| {
                        this.open_print_preview(cx);
                    },
                )),
            )
            .child(
                row("view-ctx-print", "打印").on_click(cx.listener(
                    |this, _: &ClickEvent, _window, cx| {
                        this.print_current(cx);
                    },
                )),
            );
        Some(
            div()
                .id("view-print-context-backdrop")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                        this.view_context_menu = None;
                        cx.notify();
                    }),
                )
                .child(menu)
                .into_any_element(),
        )
    }

    pub(crate) fn render_print_preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let preview = self.print_preview.clone()?;
        let paper_body: AnyElement = match &preview.body {
            PrintPreviewBody::Text(text) => div()
                .w(px(680.))
                .min_h(px(760.))
                .p(px(38.))
                .rounded(px(4.))
                .bg(theme::hex(0xffffff))
                .text_size(px(12.5))
                .line_height(relative(1.7))
                .text_color(theme::hex(0x1f2328))
                .whitespace_normal()
                .child(text.clone())
                .into_any_element(),
            PrintPreviewBody::Image {
                image,
                width,
                height,
            } => {
                let ratio = (width / height).max(0.01);
                div()
                    .w(px(680.))
                    .min_h(px(520.))
                    .p(px(28.))
                    .rounded(px(4.))
                    .bg(theme::hex(0xffffff))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(*width))
                            .aspect_ratio(ratio)
                            .child(
                                img(image.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            ),
                    )
                    .into_any_element()
            }
        };
        let print_btn = div()
            .id("print-preview-print")
            .h(px(30.))
            .px(px(14.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .cursor_pointer()
            .bg(theme::accent())
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::hex(0xffffff))
            .hover(|s| s.opacity(0.9))
            .child(crate::i18n::t("打印"))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.print_preview_now(cx);
            }));
        let close_btn = div()
            .id("print-preview-close")
            .h(px(30.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .cursor_pointer()
            .border_1()
            .border_color(theme::stroke())
            .text_size(px(12.))
            .text_color(theme::ink())
            .hover(|s| s.bg(theme::hover_strong()))
            .child(crate::i18n::t("关闭"))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.print_preview = None;
                cx.notify();
            }));
        Some(
            div()
                .id("print-preview-overlay")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme::hex(0x000000).opacity(0.35))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                        this.print_preview = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("print-preview-modal")
                        .w(px(900.))
                        .h(px(720.))
                        .max_w_full()
                        .rounded(px(14.))
                        .bg(theme::panel_bg())
                        .border_1()
                        .border_color(theme::stroke_strong())
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .h(px(52.))
                                .flex_shrink_0()
                                .px(px(18.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .border_b_1()
                                .border_color(theme::stroke())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme::ink())
                                        .child(format!(
                                            "{} · {}",
                                            preview.title,
                                            crate::i18n::t("打印预览")
                                        )),
                                )
                                .child(print_btn)
                                .child(close_btn),
                        )
                        .child(
                            div()
                                .id("print-preview-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .p(px(20.))
                                .bg(theme::window_bg())
                                .flex()
                                .justify_center()
                                .items_start()
                                .child(paper_body),
                        ),
                )
                .into_any_element(),
        )
    }
}
