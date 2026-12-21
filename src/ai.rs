//! AI 对话后端：OpenAI 兼容 / Anthropic / Gemini 三种主流请求格式，
//! SSE 流式增量、取消与 Windows DPAPI 加密保存 API Key。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde_json::{Value, json};

use crate::prefs::{AiFormat, AiPrefs, Prefs};

const REQUEST_TIMEOUT_SECS: u64 = 120;
const CONNECT_TIMEOUT_SECS: u64 = 20;
const MAX_ERROR_BODY: usize = 4000;
const ANTHROPIC_MAX_TOKENS: u32 = 4096;
const ANTHROPIC_VERSION: &str = "2023-06-01";
const DEFAULT_AI_ERROR: &str = "AI 服务返回错误";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
}

pub enum AiEvent {
    Delta(String),
    Done,
    Error(String),
}

#[derive(Clone)]
pub struct AiConfig {
    pub format: AiFormat,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

impl AiConfig {
    pub fn from_prefs(prefs: &AiPrefs) -> Self {
        Self {
            format: prefs.format,
            base_url: prefs.base_url.trim().to_string(),
            model: prefs.model.trim().to_string(),
            api_key: load_api_key(),
        }
    }

    pub fn is_configured(&self) -> bool {
        !self.base_url.is_empty() && !self.model.is_empty()
    }
}

fn key_file() -> PathBuf {
    Prefs::dir().join("ai_key.dat")
}

pub fn load_api_key() -> String {
    let Ok(data) = std::fs::read(key_file()) else {
        return String::new();
    };
    unprotect(&data)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

pub fn save_api_key(key: &str) -> Result<(), String> {
    let file = key_file();
    if key.trim().is_empty() {
        let _ = std::fs::remove_file(file);
        return Ok(());
    }
    let protected = protect(key.trim().as_bytes())?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    }
    std::fs::write(file, protected).map_err(|e| format!("保存 API Key 失败：{e}"))
}

#[cfg(windows)]
fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Security::Cryptography::{
        CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB, CryptProtectData,
    };
    use windows_sys::Win32::Foundation::LocalFree;

    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        let ok = CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        );
        if ok == 0 {
            return Err(format!(
                "加密 API Key 失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        let bytes =
            std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as *mut core::ffi::c_void);
        Ok(bytes)
    }
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Security::Cryptography::{
        CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB, CryptUnprotectData,
    };
    use windows_sys::Win32::Foundation::LocalFree;

    unsafe {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        let ok = CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        );
        if ok == 0 {
            return Err(format!(
                "解密 API Key 失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        let bytes =
            std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as *mut core::ffi::c_void);
        Ok(bytes)
    }
}

fn endpoint(format: AiFormat, base: &str, model: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    match format {
        AiFormat::OpenAi => {
            if base.ends_with("/chat/completions") {
                base.to_string()
            } else {
                format!("{base}/chat/completions")
            }
        }
        AiFormat::Anthropic => {
            if base.ends_with("/messages") {
                base.to_string()
            } else if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            }
        }
        AiFormat::Gemini => {
            if base.contains(":streamGenerateContent") {
                base.to_string()
            } else {
                format!("{base}/models/{model}:streamGenerateContent?alt=sse")
            }
        }
    }
}

fn request_body(format: AiFormat, model: &str, messages: &[ChatMessage]) -> Value {
    match format {
        AiFormat::OpenAi => json!({
            "model": model,
            "stream": true,
            "messages": messages.iter().map(|m| json!({
                "role": match m.role { Role::User => "user", Role::Assistant => "assistant" },
                "content": m.content,
            })).collect::<Vec<_>>(),
        }),
        AiFormat::Anthropic => json!({
            "model": model,
            "max_tokens": ANTHROPIC_MAX_TOKENS,
            "stream": true,
            "messages": messages.iter().map(|m| json!({
                "role": match m.role { Role::User => "user", Role::Assistant => "assistant" },
                "content": m.content,
            })).collect::<Vec<_>>(),
        }),
        AiFormat::Gemini => json!({
            "contents": messages.iter().map(|m| json!({
                "role": match m.role { Role::User => "user", Role::Assistant => "model" },
                "parts": [{"text": m.content}],
            })).collect::<Vec<_>>(),
        }),
    }
}

