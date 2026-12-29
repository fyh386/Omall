//! 剪贴板历史与下载资源监听服务：参考 ClipboardX（MIT）的 Win32 序列号监听、
//! 写入抑制、隐私格式过滤与内容去重思路，按 omall 轻量实现。

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::prefs::Prefs;

/// 监听轮询间隔：读取剪贴板序号本身无锁且开销极低。
const POLL_MS: u64 = 300;
/// 序号变化后等待写入稳定再读取（合并 Excel/WPS 等程序的多步写入）。
const SETTLE_MS: u64 = 120;
/// 单条文本历史上限。
const MAX_TEXT_BYTES: usize = 256 * 1024;
/// 单张图片历史上限（PNG 字节）。
const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// 文件列表历史上限。
const MAX_FILES_PER_ITEM: usize = 100;
/// 已处理下载候选的记忆上限（避免同一内容反复弹窗）。
const HANDLED_DOWNLOAD_LIMIT: usize = 64;
/// 种子预览文件数上限（超过时退化为单卡片，不提供文件勾选）。
const MAX_TORRENT_PREVIEW_FILES: usize = 2000;
/// 可识别为下载资源的链接扩展名。
const DOWNLOADABLE_EXTENSIONS: &[&str] = &[
    "exe", "msi", "msix", "zip", "7z", "rar", "tar", "gz", "xz", "zst", "bz2", "tgz", "iso", "img",
    "apk", "dmg", "pkg", "deb", "rpm", "mp3", "flac", "wav", "m4a", "aac", "ogg", "mp4", "mkv",
    "avi", "mov", "wmv", "flv", "webm", "ts", "m3u8", "pdf", "doc", "docx", "xls", "xlsx", "ppt",
    "pptx", "epub", "torrent", "bin", "dat",
];

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum ClipKind {
    Text,
    Link,
    Image,
    Files,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ClipItem {
    pub hash: String,
    pub kind: ClipKind,
    pub preview: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub image_blob: Option<String>,
    pub bytes: u64,
    pub created_at: i64,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Clone, Debug)]
pub struct CandidateFile {
    pub index: usize,
    pub path: String,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct DownloadCandidate {
    pub key: String,
    pub kind: crate::download::TaskKind,
    pub source: String,
    pub name: String,
    pub ext: String,
    pub size: Option<u64>,
    pub files: Vec<CandidateFile>,
}

#[derive(Clone, Debug)]
pub enum ClipboardEvent {
    HistoryChanged,
    DownloadCandidate(DownloadCandidate),
}

#[derive(Default)]
struct Store {
    items: Vec<ClipItem>,
    handled_downloads: VecDeque<String>,
}

#[derive(Clone, Copy)]
struct ConfigSnapshot {
    history: bool,
    download: bool,
    capture_images: bool,
    capture_files: bool,
    filter_secrets: bool,
}

static HISTORY_ENABLED: AtomicBool = AtomicBool::new(false);
static DOWNLOAD_WATCH: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static CAPTURE_IMAGES: AtomicBool = AtomicBool::new(true);
static CAPTURE_FILES: AtomicBool = AtomicBool::new(true);
static FILTER_SECRETS: AtomicBool = AtomicBool::new(true);
static LIMIT: AtomicUsize = AtomicUsize::new(200);
static VERSION: AtomicU64 = AtomicU64::new(0);
static SELF_WRITE_SEQ: AtomicU32 = AtomicU32::new(0);
static THREAD_RUNNING: AtomicBool = AtomicBool::new(false);

fn store_state() -> &'static Mutex<Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(load_store()))
}

fn events_queue() -> &'static Mutex<Vec<ClipboardEvent>> {
    static EVENTS: OnceLock<Mutex<Vec<ClipboardEvent>>> = OnceLock::new();
    EVENTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn push_event(ev: ClipboardEvent) {
    lock(events_queue()).push(ev);
}

pub fn take_events() -> Vec<ClipboardEvent> {
    std::mem::take(&mut *lock(events_queue()))
}

pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

fn bump_version() {
    VERSION.fetch_add(1, Ordering::Relaxed);
}

