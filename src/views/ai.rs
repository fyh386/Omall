use std::collections::{HashSet, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::ai::{self, AiConfig, AiEvent, ChatMessage, Role, ToolCall};
use crate::ai_tools::{self, PendingToolApproval, Risk, ToolConfig};
use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::prefs::Prefs;
use crate::settings::SettingsTab;
use crate::theme;

/// 保留的最大消息条数（含界面展示与请求历史），超出时丢弃最旧消息。
const MAX_MESSAGES: usize = 200;

const AI_SYSTEM_PROMPT: &str = "你是 omall 桌面工具的 AI 助手。需要操作本机文件、下载、笔记、剪贴板、桌面整理、浏览器、系统清理、截图录屏、查看器或设置时，必须调用提供的工具，不要声称已经完成未执行的操作。工具调用需要用户授权；被拒绝或失败时请解释原因或给出替代方案。用户给出路径时尽量使用其原始绝对路径，不要擅自改写。";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AiToolDecision {
    AllowOnce,
    AllowSession,
    AllowAlways,
    Deny,
}

pub struct AiState {
    pub input: Entity<TextareaState>,
    pub messages: Vec<ChatMessage>,
    pub streaming: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub scroll: ScrollHandle,
    pub file_name: String,
    pub pending_tool: Option<PendingToolApproval>,
    queued_calls: VecDeque<ToolCall>,
    session_allowed: HashSet<String>,
    tool_rounds: u32,
    needs_continue: bool,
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
            pending_tool: None,
            queued_calls: VecDeque::new(),
            session_allowed: HashSet::new(),
            tool_rounds: 0,
            needs_continue: false,
            pending: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_active(&self) -> bool {
        self.streaming || self.pending_tool.is_some()
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut App) {
        if self.streaming || self.pending_tool.is_some() {
            return;
        }
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        self.input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.submit_text(text, cx);
    }

    /// 不依赖主窗口输入框地提交一条用户消息（供右侧独立窗口使用）。
    pub fn send_text(&mut self, text: String, cx: &mut App) {
        if self.streaming || self.pending_tool.is_some() {
            return;
        }
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.submit_text(text, cx);
    }

    fn submit_text(&mut self, text: String, cx: &mut App) {
        self.messages.push(ChatMessage::user(text));
        self.tool_rounds = 0;
        self.needs_continue = false;
        self.queued_calls.clear();
        if self.messages.len() > MAX_MESSAGES {
            let drop = self.messages.len() - MAX_MESSAGES;
            self.messages.drain(..drop);
        }
        self.begin_request(cx);
    }

    /// 根据当前完整历史发起一次模型请求（含续跑工具调用）。
    pub fn begin_request(&mut self, cx: &mut App) -> bool {
        let prefs = cx.global::<Prefs>();
        let config = AiConfig::from_prefs(&prefs.ai);
        if !config.is_configured() {
            self.error = Some(crate::i18n::t("请先在 设置 → AI 对话 中配置服务地址与模型").to_string());
            self.streaming = false;
            return false;
        }
        let mut history: Vec<ChatMessage> = self
            .messages
            .iter()
            .filter(|m| match m.role {
                Role::System => false,
                Role::User | Role::Tool => true,
                Role::Assistant => !m.content.trim().is_empty() || !m.tool_calls.is_empty(),
            })
            .cloned()
            .collect();
        if history.len() > MAX_MESSAGES {
            let drop = history.len() - MAX_MESSAGES;
            history.drain(..drop);
        }
        history.insert(0, ChatMessage::system(AI_SYSTEM_PROMPT));
        self.messages.push(ChatMessage::assistant(""));
        if self.messages.len() > MAX_MESSAGES {
            let drop = self.messages.len() - MAX_MESSAGES;
            self.messages.drain(..drop);
        }
        self.error = None;
        self.notice = None;
        self.streaming = true;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.cancel = Arc::new(AtomicBool::new(false));
        let cfg = ai_tools::load_config();
        let tools = ai_tools::tool_specs(&cfg);
        ai::start_chat(config, history, tools, tx, self.cancel.clone());
        self.scroll_to_bottom();
        true
    }

    pub fn stop(&mut self) {
        if !self.is_active() {
            return;
        }
        self.cancel_stream();
        self.notice = Some(crate::i18n::t("已停止生成").to_string());
    }

    /// 关闭 AI 标签/功能：停止请求并释放会话消息与输入内容。
    pub fn shutdown(&mut self, window: &mut Window, cx: &mut App) {
        self.cancel_stream();
        self.messages.clear();
        self.pending_tool = None;
        self.queued_calls.clear();
        self.session_allowed.clear();
        self.tool_rounds = 0;
        self.needs_continue = false;
        self.error = None;
        self.notice = None;
        self.input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// 静默取消进行中的流式请求/待授权工具（功能关闭或关闭 AI 标签时清理，不写提示）。
    pub fn cancel_stream(&mut self) {
        let was_active = self.is_active();
        self.cancel.store(true, Ordering::Relaxed);
        self.pending = None;
        self.streaming = false;
        if let Some(p) = self.pending_tool.take() {
            self.messages.push(ChatMessage::tool_result(
                &p.call,
                json!({"ok": false, "error": "cancelled"}).to_string(),
            ));
        }
        while let Some(call) = self.queued_calls.pop_front() {
            self.messages.push(ChatMessage::tool_result(
                &call,
                json!({"ok": false, "error": "cancelled"}).to_string(),
            ));
        }
        self.needs_continue = false;
        self.tool_rounds = 0;
        if was_active {
            self.remove_empty_assistant();
        }
    }

    fn remove_empty_assistant(&mut self) {
        if self.messages.last().is_some_and(|m| {
            m.role == Role::Assistant && m.content.trim().is_empty() && m.tool_calls.is_empty()
        }) {
            self.messages.pop();
        }
    }

    pub fn new_chat(&mut self, window: &mut Window, cx: &mut App) {
        self.reset_conversation();
        self.input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.scroll_to_bottom();
    }

    /// 清空当前会话但保留输入框内容（独立窗口由自身输入框负责清空）。
    pub fn reset_conversation(&mut self) {
        self.cancel_stream();
        self.messages.clear();
        self.error = None;
        self.notice = None;
        self.pending_tool = None;
        self.queued_calls.clear();
        self.tool_rounds = 0;
        self.needs_continue = false;
        self.scroll_to_bottom();
    }

    fn push_tool_error(&mut self, call: &ToolCall, error: String) {
        self.messages.push(ChatMessage::tool_result(
            call,
            json!({"ok": false, "error": error}).to_string(),
        ));
        self.needs_continue = true;
    }

    fn scroll_to_bottom(&self) {
        self.scroll.scroll_to_bottom();
    }
}

/// 右侧独立 AI 窗口使用的只读会话快照。
#[derive(Clone, Default)]
pub struct AiDockSnapshot {
    pub revision: u64,
    pub messages: Vec<ChatMessage>,
    pub streaming: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub pending_tool: Option<PendingToolApproval>,
    pub configured: bool,
    pub format: String,
    pub model: String,
}

pub trait AiPanelSource {
    fn messages(&self) -> &[ChatMessage];
    fn streaming(&self) -> bool;
    fn error(&self) -> Option<&str>;
    fn notice(&self) -> Option<&str>;
    fn pending_tool(&self) -> Option<&PendingToolApproval>;
}

impl AiPanelSource for AiState {
    fn messages(&self) -> &[ChatMessage] {
        &self.messages
    }
    fn streaming(&self) -> bool {
        self.streaming
    }
    fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }
    fn pending_tool(&self) -> Option<&PendingToolApproval> {
        self.pending_tool.as_ref()
    }
}

impl AiPanelSource for AiDockSnapshot {
    fn messages(&self) -> &[ChatMessage] {
        &self.messages
    }
    fn streaming(&self) -> bool {
        self.streaming
    }
    fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }
    fn pending_tool(&self) -> Option<&PendingToolApproval> {
        self.pending_tool.as_ref()
    }
}

