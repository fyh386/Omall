use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path as FsPath, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex};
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
use url::Url;

/// 保留的最大消息条数（含界面展示与请求历史），超出时丢弃最旧消息。
const MAX_MESSAGES: usize = 200;

const AI_SYSTEM_PROMPT: &str = "你是 omall 桌面工具的 AI 助手。需要操作本机文件、下载、笔记、剪贴板、桌面整理、浏览器、系统清理、截图录屏、查看器或设置时，必须调用提供的工具，不要声称已经完成未执行的操作。工具调用需要用户授权；被拒绝或失败时请解释原因或给出替代方案。用户给出路径时尽量使用其原始绝对路径，不要擅自改写。\n\n需要操作真实桌面（关闭/移动/聚焦窗口、点击、输入、快捷键、拖动、滚动、打开应用等）时，只调用一次 deskdive.task，把用户目标完整、明确地写进 task 参数，由 DeskDive 自己的代理流程负责观察屏幕、规划、执行、审批和停止；不要再逐步调用底层 deskdive.desktop_observe/desktop_act 工具。deskdive.task 返回后，根据结果向用户汇报，不要声称未执行的操作已完成。";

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
    pub expanded_tools: HashSet<String>,
    queued_calls: VecDeque<ToolCall>,
    session_allowed: HashSet<String>,
    tool_rounds: u32,
    needs_continue: bool,
    pending: Option<Receiver<AiEvent>>,
    pending_mcp: Option<(ToolCall, Receiver<Result<crate::deskdive_mcp::McpToolResult, String>>)>,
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
            pending: None,
            pending_mcp: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_active(&self) -> bool {
        self.streaming || self.pending_tool.is_some() || self.pending_mcp.is_some()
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
        self.pending_mcp = None;
        self.expanded_tools.clear();
        self.queued_calls.clear();
        self.session_allowed.clear();
        self.tool_rounds = 0;
        self.needs_continue = false;
        self.error = None;
        self.notice = None;
        crate::deskdive_mcp::shutdown();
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
        if let Some((call, _)) = self.pending_mcp.take() {
            self.messages.push(ChatMessage::tool_result(
                &call,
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
        self.pending_mcp = None;
        self.expanded_tools.clear();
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

    fn start_deskdive_call(&mut self, call: ToolCall, args: Value) -> bool {
        let cfg = ai_tools::load_config();
        let is_task = call.name == "deskdive.task";
        let mcp_name = call
            .name
            .strip_prefix("deskdive.")
            .unwrap_or(&call.name)
            .to_string();
        let task = if is_task {
            let Some(task) = args
                .get("task")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
            else {
                self.push_tool_error(&call, "缺少 task 参数".into());
                return false;
            };
            Some(task)
        } else {
            None
        };
        let timeout = std::time::Duration::from_secs(cfg.deskdive_mcp.timeout_secs.clamp(5, 600));
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("omall-deskdive-mcp".into())
            .spawn(move || {
                let result = match task {
                    Some(task) => crate::deskdive_mcp::run_task(&cfg, &task),
                    None => crate::deskdive_mcp::call_tool(&cfg, &mcp_name, &args, timeout),
                };
                let _ = tx.send(result);
            });
        match spawned {
            Ok(_) => {
                self.pending_mcp = Some((call, rx));
                true
            }
            Err(e) => {
                self.push_tool_error(&call, format!("启动 DeskDive 调用失败：{e}"));
                false
            }
        }
    }

    fn push_deskdive_result(&mut self, call: &ToolCall, result: crate::deskdive_mcp::McpToolResult) {
        let payload = crate::deskdive_mcp::result_payload(&result);
        let text = serde_json::to_string(&payload).unwrap_or_else(|_| {
            json!({"ok": false, "error": "结果序列化失败"}).to_string()
        });
        let text: String = text.chars().take(120_000).collect();
        let images = if result.is_error {
            Vec::new()
        } else {
            result.images
        };
        let message = if images.is_empty() {
            ChatMessage::tool_result(call, text)
        } else {
            ChatMessage::tool_result_with_images(call, text, images)
        };
        self.messages.push(message);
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
        if let Some((call, rx)) = self.ai.pending_mcp.take() {
            match rx.try_recv() {
                Ok(Ok(result)) => {
                    self.ai.push_deskdive_result(&call, result);
                    changed = true;
                }
                Ok(Err(error)) => {
                    self.ai.push_tool_error(&call, error);
                    changed = true;
                }
                Err(TryRecvError::Empty) => {
                    self.ai.pending_mcp = Some((call, rx));
                }
                Err(TryRecvError::Disconnected) => {
                    self.ai.push_tool_error(&call, "DeskDive MCP 调用线程异常退出".into());
                    changed = true;
                }
            }
        }
        if !self.ai.streaming
            && self.ai.pending_tool.is_none()
            && self.ai.pending_mcp.is_none()
        {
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
        if self.ai.pending_mcp.is_some() {
            return false;
        }
        let mut changed = false;
        let cfg: ToolConfig = ai_tools::load_config();
        let always = ai_tools::load_always_allowed();
        while let Some(call) = self.ai.queued_calls.pop_front() {
            changed = true;
            let Some(def) = ai_tools::find_tool_with_config(&call.name, &cfg) else {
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
                if ai_tools::is_deskdive_mcp_tool(&call.name) {
                    if self.ai.start_deskdive_call(call, args) {
                        return true;
                    }
                    continue;
                }
                self.push_ai_tool_result(window, cx, &call, &args);
                continue;
            }
            self.ai.pending_tool = Some(PendingToolApproval {
                call,
                title: def.title.to_string(),
                description: def.description.to_string(),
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
                if ai_tools::is_deskdive_mcp_tool(&pending.call.name) {
                    self.ai.start_deskdive_call(pending.call.clone(), args);
                } else {
                    self.push_ai_tool_result(window, cx, &pending.call, &args);
                }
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
                    '。' | '，' | '、' | '；' | '：' | ',' | ';' | ':' | '.' | '!' | '?'
                        | ')' | '）' | ']' | '】' | '}' | '>' | '”' | '’'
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
                    .find(|&k| matches!(chars[k], '\n' | '\r' | '`' | '"' | '<' | '>' | '|' | '?' | '*'))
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
                        let label = candidate
                            .replace('[', "\\[")
                            .replace(']', "\\]");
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

fn tool_result_summary(tool: &str, result: Option<&ChatMessage>) -> (String, bool, Option<String>, Option<Value>) {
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

fn copy_chip(id: String, text: String, label: &'static str) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .h(px(22.))
        .px(px(7.))
        .flex()
        .items_center()
        .gap(px(4.))
        .rounded(px(5.))
        .cursor_pointer()
        .bg(theme::layer())
        .border_1()
        .border_color(theme::stroke().opacity(0.7))
        .text_size(px(10.5))
        .text_color(theme::ink2())
        .hover(|s| s.bg(theme::hover_strong()))
        .child(assets::icon(Icon::Copy, 10., theme::ink2()))
        .child(crate::i18n::t(label))
        .on_click(move |_ev: &ClickEvent, _window: &mut Window, _cx: &mut App| {
            let _ = crate::files::set_clipboard_text(&text);
        })
}

fn render_tool_file_rows(
    data: &Value,
    idp: &str,
    actions: &AiActionHandler,
    scale: f32,
) -> Vec<AnyElement> {
    let items: Vec<&Value> = data
        .get("entries")
        .or_else(|| data.get("items"))
        .or_else(|| data.get("tasks"))
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .or_else(|| data.as_array().map(|a| a.iter().collect()))
        .unwrap_or_default();
    let mut rows = Vec::new();
    for (idx, item) in items.iter().take(80).enumerate() {
        let path = item
            .get("path")
            .or_else(|| item.get("output_path"))
            .or_else(|| item.get("save_dir"))
            .or_else(|| item.get("original_path"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                FsPath::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path)
            });
        let is_dir = item.get("is_dir").and_then(Value::as_bool).unwrap_or(false);
        let size = item
            .get("size")
            .or_else(|| item.get("total"))
            .and_then(Value::as_u64);
        let extra = item
            .get("status")
            .or_else(|| item.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let handler = actions.clone();
        let path_owned = path.to_string();
        let can_open = !path.is_empty();
        let mut row = div()
            .id(SharedString::from(format!("{idp}-tf-{idx}")))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8. * scale))
            .px(px(8. * scale))
            .py(px(6. * scale))
            .rounded(px(7. * scale))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke().opacity(0.6))
            .when(can_open, |d| d.cursor_pointer().hover(|s| s.bg(theme::hover_strong())));
        if can_open {
            let path_for_click = path_owned.clone();
            row = row.on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                handler(AiPanelAction::OpenLink(path_for_click.clone()), window, cx);
            });
        }
        row = row
            .child(assets::icon(
                icon_for_path(name, is_dir),
                14. * scale,
                if is_dir { theme::accent() } else { theme::ink2() },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(11.5 * scale))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(name.to_string()),
                    )
                    .when(!path.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(10.2 * scale))
                                .text_color(theme::ink2())
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(path.to_string()),
                        )
                    }),
            );
        if let Some(size) = size {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.5 * scale))
                    .text_color(theme::ink2())
                    .child(crate::views::format_size(size.min(usize::MAX as u64) as usize)),
            );
        }
        if !extra.is_empty() {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.2 * scale))
                    .text_color(theme::accent())
                    .child(extra.to_string()),
            );
        }
        if can_open {
            row = row.child(copy_chip(format!("{idp}-tfc-{idx}"), path_owned, "复制路径"));
        }
        rows.push(row.into_any_element());
    }
    if items.len() > 80 {
        rows.push(
            div()
                .text_size(px(10.5 * scale))
                .text_color(theme::ink2())
                .child(format!("…… 其余 {} 项未显示", items.len() - 80))
                .into_any_element(),
        );
    }
    rows
}