fn snapshot_config() -> ConfigSnapshot {
    ConfigSnapshot {
        history: HISTORY_ENABLED.load(Ordering::Relaxed),
        download: DOWNLOAD_WATCH.load(Ordering::Relaxed),
        capture_images: CAPTURE_IMAGES.load(Ordering::Relaxed),
        capture_files: CAPTURE_FILES.load(Ordering::Relaxed),
        filter_secrets: FILTER_SECRETS.load(Ordering::Relaxed),
    }
}

/// 同步偏好配置并确保监听线程按需启动；功能全关时线程自行退出。
pub fn apply_prefs(prefs: &Prefs) {
    let history = prefs.layout.clipboard.enabled;
    let download = prefs.layout.download.enabled && prefs.download_watch_clipboard;
    HISTORY_ENABLED.store(history, Ordering::Relaxed);
    DOWNLOAD_WATCH.store(download, Ordering::Relaxed);
    CAPTURE_IMAGES.store(prefs.clipboard_capture_images, Ordering::Relaxed);
    CAPTURE_FILES.store(prefs.clipboard_capture_files, Ordering::Relaxed);
    FILTER_SECRETS.store(prefs.clipboard_filter_secrets, Ordering::Relaxed);
    let limit = prefs.clipboard_history_limit.clamp(20, 2000);
    let old_limit = LIMIT.swap(limit, Ordering::Relaxed);
    if history && old_limit != limit {
        let store = store_state();
        let mut guard = lock(store);
        let removed = enforce_limit(&mut guard, limit);
        if !removed.is_empty() {
            let items = guard.items.clone();
            drop(guard);
            for it in removed {
                remove_blob_if_needed(&it);
            }
            save_store(&items);
            bump_version();
            push_event(ClipboardEvent::HistoryChanged);
        }
    }
    if history || download {
        ensure_thread();
    }
}

fn ensure_thread() {
    if THREAD_RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("omall-clipboard-watch".into())
        .spawn(|| {
            monitor_loop();
            THREAD_RUNNING.store(false, Ordering::SeqCst);
            // 覆盖退出瞬间被重新开启的竞争窗口。
            let cfg = snapshot_config();
            if cfg.history || cfg.download {
                ensure_thread();
            }
        });
    if spawned.is_err() {
        THREAD_RUNNING.store(false, Ordering::SeqCst);
    }
}

fn monitor_loop() {
    let mut last_seq = clipboard_sequence();
    loop {
        let cfg = snapshot_config();
        if !cfg.history && !cfg.download {
            break;
        }
        std::thread::sleep(Duration::from_millis(POLL_MS));
        let seq = clipboard_sequence();
        if seq == 0 || seq == last_seq {
            continue;
        }
        // 等待突发写入稳定；期间再次变化则交由下一轮处理最新序号。
        std::thread::sleep(Duration::from_millis(SETTLE_MS));
        let settled = clipboard_sequence();
        if settled != seq {
            last_seq = settled;
            continue;
        }
        last_seq = seq;
        if seq == SELF_WRITE_SEQ.load(Ordering::Relaxed) {
            continue;
        }
        if clipboard_is_private() {
            continue;
        }
        let cfg = snapshot_config();
        let payload = read_payload();
        match payload {
            Some(Payload::Text(text)) => {
                if cfg.history && !PAUSED.load(Ordering::Relaxed) {
                    capture_text(&text, cfg.filter_secrets);
                }
                if cfg.download
                    && let Some(candidate) = detect_text_candidate(&text)
                {
                    emit_download_candidate(candidate);
                }
            }
            Some(Payload::Image(png)) => {
                if cfg.history && !PAUSED.load(Ordering::Relaxed) && cfg.capture_images {
                    capture_image(png);
                }
            }
            Some(Payload::Files(paths)) => {
                if cfg.history && !PAUSED.load(Ordering::Relaxed) && cfg.capture_files {
                    capture_files(paths.clone());
                }
                if cfg.download
                    && let Some(candidate) = detect_files_candidate(&paths)
                {
                    emit_download_candidate(candidate);
                }
            }
            None => {}
        }
    }
}

