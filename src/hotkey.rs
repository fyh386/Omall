//! 系统级全局快捷键（参考 free-hotkey / global-hotkey 的 Windows 实现思路）：
//! 独立线程调用 `RegisterHotKey` 并跑消息循环，`WM_HOTKEY` 经事件队列交给主循环处理。

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

use crate::prefs::ShortcutPrefs;

const HOTKEY_ID_SCREENSHOT: i32 = 1;
const HOTKEY_ID_RECORDING: i32 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HotkeyEvent {
    Screenshot,
    Recording,
}

/// 配置快捷键被占用时的候选备选，尽量避开常见软件占用的组合。
const FALLBACK_SCREENSHOT: &[&str] = &["ctrl+alt+x", "ctrl+shift+x", "alt+shift+a", "ctrl+alt+f9"];
const FALLBACK_RECORDING: &[&str] = &[
    "ctrl+alt+f10",
    "ctrl+alt+c",
    "alt+shift+r",
    "ctrl+shift+f10",
];

#[derive(Clone, PartialEq, Eq, Debug)]
struct HotkeyConfig {
    screenshot: Vec<(u32, u32, String)>,
    recording: Vec<(u32, u32, String)>,
    screenshot_label: String,
    recording_label: String,
}

fn candidate_list(enabled: bool, primary: &str, fallbacks: &[&str]) -> Vec<(u32, u32, String)> {
    if !enabled {
        return Vec::new();
    }
    let mut out: Vec<(u32, u32, String)> = Vec::new();
    for raw in std::iter::once(primary).chain(fallbacks.iter().copied()) {
        if let Some((mods, vk)) = parse_shortcut(raw)
            && !out.iter().any(|(m, v, _)| *m == mods && *v == vk)
        {
            out.push((mods, vk, display_shortcut(raw)));
        }
    }
    out
}

fn events_queue() -> &'static Mutex<Vec<HotkeyEvent>> {
    static EVENTS: OnceLock<Mutex<Vec<HotkeyEvent>>> = OnceLock::new();
    EVENTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn status_slot() -> &'static Mutex<String> {
    static STATUS: OnceLock<Mutex<String>> = OnceLock::new();
    STATUS.get_or_init(|| Mutex::new(String::new()))
}

