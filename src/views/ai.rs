use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::ai::{self, AiConfig, AiEvent, ChatMessage, Role};
use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::prefs::Prefs;
use crate::settings::SettingsTab;
use crate::theme;

/// 保留的最大消息条数（含界面展示与请求历史），超出时丢弃最旧消息。
const MAX_MESSAGES: usize = 200;

pub struct AiState {
    pub input: Entity<TextareaState>,
    pub messages: Vec<ChatMessage>,
    pub streaming: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub scroll: ScrollHandle,
    pub file_name: String,
    pending: Option<Receiver<AiEvent>>,
    cancel: Arc<AtomicBool>,
}

impl AiState {
    pub fn new(window: &mut Window, cx: &mut Context<Omall>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .placeholder(crate::i18n::t("输入消息，Enter 发送，Shift+Enter 换行"))
        });
        Self {
            input,
            messages: Vec::new(),
            streaming: false,
            error: None,
            notice: None,
            scroll: ScrollHandle::new(),
            file_name: "AI 对话".into(),
            pending: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_active(&self) -> bool {
        self.streaming
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut App) {
        if self.streaming {
            return;
        }
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let prefs = cx.global::<Prefs>();
        let config = AiConfig::from_prefs(&prefs.ai);
        if !config.is_configured() {
            self.error = Some(crate::i18n::t("请先在 设置 → AI 对话 中配置服务地址与模型").to_string());
            return;
        }
        let mut history: Vec<ChatMessage> = self
            .messages
            .iter()
            .filter(|m| !m.content.trim().is_empty())
            .cloned()
            .collect();
        history.push(ChatMessage {
            role: Role::User,
            content: text.clone(),
        });
        if history.len() > MAX_MESSAGES {
            let drop = history.len() - MAX_MESSAGES;
            history.drain(..drop);
        }
        self.messages.push(ChatMessage {
            role: Role::User,
            content: text,
        });
        self.messages.push(ChatMessage {
            role: Role::Assistant,
            content: String::new(),
        });
        if self.messages.len() > MAX_MESSAGES {
            let drop = self.messages.len() - MAX_MESSAGES;
            self.messages.drain(..drop);
        }
        self.error = None;
        self.notice = None;
        self.streaming = true;
        self.input
            .update(cx, |state, cx| state.set_value("", window, cx));
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.cancel = Arc::new(AtomicBool::new(false));
        ai::start_chat(config, history, tx, self.cancel.clone());
        self.scroll_to_bottom();
    }

    pub fn stop(&mut self) {
        if !self.streaming {
            return;
        }
        self.cancel_stream();
        self.notice = Some(crate::i18n::t("已停止生成").to_string());
    }

    /// 静默取消进行中的流式请求（功能关闭或关闭 AI 标签时清理，不写提示）。
    pub fn cancel_stream(&mut self) {
        if !self.streaming {
            return;
        }
        self.cancel.store(true, Ordering::Relaxed);
        self.pending = None;
        self.streaming = false;
        if self
            .messages
            .last()
            .is_some_and(|m| m.role == Role::Assistant && m.content.trim().is_empty())
        {
            self.messages.pop();
        }
    }

    pub fn new_chat(&mut self, window: &mut Window, cx: &mut App) {
        self.stop();
        self.messages.clear();
        self.error = None;
        self.notice = None;
        self.input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.scroll_to_bottom();
    }

    pub fn poll(&mut self) -> bool {
        let recv = match self.pending.as_ref() {
            Some(rx) => rx.try_recv(),
            None => return false,
        };
        match recv {
            Ok(AiEvent::Delta(delta)) => {
                if let Some(last) = self.messages.last_mut()
                    && last.role == Role::Assistant
                {
                    last.content.push_str(&delta);
                }
                self.scroll_to_bottom();
                true
            }
            Ok(AiEvent::Done) => {
                self.pending = None;
                self.streaming = false;
                if self
                    .messages
                    .last()
                    .is_some_and(|m| m.role == Role::Assistant && m.content.trim().is_empty())
                {
                    self.messages.pop();
                    self.error = Some(crate::i18n::t("模型没有返回内容").to_string());
                }
                self.scroll_to_bottom();
                true
            }
            Ok(AiEvent::Error(e)) => {
                self.pending = None;
                self.streaming = false;
                if self
                    .messages
                    .last()
                    .is_some_and(|m| m.role == Role::Assistant && m.content.trim().is_empty())
                {
                    self.messages.pop();
                }
                self.error = Some(e);
                self.scroll_to_bottom();
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                self.streaming = false;
                if self.messages.last().is_some_and(|m| {
                    m.role == Role::Assistant && m.content.trim().is_empty()
                }) {
                    self.messages.pop();
                }
                self.error = Some(crate::i18n::t("AI 请求线程意外退出").to_string());
                true
            }
        }
    }

    fn scroll_to_bottom(&self) {
        self.scroll.scroll_to_bottom();
    }
}