fn emit_download_candidate(candidate: DownloadCandidate) {
    let store = store_state();
    let mut guard = lock(store);
    let key = candidate.key.clone();
    if guard.handled_downloads.iter().any(|k| k == &key) {
        return;
    }
    guard.handled_downloads.push_back(key);
    while guard.handled_downloads.len() > HANDLED_DOWNLOAD_LIMIT {
        guard.handled_downloads.pop_front();
    }
    drop(guard);
    push_event(ClipboardEvent::DownloadCandidate(candidate));
}

enum Payload {
    Text(String),
    Image(Vec<u8>),
    Files(Vec<PathBuf>),
}

fn read_payload() -> Option<Payload> {
    if crate::files::clipboard_has_files()
        && let Ok(Some(files)) = crate::files::clipboard_files()
        && !files.paths.is_empty()
    {
        return Some(Payload::Files(files.paths));
    }
    match crate::files::clipboard_image_png() {
        Ok(Some(png)) if !png.is_empty() => return Some(Payload::Image(png)),
        _ => {}
    }
    match crate::files::clipboard_text() {
        Ok(Some(text)) if !text.is_empty() => Some(Payload::Text(text)),
        _ => None,
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn hash_key(kind: ClipKind, data: &[u8]) -> String {
    format!("{:016x}{:016x}", kind as u8, fnv1a64(data))
}

fn single_line_preview(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut last_space = false;
    for ch in text.trim().chars() {
        let c = if ch.is_control() || ch.is_whitespace() {
            ' '
        } else {
            ch
        };
        if c == ' ' {
            if last_space || out.is_empty() {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        out.push(c);
        if out.chars().count() >= max_chars {
            out.push('…');
            break;
        }
    }
    out
}

fn is_single_url(text: &str) -> bool {
    let t = text.trim();
    if t.chars().any(char::is_whitespace) {
        return false;
    }
    extract_url(t).is_some_and(|u| u == t)
}

/// 高置信度密钥文本过滤（参考 ClipboardX 的敏感内容判定，保持保守避免误伤普通文本）。
fn looks_like_secret(text: &str) -> bool {
    if text.contains("PRIVATE KEY-----") {
        return true;
    }
    let token_like = |tok: &str| {
        tok.len() >= 16
            && tok
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    };
    for token in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | ',' | ';' | '(' | ')' | '<' | '>' | '[' | ']'
            )
    }) {
        if !token_like(token) {
            continue;
        }
        let prefixes = [
            "ghp_",
            "gho_",
            "ghu_",
            "ghs_",
            "ghr_",
            "github_pat_",
            "sk-ant-",
            "sk-proj-",
            "sk-",
            "xoxb-",
            "xoxp-",
            "xoxa-",
            "xoxr-",
            "AIza",
        ];
        for p in prefixes {
            if token.starts_with(p) && token.len() >= p.len() + 12 {
                return true;
            }
        }
        if (token.starts_with("AKIA") || token.starts_with("ASIA"))
            && token.len() == 20
            && token
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            return true;
        }
    }
    let parts: Vec<&str> = text.trim().split('.').collect();
    parts.len() == 3
        && parts[0].starts_with("eyJ")
        && parts[0].len() >= 12
        && parts[1].len() >= 12
        && parts[2].len() >= 12
        && parts.iter().all(|p| {
            p.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
}

fn upsert_item(item: ClipItem) {
    let store = store_state();
    let mut guard = lock(store);
    let pinned = guard
        .items
        .iter()
        .find(|it| it.hash == item.hash && it.kind == item.kind)
        .map(|it| it.pinned)
        .unwrap_or(false);
    guard
        .items
        .retain(|it| !(it.hash == item.hash && it.kind == item.kind));
    let mut item = item;
    item.pinned = pinned;
    guard.items.insert(0, item);
    let limit = LIMIT.load(Ordering::Relaxed);
    let evicted = enforce_limit(&mut guard, limit);
    let items = guard.items.clone();
    drop(guard);
    for removed in evicted {
        remove_blob_if_needed(&removed);
    }
    save_store(&items);
    bump_version();
    push_event(ClipboardEvent::HistoryChanged);
}

fn capture_text(text: &str, filter_secrets: bool) {
    if text.len() > MAX_TEXT_BYTES {
        return;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    if filter_secrets && looks_like_secret(trimmed) {
        return;
    }
    let kind = if is_single_url(trimmed) {
        ClipKind::Link
    } else {
        ClipKind::Text
    };
    let item = ClipItem {
        hash: hash_key(kind, text.as_bytes()),
        kind,
        preview: single_line_preview(text, 160),
        text: Some(text.to_string()),
        files: Vec::new(),
        image_blob: None,
        bytes: text.len() as u64,
        created_at: now_unix(),
        pinned: false,
    };
    upsert_item(item);
}

fn png_dimensions(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
    Some((w, h))
}

fn capture_image(png: Vec<u8>) {
    if png.is_empty() || png.len() > MAX_IMAGE_BYTES {
        return;
    }
    let hash = hash_key(ClipKind::Image, &png);
    let blob_name = format!("{hash}.png");
    let blobs = blobs_dir();
    if fs::create_dir_all(&blobs).is_err() {
        return;
    }
    let blob_path = blobs.join(&blob_name);
    if !blob_path.is_file() {
        let Ok(protected) = crate::dpapi::protect(&png) else {
            return;
        };
        if fs::write(&blob_path, &protected).is_err() {
            return;
        }
    }
    let preview = match png_dimensions(&png) {
        Some((w, h)) => format!("图片 {w}×{h}"),
        None => "图片".to_string(),
    };
    let item = ClipItem {
        hash,
        kind: ClipKind::Image,
        preview,
        text: None,
        files: Vec::new(),
        image_blob: Some(blob_name),
        bytes: png.len() as u64,
        created_at: now_unix(),
        pinned: false,
    };
    upsert_item(item);
}

fn capture_files(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let list: Vec<String> = paths
        .iter()
        .take(MAX_FILES_PER_ITEM)
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    let key_data = list.join("\n").to_lowercase();
    let first_name = paths
        .first()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "文件".into());
    let preview = if list.len() > 1 {
        format!("{first_name} 等 {} 项", list.len())
    } else {
        first_name
    };
    if preview.trim().is_empty() {
        return;
    }
    let total_bytes: u64 = paths
        .iter()
        .take(MAX_FILES_PER_ITEM)
        .filter_map(|p| fs::metadata(p).ok())
        .map(|m| m.len())
        .sum();
    let item = ClipItem {
        hash: hash_key(ClipKind::Files, key_data.as_bytes()),
        kind: ClipKind::Files,
        preview,
        text: None,
        files: list,
        image_blob: None,
        bytes: total_bytes,
        created_at: now_unix(),
        pinned: false,
    };
    upsert_item(item);
}

/// 淘汰超出上限的最旧非置顶项，返回被淘汰项列表。
fn enforce_limit(store: &mut Store, limit: usize) -> Vec<ClipItem> {
    let mut removed = Vec::new();
    while store.items.len() > limit {
        let Some(pos) = store.items.iter().rposition(|it| !it.pinned) else {
            break;
        };
        removed.push(store.items.remove(pos));
    }
    removed
}

fn store_dir() -> PathBuf {
    Prefs::dir().join("clipboard")
}

fn history_file() -> PathBuf {
    store_dir().join("history.json")
}

fn blobs_dir() -> PathBuf {
    store_dir().join("blobs")
}

fn load_store() -> Store {
    let Ok(bytes) = fs::read(history_file()) else {
        return Store::default();
    };
    // 新格式为 DPAPI 密文；兼容旧版明文 JSON，下次保存时自动转为密文。
    let text = match crate::dpapi::unprotect(&bytes) {
        Ok(plain) => String::from_utf8_lossy(&plain).into_owned(),
        Err(_) => String::from_utf8_lossy(&bytes).into_owned(),
    };
    let items: Vec<ClipItem> = serde_json::from_str(&text).unwrap_or_default();
    let blobs = blobs_dir();
    let items: Vec<ClipItem> = items
        .into_iter()
        .filter(|it| {
            it.kind != ClipKind::Image
                || it
                    .image_blob
                    .as_ref()
                    .is_some_and(|b| blobs.join(b).is_file())
        })
        .collect();
    Store {
        items,
        handled_downloads: VecDeque::new(),
    }
}

fn save_store(items: &[ClipItem]) {
    let dir = store_dir();
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let Ok(text) = serde_json::to_string_pretty(items) else {
        return;
    };
    let Ok(protected) = crate::dpapi::protect(text.as_bytes()) else {
        return;
    };
    let file = history_file();
    let tmp = file.with_extension("json.tmp");
    if fs::write(&tmp, protected).is_ok() && fs::rename(&tmp, &file).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn remove_blob_if_needed(item: &ClipItem) {
    if let Some(blob) = &item.image_blob {
        let _ = fs::remove_file(blobs_dir().join(blob));
    }
}

/// 历史快照：置顶在前、其余按时间倒序。
pub fn history_snapshot() -> (u64, Vec<ClipItem>) {
    let store = store_state();
    let guard = lock(store);
    let mut items = guard.items.clone();
    drop(guard);
    items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.created_at.cmp(&a.created_at))
    });
    (version(), items)
}