/// 最近一次注册结果（供设置页显示，例如“已应用：截图 Ctrl+Alt+A；录屏注册失败”）。
pub fn status() -> String {
    status_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn set_status(text: String) {
    *status_slot().lock().unwrap_or_else(|e| e.into_inner()) = text;
}

/// 全局快捷键服务：配置变化时重启注册线程，事件由主循环轮询。
pub struct HotkeyService {
    applied: Option<HotkeyConfig>,
    thread: Option<JoinHandle<()>>,
    thread_id: Arc<AtomicU32>,
    stop_requested: Arc<AtomicBool>,
}

impl HotkeyService {
    pub fn new() -> Self {
        Self {
            applied: None,
            thread: None,
            thread_id: Arc::new(AtomicU32::new(0)),
            stop_requested: Arc::new(AtomicBool::new(false)),
        }
    }

    /// 与当前生效配置比较；变化时重新注册，返回是否发生了变更。
    pub fn sync(&mut self, prefs: &ShortcutPrefs) -> bool {
        let config = HotkeyConfig {
            screenshot: candidate_list(
                prefs.screenshot_enabled,
                &prefs.screenshot_hotkey,
                FALLBACK_SCREENSHOT,
            ),
            recording: candidate_list(
                prefs.recording_enabled,
                &prefs.recording_hotkey,
                FALLBACK_RECORDING,
            ),
            screenshot_label: display_shortcut(&prefs.screenshot_hotkey),
            recording_label: display_shortcut(&prefs.recording_hotkey),
        };
        if self.applied.as_ref() == Some(&config) {
            return false;
        }
        self.stop();
        self.applied = Some(config.clone());
        let tid = Arc::new(AtomicU32::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        self.thread_id = tid.clone();
        self.stop_requested = stop.clone();
        let spawned = std::thread::Builder::new()
            .name("omall-hotkey".into())
            .spawn(move || run_hotkey_thread(config, tid, stop));
        match spawned {
            Ok(handle) => self.thread = Some(handle),
            Err(err) => {
                crate::logging::info(format!("启动全局快捷键线程失败：{err}"));
                set_status("全局快捷键启动失败".into());
            }
        }
        true
    }

    pub fn stop(&mut self) {
        self.stop_requested.store(true, Ordering::SeqCst);
        let tid = self.thread_id.swap(0, Ordering::SeqCst);
        if tid != 0 {
            #[cfg(windows)]
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                    tid,
                    windows_sys::Win32::UI::WindowsAndMessaging::WM_QUIT,
                    0,
                    0,
                );
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.applied = None;
    }

    pub fn poll(&mut self) -> Vec<HotkeyEvent> {
        std::mem::take(&mut *events_queue().lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Drop for HotkeyService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_hotkey_thread(
    config: HotkeyConfig,
    tid_slot: Arc<AtomicU32>,
    stop_requested: Arc<AtomicBool>,
) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, WM_HOTKEY, WM_QUIT,
        };
        // 先创建线程消息队列，保证后续 PostThreadMessageW(WM_QUIT) 不会丢失。
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            let _ = PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
        }
        let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        tid_slot.store(tid, Ordering::SeqCst);
        if stop_requested.load(Ordering::SeqCst) {
            tid_slot.store(0, Ordering::SeqCst);
            return;
        }
        let mut registered: Vec<i32> = Vec::new();
        let mut parts: Vec<String> = Vec::new();
        let register_action = |id: i32, candidates: &[(u32, u32, String)]| -> Option<String> {
            for (mods, vk, label) in candidates {
                let ok =
                    unsafe { RegisterHotKey(std::ptr::null_mut(), id, mods | MOD_NOREPEAT, *vk) }
                        != 0;
                if ok {
                    return Some(label.clone());
                }
            }
            None
        };
        match register_action(HOTKEY_ID_SCREENSHOT, &config.screenshot) {
            Some(label) => {
                registered.push(HOTKEY_ID_SCREENSHOT);
                if label.eq_ignore_ascii_case(&config.screenshot_label) {
                    parts.push(format!("截图 {label}"));
                } else {
                    parts.push(format!(
                        "截图 {} 被占用，改用 {label}",
                        config.screenshot_label
                    ));
                }
            }
            None => {
                if config.screenshot.is_empty() {
                    parts.push("截图快捷键未启用".into());
                } else {
                    parts.push(format!(
                        "截图 {} 注册失败（快捷键均被占用）",
                        config.screenshot_label
                    ));
                }
            }
        }
        match register_action(HOTKEY_ID_RECORDING, &config.recording) {
            Some(label) => {
                registered.push(HOTKEY_ID_RECORDING);
                if label.eq_ignore_ascii_case(&config.recording_label) {
                    parts.push(format!("录屏 {label}"));
                } else {
                    parts.push(format!(
                        "录屏 {} 被占用，改用 {label}",
                        config.recording_label
                    ));
                }
            }
            None => {
                if config.recording.is_empty() {
                    parts.push("录屏快捷键未启用".into());
                } else {
                    parts.push(format!(
                        "录屏 {} 注册失败（快捷键均被占用）",
                        config.recording_label
                    ));
                }
            }
        }
        let message = format!("全局快捷键：{}", parts.join("；"));
        crate::logging::info(message.clone());
        set_status(message);
        loop {
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            let ret = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
            if ret <= 0 {
                break;
            }
            if msg.message == WM_HOTKEY {
                let event = match msg.wParam as i32 {
                    HOTKEY_ID_SCREENSHOT => Some(HotkeyEvent::Screenshot),
                    HOTKEY_ID_RECORDING => Some(HotkeyEvent::Recording),
                    _ => None,
                };
                if let Some(event) = event {
                    events_queue()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(event);
                }
            }
            if msg.message == WM_QUIT {
                break;
            }
        }
        for id in registered {
            unsafe {
                UnregisterHotKey(std::ptr::null_mut(), id);
            }
        }
        tid_slot.store(0, Ordering::SeqCst);
    }
    #[cfg(not(windows))]
    {
        let _ = (config, tid_slot, stop_requested);
    }
}

fn key_code(key: &str) -> Option<u32> {
    let bytes = key.as_bytes();
    if bytes.len() == 1 {
        let c = bytes[0];
        if c.is_ascii_lowercase() {
            return Some(c.to_ascii_uppercase() as u32);
        }
        if c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    if let Some(num) = key.strip_prefix('f').and_then(|s| s.parse::<u32>().ok())
        && (1..=24).contains(&num)
    {
        return Some(0x6F + num);
    }
    match key {
        "space" => Some(0x20),
        "tab" => Some(0x09),
        "enter" | "return" => Some(0x0D),
        "insert" => Some(0x2D),
        "delete" => Some(0x2E),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" => Some(0x21),
        "pagedown" => Some(0x22),
        "printscreen" | "snapshot" => Some(0x2C),
        "pause" => Some(0x13),
        "up" => Some(0x26),
        "down" => Some(0x28),
        "left" => Some(0x25),
        "right" => Some(0x27),
        _ => None,
    }
}

/// 解析 "ctrl+alt+a" 形式的快捷键为 (RegisterHotKey 修饰键, 虚拟键码)；至少需要一个修饰键。
pub fn parse_shortcut(raw: &str) -> Option<(u32, u32)> {
    let mut mods = 0u32;
    let mut vk = None;
    for part in raw.split('+') {
        let key = part.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        match key.as_str() {
            "ctrl" | "control" => mods |= 0x0002,
            "alt" => mods |= 0x0001,
            "shift" => mods |= 0x0004,
            "win" | "super" | "meta" => mods |= 0x0008,
            other => {
                vk = Some(key_code(other)?);
            }
        }
    }
    let vk = vk?;
    if mods == 0 {
        return None;
    }
    Some((mods, vk))
}

/// 由按键事件拼出规范快捷键字符串；无修饰键、仅修饰键或未知按键返回 None。
pub fn shortcut_from_parts(
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
    key: &str,
) -> Option<String> {
    let key = key.trim().to_ascii_lowercase();
    if key.is_empty()
        || matches!(
            key.as_str(),
            "control"
                | "ctrl"
                | "alt"
                | "shift"
                | "platform"
                | "super"
                | "meta"
                | "win"
                | "function"
                | "fn"
                | "capslock"
                | "unknown"
        )
    {
        return None;
    }
    key_code(&key)?;
    if !(ctrl || alt || shift || win) {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    if ctrl {
        parts.push("ctrl");
    }
    if alt {
        parts.push("alt");
    }
    if shift {
        parts.push("shift");
    }
    if win {
        parts.push("win");
    }
    Some(format!("{}+{}", parts.join("+"), key))
}

/// 面向界面的显示形式，例如 "Ctrl+Alt+A"。
pub fn display_shortcut(raw: &str) -> String {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut win = false;
    let mut key = String::new();
    for part in raw.split('+') {
        let lower = part.trim().to_ascii_lowercase();
        match lower.as_str() {
            "" => {}
            "ctrl" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "win" | "super" | "meta" => win = true,
            other => key = other.to_string(),
        }
    }
    if key.is_empty() {
        return raw.to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    if ctrl {
        parts.push("Ctrl".into());
    }
    if alt {
        parts.push("Alt".into());
    }
    if shift {
        parts.push("Shift".into());
    }
    if win {
        parts.push("Win".into());
    }
    parts.push(if key.len() == 1 {
        key.to_ascii_uppercase()
    } else {
        key.to_uppercase()
    });
    parts.join("+")
}