fn render_tool_card(
    call: &ToolCall,
    result: Option<&ChatMessage>,
    expanded: bool,
    actions: &AiActionHandler,
    idp: &str,
    idx: usize,
    scale: f32,
) -> AnyElement {
    let ink = theme::ink();
    let muted = theme::ink2();
    let accent = theme::accent();
    let line = theme::stroke();
    let surface = theme::card();
    let canvas = theme::window_bg();
    let (summary, ok, err, data) = tool_result_summary(&call.name, result);
    let display_summary: String = summary.chars().take(80).collect();
    let status_color = if result.is_none() {
        accent
    } else if ok {
        theme::hex(0x1a7f37)
    } else {
        theme::danger()
    };
    let status_text = if result.is_none() {
        crate::i18n::t("执行中")
    } else if ok {
        crate::i18n::t("成功")
    } else {
        crate::i18n::t("失败")
    };
    let toggle_handler = actions.clone();
    let call_id = call.id.clone();
    let toggle_btn = div()
        .id(SharedString::from(format!("{idp}-tt-{idx}")))
        .h(px(24. * scale))
        .px(px(7. * scale))
        .flex()
        .items_center()
        .gap(px(4. * scale))
        .rounded(px(5. * scale))
        .cursor_pointer()
        .text_size(px(10.5 * scale))
        .text_color(muted)
        .hover(|s| s.bg(theme::hover_strong()))
        .child(assets::icon(
            if expanded { Icon::ChevronDown } else { Icon::ChevronRight },
            10.,
            muted,
        ))
        .child(crate::i18n::t(if expanded { "收起" } else { "展开" }))
        .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
            toggle_handler(AiPanelAction::ToggleTool(call_id.clone()), window, cx);
        });

    let args_text: String = call.arguments.chars().take(180).collect();
    let mut card = div()
        .w_full()
        .rounded(px(9. * scale))
        .border_1()
        .border_color(line.opacity(0.75))
        .bg(surface)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6. * scale))
                .px(px(9. * scale))
                .py(px(6. * scale))
                .bg(theme::panel_bg())
                .child(assets::icon(Icon::Chip, 12., muted))
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(11. * scale))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child(call.name.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px(px(5. * scale))
                        .h(px(17. * scale))
                        .flex()
                        .items_center()
                        .rounded(px(4. * scale))
                        .bg(status_color.opacity(0.12))
                        .text_size(px(10.))
                        .text_color(status_color)
                        .child(status_text),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(10.5 * scale))
                        .text_color(muted)
                        .child(if display_summary.is_empty() {
                            args_text.clone()
                        } else {
                            format!("{display_summary} · {args_text}")
                        }),
                )
                .child(toggle_btn),
        );
    if expanded {
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6. * scale))
            .p(px(8. * scale))
            .bg(canvas);
        if let Some(err) = &err {
            body = body.child(
                div()
                    .text_size(px(11. * scale))
                    .text_color(theme::danger())
                    .child(err.clone()),
            );
        }
        if let Some(data) = &data {
            let rows = if matches!(call.name.as_str(), "archive.diff" | "archive.hash") {
                Vec::new()
            } else {
                render_tool_file_rows(data, idp, actions, scale)
            };
            if !rows.is_empty() {
                body = body.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(4. * scale))
                        .children(rows),
                );
            } else if let Some(hits) = data.get("hits").and_then(Value::as_array) {
                for (hi, hit) in hits.iter().take(80).enumerate() {
                    let name = hit.get("name").and_then(Value::as_str).unwrap_or_default();
                    let line_no = hit
                        .get("line")
                        .and_then(Value::as_u64)
                        .map(|n| format!(":{n}"))
                        .unwrap_or_default();
                    let text = hit.get("text").and_then(Value::as_str).unwrap_or_default();
                    body = body.child(
                        div()
                            .id(SharedString::from(format!("{idp}-hit-{hi}")))
                            .w_full()
                            .flex()
                            .items_start()
                            .gap(px(6. * scale))
                            .px(px(7. * scale))
                            .py(px(5. * scale))
                            .rounded(px(6. * scale))
                            .bg(surface)
                            .border_1()
                            .border_color(theme::stroke().opacity(0.6))
                            .text_size(px(11. * scale))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(theme::FONT_MONO)
                                    .text_color(accent)
                                    .child(format!("{name}{line_no}")),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(ink)
                                    .child(text.to_string()),
                            ),
                    );
                }
                if hits.len() > 80 {
                    body = body.child(
                        div()
                            .text_size(px(10.5 * scale))
                            .text_color(muted)
                            .child(format!("…… 其余 {} 条命中未显示", hits.len() - 80)),
                    );
                }
            } else if call.name == "archive.hash" {
                if let Some(rows_arr) = data.get("rows").and_then(Value::as_array) {
                    for (ri, r) in rows_arr.iter().take(60).enumerate() {
                        let name = r.get("name").and_then(Value::as_str).unwrap_or_default();
                        let digest = r.get("digest").and_then(Value::as_str).unwrap_or_default();
                        body = body.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6. * scale))
                                .text_size(px(10.5 * scale))
                                .child(div().flex_1().min_w_0().text_color(ink).overflow_hidden().text_ellipsis().whitespace_nowrap().child(name.to_string()))
                                .child(copy_chip(format!("{idp}-th-{ri}"), digest.to_string(), "复制")),
                        );
                    }
                }
            } else if call.name == "archive.diff" {
                if let Some(entries) = data.get("entries").and_then(Value::as_array) {
                    for (di, ent) in entries.iter().enumerate() {
                        let name = ent.get("name").and_then(Value::as_str).unwrap_or_default();
                        let status = ent.get("status").and_then(Value::as_str).unwrap_or("");
                        let status_color = match status {
                            "added" => theme::hex(0x1a7f37),
                            "removed" => theme::danger(),
                            _ => theme::hex(0x9a6700),
                        };
                        body = body.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6. * scale))
                                .text_size(px(11. * scale))
                                .child(div().px(px(5.)).rounded(px(4.)).bg(status_color.opacity(0.12)).text_color(status_color).child(status.to_string()))
                                .child(div().flex_1().min_w_0().text_color(ink).overflow_hidden().text_ellipsis().whitespace_nowrap().child(name.to_string())),
                        );
                        if let Some(patch) = ent.get("patch").and_then(Value::as_str) {
                            let mut lines = Vec::new();
                            for line in patch.lines().take(120) {
                                let color = if line.starts_with('+') {
                                    theme::hex(0x1a7f37)
                                } else if line.starts_with('-') {
                                    theme::danger()
                                } else if line.starts_with('@') {
                                    accent
                                } else {
                                    muted
                                };
                                lines.push(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(10.2 * scale))
                                        .text_color(color)
                                        .whitespace_nowrap()
                                        .child(line.to_string())
                                        .into_any_element(),
                                );
                            }
                            body = body.child(
                                div()
                                    .id(SharedString::from(format!("{idp}-diff-{di}")))
                                    .w_full()
                                    .max_h(px(220. * scale))
                                    .overflow_y_scroll()
                                    .p(px(6. * scale))
                                    .rounded(px(6. * scale))
                                    .bg(theme::layer())
                                    .flex()
                                    .flex_col()
                                    .children(lines),
                            );
                        }
                    }
                }
            } else if let Some(obj) = data.as_object() {
                for (k, v) in obj.iter().take(40) {
                    let val = match v {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        Value::Bool(b) => b.to_string(),
                        other => json_preview_text(other, 160),
                    };
                    let val: String = val.chars().take(240).collect();
                    body = body.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8. * scale))
                            .text_size(px(11. * scale))
                            .child(div().w(px(110. * scale)).flex_shrink_0().text_color(muted).child(k.clone()))
                            .child(div().flex_1().min_w_0().text_color(ink).child(val)),
                    );
                }
            } else {
                body = body.child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(10.5 * scale))
                        .text_color(ink)
                        .child(serde_json::to_string_pretty(data).unwrap_or_else(|_| data.to_string())),
                );
            }
            let copy_text = serde_json::to_string_pretty(data).unwrap_or_else(|_| data.to_string());
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6. * scale))
                    .child(copy_chip(format!("{idp}-tjson-{idx}"), copy_text, "复制结果")),
            );
        }
        card = card.child(body);
    }
    card.into_any_element()
}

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
            format!("{idp}-export"),
            Icon::Save,
            "",
            AiPanelAction::ExportChat,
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
        let mut tool_cards: Vec<AnyElement> = Vec::new();
        for (j, call) in msg.tool_calls.iter().enumerate() {
            let result_msg = messages.iter().find(|m| {
                m.role == Role::Tool && m.tool_call_id.as_deref() == Some(call.id.as_str())
            });
            let expanded = source.expanded_tools().contains(&call.id);
            tool_cards.push(render_tool_card(
                call,
                result_msg,
                expanded,
                actions,
                idp,
                i * 100 + j,
                scale,
            ));
        }
        let content_body: AnyElement = if msg.content.is_empty() && !msg.tool_calls.is_empty() {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6. * scale))
                .children(tool_cards)
                .into_any_element()
        } else if msg.content.is_empty() {
            streaming_hint(if streaming { "正在生成" } else { "" })
        } else {
            let display_content = linkify_local_paths(&msg.content);
            let actions_regenerate = actions.clone();
            let msg_id = i;
            let raw_content = msg.content.clone();
            let is_last = i == last_index;
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(7. * scale))
                .child(
                    TextView::markdown(
                        SharedString::from(format!("{idp}-msg-{i}")),
                        SharedString::from(display_content),
                    )
                    .selectable(true)
                    .style(text_style.clone())
                    .text_size(px(ui))
                    .line_height(relative(1.72))
                    .text_color(ink)
                    .w_full()
                    .on_link_click(move |url, _event, _window, _cx| {
                        let _ = open_ai_link(url);
                    })
                    .image_source(|uri| {
                        let text = uri.to_string();
                        let maybe_path = if text.starts_with("file://") {
                            Url::parse(&text).ok().and_then(|u| u.to_file_path().ok())
                        } else {
                            let p = PathBuf::from(&text);
                            p.exists().then_some(p)
                        };
                        match maybe_path {
                            Some(path) if path.is_file() => ImageSource::from(path),
                            _ => ImageSource::from(uri.clone()),
                        }
                    })
                    .code_block_actions(|code_block, _window, _cx| {
                        let text = code_block.code().to_string();
                        let lang = code_block.lang().map(|s| s.to_string());
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(theme::ink2())
                                    .child(lang.unwrap_or_default()),
                            )
                            .child(
                                div()
                                    .id("ai-code-copy")
                                    .h(px(22.))
                                    .px(px(7.))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .bg(theme::layer())
                                    .border_1()
                                    .border_color(theme::stroke().opacity(0.7))
                                    .text_size(px(10.5))
                                    .text_color(theme::ink2())
                                    .hover(|s| s.bg(theme::hover_strong()))
                                    .child(assets::icon(Icon::Copy, 10., theme::ink2()))
                                    .child(crate::i18n::t("复制"))
                                    .on_click(move |_ev: &ClickEvent, _window: &mut Window, _cx: &mut App| {
                                        let _ = crate::files::set_clipboard_text(&text);
                                    }),
                            )
                    })
                    .table_actions(|table, _window, _cx| {
                        let markdown = table.markdown.clone();
                        div()
                            .id("ai-table-copy")
                            .h(px(22.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .bg(theme::layer())
                            .border_1()
                            .border_color(theme::stroke().opacity(0.7))
                            .text_size(px(10.5))
                            .text_color(theme::ink2())
                            .hover(|s| s.bg(theme::hover_strong()))
                            .child(assets::icon(Icon::Copy, 10., theme::ink2()))
                            .child(crate::i18n::t("复制表格"))
                            .on_click(move |_ev: &ClickEvent, _window: &mut Window, _cx: &mut App| {
                                let _ = crate::files::set_clipboard_text(&markdown);
                            })
                    }),
                )
                .when(streaming && is_last, |d| d.child(streaming_hint("生成中")))
                .when(!tool_cards.is_empty(), |d| {
                    d.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(6. * scale))
                            .children(tool_cards),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6. * scale))
                        .child(
                            div()
                                .id(SharedString::from(format!("{idp}-mc-{msg_id}")))
                                .h(px(24. * scale))
                                .px(px(7. * scale))
                                .flex()
                                .items_center()
                                .gap(px(4. * scale))
                                .rounded(px(5. * scale))
                                .cursor_pointer()
                                .text_size(px(10.5 * scale))
                                .text_color(muted)
                                .hover(|s| s.bg(theme::hover_strong()))
                                .child(assets::icon(Icon::Copy, 10., muted))
                                .child(crate::i18n::t("复制"))
                                .on_click(move |_ev: &ClickEvent, _window: &mut Window, _cx: &mut App| {
                                    let _ = crate::files::set_clipboard_text(&raw_content);
                                }),
                        )
                        .when(is_last && !streaming, |d| {
                            d.child(
                                div()
                                    .id(SharedString::from(format!("{idp}-regen-{msg_id}")))
                                    .h(px(24. * scale))
                                    .px(px(7. * scale))
                                    .flex()
                                    .items_center()
                                    .gap(px(4. * scale))
                                    .rounded(px(5. * scale))
                                    .cursor_pointer()
                                    .text_size(px(10.5 * scale))
                                    .text_color(muted)
                                    .hover(|s| s.bg(theme::hover_strong()))
                                    .child(assets::icon(Icon::Refresh, 10., muted))
                                    .child(crate::i18n::t("重新生成"))
                                    .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                                        actions_regenerate(AiPanelAction::Regenerate, window, cx);
                                    }),
                            )
                        }),
                )
                .into_any_element()
        };
        let content = content_body;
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
                    .child(crate::i18n::s(&pending.description)),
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