pub fn is_paused() -> bool {
    PAUSED.load(Ordering::Relaxed)
}

pub fn set_paused(paused: bool) {
    PAUSED.store(paused, Ordering::Relaxed);
}

pub fn set_pinned(hash: &str, kind: ClipKind, pinned: bool) {
    let store = store_state();
    let mut guard = lock(store);
    if let Some(it) = guard
        .items
        .iter_mut()
        .find(|it| it.hash == hash && it.kind == kind)
    {
        it.pinned = pinned;
        let items = guard.items.clone();
        drop(guard);
        save_store(&items);
        bump_version();
        push_event(ClipboardEvent::HistoryChanged);
    }
}

pub fn remove_item(hash: &str, kind: ClipKind) {
    let store = store_state();
    let mut guard = lock(store);
    if let Some(pos) = guard
        .items
        .iter()
        .position(|it| it.hash == hash && it.kind == kind)
    {
        let removed = guard.items.remove(pos);
        let items = guard.items.clone();
        drop(guard);
        remove_blob_if_needed(&removed);
        save_store(&items);
        bump_version();
        push_event(ClipboardEvent::HistoryChanged);
    }
}

pub fn clear_all() {
    let store = store_state();
    let mut guard = lock(store);
    let removed: Vec<ClipItem> = std::mem::take(&mut guard.items);
    drop(guard);
    for it in removed {
        remove_blob_if_needed(&it);
    }
    save_store(&[]);
    bump_version();
    push_event(ClipboardEvent::HistoryChanged);
}