pub fn start_chat(
    config: AiConfig,
    messages: Vec<ChatMessage>,
    tx: Sender<AiEvent>,
    cancel: Arc<AtomicBool>,
) {
    let err_tx = tx.clone();
    let spawned = std::thread::Builder::new()
        .name("omall-ai".into())
        .spawn(move || {
            let result = run_chat(&config, &messages, &tx, &cancel);
            if let Err(e) = result
                && !cancel.load(Ordering::Relaxed)
            {
                let _ = tx.send(AiEvent::Error(e));
            }
        });
    if let Err(e) = spawned {
        let _ = err_tx.send(AiEvent::Error(format!("启动 AI 请求线程失败：{e}")));
    }
}

fn run_chat(
    config: &AiConfig,
    messages: &[ChatMessage],
    tx: &Sender<AiEvent>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("创建 AI 运行时失败：{e}"))?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
            .read_timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .build()
            .map_err(|e| format!("创建网络客户端失败：{e}"))?;
        let url = endpoint(config.format, &config.base_url, &config.model);
        let body = request_body(config.format, &config.model, messages).to_string();
        crate::self_monitor::add_tx(body.len() as u64);
        let mut req = client
            .post(&url)
            .header(ACCEPT, "text/event-stream")
            .header(CONTENT_TYPE, "application/json")
            .body(body);
        let key = config.api_key.trim();
        req = match config.format {
            AiFormat::OpenAi => {
                if key.is_empty() {
                    req
                } else {
                    req.bearer_auth(key)
                }
            }
            AiFormat::Anthropic => {
                if key.is_empty() {
                    req
                } else {
                    req.header("x-api-key", key)
                }
                .header("anthropic-version", ANTHROPIC_VERSION)
            }
            AiFormat::Gemini => {
                if key.is_empty() {
                    req
                } else {
                    req.header("x-goog-api-key", key)
                }
            }
        };
        let resp = req
            .send()
            .await
            .map_err(|e| format!("请求 AI 服务失败：{e}"))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            crate::self_monitor::add_rx(text.len() as u64);
            let text: String = text.chars().take(MAX_ERROR_BODY).collect();
            return Err(format!("AI 服务返回 {status}：{text}"));
        }
        let is_sse = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("event-stream"));
        if !is_sse {
            let text = resp.text().await.unwrap_or_default();
            crate::self_monitor::add_rx(text.len() as u64);
            if text.trim_start().starts_with("data:") {
                for line in text.lines() {
                    if cancel.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    if let Some(stop) = handle_sse_line(line, config.format, tx)? {
                        if stop {
                            return Ok(());
                        }
                    }
                }
                if !cancel.load(Ordering::Relaxed) {
                    let _ = tx.send(AiEvent::Done);
                }
                return Ok(());
            }
            if let Some(content) = full_text(config.format, &text) {
                if !cancel.load(Ordering::Relaxed) && !content.is_empty() {
                    let _ = tx.send(AiEvent::Delta(content));
                }
                if !cancel.load(Ordering::Relaxed) {
                    let _ = tx.send(AiEvent::Done);
                }
                return Ok(());
            }
            return Err(format!("无法解析 AI 响应：{text}"));
        }

        let mut stream = resp.bytes_stream();
        // 按字节缓冲，确保跨 chunk 的多字节 UTF-8 在拼成完整行后再解码。
        let mut buffer: Vec<u8> = Vec::new();
        let mut stopped = false;
        while let Some(chunk) = stream.next().await {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let chunk = chunk.map_err(|e| format!("读取 AI 流失败：{e}"))?;
            crate::self_monitor::add_rx(chunk.len() as u64);
            buffer.extend_from_slice(&chunk);
            while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = buffer.drain(..=pos).collect();
                let line = decode_stream_line(&line_bytes);
                let line = line.trim_end_matches(['\r', '\n']);
                if handle_sse_line(line, config.format, tx)?.is_some() {
                    stopped = true;
                    break;
                }
            }
            if stopped {
                break;
            }
        }
        if !stopped && !buffer.is_empty() {
            let line = decode_stream_line(&buffer);
            let line = line.trim_end_matches(['\r', '\n']);
            stopped = handle_sse_line(line, config.format, tx)?.is_some();
        }
        if !stopped && !cancel.load(Ordering::Relaxed) {
            let _ = tx.send(AiEvent::Done);
        }
        Ok(())
    })
}