/// 独立窗口向主窗体回传的操作。
pub enum AiDockCommand {
    Send(String),
    Stop,
    NewChat,
    Decide(AiToolDecision),
    OpenSettings,
    DockBack(String),
}

pub struct AiDockShared {
    pub snapshot: Mutex<AiDockSnapshot>,
    pub commands: Mutex<VecDeque<AiDockCommand>>,
}

impl AiDockShared {
    pub fn new() -> Self {
        Self {
            snapshot: Mutex::new(AiDockSnapshot::default()),
            commands: Mutex::new(VecDeque::new()),
        }
    }
    pub fn push(&self, cmd: AiDockCommand) {
        if let Ok(mut q) = self.commands.lock() {
            q.push_back(cmd);
        }
    }
}

fn should_report_worker_exit(disconnected: bool, terminal: bool) -> bool {
    disconnected && !terminal
}

impl Omall {
    /// 主循环轮询 AI：消费流事件、处理工具调用队列与权限确认。
    pub fn poll_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let mut events = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = self.ai.pending.as_ref() {
            loop {
                match rx.try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        let terminal = events
            .iter()
            .any(|e| matches!(e, AiEvent::Done | AiEvent::Error(_) | AiEvent::ToolCalls(_)));
        let ended = disconnected || terminal;
        if ended {
            self.ai.pending = None;
        }
        for ev in events {
            match ev {
                AiEvent::Delta(delta) => {
                    if let Some(last) = self.ai.messages.last_mut()
                        && last.role == Role::Assistant
                    {
                        last.content.push_str(&delta);
                    }
                    changed = true;
                }
                AiEvent::ToolCalls(calls) => {
                    self.ai.streaming = false;
                    self.ai.tool_rounds = self.ai.tool_rounds.saturating_add(1);
                    if let Some(last) = self.ai.messages.last_mut()
                        && last.role == Role::Assistant
                    {
                        last.tool_calls = calls.clone();
                    } else {
                        self.ai.messages.push(ChatMessage::assistant_with_calls("", calls.clone()));
                    }
                    let cfg = ai_tools::load_config();
                    if self.ai.tool_rounds > cfg.max_rounds.max(1) {
                        for call in &calls {
                            self.ai.messages.push(ChatMessage::tool_result(
                                call,
                                json!({"ok": false, "error": "max_tool_rounds_exceeded"})
                                    .to_string(),
                            ));
                        }
                        self.ai.error = Some(format!(
                            "工具调用轮次已达到上限（{} 轮），已停止自动执行",
                            cfg.max_rounds
                        ));
                        self.ai.needs_continue = false;
                    } else {
                        self.ai.queued_calls.extend(calls);
                    }
                    changed = true;
                }
                AiEvent::Done => {
                    self.ai.streaming = false;
                    if self.ai.messages.last().is_some_and(|m| {
                        m.role == Role::Assistant
                            && m.content.trim().is_empty()
                            && m.tool_calls.is_empty()
                    }) {
                        self.ai.messages.pop();
                        self.ai.error = Some(crate::i18n::t("模型没有返回内容").to_string());
                    }
                    changed = true;
                }
                AiEvent::Error(e) => {
                    self.ai.streaming = false;
                    if self.ai.messages.last().is_some_and(|m| {
                        m.role == Role::Assistant
                            && m.content.trim().is_empty()
                            && m.tool_calls.is_empty()
                    }) {
                        self.ai.messages.pop();
                    }
                    self.ai.error = Some(e);
                    changed = true;
                }
            }
        }
        if should_report_worker_exit(disconnected, terminal) {
            self.ai.streaming = false;
            self.ai.remove_empty_assistant();
            self.ai.error = Some(crate::i18n::t("AI 请求线程意外退出").to_string());
            changed = true;
        }
        if !self.ai.streaming && self.ai.pending_tool.is_none() {
            changed |= self.process_ai_tool_queue(window, cx);
        }
        if changed {
            self.ai.scroll_to_bottom();
            cx.notify();
        }
        changed
    }

    fn push_ai_tool_result(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        call: &ToolCall,
        args: &Value,
    ) {
        let result = ai_tools::execute_tool(self, window, cx, &call.name, args);
        let payload = match result {
            Ok(data) => json!({"ok": true, "data": data}),
            Err(error) => json!({"ok": false, "error": error}),
        };
        let text = serde_json::to_string(&payload).unwrap_or_else(|_| {
            json!({"ok": false, "error": "结果序列化失败"}).to_string()
        });
        let text: String = text.chars().take(120_000).collect();
        self.ai.messages.push(ChatMessage::tool_result(call, text));
        self.ai.needs_continue = true;
    }

    fn process_ai_tool_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let cfg: ToolConfig = ai_tools::load_config();
        let always = ai_tools::load_always_allowed();
        while let Some(call) = self.ai.queued_calls.pop_front() {
            changed = true;
            let Some(def) = ai_tools::find_tool(&call.name) else {
                self.ai.push_tool_error(&call, format!("未知工具：{}", call.name));
                continue;
            };
            if def.risk.requires_config() && !cfg.allow_destructive {
                self.ai.push_tool_error(
                    &call,
                    "该工具为破坏性操作，默认未开放；请在配置文件 ai_tools.json 中设置 allow_destructive=true 后重启或重试"
                        .into(),
                );
                continue;
            }
            let args: Value = serde_json::from_str(&call.arguments).unwrap_or(Value::Null);
            if let Err(e) = ai_tools::validate_args(&def.schema, &args) {
                self.ai.push_tool_error(&call, format!("参数校验失败：{e}"));
                continue;
            }
            if ai_tools::can_auto_allow(&def, &cfg, &always, &self.ai.session_allowed) {
                self.push_ai_tool_result(window, cx, &call, &args);
                continue;
            }
            self.ai.pending_tool = Some(PendingToolApproval {
                call,
                title: def.title,
                description: def.description,
                summary: ai_tools::summarize_call(&def, &args),
                risk: def.risk,
            });
            return true;
        }
        if self.ai.needs_continue
            && !self.ai.streaming
            && self.ai.pending_tool.is_none()
            && self.ai.queued_calls.is_empty()
        {
            self.ai.needs_continue = false;
            if self.ai.begin_request(cx) {
                changed = true;
            }
        }
        changed
    }

