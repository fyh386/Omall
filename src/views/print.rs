use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::{Omall, Tab};
use crate::theme;

/// 打印预览/打印临时文件前缀（由 `unique_temp` 生成），清理时只处理该前缀。
const PRINT_TEMP_PREFIX: &str = "omall-print-";
/// 打印临时文件保留时长，超过后在下一次打印或预览前清理。
const PRINT_TEMP_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone)]
pub enum PrintPreviewBody {
    Text(String),
    Markdown {
        source: String,
        base_dir: Option<PathBuf>,
        images: Vec<(String, Vec<u8>)>,
    },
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
        "{PRINT_TEMP_PREFIX}{}-{stamp}.{ext}",
        std::process::id()
    ))
}

/// 清理超过保留时长的旧打印临时文件；只匹配自身前缀且跳过目录。
fn cleanup_stale_print_temp() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with(PRINT_TEMP_PREFIX) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let expired = meta
            .modified()
            .ok()
            .and_then(|time| now.duration_since(time).ok())
            .is_some_and(|age| age >= PRINT_TEMP_MAX_AGE);
        if expired {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn resolve_print_image_url(
    src: &str,
    base_dir: Option<&std::path::Path>,
    office_images: &[(String, String)],
) -> String {
    if let Some((_, url)) = office_images.iter().find(|(key, _)| key == src) {
        return url.clone();
    }
    let lower = src.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("data:")
        || lower.starts_with("file:")
        || lower.starts_with("//")
    {
        return src.to_string();
    }
    let decoded = percent_encoding::percent_decode_str(src)
        .decode_utf8_lossy()
        .to_string();
    let path = PathBuf::from(decoded);
    let resolved = if path.is_absolute() {
        path
    } else if let Some(base) = base_dir {
        base.join(path)
    } else {
        path
    };
    if resolved.is_file() {
        url::Url::from_file_path(&resolved)
            .map(|u| u.to_string())
            .unwrap_or_else(|_| src.to_string())
    } else {
        src.to_string()
    }
}

fn markdown_to_html(
    source: &str,
    base_dir: Option<&std::path::Path>,
    images: &[(String, Vec<u8>)],
) -> Result<String, String> {
    use pulldown_cmark::{Event, Options, Parser, Tag, html};
    let mut office_images: Vec<(String, String)> = Vec::new();
    for (key, png) in images {
        let image_path = unique_temp("png");
        std::fs::write(&image_path, png)
            .map_err(|e| format!("写入打印图片失败：{e}"))?;
        let url = url::Url::from_file_path(&image_path)
            .map_err(|_| "无法生成图片路径 URL".to_string())?
            .to_string();
        office_images.push((key.clone(), url));
    }
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let mut events: Vec<Event> = Vec::new();
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let resolved =
                    resolve_print_image_url(&dest_url, base_dir, &office_images);
                events.push(Event::Start(Tag::Image {
                    link_type,
                    dest_url: resolved.into(),
                    title,
                    id,
                }));
            }
            other => events.push(other),
        }
    }
    let mut out = String::new();
    html::push_html(&mut out, events.into_iter());
    Ok(out)
}

