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
                .placeholder("输入消息，Enter 发送，Shift+Enter 换行")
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
            self.error = Some("请先在 设置 → AI 对话 中配置服务地址与模型".into());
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
        self.messages.push(ChatMessage {
            role: Role::User,
            content: text,
        });
        self.messages.push(ChatMessage {
            role: Role::Assistant,
            content: String::new(),
        });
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
        self.notice = Some("已停止生成".into());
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
                    self.error = Some("模型没有返回内容".into());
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
                self.error = Some("AI 请求线程意外退出".into());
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
        let style = cx.global::<Prefs>().style_for("ai", manifest.style());
        let fields = manifest.status_fields();
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let soft = colors.softer;

        let prefs = cx.global::<Prefs>().clone();
        let configured =
            !prefs.ai.base_url.trim().is_empty() && !prefs.ai.model.trim().is_empty();
        let error = self.ai.error.clone();
        let notice = self.ai.notice.clone();
        let streaming = self.ai.streaming;

        let mut message_els: Vec<AnyElement> = Vec::new();
        let mut text_style = TextViewStyle::default();
        text_style.is_dark = theme::is_dark();
        text_style.heading_base_font_size = px(15.);
        for (i, msg) in self.ai.messages.iter().enumerate() {
            let user = msg.role == Role::User;
            let content: AnyElement = if user {
                div()
                    .w_full()
                    .text_size(px(12.5))
                    .line_height(relative(1.6))
                    .text_color(ink)
                    .child(msg.content.clone())
                    .into_any_element()
            } else if msg.content.is_empty() {
                div()
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child(if streaming { "正在生成…" } else { "" })
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .child(
                        TextView::markdown(
                            SharedString::from(format!("ai-msg-{i}")),
                            msg.content.clone(),
                        )
                        .selectable(true)
                        .style(text_style.clone())
                        .w_full(),
                    )
                    .into_any_element()
            };
            let bubble = div()
                .max_w(px(780.))
                .p(px(12.))
                .rounded(px(12.))
                .bg(if user {
                    accent.opacity(0.12)
                } else {
                    theme::layer()
                })
                .border_1()
                .border_color(if user { accent.opacity(0.22) } else { line })
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div()
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if user { accent } else { muted })
                        .child(if user { "你" } else { "AI" }),
                )
                .child(content);
            message_els.push(
                div()
                    .w_full()
                    .flex()
                    .when(user, |d| d.justify_end())
                    .child(bubble)
                    .into_any_element(),
            );
        }

        let body: AnyElement = if self.ai.messages.is_empty() {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child(
                    div()
                        .w(px(58.))
                        .h(px(58.))
                        .rounded(px(17.))
                        .bg(accent.opacity(0.14))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(Icon::Ai, 28., accent)),
                )
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child("开始一段 AI 对话"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(if configured {
                            "支持 OpenAI 兼容、Anthropic 与 Gemini，回复会流式输出"
                        } else {
                            "先配置服务地址、模型与 API Key，再开始对话"
                        }),
                )
                .when(!configured, |d| {
                    d.child(
                        div()
                            .id("ai-open-settings")
                            .mt(px(4.))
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
                            .child("配置 AI 服务")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.open_settings(window, cx, SettingsTab::Ai);
                            })),
                    )
                })
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(message_els)
                .into_any_element()
        };

        let input_el = div().flex_1().min_w_0().child(
            Textarea::new(&self.ai.input)
                .appearance(false)
                .bordered(true)
                .w_full()
                .min_h(px(38.))
                .max_h(px(150.))
                .px(px(10.))
                .py(px(8.))
                .text_size(px(12.5))
                .text_color(ink),
        );
        let send_btn = if streaming {
            div()
                .id("ai-stop")
                .h(px(34.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .bg(soft)
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .hover(|s| s.bg(theme::hover_strong()))
                .child("停止")
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.ai.stop();
                    cx.notify();
                }))
        } else {
            div()
                .id("ai-send")
                .h(px(34.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .bg(accent.opacity(0.16))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(accent)
                .hover(|s| s.bg(accent.opacity(0.24)))
                .child("发送")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.ai.send(window, cx);
                    cx.notify();
                }))
        };
        let composer = div()
            .flex_shrink_0()
            .flex()
            .items_end()
            .gap(px(8.))
            .p(px(10.))
            .bg(toolbar_bg)
            .border_t_1()
            .border_color(line)
            .child(input_el)
            .child(send_btn);

        let field_text = |field: &str| -> Option<String> {
            match field {
                "format" => Some(prefs.ai.format.label().to_string()),
                "model" => Some(if prefs.ai.model.trim().is_empty() {
                    "未配置模型".to_string()
                } else {
                    prefs.ai.model.clone()
                }),
                "status" => Some(if streaming {
                    "生成中…".to_string()
                } else if configured {
                    "就绪".to_string()
                } else {
                    "未配置".to_string()
                }),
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
            .when_some(notice, |d, n| {
                d.child(div().flex_1()).child(
                    div()
                        .text_size(px(11.5))
                        .text_color(accent)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(n),
                )
            });

        let mut column = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(paper)
            .child(
                div()
                    .id("ai-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.ai.scroll)
                    .p(px(16.))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(900.))
                            .mx_auto()
                            .child(body),
                    ),
            );
        if let Some(err) = error {
            column = column.child(
                div()
                    .mx(px(16.))
                    .mb(px(8.))
                    .p(px(9.))
                    .rounded(px(8.))
                    .bg(theme::danger().opacity(0.10))
                    .border_1()
                    .border_color(theme::danger().opacity(0.25))
                    .text_size(px(11.5))
                    .text_color(theme::danger())
                    .child(err),
            );
        }
        column = column.child(composer).child(status);
        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden()
            .child(column)
            .into_any_element()
    }
}