    pub fn decide_ai_tool(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        decision: AiToolDecision,
    ) {
        let Some(pending) = self.ai.pending_tool.take() else {
            return;
        };
        let cfg = ai_tools::load_config();
        let mut allowed = false;
        match decision {
            AiToolDecision::AllowOnce => allowed = true,
            AiToolDecision::AllowSession => {
                self.ai.session_allowed.insert(pending.call.name.clone());
                allowed = true;
            }
            AiToolDecision::AllowAlways => {
                self.ai.session_allowed.insert(pending.call.name.clone());
                ai_tools::add_always_allowed(&pending.call.name);
                allowed = true;
            }
            AiToolDecision::Deny => {}
        }
        if allowed {
            if pending.risk.requires_config() && !cfg.allow_destructive {
                self.ai.push_tool_error(&pending.call, "破坏性工具未在配置文件中开放".into());
            } else {
                let args: Value =
                    serde_json::from_str(&pending.call.arguments).unwrap_or(json!({}));
                self.push_ai_tool_result(window, cx, &pending.call, &args);
            }
        } else {
            self.ai.push_tool_error(&pending.call, "user_denied".into());
        }
        let _ = self.process_ai_tool_queue(window, cx);
        cx.notify();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AiPanelMode {
    Embedded,
    Docked,
}

#[derive(Clone)]
pub enum AiPanelAction {
    Send,
    SendSuggestion(&'static str),
    Stop,
    NewChat,
    OpenSettings,
    Detach,
    DockBack,
    Decide(AiToolDecision),
}

pub type AiActionHandler = Rc<dyn Fn(AiPanelAction, &mut Window, &mut App)>;

pub struct AiPanelOptions {
    pub mode: AiPanelMode,
    pub configured: bool,
    pub format: String,
    pub model: String,
    pub input_empty: bool,
}

const AI_SUGGESTIONS: [(&str, &str); 3] = [
    ("整理桌面", "帮我整理桌面上的文件，先看看桌面上有哪些内容"),
    ("查看当前页面", "现在 omall 打开了哪些标签和功能？"),
    ("总结文件夹", "帮我查看当前文件夹的文件并做简要总结"),
];

fn render_ai_panel<S: AiPanelSource + ?Sized>(
    source: &S,
    input: &Entity<TextareaState>,
    scroll: &ScrollHandle,
    opts: &AiPanelOptions,
    actions: &AiActionHandler,
) -> AnyElement {
    let scale = theme::ui_scale();
    let ui = theme::ui_font_size();
    let ui_small = (ui * 0.84).max(10.5);
    let is_dark = theme::is_dark();
    let ink = theme::ink();
    let muted = theme::ink2();
    let accent = theme::accent();
    let line = theme::stroke();
    let soft = theme::layer();
    let canvas = theme::window_bg();
    let surface = theme::card();
    let panel_bg = theme::panel_bg();
    let docked = opts.mode == AiPanelMode::Docked;
    let idp = if docked { "aid" } else { "ai" };
    let content_pad = if docked { 12. } else { 24. };
    let max_content = if docked { f32::INFINITY } else { 780. };
    let has_max_content = max_content.is_finite();

    let streaming = source.streaming();
    let configured = opts.configured;

    let actions_btn = {
        let actions = actions.clone();
        move |id: String,
              icon: Icon,
              label: &'static str,
              action: AiPanelAction,
              primary: bool| {
            let handler = actions.clone();
            div()
                .id(SharedString::from(id))
                .h(px(28. * scale))
                .px(px(if label.is_empty() { 7. } else { 9. } * scale))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5. * scale))
                .rounded(px(7. * scale))
                .cursor_pointer()
                .border_1()
                .border_color(if primary { accent.opacity(0.22) } else { line.opacity(0.8) })
                .bg(if primary { accent.opacity(0.10) } else { surface })
                .text_size(px(ui_small))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if primary { accent } else { ink })
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(icon, if label.is_empty() { 13. } else { 12. }, if primary { accent } else { muted }))
                .when(!label.is_empty(), |d| d.child(crate::i18n::t(label)))
                .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                    handler(action.clone(), window, cx);
                })
        }
    };

    let status_label = if streaming {
        crate::i18n::t("生成中")
    } else if configured {
        crate::i18n::t("就绪")
    } else {
        crate::i18n::t("未配置")
    };
    let subtitle = if opts.model.trim().is_empty() {
        format!("{} · {}", opts.format, status_label)
    } else {
        format!("{} · {}", opts.model, status_label)
    };

    let mut header_actions: Vec<AnyElement> = Vec::new();
    header_actions.push(
        actions_btn(
            format!("{idp}-new-chat"),
            Icon::Plus,
            "新对话",
            AiPanelAction::NewChat,
            false,
        )
        .into_any_element(),
    );
    header_actions.push(
        actions_btn(
            format!("{idp}-settings"),
            Icon::Settings,
            "",
            AiPanelAction::OpenSettings,
            false,
        )
        .into_any_element(),
    );
    if !docked {
        header_actions.push(
            actions_btn(
                format!("{idp}-detach"),
                Icon::Layout,
                "停靠右侧",
                AiPanelAction::Detach,
                true,
            )
            .into_any_element(),
        );
    }

    let header = div()
        .h(px(52. * scale))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(10. * scale))
        .px(px(if docked { 12. } else { 16. } * scale))
        .bg(panel_bg)
        .border_b_1()
        .border_color(line.opacity(0.75))
        .child(
            div()
                .w(px(30. * scale))
                .h(px(30. * scale))
                .flex_shrink_0()
                .rounded(px(9. * scale))
                .bg(accent.opacity(0.10))
                .border_1()
                .border_color(accent.opacity(0.16))
                .flex()
                .items_center()
                .justify_center()
                .child(assets::icon(Icon::Ai, 15., accent)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1. * scale))
                .child(
                    div()
                        .text_size(px(13. * scale))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("AI 对话")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5. * scale))
                        .min_w_0()
                        .child(
                            div()
                                .w(px(5. * scale))
                                .h(px(5. * scale))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(if streaming {
                                    accent
                                } else if configured {
                                    theme::hex(0x1a7f37)
                                } else {
                                    muted.opacity(0.55)
                                }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(ui_small * 0.95))
                                .text_color(muted)
                                .child(subtitle),
                        ),
                ),
        )
        .children(header_actions);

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
    let messages = source.messages();
    let last_index = messages.len().saturating_sub(1);
    for (i, msg) in messages.iter().enumerate() {
        if matches!(msg.role, Role::System | Role::Tool) {
            continue;
        }
        let user = msg.role == Role::User;
        if user {
            message_els.push(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .max_w(px(if docked { 300. * scale } else { 600. * scale }))
                            .px(px(13. * scale))
                            .py(px(9. * scale))
                            .rounded(px(13. * scale))
                            .bg(accent.opacity(if is_dark { 0.22 } else { 0.09 }))
                            .border_1()
                            .border_color(accent.opacity(if is_dark { 0.26 } else { 0.12 }))
                            .text_size(px(ui))
                            .line_height(relative(1.65))
                            .text_color(ink)
                            .child(msg.content.clone()),
                    )
                    .into_any_element(),
            );
            continue;
        }
        let tool_names: Vec<String> = msg
            .tool_calls
            .iter()
            .map(|c| format!("{} {}", c.name, c.arguments))
            .collect();
        let content: AnyElement = if msg.content.is_empty() && !msg.tool_calls.is_empty() {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(5. * scale))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5. * scale))
                        .text_size(px(ui_small))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted)
                        .child(assets::icon(Icon::Chip, 12., muted))
                        .child(crate::i18n::t("已请求工具")),
                )
                .children(tool_names.into_iter().map(|name| {
                    div()
                        .w_full()
                        .px(px(8. * scale))
                        .py(px(5. * scale))
                        .rounded(px(6. * scale))
                        .bg(soft)
                        .border_1()
                        .border_color(line.opacity(0.55))
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(ui_small * 0.95))
                        .text_color(muted)
                        .child(name)
                        .into_any_element()
                }))
                .into_any_element()
        } else if msg.content.is_empty() {
            streaming_hint(if streaming { "正在生成" } else { "" })
        } else {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(7. * scale))
                .child(
                    TextView::markdown(
                        SharedString::from(format!("{idp}-msg-{i}")),
                        msg.content.clone(),
                    )
                    .selectable(true)
                    .style(text_style.clone())
                    .text_size(px(ui))
                    .line_height(relative(1.72))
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
                .gap(px(if docked { 8. } else { 10. } * scale))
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

    let body: AnyElement = if messages.is_empty() {
        let mut suggestion_row = div()
            .mt(px(6. * scale))
            .w_full()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(8. * scale));
        if configured {
            for (label, prompt) in AI_SUGGESTIONS {
                let handler = actions.clone();
                suggestion_row = suggestion_row.child(
                    div()
                        .id(SharedString::from(format!("{idp}-sugg-{label}")))
                        .h(px(30. * scale))
                        .px(px(11. * scale))
                        .flex()
                        .items_center()
                        .gap(px(6. * scale))
                        .rounded(px(16. * scale))
                        .cursor_pointer()
                        .bg(surface)
                        .border_1()
                        .border_color(line)
                        .text_size(px(ui_small))
                        .text_color(ink)
                        .hover(|s| s.bg(theme::hover_strong()))
                        .child(crate::i18n::t(label))
                        .child(assets::icon(Icon::ArrowRight, 11., muted))
                        .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                            handler(AiPanelAction::SendSuggestion(prompt), window, cx);
                        }),
                );
            }
        }
        let settings_btn = {
            let handler = actions.clone();
            div()
                .id(SharedString::from(format!("{idp}-open-settings")))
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
                .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                    handler(AiPanelAction::OpenSettings, window, cx);
                })
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .px(px(if docked { 18. } else { 32. } * scale))
            .py(px(20. * scale))
            .child(
                div()
                    .max_w(px(if docked { 360. } else { 460. } * scale))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10. * scale))
                    .child(
                        div()
                            .w(px(58. * scale))
                            .h(px(58. * scale))
                            .rounded(px(17. * scale))
                            .bg(accent.opacity(0.10))
                            .border_1()
                            .border_color(accent.opacity(0.16))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(assets::icon(Icon::Ai, 26., accent)),
                    )
                    .child(
                        div()
                            .pt(px(4. * scale))
                            .text_size(px(if docked { ui * 1.28 } else { ui * 1.5 }))
                            .font_weight(FontWeight::SEMIBOLD)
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
                    .when(!configured, |d| d.child(settings_btn))
                    .when(configured, |d| d.child(suggestion_row))
                    .into_any_element(),
            )
            .into_any_element()
    } else {
        div()
            .id(SharedString::from(format!("{idp}-scroll")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .child(
                div()
                    .w_full()
                    .when(has_max_content, |d| {
                        d.max_w(px(max_content * scale)).mx_auto()
                    })
                    .px(px(content_pad * scale))
                    .py(px(if docked { 16. } else { 24. } * scale))
                    .flex()
                    .flex_col()
                    .gap(px(if docked { 18. } else { 24. } * scale))
                    .children(message_els),
            )
            .into_any_element()
    };

    let input_empty = opts.input_empty;
    let input_el = div().flex_1().min_w_0().child(
        Textarea::new(input)
            .appearance(false)
            .bordered(false)
            .w_full()
            .min_h(px(36. * scale))
            .max_h(px(168. * scale))
            .px(px(10. * scale))
            .py(px(8. * scale))
            .text_size(px(ui))
            .text_color(ink),
    );
    let send_btn = if streaming {
        let handler = actions.clone();
        div()
            .id(SharedString::from(format!("{idp}-stop")))
            .w(px(32. * scale))
            .h(px(32. * scale))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(9. * scale))
            .cursor_pointer()
            .bg(soft)
            .border_1()
            .border_color(line)
            .hover(|s| s.bg(theme::hover_strong()))
            .child(assets::icon(Icon::Stop, 13., ink))
            .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                handler(AiPanelAction::Stop, window, cx);
            })
    } else {
        let handler = actions.clone();
        let send_bg = if input_empty {
            accent.opacity(0.10)
        } else {
            accent
        };
        div()
            .id(SharedString::from(format!("{idp}-send")))
            .w(px(32. * scale))
            .h(px(32. * scale))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(9. * scale))
            .cursor_pointer()
            .bg(send_bg)
            .when(input_empty, |d| d.opacity(0.55))
            .when(!input_empty, |d| d.hover(|s| s.opacity(0.88)))
            .child(assets::icon(
                Icon::Up,
                14.,
                if input_empty { accent } else { theme::hex(0xffffff) },
            ))
            .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                handler(AiPanelAction::Send, window, cx);
            })
    };

    let permission_card: Option<AnyElement> = source.pending_tool().map(|pending| {
        let risk_color = match pending.risk {
            Risk::Read => theme::hex(0x1a7f37),
            Risk::Write | Risk::External => theme::hex(0x9a6700),
            Risk::Destructive => theme::danger(),
        };
        let btn = |actions: &AiActionHandler,
                   id: &'static str,
                   label: &'static str,
                   decision: AiToolDecision,
                   primary: bool| {
            let handler = actions.clone();
            div()
                .id(SharedString::from(format!("{idp}-{id}")))
                .h(px(28. * scale))
                .px(px(11. * scale))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7. * scale))
                .cursor_pointer()
                .text_size(px(ui_small))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if primary { accent } else { ink })
                .bg(if primary { accent.opacity(0.14) } else { soft })
                .border_1()
                .border_color(if primary { accent.opacity(0.24) } else { line })
                .hover(|s| s.bg(theme::hover_strong()))
                .child(crate::i18n::t(label))
                .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                    handler(AiPanelAction::Decide(decision), window, cx);
                })
        };
        div()
            .w_full()
            .when(has_max_content, |d| {
                d.max_w(px(max_content * scale)).mx_auto()
            })
            .p(px(12. * scale))
            .rounded(px(10. * scale))
            .bg(surface)
            .border_1()
            .border_color(risk_color.opacity(0.45))
            .flex()
            .flex_col()
            .gap(px(8. * scale))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8. * scale))
                    .child(
                        div()
                            .text_size(px(ui_small))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(format!("{}：{}", crate::i18n::t("需要授权"), pending.title)),
                    )
                    .child(
                        div()
                            .px(px(6. * scale))
                            .h(px(18. * scale))
                            .flex()
                            .items_center()
                            .rounded(px(4. * scale))
                            .bg(risk_color.opacity(0.12))
                            .text_size(px(10.5))
                            .text_color(risk_color)
                            .child(crate::i18n::t(pending.risk.label())),
                    ),
            )
            .child(
                div()
                    .text_size(px(ui_small))
                    .text_color(muted)
                    .child(crate::i18n::s(pending.description)),
            )
            .child(
                div()
                    .p(px(8. * scale))
                    .rounded(px(7. * scale))
                    .bg(canvas)
                    .border_1()
                    .border_color(line.opacity(0.7))
                    .font_family(theme::FONT_MONO)
                    .text_size(px(ui_small * 0.95))
                    .text_color(ink)
                    .child(pending.summary.clone()),
            )
            .when(pending.risk == Risk::Destructive, |d| {
                d.child(
                    div()
                        .text_size(px(ui_small))
                        .text_color(theme::danger())
                        .child(crate::i18n::t("破坏性操作每次都需要手动确认")),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6. * scale))
                    .flex_wrap()
                    .child(btn(
                        actions,
                        "tool-allow-once",
                        "允许一次",
                        AiToolDecision::AllowOnce,
                        true,
                    ))
                    .when(pending.risk != Risk::Destructive, |d| {
                        d.child(btn(
                            actions,
                            "tool-allow-session",
                            "本会话允许",
                            AiToolDecision::AllowSession,
                            false,
                        ))
                        .child(btn(
                            actions,
                            "tool-allow-always",
                            "始终允许",
                            AiToolDecision::AllowAlways,
                            false,
                        ))
                    })
                    .child(btn(
                        actions,
                        "tool-deny",
                        "拒绝",
                        AiToolDecision::Deny,
                        false,
                    )),
            )
            .into_any_element()
    });

    let composer = div()
        .w_full()
        .when(has_max_content, |d| {
            d.max_w(px(max_content * scale)).mx_auto()
        })
        .flex()
        .flex_col()
        .rounded(px(12. * scale))
        .border_1()
        .border_color(line)
        .bg(surface)
        .child(
            div()
                .flex()
                .items_end()
                .gap(px(6. * scale))
                .p(px(7. * scale))
                .child(input_el)
                .child(send_btn),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8. * scale))
                .px(px(13. * scale))
                .pb(px(7. * scale))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(ui_small * 0.92))
                        .text_color(muted.opacity(0.75))
                        .child(crate::i18n::t("Enter 发送 · Shift+Enter 换行")),
                )
                .when(streaming, |d| {
                    d.child(
                        div()
                            .text_size(px(ui_small * 0.92))
                            .text_color(accent)
                            .child(crate::i18n::t("正在生成…")),
                    )
                }),
        );

    let mut footer = div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(8. * scale))
        .px(px(if docked { 12. } else { 20. } * scale))
        .pt(px(8. * scale))
        .pb(px(if docked { 10. } else { 14. } * scale))
        .when_some(permission_card, |d, card| d.child(card))
        .child(composer);
    if let Some(err) = source.error() {
        footer = footer.child(
            div()
                .w_full()
                .when(has_max_content, |d| {
                    d.max_w(px(max_content * scale)).mx_auto()
                })
                .p(px(9. * scale))
                .rounded(px(8. * scale))
                .bg(theme::danger().opacity(0.08))
                .border_1()
                .border_color(theme::danger().opacity(0.20))
                .text_size(px(ui_small))
                .text_color(theme::danger())
                .child(err.to_string()),
        );
    }
    if let Some(notice) = source.notice() {
        footer = footer.child(
            div()
                .w_full()
                .when(has_max_content, |d| {
                    d.max_w(px(max_content * scale)).mx_auto()
                })
                .px(px(9. * scale))
                .text_size(px(ui_small * 0.95))
                .text_color(accent)
                .child(notice.to_string()),
        );
    }

    div()
        .size_full()
        .flex()
        .flex_col()
        .rounded(if docked { px(0.) } else { theme::radius_card() })
        .border_1()
        .border_color(line)
        .bg(canvas)
        .overflow_hidden()
        .child(header)
        .child(body)
        .child(footer)
        .into_any_element()
}