pub fn image_bytes(blob: &str) -> Option<Vec<u8>> {
    let bytes = fs::read(blobs_dir().join(blob)).ok()?;
    Some(crate::dpapi::unprotect(&bytes).unwrap_or(bytes))
}

/// 把历史条目写回系统剪贴板（写入会被自动标记为自写，不重复入历史）。
pub fn copy_item_to_clipboard(item: &ClipItem) -> Result<(), String> {
    match item.kind {
        ClipKind::Text | ClipKind::Link => {
            let text = item.text.as_deref().unwrap_or("");
            crate::files::set_clipboard_text(text)
        }
        ClipKind::Files => {
            let paths: Vec<PathBuf> = item.files.iter().map(PathBuf::from).collect();
            crate::files::set_clipboard_files(&paths, false)
        }
        ClipKind::Image => {
            let blob = item
                .image_blob
                .as_deref()
                .ok_or_else(|| "图片数据缺失".to_string())?;
            let bytes = image_bytes(blob).ok_or_else(|| "图片数据缺失".to_string())?;
            crate::files::set_clipboard_image_png(&bytes)
        }
    }
}

/// 按 hash/kind 查找历史条目并写回系统剪贴板（避免 UI 每帧复制整条历史数据）。
pub fn copy_hash_to_clipboard(hash: &str, kind: ClipKind) -> Result<(), String> {
    let guard = lock(store_state());
    let Some(item) = guard
        .items
        .iter()
        .find(|it| it.hash == hash && it.kind == kind)
    else {
        return Err("剪贴板条目不存在".into());
    };
    copy_item_to_clipboard(item)
}

/// 标记 omall 自己刚写入剪贴板的序号，监听线程会跳过该次变化。
pub fn note_self_write() {
    let seq = clipboard_sequence();
    if seq != 0 {
        SELF_WRITE_SEQ.store(seq, Ordering::Relaxed);
    }
}