fn decode_stream_line(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => String::from_utf8_lossy(bytes).to_string(),
    }
}

/// 返回 Some(true) 表示流已结束（如 OpenAI 的 [DONE]）。
fn handle_sse_line(
    line: &str,
    format: AiFormat,
    tx: &Sender<AiEvent>,
) -> Result<Option<bool>, String> {
    let Some(data) = line.trim().strip_prefix("data:") else {
        return Ok(None);
    };
    let data = data.trim();
    if data.is_empty() {
        return Ok(None);
    }
    if data == "[DONE]" {
        let _ = tx.send(AiEvent::Done);
        return Ok(Some(true));
    }
    let Ok(value) = serde_json::from_str::<Value>(data) else {
        return Ok(None);
    };
    if value.get("type").and_then(Value::as_str) == Some("error")
        || value.get("error").is_some_and(|e| !e.is_null())
    {
        let msg = value
            .pointer("/error/message")
            .and_then(Value::as_str)
            .or_else(|| value.get("error").and_then(Value::as_str))
            .unwrap_or(DEFAULT_AI_ERROR);
        return Err(msg.to_string());
    }
    if let Some(text) = delta_text(format, &value)
        && !text.is_empty()
    {
        let _ = tx.send(AiEvent::Delta(text));
    }
    Ok(None)
}

fn delta_text(format: AiFormat, value: &Value) -> Option<String> {
    match format {
        AiFormat::OpenAi => value
            .pointer("/choices/0/delta/content")
            .and_then(Value::as_str)
            .map(str::to_string),
        AiFormat::Anthropic => value
            .pointer("/delta/text")
            .and_then(Value::as_str)
            .map(str::to_string),
        AiFormat::Gemini => value
            .pointer("/candidates/0/content/parts")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty()),
    }
}