impl Omall {
    pub fn render_ai(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.ai_dock.is_some() {
            return self.render_ai_detached_placeholder(cx);
        }
        let prefs = cx.global::<Prefs>().clone();
        let configured =
            !prefs.ai.base_url.trim().is_empty() && !prefs.ai.model.trim().is_empty();
        let opts = AiPanelOptions {
            mode: AiPanelMode::Embedded,
            configured,
            format: prefs.ai.format.label().to_string(),
            model: prefs.ai.model.clone(),
            input_empty: self.ai.input.read(cx).value().trim().is_empty(),
        };
        let weak = cx.entity().downgrade();
        let actions: AiActionHandler = Rc::new(move |action, window, cx| {
            let _ = weak.update(cx, |this, cx| match action {
                AiPanelAction::Send => {
                    this.ai.send(window, cx);
                    cx.notify();
                }
                AiPanelAction::SendSuggestion(text) => {
                    this.ai
                        .input
                        .update(cx, |state, cx| state.set_value(text, window, cx));
                    this.ai.send(window, cx);
                    cx.notify();
                }
                AiPanelAction::Stop => {
                    this.ai.stop();
                    cx.notify();
                }
                AiPanelAction::NewChat => {
                    this.ai.new_chat(window, cx);
                    cx.notify();
                }
                AiPanelAction::OpenSettings => {
                    this.open_settings(window, cx, SettingsTab::Ai);
                }
                AiPanelAction::Detach => {
                    this.detach_ai_window(window, cx);
                }
                AiPanelAction::DockBack => {}
                AiPanelAction::Decide(decision) => {
                    this.decide_ai_tool(window, cx, decision);
                    cx.notify();
                }
            });
        });
        render_ai_panel(&self.ai, &self.ai.input, &self.ai.scroll, &opts, &actions)
    }