fn build_html(preview: &PrintPreview, auto_print: bool) -> Result<String, String> {
    let title = escape_html(&preview.title);
    let content = match &preview.body {
        PrintPreviewBody::Text(text) => format!("<pre class=\"text\">{}</pre>", escape_html(text)),
        PrintPreviewBody::Markdown {
            source,
            base_dir,
            images,
        } => format!(
            "<article class=\"markdown-body\">{}</article>",
            markdown_to_html(source, base_dir.as_deref(), images)?
        ),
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
         .markdown-body{{font-size:13px;line-height:1.7;color:#1f2328;}}\
         .markdown-body h1{{font-size:22px;margin:0 0 14px;}}\
         .markdown-body h2{{font-size:18px;margin:20px 0 10px;}}\
         .markdown-body h3{{font-size:15px;margin:16px 0 8px;}}\
         .markdown-body h4,.markdown-body h5,.markdown-body h6{{font-size:13px;margin:14px 0 6px;}}\
         .markdown-body p{{margin:0 0 10px;}}\
         .markdown-body ul,.markdown-body ol{{margin:0 0 10px;padding-left:22px;}}\
         .markdown-body li{{margin:3px 0;}}\
         .markdown-body blockquote{{margin:10px 0;padding:6px 12px;border-left:3px solid #d0d7de;color:#57606a;}}\
         .markdown-body pre{{padding:10px 12px;background:#f6f8fa;border-radius:6px;white-space:pre-wrap;word-break:break-word;font-family:\"Cascadia Code\",Consolas,monospace;font-size:12px;line-height:1.55;}}\
         .markdown-body code{{font-family:\"Cascadia Code\",Consolas,monospace;font-size:12px;background:#f6f8fa;padding:1px 4px;border-radius:4px;}}\
         .markdown-body pre code{{padding:0;background:transparent;}}\
         .markdown-body table{{border-collapse:collapse;width:100%;margin:10px 0;font-size:12px;}}\
         .markdown-body th,.markdown-body td{{border:1px solid #d0d7de;padding:5px 8px;text-align:left;vertical-align:top;}}\
         .markdown-body th{{background:#f6f8fa;font-weight:600;}}\
         .markdown-body img{{display:block;max-width:100%;height:auto;margin:10px auto;}}\
         .markdown-body hr{{border:0;border-top:1px solid #d0d7de;margin:16px 0;}}\
         .image{{display:block;max-width:100%;height:auto;margin:0 auto;}}\
         @media print{{body{{padding:0}}h1{{margin-bottom:12px}}}}\
         </style></head><body><h1>{title}</h1>{content}{script}</body></html>"
    ))
}

fn open_system_print(preview: &PrintPreview, auto_print: bool) -> Result<(), String> {
    cleanup_stale_print_temp();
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
                body: PrintPreviewBody::Markdown {
                    source: self.md.editor.read(cx).value().to_string(),
                    base_dir: self
                        .md
                        .path
                        .as_ref()
                        .and_then(|p| p.parent())
                        .map(PathBuf::from),
                    images: Vec::new(),
                },
            },
            Tab::Office => {
                let title = self.office.file_name.clone();
                let body = match &self.office.doc {
                    Some(crate::office::OfficeDoc::Converted(doc)) => {
                        let images = doc
                            .images
                            .iter()
                            .map(|(id, image)| {
                                (format!("omall-office://{id}"), image.png.clone())
                            })
                            .collect();
                        PrintPreviewBody::Markdown {
                            source: doc.markdown.clone(),
                            base_dir: None,
                            images,
                        }
                    }
                    Some(crate::office::OfficeDoc::Legacy(msg)) => {
                        PrintPreviewBody::Text(msg.clone())
                    }
                    None => PrintPreviewBody::Text(
                        crate::i18n::t("尚未打开 Office 文件").to_string(),
                    ),
                };
                PrintPreview { title, body }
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
        let result = open_system_print(&preview, false);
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
        let mut menu = div()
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
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        match self.active {
            Tab::Text => {
                menu = menu
                    .child(row("view-ctx-find", "查找").on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.view_context_menu = None;
                            this.open_text_find(false, window, cx);
                        },
                    )))
                    .child(row("view-ctx-replace", "替换").on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.view_context_menu = None;
                            this.open_text_find(true, window, cx);
                        },
                    )))
                    .child(div().h(px(1.)).bg(theme::stroke()).my(px(2.)));
            }
            Tab::Markdown => {
                menu = menu
                    .child(row("view-ctx-find", "查找").on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.view_context_menu = None;
                            this.open_markdown_find(false, window, cx);
                        },
                    )))
                    .child(row("view-ctx-replace", "替换").on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.view_context_menu = None;
                            this.open_markdown_find(true, window, cx);
                        },
                    )))
                    .child(div().h(px(1.)).bg(theme::stroke()).my(px(2.)));
            }
            Tab::Office => {
                menu = menu
                    .child(row("view-ctx-find", "查找").on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.view_context_menu = None;
                            this.open_office_find(window, cx);
                        },
                    )))
                    .child(div().h(px(1.)).bg(theme::stroke()).my(px(2.)));
            }
            _ => {}
        }
        menu = menu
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
