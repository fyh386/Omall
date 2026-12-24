//! DeskDive MCP 客户端：通过 stdio 行分隔 JSON-RPC 启动 `deskdive mcp --headless`，
//! 把 DeskDive 的桌面观察/操作工具接入 omall AI 工具系统。

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai::ImageAttachment;
use crate::ai_tools::ToolConfig;

const MCP_PROTOCOL_VERSION: &str = "2025-06-18";
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
pub struct McpTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "inputSchema", default)]
    pub input_schema: Value,
}

#[derive(Clone, Debug)]
pub struct McpToolResult {
    pub is_error: bool,
    pub text: String,
    pub images: Vec<ImageAttachment>,
}

pub fn result_payload(result: &McpToolResult) -> Value {
    if result.is_error {
        let error = if result.text.trim().is_empty() {
            "DeskDive MCP 工具返回错误".to_string()
        } else {
            result.text.clone()
        };
        json!({"ok": false, "error": error})
    } else if let Ok(value) = serde_json::from_str::<Value>(&result.text) {
        json!({"ok": true, "data": value})
    } else if result.text.trim().is_empty() {
        json!({"ok": true, "data": {}})
    } else {
        json!({"ok": true, "data": {"text": result.text}})
    }
}

struct Client {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    next_id: u64,
    tools: Vec<McpTool>,
    signature: String,
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static CLIENT: LazyLock<Mutex<Option<Client>>> = LazyLock::new(|| Mutex::new(None));

fn find_in_path(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let with_ext = dir.join(format!("{exe}.exe"));
            if with_ext.is_file() {
                return Some(with_ext);
            }
        }
    }
    None
}

/// 在不启动进程的情况下探测 DeskDive 可执行文件位置。
fn resolve_program(cfg: &ToolConfig) -> Result<String, String> {
    let configured = cfg.deskdive_mcp.command.trim();
    if !configured.is_empty() {
        let path = PathBuf::from(configured);
        if path.is_absolute() || path.components().count() > 1 {
            if path.is_file() {
                return Ok(path.to_string_lossy().to_string());
            }
            return Err(format!("未检测到 DeskDive 可执行文件：{configured}"));
        }
        return find_in_path(configured)
            .map(|p| p.to_string_lossy().to_string())
            .ok_or_else(|| format!("未在 PATH 中检测到 DeskDive：{configured}"));
    }
    if let Some(dir) = std::env::var_os("DESKDIVE_BIN").filter(|v| !v.is_empty()) {
        let path = PathBuf::from(dir);
        if path.is_file() {
            return Ok(path.to_string_lossy().to_string());
        }
        return Err(format!("DESKDIVE_BIN 指向的文件不存在：{}", path.display()));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("DeskDive").join("bin").join("deskdive.exe"))
        .filter(|p| p.is_file())
    {
        return Ok(local.to_string_lossy().to_string());
    }
    find_in_path("deskdive")
        .map(|p| p.to_string_lossy().to_string())
        .ok_or_else(|| {
            "未检测到 DeskDive（已检查 PATH 与 %LOCALAPPDATA%\\DeskDive\\bin）".to_string()
        })
}

fn resolve_command(cfg: &ToolConfig) -> (String, Vec<String>) {
    let program = resolve_program(cfg).unwrap_or_else(|_| "deskdive".to_string());
    let args = if cfg.deskdive_mcp.args.is_empty() {
        vec!["mcp".to_string()]
    } else {
        cfg.deskdive_mcp.args.clone()
    };
    (program, args)
}

fn signature(cfg: &ToolConfig) -> String {
    let (program, args) = resolve_command(cfg);
    format!("{program}\u{1f}{args:?}")
}

impl Client {
    fn start(cfg: &ToolConfig) -> Result<Self, String> {
        let program = resolve_program(cfg)?;
        let (_, args) = resolve_command(cfg);
        let mut command = Command::new(&program);
        command
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("无法启动 DeskDive MCP（{program}）：{e}"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "无法打开 DeskDive MCP stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "无法打开 DeskDive MCP stdout".to_string())?;
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("omall-deskdive-mcp-reader".into())
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines() {
                    let Ok(line) = line else { break };
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    if let Ok(value) = serde_json::from_str::<Value>(line)
                        && tx.send(value).is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|e| format!("启动 DeskDive MCP 读取线程失败：{e}"))?;
        let mut client = Self {
            child,
            stdin,
            rx,
            next_id: 0,
            tools: Vec::new(),
            signature: signature(cfg),
        };
        let timeout = Duration::from_secs(cfg.deskdive_mcp.timeout_secs.clamp(5, 600));
        client.request(
            "initialize",
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "omall", "version": env!("CARGO_PKG_VERSION")},
            }),
            timeout,
        )?;
        client.notify("notifications/initialized", json!({}))?;
        let listed = client.request("tools/list", json!({}), timeout)?;
        let tools = listed
            .get("tools")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|item| serde_json::from_value::<McpTool>(item.clone()).ok())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        client.tools = tools;
        Ok(client)
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        let message = json!({"jsonrpc": "2.0", "method": method, "params": params});
        let line = serde_json::to_string(&message).map_err(|e| format!("构造 MCP 消息失败：{e}"))?;
        writeln!(self.stdin, "{line}").map_err(|e| format!("写入 DeskDive MCP 失败：{e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("刷新 DeskDive MCP 失败：{e}"))
    }

    fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        let message = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let line = serde_json::to_string(&message).map_err(|e| format!("构造 MCP 消息失败：{e}"))?;
        writeln!(self.stdin, "{line}").map_err(|e| format!("写入 DeskDive MCP 失败：{e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("刷新 DeskDive MCP 失败：{e}"))?;
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!("DeskDive MCP 请求超时：{method}"));
            }
            match self.rx.recv_timeout(remaining) {
                Ok(value) => {
                    if value.get("id").and_then(Value::as_u64) == Some(id) {
                        if let Some(error) = value.get("error") {
                            let text = error
                                .get("message")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .unwrap_or_else(|| error.to_string());
                            return Err(format!("DeskDive MCP 错误：{text}"));
                        }
                        return Ok(value.get("result").cloned().unwrap_or(Value::Null));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!("DeskDive MCP 请求超时：{method}"));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("DeskDive MCP 进程已退出".to_string());
                }
            }
        }
    }
}