fn full_text(format: AiFormat, body: &str) -> Option<String> {
    let value = serde_json::from_str::<Value>(body).ok()?;
    match format {
        AiFormat::OpenAi => value
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .map(str::to_string),
        AiFormat::Anthropic => {
            let parts = value.get("content")?.as_array()?;
            Some(
                parts
                    .iter()
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect::<String>(),
            )
        }
        AiFormat::Gemini => value
            .pointer("/candidates/0/content/parts")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect::<String>()
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_openai_anthropic_gemini_stream_deltas() {
        let openai = json!({"choices":[{"delta":{"content":"hello"}}]});
        assert_eq!(delta_text(AiFormat::OpenAi, &openai).as_deref(), Some("hello"));
        let anthropic =
            json!({"type":"content_block_delta","delta":{"type":"text_delta","text":"世界"}});
        assert_eq!(
            delta_text(AiFormat::Anthropic, &anthropic).as_deref(),
            Some("世界")
        );
        let gemini = json!({"candidates":[{"content":{"parts":[{"text":"a"},{"text":"b"}]}}]});
        assert_eq!(delta_text(AiFormat::Gemini, &gemini).as_deref(), Some("ab"));
    }

    #[test]
    fn parses_full_responses() {
        let openai = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
        assert_eq!(full_text(AiFormat::OpenAi, openai).as_deref(), Some("ok"));
        let anthropic = r#"{"content":[{"type":"text","text":"hi"}]}"#;
        assert_eq!(full_text(AiFormat::Anthropic, anthropic).as_deref(), Some("hi"));
        let gemini = r#"{"candidates":[{"content":{"parts":[{"text":"yo"}]}}]}"#;
        assert_eq!(full_text(AiFormat::Gemini, gemini).as_deref(), Some("yo"));
    }

    #[test]
    fn request_bodies_match_provider_shapes() {
        let msgs = vec![
            ChatMessage { role: Role::User, content: "hi".into() },
            ChatMessage { role: Role::Assistant, content: "yo".into() },
        ];
        let openai = request_body(AiFormat::OpenAi, "m", &msgs);
        assert_eq!(openai["messages"][0]["role"], "user");
        assert_eq!(openai["stream"], true);
        let anthropic = request_body(AiFormat::Anthropic, "m", &msgs);
        assert_eq!(anthropic["max_tokens"], 4096);
        assert_eq!(anthropic["messages"][1]["role"], "assistant");
        let gemini = request_body(AiFormat::Gemini, "m", &msgs);
        assert_eq!(gemini["contents"][1]["role"], "model");
        assert_eq!(gemini["contents"][1]["parts"][0]["text"], "yo");
    }

    #[test]
    fn endpoint_normalization() {
        assert_eq!(
            endpoint(AiFormat::OpenAi, "https://api.openai.com/v1/", "m"),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            endpoint(AiFormat::OpenAi, "https://api.deepseek.com/chat/completions", "m"),
            "https://api.deepseek.com/chat/completions"
        );
        assert_eq!(
            endpoint(AiFormat::Anthropic, "https://api.anthropic.com", "m"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            endpoint(
                AiFormat::Gemini,
                "https://generativelanguage.googleapis.com/v1beta",
                "gemini-2.0-flash"
            ),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:streamGenerateContent?alt=sse"
        );
    }

    #[test]
    fn streams_openai_sse_from_local_server() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::mpsc::channel;
        use std::sync::atomic::AtomicBool;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            let body = concat!(
                "HTTP/1.1 200 OK
",
                "Content-Type: text/event-stream
",
                "Connection: close
",
                "
",
                "data: {\"choices\":[{\"delta\":{\"content\":\"hello \"}}]}

",
                "data: {\"choices\":[{\"delta\":{\"content\":\"world\"}}]}

",
                "data: [DONE]

"
            );
            let _ = stream.write_all(body.as_bytes());
            let _ = stream.flush();
        });
        let config = AiConfig {
            format: AiFormat::OpenAi,
            base_url: format!("http://{addr}/v1"),
            model: "mock".into(),
            api_key: String::new(),
        };
        let messages = vec![ChatMessage {
            role: Role::User,
            content: "hi".into(),
        }];
        let (tx, rx) = channel();
        run_chat(&config, &messages, &tx, &AtomicBool::new(false)).unwrap();
        let mut text = String::new();
        loop {
            match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
                AiEvent::Delta(d) => text.push_str(&d),
                AiEvent::Done => break,
                AiEvent::Error(e) => panic!("unexpected error: {e}"),
            }
        }
        assert_eq!(text, "hello world");
        server.join().unwrap();
    }

    #[test]
    fn recognizes_openai_style_error_events() {
        use std::sync::mpsc::channel;
        let (tx, _rx) = channel();
        let err = handle_sse_line(
            r#"data: {"error":{"message":"额度不足","type":"insufficient_quota"}}"#,
            AiFormat::OpenAi,
            &tx,
        )
        .unwrap_err();
        assert_eq!(err, "额度不足");
        let (tx, _rx) = channel();
        let err = handle_sse_line(
            r#"data: {"type":"error","error":{"type":"overloaded_error","message":"繁忙"}}"#,
            AiFormat::Anthropic,
            &tx,
        )
        .unwrap_err();
        assert_eq!(err, "繁忙");
    }

    #[test]
    fn decodes_utf8_lines_with_lossy_fallback() {
        assert_eq!(decode_stream_line("中文行\r\n".as_bytes()), "中文行\r\n");
        let broken = [0xe4, 0xb8];
        assert!(!decode_stream_line(&broken).is_empty());
    }

    #[test]
    fn streams_utf8_split_across_chunks_without_trailing_newline() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::AtomicBool;
        use std::sync::mpsc::channel;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
            let line = "data: {\"choices\":[{\"delta\":{\"content\":\"中文测试\"}}]}\n";
            let bytes = line.as_bytes();
            let cut = line.find('中').unwrap() + 1;
            let _ = stream.write_all(&bytes[..cut]);
            let _ = stream.flush();
            std::thread::sleep(Duration::from_millis(30));
            let _ = stream.write_all(&bytes[cut..]);
            let _ = stream.flush();
        });
        let config = AiConfig {
            format: AiFormat::OpenAi,
            base_url: format!("http://{addr}/v1"),
            model: "mock".into(),
            api_key: String::new(),
        };
        let messages = vec![ChatMessage {
            role: Role::User,
            content: "hi".into(),
        }];
        let (tx, rx) = channel();
        run_chat(&config, &messages, &tx, &AtomicBool::new(false)).unwrap();
        let mut text = String::new();
        loop {
            match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
                AiEvent::Delta(d) => text.push_str(&d),
                AiEvent::Done => break,
                AiEvent::Error(e) => panic!("unexpected error: {e}"),
            }
        }
        assert_eq!(text, "中文测试");
        server.join().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip() {
        let secret = b"sk-test-123";
        let protected = protect(secret).unwrap();
        assert_ne!(protected, secret);
        assert_eq!(unprotect(&protected).unwrap(), secret);
    }
}
/// 设置页「测试连接」：发送极短的非流式请求验证地址、模型与 Key。
pub fn test_connection(config: AiConfig) -> Result<String, String> {
    if !config.is_configured() {
        return Err("请先填写服务地址与模型".into());
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("创建测试运行时失败：{e}"))?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| format!("创建网络客户端失败：{e}"))?;
        let base = config.base_url.trim().trim_end_matches('/');
        let model = config.model.trim();
        let url = match config.format {
            AiFormat::OpenAi => endpoint(config.format, base, model),
            AiFormat::Anthropic => endpoint(config.format, base, model),
            AiFormat::Gemini => {
                if base.contains(":generateContent") {
                    base.to_string()
                } else {
                    format!("{base}/models/{model}:generateContent")
                }
            }
        };
        let body = match config.format {
            AiFormat::OpenAi => json!({
                "model": model,
                "stream": false,
                "max_tokens": 8,
                "messages": [{"role": "user", "content": "ping"}],
            }),
            AiFormat::Anthropic => json!({
                "model": model,
                "stream": false,
                "max_tokens": 8,
                "messages": [{"role": "user", "content": "ping"}],
            }),
            AiFormat::Gemini => json!({
                "contents": [{"role": "user", "parts": [{"text": "ping"}]}],
                "generationConfig": {"maxOutputTokens": 8},
            }),
        };
        let body = body.to_string();
        crate::self_monitor::add_tx(body.len() as u64);
        let key = config.api_key.trim();
        let mut req = client
            .post(&url)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json")
            .body(body);
        req = match config.format {
            AiFormat::OpenAi => {
                if key.is_empty() {
                    req
                } else {
                    req.bearer_auth(key)
                }
            }
            AiFormat::Anthropic => {
                if key.is_empty() {
                    req
                } else {
                    req.header("x-api-key", key)
                }
                .header("anthropic-version", ANTHROPIC_VERSION)
            }
            AiFormat::Gemini => {
                if key.is_empty() {
                    req
                } else {
                    req.header("x-goog-api-key", key)
                }
            }
        };
        let resp = req
            .send()
            .await
            .map_err(|e| format!("连接 AI 服务失败：{e}"))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        crate::self_monitor::add_rx(text.len() as u64);
        if !status.is_success() {
            let detail: String = text.chars().take(MAX_ERROR_BODY).collect();
            return Err(format!("服务返回 {status}：{detail}"));
        }
        if serde_json::from_str::<Value>(&text).is_err() {
            let detail: String = text.chars().take(300).collect();
            return Err(format!("响应不是有效 JSON：{detail}"));
        }
        Ok(format!("{model} · 连接成功"))
    })
}