#[cfg(test)]
mod tests {
    use super::near_scroll_bottom;

    #[test]
    fn near_scroll_bottom_uses_negative_gpui_offset() {
        assert!(near_scroll_bottom(0.0, 0.0));
        assert!(near_scroll_bottom(900.0, -900.0));
        assert!(near_scroll_bottom(900.0, -860.0));
        assert!(!near_scroll_bottom(900.0, -700.0));
    }

    use super::{linkify_local_paths, should_report_worker_exit};

    #[test]
    fn terminal_event_with_disconnected_channel_is_not_worker_exit() {
        assert!(!should_report_worker_exit(true, true));
        assert!(!should_report_worker_exit(false, true));
        assert!(!should_report_worker_exit(false, false));
        assert!(should_report_worker_exit(true, false));
    }
    #[test]
    fn linkifies_existing_local_paths() {
        let dir = std::env::temp_dir().join("omall_ai_linkify_test");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("sample file.txt");
        let _ = std::fs::write(&file, "x");
        let path_text = file.to_string_lossy().to_string();
        let src = format!("请看文件 {path_text} 谢谢");
        let out = linkify_local_paths(&src);
        assert!(out.contains("file://"), "linkified output missing file url: {out}");
        assert!(out.contains("sample"));
        let cached = linkify_local_paths(&src);
        assert_eq!(out, cached);
        let _ = std::fs::remove_dir_all(&dir);
    }

}