fn clipboard_sequence() -> u32 {
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

fn registered_format(name: &str) -> u32 {
    use windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW;
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
}

fn read_format_dword(fmt: u32) -> Option<u32> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let mut out = None;
        let handle = GetClipboardData(fmt);
        if !handle.is_null() && GlobalSize(handle) >= 4 {
            let p = GlobalLock(handle) as *const u32;
            if !p.is_null() {
                out = Some(std::ptr::read_unaligned(p));
                let _ = GlobalUnlock(handle);
            }
        }
        CloseClipboard();
        out
    }
}

/// 遵循 Windows 隐私约定：密码管理器等写入的排除格式不进入历史，也不触发下载监听。
fn clipboard_is_private() -> bool {
    use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
    let exclude = registered_format("ExcludeClipboardContentFromMonitorProcessing");
    let ignore = registered_format("Clipboard Viewer Ignore");
    let can_include = registered_format("CanIncludeInClipboardHistory");
    unsafe {
        if (exclude != 0 && IsClipboardFormatAvailable(exclude) != 0)
            || (ignore != 0 && IsClipboardFormatAvailable(ignore) != 0)
        {
            return true;
        }
        if can_include != 0
            && IsClipboardFormatAvailable(can_include) != 0
            && let Some(v) = read_format_dword(can_include)
            && v == 0
        {
            return true;
        }
    }
    false
}

/// 从任意文本中提取第一个 http(s) 链接（去掉首尾常见标点）。
fn extract_url(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut start = None;
    for scheme in ["https://", "http://"] {
        if let Some(pos) = lower.find(scheme)
            && start.is_none_or(|s| pos < s)
        {
            start = Some(pos);
        }
    }
    let start = start?;
    let rest = &text[start..];
    let mut end = rest.len();
    for (i, ch) in rest.char_indices() {
        if ch.is_whitespace() || matches!(ch, '"' | '\'' | '<' | '>' | '`') {
            end = i;
            break;
        }
    }
    let mut url = rest[..end].trim_end_matches([
        '.', ',', ';', '!', '?', ')', ']', '}', '）', '】', '」', '”', '。', '，', '；', '！',
        '？', '、',
    ]);
    while url.ends_with(')') && !url.contains('(') {
        url = &url[..url.len() - 1];
    }
    if url.len() <= "https://".len() {
        return None;
    }
    Some(url.to_string())
}

fn is_downloadable_url(url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let path = parsed.path().to_ascii_lowercase();
    if path.ends_with(".m3u8") || path.contains(".m3u8") {
        return true;
    }
    let Some(name) = path.rsplit('/').next() else {
        return false;
    };
    let Some(ext) = name.rsplit_once('.').map(|(_, e)| e) else {
        return false;
    };
    DOWNLOADABLE_EXTENSIONS.contains(&ext)
}

fn ext_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default()
}

fn detect_text_candidate(text: &str) -> Option<DownloadCandidate> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let slice: &str = if trimmed.len() > 16 * 1024 {
        let mut end = 16 * 1024;
        while end > 0 && !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        &trimmed[..end]
    } else {
        trimmed
    };
    let source = if let Some(pos) = slice.find("magnet:") {
        let rest = &slice[pos..];
        let magnet = rest
            .split_whitespace()
            .next()
            .unwrap_or(rest)
            .trim_end_matches(['。', '，', '；', '、', '）', '】'])
            .to_string();
        if magnet.contains("xt=") {
            magnet
        } else {
            return None;
        }
    } else {
        let url = extract_url(slice)?;
        if !is_downloadable_url(&url) {
            return None;
        }
        url
    };
    let (kind, name, _) = crate::download::classify_source(&source).ok()?;
    let ext = match kind {
        crate::download::TaskKind::Magnet => "magnet".to_string(),
        crate::download::TaskKind::M3u8 => "m3u8".to_string(),
        _ => ext_of(&name),
    };
    let key = format!("{:016x}", fnv1a64(format!("{kind:?}:{source}").as_bytes()));
    Some(DownloadCandidate {
        key,
        kind,
        source,
        name,
        ext,
        size: None,
        files: Vec::new(),
    })
}

struct TorrentPreview {
    name: Option<String>,
    files: Vec<CandidateFile>,
    total_size: u64,
}

