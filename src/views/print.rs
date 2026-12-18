use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Omall, Tab};
use crate::theme;

#[derive(Clone)]
pub enum PrintPreviewBody {
    Text(String),
    Image {
        png: Vec<u8>,
        width: u32,
        height: u32,
    },
}

#[derive(Clone)]
pub struct PrintPreview {
    pub title: String,
    pub body: PrintPreviewBody,
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn unique_temp(ext: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "omall-print-{}-{stamp}.{ext}",
        std::process::id()
    ))
}

fn build_html(preview: &PrintPreview, auto_print: bool) -> Result<String, String> {
    let title = escape_html(&preview.title);
    let content = match &preview.body {
        PrintPreviewBody::Text(text) => format!("<pre class=\"text\">{}</pre>", escape_html(text)),
        PrintPreviewBody::Image { png, width, height } => {
            let image_path = unique_temp("png");
            std::fs::write(&image_path, png)
                .map_err(|e| format!("写入打印图片失败：{e}"))?;
            let url = url::Url::from_file_path(&image_path)
                .map_err(|_| "无法生成图片路径 URL".to_string())?
                .to_string();
            format!(
                "<img class=\"image\" src=\"{}\" width=\"{}\" height=\"{}\" alt=\"{}\" />",
                escape_html(&url),
                width,
                height,
                title
            )
        }
    };
    let script = if auto_print {
        "<script>window.addEventListener('load', function(){ setTimeout(function(){ window.print(); }, 250); });</script>"
    } else {
        ""
    };
    Ok(format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title>\
         <style>\
         *{{box-sizing:border-box}}\
         body{{margin:0;padding:28px;background:#fff;color:#111;font-family:\"Microsoft YaHei UI\",\"Segoe UI\",sans-serif;}}\
         h1{{font-size:18px;margin:0 0 16px;font-weight:600;color:#111;}}\
         .text{{margin:0;white-space:pre-wrap;word-break:break-word;font-family:\"Cascadia Code\",Consolas,monospace;font-size:12px;line-height:1.65;}}\
         .image{{display:block;max-width:100%;height:auto;margin:0 auto;}}\
         @media print{{body{{padding:0}}h1{{margin-bottom:12px}}}}\
         </style></head><body><h1>{title}</h1>{content}{script}</body></html>"
    ))
}

fn open_system_print(preview: &PrintPreview, auto_print: bool) -> Result<(), String> {
    let html = build_html(preview, auto_print)?;
    let path = unique_temp("html");
    std::fs::write(&path, html.as_bytes()).map_err(|e| format!("写入打印文件失败：{e}"))?;
    crate::files::shell_execute_async("open", path.as_os_str())
}

impl Omall {
    fn current_print_preview(&self, cx: &App) -> PrintPreview {
        match self.active {
            Tab::Text => {
                let title = self.text.file_name.clone();
                let text = if self.text.large.is_some() {
                    crate::i18n::t("大文件只读模式：打印将调用系统默认打印程序").to_string()
                } else {
                    self.text.editor.read(cx).value().to_string()
                };
                PrintPreview {
                    title,
                    body: PrintPreviewBody::Text(text),
                }
            }
            Tab::Markdown => PrintPreview {
                title: self.md.file_name.clone(),
                body: PrintPreviewBody::Text(self.md.editor.read(cx).value().to_string()),
            },
            Tab::Office => {
                let title = self.office.file_name.clone();
                let text = match &self.office.doc {
                    Some(crate::office::OfficeDoc::Converted(doc)) => doc.markdown.clone(),
                    Some(crate::office::OfficeDoc::Legacy(msg)) => msg.clone(),
                    None => crate::i18n::t("尚未打开 Office 文件").to_string(),
                };
                PrintPreview {
                    title,
                    body: PrintPreviewBody::Text(text),
                }
            }
            Tab::Image => {
                let current = self.image.current();
                PrintPreview {
                    title: current.name.clone(),
                    body: PrintPreviewBody::Image {
                        png: crate::samples::encode_png(&current.data),
                        width: current.width.max(1),
                        height: current.height.max(1),
                    },
                }
            }
            _ => PrintPreview {
                title: self.active.manifest(&self.manifests).name.clone(),
                body: PrintPreviewBody::Text(String::new()),
            },
        }
    }

    fn set_print_notice(&mut self, result: Result<(), String>) {
        let msg = match result {
            Ok(()) => crate::i18n::t("已调用系统打印").to_string(),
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
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn open_print_preview(&mut self, cx: &mut Context<Self>) {
        self.view_context_menu = None;
        let preview = self.current_print_preview(cx);
        let result = open_system_print(&preview, true);
        self.set_print_notice(result);
        cx.notify();
    }

    pub(crate) fn print_current(&mut self, cx: &mut Context<Self>) {
        self.view_context_menu = None;
        let preview = self.current_print_preview(cx);
        let result = open_system_print(&preview, true);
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
}