fn with_client<T>(
    cfg: &ToolConfig,
    f: impl FnOnce(&mut Client) -> Result<T, String>,
) -> Result<T, String> {
    let mut guard = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    let want = signature(cfg);
    if guard
        .as_ref()
        .is_some_and(|client| client.signature != want)
    {
        *guard = None;
    }
    if guard.is_none() {
        *guard = Some(Client::start(cfg)?);
    }
    let result = match guard.as_mut() {
        Some(client) => f(client),
        None => Err("DeskDive MCP 客户端不可用".to_string()),
    };
    if result.is_err() {
        *guard = None;
    }
    result
}

/// 读取 DeskDive MCP 工具清单；未启用或启动失败时返回空列表。
pub fn list_tools(cfg: &ToolConfig) -> Vec<McpTool> {
    if !cfg.deskdive_mcp.enabled || resolve_program(cfg).is_err() {
        return Vec::new();
    }
    with_client(cfg, |client| Ok(client.tools.clone())).unwrap_or_default()
}

/// 调用一个 DeskDive MCP 工具。
pub fn call_tool(
    cfg: &ToolConfig,
    name: &str,
    arguments: &Value,
    timeout: Duration,
) -> Result<McpToolResult, String> {
    let result = with_client(cfg, |client| {
        client.request(
            "tools/call",
            json!({"name": name, "arguments": arguments}),
            timeout,
        )
    })?;
    parse_tool_result(&result)
}

fn parse_tool_result(result: &Value) -> Result<McpToolResult, String> {
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut texts = Vec::new();
    let mut images = Vec::new();
    if let Some(content) = result.get("content").and_then(Value::as_array) {
        for item in content {
            match item.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text) = item.get("text").and_then(Value::as_str) {
                        texts.push(text.to_string());
                    }
                }
                Some("image") => {
                    let mime = item
                        .get("mimeType")
                        .and_then(Value::as_str)
                        .unwrap_or("image/jpeg")
                        .to_string();
                    if let Some(data) = item.get("data").and_then(Value::as_str)
                        && data.len() <= MAX_IMAGE_BYTES
                    {
                        images.push(ImageAttachment {
                            mime_type: mime,
                            data: data.to_string(),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    if texts.is_empty()
        && let Some(structured) = result.get("structuredContent")
    {
        texts.push(structured.to_string());
    }
    Ok(McpToolResult {
        is_error,
        text: texts.join("\n"),
        images,
    })
}

/// 是否检测到可用的 DeskDive 可执行文件。
pub fn available(cfg: &ToolConfig) -> bool {
    cfg.deskdive_mcp.enabled && resolve_program(cfg).is_ok()
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else if ch != '\r' {
            out.push(ch);
        }
    }
    out
}

fn extract_task_reply(raw: &str) -> String {
    let clean = strip_ansi(raw);
    let lines: Vec<&str> = clean.lines().collect();
    let start = lines
        .iter()
        .rposition(|l| l.trim() == "运行中")
        .map(|i| i + 1)
        .unwrap_or(0);
    let end = lines
        .iter()
        .enumerate()
        .skip(start)
        .rev()
        .find(|(_, l)| l.trim() == "就绪")
        .map(|(i, _)| i)
        .unwrap_or(lines.len());
    let reply = lines[start..end].join("\n").trim().to_string();
    if reply.is_empty() {
        clean.trim().to_string()
    } else {
        reply
    }
}

/// 把一整句桌面任务交给 DeskDive 自己的 run 流程执行（由其负责观察、规划、输入与审批）。
pub fn run_task(cfg: &ToolConfig, task: &str) -> Result<McpToolResult, String> {
    if !cfg.deskdive_mcp.enabled {
        return Err("DeskDive 集成已在配置中关闭".into());
    }
    let task = task.trim();
    if task.is_empty() {
        return Err("缺少桌面任务描述".into());
    }
    let program = resolve_program(cfg)?;
    let timeout = Duration::from_secs(cfg.deskdive_mcp.task_timeout_secs.clamp(10, 900));
    let mut command = Command::new(&program);
    command
        .args(["run", "--text-only", "--prompt", task])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("启动 DeskDive 任务失败（{program}）：{e}"))?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_handle = stdout_pipe.map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = String::new();
            use std::io::Read;
            let _ = pipe.read_to_string(&mut buf);
            buf
        })
    });
    let err_handle = stderr_pipe.map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = String::new();
            use std::io::Read;
            let _ = pipe.read_to_string(&mut buf);
            buf
        })
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "DeskDive 任务超时（{} 秒）；可提高 ai_tools.json 中 deskdive_mcp.task_timeout_secs",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("等待 DeskDive 任务失败：{e}"));
            }
        }
    };
    let stdout = out_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr = err_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let reply = extract_task_reply(&stdout);
    if !status.success() {
        let detail = if !reply.is_empty() { reply } else { strip_ansi(&stderr).trim().to_string() };
        return Ok(McpToolResult {
            is_error: true,
            text: if detail.is_empty() {
                format!("DeskDive 任务退出码 {}", status.code().unwrap_or(-1))
            } else {
                format!("DeskDive 任务失败：{detail}")
            },
            images: Vec::new(),
        });
    }
    Ok(McpToolResult {
        is_error: false,
        text: reply,
        images: Vec::new(),
    })
}

