use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path as FsPath, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, LazyLock, Mutex};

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
use url::Url;

/// 保留的最大消息条数（含界面展示与请求历史），超出时丢弃最旧消息。
mod render;
#[cfg(test)]
mod tests;

use render::render_ai_panel;

const MAX_MESSAGES: usize = 200;

const AI_SYSTEM_PROMPT: &str = "你是 omall 桌面工具的 AI 助手。需要操作本机文件、下载、笔记、剪贴板、桌面整理、浏览器、系统清理、截图录屏、查看器或设置时，必须调用提供的工具，不要声称已经完成未执行的操作。工具调用需要用户授权；被拒绝或失败时请解释原因或给出替代方案。用户给出路径时尽量使用其原始绝对路径，不要擅自改写。";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AiToolDecision {
    AllowOnce,
    AllowSession,
    AllowAlways,
    Deny,
}

/// 正在后台线程执行的慢工具（如文件搜索 / 列目录），结果就绪后由 poll_ai 收尾。
struct PendingAsyncTool {
    call: ToolCall,
    rx: Receiver<Result<Value, String>>,
    cancel: Arc<AtomicBool>,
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
    pub expanded_tools: HashSet<String>,
    queued_calls: VecDeque<ToolCall>,
    session_allowed: HashSet<String>,
    tool_rounds: u32,
    needs_continue: bool,
    /// 达到轮次上限后的最后一次请求：不再附带工具，让模型基于已有结果收尾作答。
    suppress_tools: bool,
    async_tool: Option<PendingAsyncTool>,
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
            expanded_tools: HashSet::new(),
            queued_calls: VecDeque::new(),
            session_allowed: HashSet::new(),
            tool_rounds: 0,
            needs_continue: false,
            suppress_tools: false,
            async_tool: None,
            pending: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_active(&self) -> bool {
        self.streaming || self.pending_tool.is_some() || self.async_tool.is_some()
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut App) {
        if self.is_active() {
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
        if self.is_active() {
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
        self.suppress_tools = false;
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
            self.error =
                Some(crate::i18n::t("请先在 设置 → AI 对话 中配置服务地址与模型").to_string());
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
        let tools = if self.suppress_tools {
            Vec::new()
        } else {
            ai_tools::tool_specs(&cfg)
        };
        self.suppress_tools = false;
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
        self.expanded_tools.clear();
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
        if let Some(p) = self.async_tool.take() {
            p.cancel.store(true, Ordering::Relaxed);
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
        self.notice = None;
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
        self.expanded_tools.clear();
        self.queued_calls.clear();
        self.tool_rounds = 0;
        self.needs_continue = false;
        self.suppress_tools = false;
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

    /// 仅当用户停留在接近底部时跟随新内容，主动上滑后不强制拉回。
    fn follow_bottom_if_near(&self) {
        let max = self.scroll.max_offset().y.as_f32();
        let off = self.scroll.offset().y.as_f32();
        if near_scroll_bottom(max, off) {
            self.scroll.scroll_to_bottom();
        }
    }

    pub fn regenerate(&mut self, cx: &mut App) {
        if self.is_active() {
            return;
        }
        let mut has_user = false;
        while let Some(last) = self.messages.last() {
            match last.role {
                Role::Assistant => {
                    self.messages.pop();
                }
                Role::Tool => {
                    self.messages.pop();
                }
                Role::User => {
                    has_user = true;
                    break;
                }
                Role::System => break,
            }
        }
        if !has_user {
            return;
        }
        self.cancel_stream();
        self.error = None;
        self.notice = None;
        self.tool_rounds = 0;
        self.needs_continue = false;
        self.suppress_tools = false;
        self.queued_calls.clear();
        self.begin_request(cx);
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
    pub expanded_tools: HashSet<String>,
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
    fn expanded_tools(&self) -> &HashSet<String>;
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
    fn expanded_tools(&self) -> &HashSet<String> {
        &self.expanded_tools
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
    fn expanded_tools(&self) -> &HashSet<String> {
        &self.expanded_tools
    }
}

/// 独立窗口向主窗体回传的操作。
pub enum AiDockCommand {
    Send(String),
    Stop,
    NewChat,
    ToggleTool(String),
    Regenerate,
    ExportChat,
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

/// GPUI 向下滚动时 offset.y 为负、max_offset.y 为正，距底部距离为 max + offset。
fn near_scroll_bottom(max: f32, offset: f32) -> bool {
    max <= 0.0 || max + offset < 80.0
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
                        self.ai
                            .messages
                            .push(ChatMessage::assistant_with_calls("", calls.clone()));
                    }
                    let cfg = ai_tools::load_config();
                    let max_rounds = cfg.max_rounds.clamp(1, 32);
                    if self.ai.tool_rounds > max_rounds {
                        for call in &calls {
                            self.ai.messages.push(ChatMessage::tool_result(
                                call,
                                json!({"ok": false, "error": "max_tool_rounds_exceeded"})
                                    .to_string(),
                            ));
                        }
                        self.ai.error = Some(format!(
                            "工具调用轮次已达到上限（{max_rounds} 轮），已停止继续调用工具；可在 设置 → AI 对话 → 工具与授权 中调整轮次上限"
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
        // 后台慢工具（搜索 / 列目录）完成：把结果写回对话并继续
        if let Some(p) = &self.ai.async_tool {
            let outcome = match p.rx.try_recv() {
                Ok(res) => Some(res),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err(crate::i18n::t("工具执行线程意外退出").to_string()))
                }
            };
            if let Some(res) = outcome {
                let pending = self.ai.async_tool.take();
                if let Some(pending) = pending {
                    let payload = match res {
                        Ok(data) => json!({"ok": true, "data": data}),
                        Err(error) => json!({"ok": false, "error": error}),
                    };
                    let text = serde_json::to_string(&payload)
                        .unwrap_or_else(|_| json!({"ok": false, "error": "结果序列化失败"}).to_string());
                    let text: String = text.chars().take(120_000).collect();
                    self.ai
                        .messages
                        .push(ChatMessage::tool_result(&pending.call, text));
                    self.ai.notice = None;
                    self.ai.needs_continue = true;
                    changed = true;
                }
            }
        }
        if !self.ai.streaming && self.ai.pending_tool.is_none() && self.ai.async_tool.is_none() {
            changed |= self.process_ai_tool_queue(window, cx);
        }
        if changed {
            self.ai.follow_bottom_if_near();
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
        if ai_tools::is_slow_tool(&call.name) {
            // 慢工具（文件搜索 / 列目录）放到后台线程，避免阻塞界面主线程导致「未响应」
            let name = call.name.clone();
            let args_owned = args.clone();
            let cancel = Arc::new(AtomicBool::new(false));
            let cancel_thread = cancel.clone();
            let (tx, rx) = mpsc::channel::<Result<Value, String>>();
            let _ = std::thread::Builder::new()
                .name("omall-ai-tool".into())
                .spawn(move || {
                    let res = ai_tools::execute_slow_tool(&name, &args_owned, &cancel_thread);
                    let _ = tx.send(res);
                });
            let title = ai_tools::find_tool(&call.name)
                .map(|d| d.title)
                .unwrap_or("工具");
            self.ai.notice = Some(format!(
                "正在执行：{}…（可点停止取消）",
                crate::i18n::s(title)
            ));
            self.ai.async_tool = Some(PendingAsyncTool {
                call: call.clone(),
                rx,
                cancel,
            });
            return;
        }
        let result = ai_tools::execute_tool(self, window, cx, &call.name, args);
        let payload = match result {
            Ok(data) => json!({"ok": true, "data": data}),
            Err(error) => json!({"ok": false, "error": error}),
        };
        let text = serde_json::to_string(&payload)
            .unwrap_or_else(|_| json!({"ok": false, "error": "结果序列化失败"}).to_string());
        let text: String = text.chars().take(120_000).collect();
        self.ai.messages.push(ChatMessage::tool_result(call, text));
        self.ai.needs_continue = true;
    }

    fn process_ai_tool_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.ai.async_tool.is_some() {
            return false;
        }
        let mut changed = false;
        let cfg: ToolConfig = ai_tools::load_config();
        let always = ai_tools::load_always_allowed();
        while let Some(call) = self.ai.queued_calls.pop_front() {
            changed = true;
            let Some(def) = ai_tools::find_tool(&call.name) else {
                self.ai
                    .push_tool_error(&call, format!("未知工具：{}", call.name));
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
                if self.ai.async_tool.is_some() {
                    return true;
                }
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
            let max_rounds = ai_tools::load_config().max_rounds.clamp(1, 32);
            // 已用完工具轮次：最后一次请求不带工具，让模型基于已有结果收尾，而不是再发起第 N+1 轮工具调用
            self.ai.suppress_tools = self.ai.tool_rounds >= max_rounds;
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
                if pending.risk == ai_tools::Risk::Read {
                    // 只读工具：本会话内所有只读工具一并放行，避免逐条确认
                    self.ai.session_allowed.insert(pending.call.name.clone());
                    self.ai
                        .session_allowed
                        .insert(ai_tools::READ_SESSION_ALL.to_string());
                }
                allowed = true;
            }
            AiToolDecision::AllowAlways => {
                if pending.risk == ai_tools::Risk::Read {
                    self.ai.session_allowed.insert(pending.call.name.clone());
                    self.ai
                        .session_allowed
                        .insert(ai_tools::READ_SESSION_ALL.to_string());
                    ai_tools::add_always_allowed(&pending.call.name);
                    // 始终允许只读工具 = 持久开启只读自动放行（覆盖以后新出现的只读工具）
                    ai_tools::set_auto_allow_readonly(true);
                }
                allowed = true;
            }
            AiToolDecision::Deny => {}
        }
        if allowed {
            if pending.risk.requires_config() && !cfg.allow_destructive {
                self.ai
                    .push_tool_error(&pending.call, "破坏性工具未在配置文件中开放".into());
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
    ToggleTool(String),
    Regenerate,
    ExportChat,
    OpenLink(String),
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

static AI_LINKIFY_CACHE: LazyLock<Mutex<HashMap<String, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn open_ai_link(link: &str) -> Result<(), String> {
    let link = link.trim();
    if link.is_empty() {
        return Err("链接为空".into());
    }
    let lower = link.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return crate::files::shell_execute_async("open", std::ffi::OsStr::new(link));
    }
    let path = if lower.starts_with("file://") {
        Url::parse(link)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .ok_or_else(|| "无效的文件链接".to_string())?
    } else {
        PathBuf::from(link)
    };
    if !path.exists() {
        return Err(format!("路径不存在：{}", path.display()));
    }
    crate::files::open_with_system(&path)
}

fn file_url_for(path: &FsPath) -> Option<String> {
    Url::from_file_path(path).ok().map(|u| u.to_string())
}

fn looks_like_path_start(chars: &[char], i: usize) -> Option<usize> {
    // 返回路径前缀长度：盘符路径（3）或 UNC（2）
    if i + 2 < chars.len()
        && chars[i].is_ascii_alphabetic()
        && chars[i + 1] == ':'
        && (chars[i + 2] == '\\' || chars[i + 2] == '/')
    {
        return Some(3);
    }
    if i + 1 < chars.len() && chars[i] == '\\' && chars[i + 1] == '\\' {
        return Some(2);
    }
    None
}

fn trim_path_suffix(mut candidate: &str) -> &str {
    loop {
        let trimmed = candidate.trim_end_matches(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '。' | '，'
                        | '、'
                        | '；'
                        | '：'
                        | ','
                        | ';'
                        | ':'
                        | '.'
                        | '!'
                        | '?'
                        | ')'
                        | '）'
                        | ']'
                        | '】'
                        | '}'
                        | '>'
                        | '”'
                        | '’'
                )
        });
        if trimmed == candidate {
            return candidate;
        }
        candidate = trimmed;
    }
}

fn linkify_local_paths(content: &str) -> String {
    if let Ok(cache) = AI_LINKIFY_CACHE.lock()
        && let Some(hit) = cache.get(content)
    {
        return hit.clone();
    }
    let mut out = String::with_capacity(content.len() + 32);
    let mut in_fence = false;
    for line in content.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0usize;
        let mut in_backtick = false;
        while i < chars.len() {
            let ch = chars[i];
            if ch == '`' {
                in_backtick = !in_backtick;
                out.push(ch);
                i += 1;
                continue;
            }
            if !in_backtick
                && !(i > 0 && matches!(chars[i - 1], '(' | '[' | '\\'))
                && let Some(prefix_len) = looks_like_path_start(&chars, i)
            {
                let max_end = (i..chars.len())
                    .find(|&k| {
                        matches!(
                            chars[k],
                            '\n' | '\r' | '`' | '"' | '<' | '>' | '|' | '?' | '*'
                        )
                    })
                    .unwrap_or(chars.len());
                let mut end = max_end;
                let mut found: Option<(usize, String)> = None;
                while end > i + prefix_len + 2 {
                    let candidate: String = chars[i..end].iter().collect();
                    let candidate = trim_path_suffix(&candidate).to_string();
                    if candidate.chars().count() < 4 {
                        break;
                    }
                    let path = FsPath::new(&candidate);
                    if path.exists()
                        && let Some(url) = file_url_for(path)
                    {
                        let label = candidate.replace('[', "\\[").replace(']', "\\]");
                        found = Some((i + candidate.chars().count(), format!("[{label}]({url})")));
                        break;
                    }
                    // 逐步缩短到上一个分隔符或字符，尝试去掉句尾附加文字
                    if end <= i + prefix_len + 2 {
                        break;
                    }
                    end -= 1;
                }
                if let Some((next_i, link)) = found {
                    out.push_str(&link);
                    i = next_i;
                    continue;
                }
            }
            out.push(ch);
            i += 1;
        }
    }
    if let Ok(mut cache) = AI_LINKIFY_CACHE.lock() {
        if cache.len() > 128 {
            cache.clear();
        }
        cache.insert(content.to_string(), out.clone());
    }
    out
}

fn icon_for_path(name: &str, is_dir: bool) -> Icon {
    if is_dir {
        return Icon::Files;
    }
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" => Icon::Image,
        "mp3" | "wav" | "flac" | "mp4" | "mkv" | "avi" | "mov" | "webm" | "mpv" => Icon::Media,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" | "lz4" => Icon::Archive,
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pdf" => Icon::Office,
        "md" | "markdown" => Icon::Markdown,
        "txt" | "log" | "json" | "toml" | "yaml" | "yml" | "rs" | "ts" | "js" | "py" => Icon::Text,
        _ => Icon::File,
    }
}

fn json_preview_text(data: &Value, limit: usize) -> String {
    let text = match data {
        Value::String(s) => s.clone(),
        other => serde_json::to_string(other).unwrap_or_else(|_| other.to_string()),
    };
    text.chars().take(limit).collect()
}

fn tool_result_summary(
    tool: &str,
    result: Option<&ChatMessage>,
) -> (String, bool, Option<String>, Option<Value>) {
    let Some(msg) = result else {
        return ("执行中".to_string(), false, None, None);
    };
    let value: Value = serde_json::from_str(&msg.content).unwrap_or(Value::Null);
    let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(true);
    let err = value
        .get("error")
        .and_then(Value::as_str)
        .map(|s| s.to_string());
    let data = value.get("data").cloned().or_else(|| {
        if value.is_null() {
            None
        } else {
            Some(value.clone())
        }
    });
    let summary = if !ok {
        err.clone().unwrap_or_else(|| "执行失败".into())
    } else if let Some(data) = &data {
        let arr = data
            .get("entries")
            .or_else(|| data.get("items"))
            .or_else(|| data.get("tasks"))
            .or_else(|| data.get("rows"))
            .or_else(|| data.get("entries"))
            .and_then(Value::as_array)
            .or_else(|| data.as_array());
        if let Some(arr) = arr {
            format!("{} 项", arr.len())
        } else if tool == "files.list" || tool == "files.search" {
            "空结果".to_string()
        } else if let Some(obj) = data.as_object() {
            format!("{} 个字段", obj.len())
        } else {
            json_preview_text(data, 80)
        }
    } else {
        String::new()
    };
    (summary, ok, err, data)
}

impl Omall {
    pub fn render_ai(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.ai_dock.is_some() {
            return self.render_ai_detached_placeholder(cx);
        }
        let prefs = cx.global::<Prefs>().clone();
        let configured = !prefs.ai.base_url.trim().is_empty() && !prefs.ai.model.trim().is_empty();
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
                AiPanelAction::ToggleTool(id) => {
                    if !this.ai.expanded_tools.remove(&id) {
                        this.ai.expanded_tools.insert(id);
                    }
                    cx.notify();
                }
                AiPanelAction::Regenerate => {
                    this.ai.regenerate(cx);
                    cx.notify();
                }
                AiPanelAction::ExportChat => {
                    this.export_ai_chat(window, cx);
                }
                AiPanelAction::OpenLink(url) => {
                    let _ = open_ai_link(&url);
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
                            .bg(theme::accent_soft())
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
        window.on_next_frame(|window, _| crate::window_frame::install(window));
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .placeholder(crate::i18n::t("输入消息，Enter 发送，Shift+Enter 换行"))
        });
        if !draft.is_empty() {
            input.update(cx, |state, cx| state.set_value(draft, window, cx));
        }
        let sub = cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, window, cx| match event {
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
            },
        );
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
            .pl(theme::space_md())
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
                            .text_size(theme::text_ui())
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
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .text_size(theme::text_meta())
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
            let max = self.scroll.max_offset().y.as_f32();
            let off = self.scroll.offset().y.as_f32();
            if near_scroll_bottom(max, off) {
                self.scroll.scroll_to_bottom();
            }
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
            AiPanelAction::ToggleTool(id) => shared_cmd.push(AiDockCommand::ToggleTool(id)),
            AiPanelAction::Regenerate => shared_cmd.push(AiDockCommand::Regenerate),
            AiPanelAction::ExportChat => shared_cmd.push(AiDockCommand::ExportChat),
            AiPanelAction::OpenLink(url) => {
                let _ = open_ai_link(&url);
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