    fn render_ai_detached_placeholder(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let scale = theme::ui_scale();
        let ink = theme::ink();
        let muted = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let surface = theme::card();
        let canvas = theme::window_bg();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(canvas)
            .child(
                div()
                    .max_w(px(460. * scale))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12. * scale))
                    .child(
                        div()
                            .w(px(58. * scale))
                            .h(px(58. * scale))
                            .rounded(px(17. * scale))
                            .bg(accent.opacity(0.10))
                            .border_1()
                            .border_color(accent.opacity(0.16))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(assets::icon(Icon::Ai, 26., accent)),
                    )
                    .child(
                        div()
                            .text_size(px(theme::ui_font_size() * 1.45))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(crate::i18n::t("AI 对话已停靠在右侧")),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_size(px(theme::ui_font_size()))
                            .line_height(relative(1.7))
                            .text_color(muted)
                            .child(crate::i18n::t(
                                "对话在独立窗口中继续运行，并会随主窗体移动与缩放；可随时收回主窗体。",
                            )),
                    )
                    .child(
                        div()
                            .mt(px(4. * scale))
                            .flex()
                            .items_center()
                            .gap(px(8. * scale))
                            .child(
                                div()
                                    .id("ai-dock-back-main")
                                    .h(px(32. * scale))
                                    .px(px(14. * scale))
                                    .flex()
                                    .items_center()
                                    .gap(px(6. * scale))
                                    .rounded(px(8. * scale))
                                    .cursor_pointer()
                                    .bg(accent)
                                    .text_size(px(theme::ui_font_size() * 0.88))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::hex(0xffffff))
                                    .hover(|s| s.opacity(0.9))
                                    .child(crate::i18n::t("回到主窗体"))
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                        this.dock_ai_back(window, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .id("ai-dock-focus")
                                    .h(px(32. * scale))
                                    .px(px(14. * scale))
                                    .flex()
                                    .items_center()
                                    .gap(px(6. * scale))
                                    .rounded(px(8. * scale))
                                    .cursor_pointer()
                                    .bg(surface)
                                    .border_1()
                                    .border_color(line)
                                    .text_size(px(theme::ui_font_size() * 0.88))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ink)
                                    .hover(|s| s.bg(theme::hover_strong()))
                                    .child(crate::i18n::t("激活独立窗口"))
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.focus_ai_dock(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

}

/// 右侧吸附式独立 AI 对话窗口。
pub struct AiDockView {
    input: Entity<TextareaState>,
    scroll: ScrollHandle,
    shared: Arc<AiDockShared>,
    last_revision: u64,
    _subs: Vec<Subscription>,
}

impl AiDockView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        shared: Arc<AiDockShared>,
        draft: String,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .placeholder(crate::i18n::t("输入消息，Enter 发送，Shift+Enter 换行"))
        });
        if !draft.is_empty() {
            input.update(cx, |state, cx| state.set_value(draft, window, cx));
        }
        let sub = cx.subscribe_in(&input, window, move |this, input, event: &InputEvent, window, cx| {
            match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { shift: false, .. } => {
                    let text = input.read(cx).value().trim().to_string();
                    if !text.is_empty() {
                        this.shared.push(AiDockCommand::Send(text));
                        input.update(cx, |state, cx| state.set_value("", window, cx));
                        cx.notify();
                    }
                }
                _ => {}
            }
        });
        Self {
            input,
            scroll: ScrollHandle::new(),
            shared,
            last_revision: 0,
            _subs: vec![sub],
        }
    }

    pub(crate) fn on_external_update(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    fn render_side_titlebar(&self, actions: &AiActionHandler, _cx: &mut Context<Self>) -> Div {
        let ink = theme::ink();
        let muted = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let back_handler = actions.clone();
        let titlebar_height = 38.0;
        div()
            .h(px(titlebar_height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(px(12.))
            .bg(theme::card())
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(assets::icon(Icon::Ai, 14., accent))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child("AI 对话"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                div()
                    .id("ai-dock-return")
                    .h(px(26.))
                    .px(px(9.))
                    .mr(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(Icon::Layout, 12., muted))
                    .child(crate::i18n::t("回到主窗体"))
                    .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                        back_handler(AiPanelAction::DockBack, window, cx);
                    }),
            )
            .child(crate::app::caption_button(
                "ai-dock-min",
                Icon::WinMin,
                WindowControlArea::Min,
                false,
            ))
            .child(crate::app::caption_button(
                "ai-dock-close",
                Icon::WinClose,
                WindowControlArea::Close,
                true,
            ))
    }
}