fn parse_torrent_preview(path: &Path) -> Option<TorrentPreview> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() > 32 * 1024 * 1024 {
        return None;
    }
    let meta = librqbit::torrent_from_bytes(&bytes).ok()?;
    let name = meta
        .info
        .data
        .name
        .as_ref()
        .map(|b| crate::encoding::decode_filename(b.0))
        .filter(|s| !s.trim().is_empty());
    let mut files = Vec::new();
    let mut total = 0u64;
    if let Some(list) = &meta.info.data.files {
        if list.len() > MAX_TORRENT_PREVIEW_FILES {
            return Some(TorrentPreview {
                name,
                files: Vec::new(),
                total_size: list.iter().map(|f| f.length).sum(),
            });
        }
        for (index, f) in list.iter().enumerate() {
            let rel = f
                .path
                .iter()
                .map(|p| crate::encoding::decode_filename(p.0))
                .collect::<Vec<_>>()
                .join("/");
            total = total.saturating_add(f.length);
            files.push(CandidateFile {
                index,
                path: rel,
                size: f.length,
            });
        }
    } else if let Some(len) = meta.info.data.length {
        total = len;
    }
    Some(TorrentPreview {
        name,
        files,
        total_size: total,
    })
}

fn detect_files_candidate(paths: &[PathBuf]) -> Option<DownloadCandidate> {
    let path = paths.iter().find(|p| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
            && p.is_file()
    })?;
    let fallback_name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "种子任务".into());
    let preview = parse_torrent_preview(path);
    let (name, files, size) = match preview {
        Some(p) => (
            p.name.unwrap_or_else(|| fallback_name.clone()),
            p.files,
            Some(p.total_size),
        ),
        None => (fallback_name, Vec::new(), None),
    };
    let source = path.to_string_lossy().to_string();
    let key = format!("{:016x}", fnv1a64(format!("torrent:{source}").as_bytes()));
    Some(DownloadCandidate {
        key,
        kind: crate::download::TaskKind::Torrent,
        source,
        ext: "torrent".to_string(),
        name,
        size,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_downloadable_links_and_extensions() {
        assert!(is_downloadable_url("https://example.com/a/setup.exe"));
        assert!(is_downloadable_url(
            "https://example.com/v/index.m3u8?token=1"
        ));
        assert!(!is_downloadable_url("https://example.com/article"));
        assert_eq!(
            extract_url("看这个 https://example.com/a.zip。").as_deref(),
            Some("https://example.com/a.zip")
        );
        let cand = detect_text_candidate("https://example.com/app.zip").unwrap();
        assert_eq!(cand.kind, crate::download::TaskKind::Http);
        assert_eq!(cand.ext, "zip");
        let magnet = detect_text_candidate("magnet:?xt=urn:btih:abcdef0123456789&dn=Demo").unwrap();
        assert_eq!(magnet.kind, crate::download::TaskKind::Magnet);
        assert!(detect_text_candidate("普通文本 hello world").is_none());
    }

    #[test]
    fn filters_high_confidence_secrets() {
        assert!(looks_like_secret("ghp_1234567890abcdefghij"));
        assert!(looks_like_secret("sk-proj-abcdefghijklmnopqrstuvwxyz"));
        assert!(looks_like_secret("-----BEGIN RSA PRIVATE KEY-----"));
        assert!(!looks_like_secret("普通中文内容，不包含密钥"));
        assert!(!looks_like_secret("https://example.com/download/app.zip"));
    }

    #[test]
    fn store_upsert_keeps_pinned_and_evicts_oldest() {
        let make = |hash: &str, created_at: i64, pinned: bool| ClipItem {
            hash: hash.into(),
            kind: ClipKind::Text,
            preview: hash.into(),
            text: Some(hash.into()),
            files: Vec::new(),
            image_blob: None,
            bytes: 1,
            created_at,
            pinned,
        };
        let mut store = Store::default();
        store.items.push(make("a", 3, true));
        store.items.push(make("b", 2, false));
        store.items.push(make("c", 1, false));
        let removed = enforce_limit(&mut store, 2);
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].hash, "c");
        assert_eq!(store.items.len(), 2);
        assert!(store.items.iter().any(|it| it.hash == "a" && it.pinned));
    }
}