impl Omall {
    pub fn render_ai(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest = &self.manifests.ai;
        let fields = manifest.status_fields();
        let prefs = cx.global::<Prefs>().clone();
        let configured =
            !prefs.ai.base_url.trim().is_empty() && !prefs.ai.model.trim().is_empty();
        let error = self.ai.error.clone();
        let notice = self.ai.notice.clone();
        let streaming = self.ai.streaming;
        let ui = theme::ui_font_size();
        let scale = theme::ui_scale();
        let ui_small = (ui * 0.84).max(10.5);
        let is_dark = theme::is_dark();
        let ink = theme::ink();
        let muted = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let soft = theme::layer();
        let canvas = theme::window_bg();
        let surface = theme::card();

        let streaming_hint = |label: &str| -> AnyElement {
            div()
                .flex()
                .items_center()
                .gap(px(7. * scale))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3. * scale))
                        .children((0..3).map(|_| {
                            div()
                                .w(px(4. * scale))
                                .h(px(4. * scale))
                                .rounded_full()
                                .bg(accent.opacity(0.45))
                                .into_any_element()
                        })),
                )
                .child(
                    div()
                        .text_size(px(ui_small))
                        .text_color(muted)
                        .child(crate::i18n::s(label)),
                )
                .into_any_element()
        };

        let mut message_els: Vec<AnyElement> = Vec::new();
        let mut text_style = TextViewStyle::default();
        text_style.is_dark = is_dark;
        text_style.heading_base_font_size = px(ui + 1.);
        let last_index = self.ai.messages.len().saturating_sub(1);
        for (i, msg) in self.ai.messages.iter().enumerate() {
            let user = msg.role == Role::User;
            if user {
                message_els.push(
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .child(
                            div()
                                .max_w(px(600. * scale))
                                .px(px(14. * scale))
                                .py(px(10. * scale))
                                .rounded(px(12. * scale))
                                .bg(accent.opacity(if is_dark { 0.20 } else { 0.08 }))
                                .border_1()
                                .border_color(accent.opacity(if is_dark { 0.24 } else { 0.10 }))
                                .text_size(px(ui))
                                .line_height(relative(1.65))
                                .text_color(ink)
                                .child(msg.content.clone()),
                        )
                        .into_any_element(),
                );
                continue;
            }
            let content: AnyElement = if msg.content.is_empty() {
                streaming_hint(if streaming { "正在生成" } else { "" })
            } else {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(7. * scale))
                    .child(
                        TextView::markdown(
                            SharedString::from(format!("ai-msg-{i}")),
                            msg.content.clone(),
                        )
                        .selectable(true)
                        .style(text_style.clone())
                        .text_size(px(ui))
                        .line_height(relative(1.7))
                        .text_color(ink)
                        .w_full(),
                    )
                    .when(streaming && i == last_index, |d| {
                        d.child(streaming_hint("生成中"))
                    })
                    .into_any_element()
            };
            message_els.push(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(px(10. * scale))
                    .child(
                        div()
                            .w(px(26. * scale))
                            .h(px(26. * scale))
                            .flex_shrink_0()
                            .rounded(px(8. * scale))
                            .bg(accent.opacity(0.10))
                            .border_1()
                            .border_color(accent.opacity(0.14))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(assets::icon(Icon::Ai, 14., accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pt(px(2. * scale))
                            .child(content),
                    )
                    .into_any_element(),
            );
        }

        let body: AnyElement = if self.ai.messages.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .p(px(32. * scale))
                .child(
                    div()
                        .max_w(px(440. * scale))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10. * scale))
                        .child(
                            div()
                                .w(px(56. * scale))
                                .h(px(56. * scale))
                                .rounded(px(16. * scale))
                                .bg(accent.opacity(0.10))
                                .border_1()
                                .border_color(accent.opacity(0.16))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(assets::icon(Icon::Ai, 25., accent)),
                        )
                        .child(
                            div()
                                .pt(px(5. * scale))
                                .text_size(px(ui * 1.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(crate::i18n::t("有什么可以帮你？")),
                        )
                        .child(
                            div()
                                .max_w(px(380. * scale))
                                .text_center()
                                .text_size(px(ui))
                                .line_height(relative(1.7))
                                .text_color(muted)
                                .child(if configured {
                                    crate::i18n::t("支持 OpenAI 兼容 / Anthropic / Gemini，回复实时流式呈现")
                                } else {
                                    crate::i18n::t("还没有配置服务。设置地址、模型与 API Key 后即可开始。")
                                }),
                        )
                        .when(!configured, |d| {
                            d.child(
                                div()
                                    .id("ai-open-settings")
                                    .mt(px(4. * scale))
                                    .h(px(32. * scale))
                                    .px(px(13. * scale))
                                    .flex()
                                    .items_center()
                                    .gap(px(6. * scale))
                                    .rounded(px(8. * scale))
                                    .cursor_pointer()
                                    .bg(accent.opacity(0.10))
                                    .border_1()
                                    .border_color(accent.opacity(0.16))
                                    .text_size(px(ui_small))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(accent)
                                    .hover(|s| s.bg(accent.opacity(0.16)))
                                    .child(crate::i18n::t("配置 AI 服务"))
                                    .child(assets::icon(Icon::ArrowRight, 12., accent))
                                    .on_click(cx.listener(
                                        |this, _: &ClickEvent, window, cx| {
                                            this.open_settings(window, cx, SettingsTab::Ai);
                                        },
                                    )),
                            )
                        })
                        .into_any_element(),
                )
                .into_any_element()
        } else {
            div()
                .id("ai-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.ai.scroll)
                .child(
                    div()
                        .w_full()
                        .max_w(px(760. * scale))
                        .mx_auto()
                        .px(px(24. * scale))
                        .py(px(28. * scale))
                        .flex()
                        .flex_col()
                        .gap(px(24. * scale))
                        .children(message_els),
                )
                .into_any_element()
        };

        let input_empty = self.ai.input.read(cx).value().trim().is_empty();
        let input_el = div().flex_1().min_w_0().child(
            Textarea::new(&self.ai.input)
                .appearance(false)
                .bordered(false)
                .w_full()
                .min_h(px(36. * scale))
                .max_h(px(168. * scale))
                .px(px(12. * scale))
                .py(px(8. * scale))
                .text_size(px(ui))
                .text_color(ink),
        );
        let send_btn = if streaming {
            div()
                .id("ai-stop")
                .w(px(30. * scale))
                .h(px(30. * scale))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(9. * scale))
                .cursor_pointer()
                .bg(soft)
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(Icon::Stop, 13., ink))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.ai.stop();
                    cx.notify();
                }))
        } else {
            let send_bg = if input_empty {
                accent.opacity(0.10)
            } else {
                accent
            };
            div()
                .id("ai-send")
                .w(px(30. * scale))
                .h(px(30. * scale))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7. * scale))
                .cursor_pointer()
                .bg(send_bg)
                .when(input_empty, |d| d.opacity(0.55))
                .when(!input_empty, |d| d.hover(|s| s.opacity(0.88)))
                .child(assets::icon(
                    Icon::Up,
                    14.,
                    if input_empty {
                        accent
                    } else {
                        theme::hex(0xffffff)
                    },
                ))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.ai.send(window, cx);
                    cx.notify();
                }))
        };
        let composer = div()
            .w_full()
            .max_w(px(760. * scale))
            .mx_auto()
            .flex()
            .flex_col()
            .rounded(px(10. * scale))
            .border_1()
            .border_color(line)
            .bg(surface)
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(6. * scale))
                    .p(px(8. * scale))
                    .child(input_el)
                    .child(send_btn),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8. * scale))
                    .px(px(14. * scale))
                    .pb(px(8. * scale))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(ui_small * 0.95))
                            .text_color(muted.opacity(0.75))
                            .child(crate::i18n::t("Enter 发送 · Shift+Enter 换行")),
                    )
                    .when(streaming, |d| {
                        d.child(
                            div()
                                .text_size(px(ui_small * 0.95))
                                .text_color(accent)
                                .child(crate::i18n::t("正在生成…")),
                        )
                    }),
            );

        let field_text = |field: &str| -> Option<String> {
            match field {
                "format" => Some(prefs.ai.format.label().to_string()),
                "model" => Some(if prefs.ai.model.trim().is_empty() {
                    crate::i18n::t("未配置模型").to_string()
                } else {
                    prefs.ai.model.clone()
                }),
                "status" => Some(if streaming {
                    crate::i18n::t("生成中").to_string()
                } else if configured {
                    crate::i18n::t("就绪").to_string()
                } else {
                    crate::i18n::t("未配置").to_string()
                }),
                _ => None,
            }
        };
        let status_items: Vec<AnyElement> = fields
            .iter()
            .filter_map(|f| field_text(f))
            .map(|v| {
                div()
                    .text_size(px(ui_small * 0.95))
                    .text_color(muted)
                    .child(v)
                    .into_any_element()
            })
            .collect();
        let status = div()
            .h(px(28. * scale))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(12. * scale))
            .px(px(18. * scale))
            .bg(canvas)
            .border_t_1()
            .border_color(line.opacity(0.65))
            .child(
                div()
                    .w(px(5. * scale))
                    .h(px(5. * scale))
                    .rounded_full()
                    .bg(if streaming {
                        accent
                    } else if configured {
                        accent.opacity(0.45)
                    } else {
                        muted.opacity(0.55)
                    }),
            )
            .children(status_items)
            .when_some(notice, |d, n| {
                d.child(div().flex_1()).child(
                    div()
                        .text_size(px(ui_small * 0.95))
                        .text_color(accent)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(n),
                )
            });

        let mut footer = div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(8. * scale))
            .px(px(20. * scale))
            .pt(px(8. * scale))
            .pb(px(14. * scale))
            .child(composer);
        if let Some(err) = error {
            footer = footer.child(
                div()
                    .w_full()
                    .max_w(px(760. * scale))
                    .mx_auto()
                    .p(px(9. * scale))
                    .rounded(px(8. * scale))
                    .bg(theme::danger().opacity(0.08))
                    .border_1()
                    .border_color(theme::danger().opacity(0.20))
                    .text_size(px(ui_small))
                    .text_color(theme::danger())
                    .child(err),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(canvas)
            .overflow_hidden()
            .child(body)
            .child(footer)
            .child(status)
            .into_any_element()
    }
}