impl Render for AiDockView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self
            .shared
            .snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        if snapshot.revision != self.last_revision {
            self.last_revision = snapshot.revision;
            self.scroll.scroll_to_bottom();
        }
        let shared_cmd = self.shared.clone();
        let input_for_action = self.input.clone();
        let actions: AiActionHandler = Rc::new(move |action, window, cx| match action {
            AiPanelAction::Send => {
                let text = input_for_action.read(cx).value().trim().to_string();
                if !text.is_empty() {
                    shared_cmd.push(AiDockCommand::Send(text));
                    input_for_action.update(cx, |state, cx| state.set_value("", window, cx));
                }
            }
            AiPanelAction::SendSuggestion(text) => {
                shared_cmd.push(AiDockCommand::Send(text.to_string()));
                input_for_action.update(cx, |state, cx| state.set_value("", window, cx));
            }
            AiPanelAction::Stop => shared_cmd.push(AiDockCommand::Stop),
            AiPanelAction::NewChat => {
                shared_cmd.push(AiDockCommand::NewChat);
                input_for_action.update(cx, |state, cx| state.set_value("", window, cx));
            }
            AiPanelAction::OpenSettings => shared_cmd.push(AiDockCommand::OpenSettings),
            AiPanelAction::Detach => {}
            AiPanelAction::DockBack => {
                let draft = input_for_action.read(cx).value().to_string();
                shared_cmd.push(AiDockCommand::DockBack(draft));
            }
            AiPanelAction::Decide(decision) => shared_cmd.push(AiDockCommand::Decide(decision)),
        });
        let opts = AiPanelOptions {
            mode: AiPanelMode::Docked,
            configured: snapshot.configured,
            format: snapshot.format.clone(),
            model: snapshot.model.clone(),
            input_empty: self.input.read(cx).value().trim().is_empty(),
        };
        let titlebar = self.render_side_titlebar(&actions, cx);
        let panel = render_ai_panel(&snapshot, &self.input, &self.scroll, &opts, &actions);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .font_family(theme::ui_font_family())
            .text_size(px(theme::ui_font_size()))
            .text_color(theme::ink())
            .child(titlebar)
            .child(div().flex_1().min_h_0().child(panel))
    }
}

#[cfg(test)]
mod tests {
    use super::should_report_worker_exit;

    #[test]
    fn terminal_event_with_disconnected_channel_is_not_worker_exit() {
        assert!(!should_report_worker_exit(true, true));
        assert!(!should_report_worker_exit(false, true));
        assert!(!should_report_worker_exit(false, false));
        assert!(should_report_worker_exit(true, false));
    }
}