/// 主动结束空闲的 MCP 子进程（下次调用会重新握手）；有请求执行中时不阻塞 UI。
pub fn shutdown() {
    if let Ok(mut guard) = CLIENT.try_lock() {
        *guard = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mcp_text_and_image_result() {
        let raw = json!({
            "content": [
                {"type": "text", "text": "{\"observation_id\":1}"},
                {"type": "image", "mimeType": "image/jpeg", "data": "aGVsbG8="}
            ],
            "isError": false
        });
        let result = parse_tool_result(&raw).unwrap();
        assert!(!result.is_error);
        assert_eq!(result.text, "{\"observation_id\":1}");
        assert_eq!(result.images.len(), 1);
        assert_eq!(result.images[0].mime_type, "image/jpeg");
        assert_eq!(result_payload(&result)["ok"], true);
        assert_eq!(result_payload(&result)["data"]["observation_id"], 1);
    }

    #[test]
    fn marks_mcp_error_results() {
        let raw = json!({
            "content": [{"type": "text", "text": "denied"}],
            "isError": true
        });
        let result = parse_tool_result(&raw).unwrap();
        assert!(result.is_error);
        assert_eq!(result_payload(&result)["ok"], false);
        assert_eq!(result_payload(&result)["error"], "denied");
    }

    #[test]
    fn extracts_deskdive_task_reply() {
        let raw = "Type a command, /resume or quit.\r\n就绪\r\n运行中\r\n已关闭 WorkBuddy\r\n  完成  \r\n就绪\r\n";
        assert_eq!(extract_task_reply(raw), "已关闭 WorkBuddy\n  完成");
    }

    #[test]
    fn missing_deskdive_is_not_spawned() {
        let cfg = ToolConfig {
            deskdive_mcp: super::super::ai_tools::DeskDiveMcpConfig {
                command: "Z:\\definitely-missing-deskdive.exe".to_string(),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(list_tools(&cfg).is_empty());
        assert!(call_tool(&cfg, "session_status", &json!({}), Duration::from_secs(1)).is_err());
    }

    #[test]
    #[ignore]
    fn live_deskdive_lists_tools() {
        let cfg = ToolConfig {
            deskdive_mcp: super::super::ai_tools::DeskDiveMcpConfig {
                args: vec!["mcp".to_string(), "--headless".to_string()],
                timeout_secs: 30,
                ..Default::default()
            },
            ..Default::default()
        };
        let tools = list_tools(&cfg);
        assert!(
            tools.iter().any(|t| t.name == "desktop_observe"),
            "DeskDive MCP 工具列表为空或缺少 desktop_observe：{tools:?}"
        );
        let status = call_tool(&cfg, "session_status", &json!({}), Duration::from_secs(30))
            .expect("调用 session_status 失败");
        assert!(!status.is_error, "session_status 返回错误：{}", status.text);
        let specs = crate::ai_tools::tool_specs(&cfg);
        assert!(
            specs.iter().any(|s| s.name == "deskdive.task"),
            "tool_specs 未包含 DeskDive task 工具"
        );
        assert!(
            !specs.iter().any(|s| s.name == "deskdive.desktop_observe"),
            "默认不应暴露底层 DeskDive MCP 工具"
        );
        let def = crate::ai_tools::find_tool_with_config("deskdive.task", &cfg)
            .expect("find_tool_with_config 未找到 DeskDive task 工具");
        assert_eq!(def.risk, crate::ai_tools::Risk::Write);
        shutdown();
    }
}
