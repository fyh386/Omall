use std::path::PathBuf;

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::OneSoft;
use crate::assets::{self, Icon};
use crate::samples;
use crate::theme;
use crate::views;

pub struct TextState {
    pub editor: Entity<TextareaState>,
    pub file_name: String,
    pub path: Option<PathBuf>,
    pub notice: Option<String>,
}

impl TextState {
    pub fn new(window: &mut Window, cx: &mut Context<OneSoft>) -> Self {
        let editor = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx);
            state.set_value(samples::SAMPLE_TEXT, window, cx);
            state
        });
        Self {
            editor,
            file_name: "onesoft-notes.txt".into(),
            path: None,
            notice: None,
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
        self.notice = None;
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

fn command_icon(id: &str) -> Icon {
    match id {
        "text.open" => Icon::Open,
        "text.save" => Icon::Save,
        _ => Icon::Open,
    }
}

impl OneSoft {
    pub fn render_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest = &self.manifests.text;
        let style = manifest.style().clone();
        let commands = manifest.toolbar_commands("viewer.toolbar");
        let fields = manifest.status_fields();

        let paper = theme::parse_hex(&style.paper, theme::hex(0xfaf7f0));
        let toolbar_bg = theme::parse_hex(&style.toolbar, theme::hex(0xf3eee3));
        let ink = theme::parse_hex(&style.ink, theme::hex(0x26231d));
        let muted = theme::parse_hex(&style.muted, theme::hex(0x8c8475));
        let accent = theme::parse_hex(&style.accent, theme::hex(0xb45309));
        let line = theme::parse_hex(&style.line, theme::hex(0xe6dfd1));
        let editor_family: String = style
            .editor_font
            .clone()
            .unwrap_or_else(|| theme::FONT_MONO.to_string());

        let file_name = self.text.file_name.clone();
        let notice = self.text.notice.clone();
        let value = self.text.editor.read(cx).value().to_string();
        let pos = self.text.editor.read(cx).cursor_position();
        let meta = views::compute_meta(&value, Some((pos.line, pos.character)));

        let mut buttons: Vec<AnyElement> = Vec::new();
        for cmd in &commands {
            let icon = command_icon(&cmd.id);
            let label = cmd.title.clone();
            let is_open = cmd.id == "text.open";
            let fg = if is_open { accent } else { ink };
            let cmd_id = cmd.id.clone();
            let btn = div()
                .id(SharedString::from(format!("text-tb-{}", cmd.id)))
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
                        "text.open" => {
                            let picked = rfd::FileDialog::new()
                                .add_filter(
                                    "文本",
                                    &[
                                        "txt", "log", "json", "xml", "yaml", "yml", "toml", "ini",
                                        "csv", "md",
                                    ],
                                )
                                .pick_file();
                            if let Some(path) = picked {
                                this.text.open(path, window, cx);
                                cx.notify();
                            }
                        }
                        "text.save" => {
                            this.text.save(cx);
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
                    .child(assets::icon(Icon::Text, 16., accent))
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
                            .child("纯文本"),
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
                    .py(px(16.))
                    .font_family(editor_family)
                    .text_size(px(13.5))
                    .line_height(relative(1.65))
                    .text_color(ink),
            );

        let field_text = |field: &str| -> Option<String> {
            match field {
                "cursor" => Some(format!("行 {}，列 {}", meta.line, meta.col)),
                "lines" => Some(format!("共 {} 行", meta.lines)),
                "chars" => Some(format!("{} 字符", meta.chars)),
                "words" => Some(format!("{} 词", meta.words)),
                "encoding" => Some("UTF-8".into()),
                "syntax" => Some("纯文本".into()),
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
            .child(editor)
            .child(status_bar)
            .into_any_element()
    }
}
