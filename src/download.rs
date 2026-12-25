//! 文件下载引擎：HTTP 多连接 Range 分片（断点信息本地持久化 + 全局令牌桶限速）、
//! HLS/m3u8 并发分片下载与 AES-128-CBC 解密合并、BT/磁力（librqbit：DHT/Tracker/PEX/多对端）。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aes::Aes128;
use cbc::Decryptor;
use cbc::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use librqbit::api::TorrentIdOrHash;
use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ListenerOptions, ManagedTorrent, Session,
    SessionOptions, TorrentStatsState,
};
use reqwest::header::{
    CONTENT_DISPOSITION, CONTENT_RANGE, HeaderMap, HeaderName, HeaderValue, RANGE,
};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::task::{AbortHandle, JoinSet};
use url::Url;

use crate::prefs::Prefs;

mod hls;
mod http;
mod persist;
mod torrent;

use hls::*;
use http::*;
use persist::*;
use torrent::*;

pub const DEFAULT_CONNECTIONS: usize = 8;
pub const MIN_CONNECTIONS: usize = 1;
pub const MAX_CONNECTIONS: usize = 32;
const HTTP_CHUNK_MIN: u64 = 256 * 1024;
const HTTP_CHUNK_MAX: u64 = 8 * 1024 * 1024;
const RETRIES: usize = 5;
const RETRY_BASE_MS: u64 = 500;
const MAX_PLAYLIST_BYTES: usize = 16 * 1024 * 1024;
const HTTP_CONNECT_TIMEOUT_SECS: u64 = 15;
const HTTP_READ_TIMEOUT_SECS: u64 = 60;
const HTTP_REDIRECT_LIMIT: usize = 10;
const STOP_WAIT_MS: u64 = 250;
const TORRENT_WATCH_INTERVAL_MS: u64 = 400;
const MAX_FILENAME_CHARS: usize = 120;
const MAX_UNIQUE_PATH_ATTEMPTS: u32 = 10_000;
const USER_AGENT: &str = concat!("omall/", env!("CARGO_PKG_VERSION"), " (download)");

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskKind {
    Http,
    Torrent,
    Magnet,
    M3u8,
}

impl TaskKind {
    pub fn label(self) -> &'static str {
        match self {
            TaskKind::Http => "HTTP",
            TaskKind::Torrent => "种子",
            TaskKind::Magnet => "磁力",
            TaskKind::M3u8 => "M3U8",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Queued,
    Downloading,
    Paused,
    Completed,
    Failed,
    Stopped,
}

impl TaskStatus {
    pub fn label(self) -> &'static str {
        match self {
            TaskStatus::Queued => "等待中",
            TaskStatus::Downloading => "下载中",
            TaskStatus::Paused => "已暂停",
            TaskStatus::Completed => "已完成",
            TaskStatus::Failed => "失败",
            TaskStatus::Stopped => "已停止",
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, TaskStatus::Queued | TaskStatus::Downloading)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TorrentFileInfo {
    pub index: usize,
    pub path: String,
    pub size: u64,
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskInfo {
    pub id: u64,
    pub kind: TaskKind,
    pub name: String,
    pub source: String,
    pub save_dir: String,
    pub output_path: String,
    pub status: TaskStatus,
    pub error: Option<String>,
    pub created_at: u64,
    pub done: u64,
    pub total: u64,
    pub done_units: u64,
    pub total_units: u64,
    /// 当前有效连接数：HTTP/HLS 为活跃传输连接数，BT 为已连接对端数。
    pub connections: u32,
    /// 元数据已就绪、等待用户勾选要下载的文件。
    pub selecting: bool,
    pub torrent_files: Vec<TorrentFileInfo>,
}

#[derive(Default)]
pub struct Progress {
    done: AtomicU64,
    total: AtomicU64,
    done_units: AtomicU64,
    total_units: AtomicU64,
    connections: AtomicU64,
}

impl Progress {
    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }
    pub fn total(&self) -> u64 {
        self.total.load(Ordering::Relaxed)
    }
    pub fn done_units(&self) -> u64 {
        self.done_units.load(Ordering::Relaxed)
    }
    pub fn total_units(&self) -> u64 {
        self.total_units.load(Ordering::Relaxed)
    }
    pub fn connections(&self) -> u64 {
        self.connections.load(Ordering::Relaxed)
    }
    fn set_connections(&self, v: u64) {
        self.connections.store(v, Ordering::Relaxed);
    }
    fn add_connection(&self) {
        self.connections.fetch_add(1, Ordering::Relaxed);
    }
    fn sub_connection(&self) {
        let _ = self
            .connections
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                Some(cur.saturating_sub(1))
            });
    }
    fn set_done(&self, v: u64) {
        self.done.store(v, Ordering::Relaxed);
    }
    fn add_done(&self, v: u64) {
        self.done.fetch_add(v, Ordering::Relaxed);
    }
    fn sub_done(&self, v: u64) {
        let _ = self
            .done
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                Some(cur.saturating_sub(v))
            });
    }
    fn set_total(&self, v: u64) {
        self.total.store(v, Ordering::Relaxed);
    }
    fn set_units(&self, done: u64, total: u64) {
        self.done_units.store(done, Ordering::Relaxed);
        self.total_units.store(total, Ordering::Relaxed);
    }
    fn add_unit(&self) {
        self.done_units.fetch_add(1, Ordering::Relaxed);
    }
}

/// 活跃连接计数守卫：离开作用域自动减一，暂停/中止/重试失败时计数也能归零。
pub(super) struct ConnGuard(Arc<Progress>);

impl ConnGuard {
    pub(super) fn new(progress: &Arc<Progress>) -> Self {
        progress.add_connection();
        Self(progress.clone())
    }
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.0.sub_connection();
    }
}

pub fn clamp_connections(value: usize) -> usize {
    value.clamp(MIN_CONNECTIONS, MAX_CONNECTIONS)
}

/// 解析 Tracker 列表：逐行校验 http/https/udp 地址，去重并保持原有顺序。
pub fn parse_trackers(lines: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for raw in lines {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let url = Url::parse(line).map_err(|_| format!("Tracker 地址无效：{line}"))?;
        if !matches!(url.scheme(), "http" | "https" | "udp") || url.host_str().is_none() {
            return Err(format!("Tracker 仅支持 http / https / udp 地址：{line}"));
        }
        if !out.iter().any(|t| t == line) {
            out.push(line.to_string());
        }
    }
    Ok(out)
}

/// 将自定义 Tracker 追加到磁力链接的 tr 参数中（已包含的不重复追加）。
fn append_magnet_trackers(source: &str, trackers: &[String]) -> String {
    if trackers.is_empty() || !source.starts_with("magnet:") {
        return source.to_string();
    }
    let mut out = source.to_string();
    for tracker in trackers {
        let encoded: String = url::form_urlencoded::byte_serialize(tracker.as_bytes()).collect();
        if out.contains(&format!("tr={encoded}")) {
            continue;
        }
        out.push('&');
        out.push_str("tr=");
        out.push_str(&encoded);
    }
    out
}

struct SpeedLimiter {
    limit: AtomicU64,
    bucket: Mutex<(f64, Instant)>,
}

impl SpeedLimiter {
    fn new(limit: Option<u64>) -> Self {
        Self {
            limit: AtomicU64::new(limit.unwrap_or(0)),
            bucket: Mutex::new((0.0, Instant::now())),
        }
    }

    fn set(&self, limit: Option<u64>) {
        self.limit.store(limit.unwrap_or(0), Ordering::Relaxed);
    }

    /// 全局令牌桶：所有 HTTP/HLS 连接共享同一限速额度。
    async fn acquire(&self, bytes: u64) {
        if bytes == 0 {
            return;
        }
        loop {
            let limit = self.limit.load(Ordering::Relaxed);
            if limit == 0 {
                return;
            }
            let wait = {
                let mut b = lock(&self.bucket);
                let now = Instant::now();
                let elapsed = now.duration_since(b.1).as_secs_f64();
                b.1 = now;
                let cap = limit as f64;
                b.0 = (b.0 + elapsed * cap).min(cap);
                if b.0 >= bytes as f64 {
                    b.0 -= bytes as f64;
                    None
                } else {
                    Some(Duration::from_secs_f64((bytes as f64 - b.0) / cap))
                }
            };
            match wait {
                None => return,
                Some(d) => tokio::time::sleep(d.min(Duration::from_millis(100))).await,
            }
        }
    }
}

#[derive(Clone)]
enum Control {
    Abort(AbortHandle),
    Torrent {
        handle: Arc<ManagedTorrent>,
        torrent_id: usize,
    },
}

struct TaskRec {
    id: u64,
    kind: TaskKind,
    source: String,
    name: String,
    save_dir: String,
    output_path: String,
    status: TaskStatus,
    error: Option<String>,
    created_at: u64,
    files: Vec<String>,
    selecting: bool,
    torrent_files: Vec<TorrentFileInfo>,
    progress: Arc<Progress>,
}

impl TaskRec {
    fn info(&self) -> TaskInfo {
        TaskInfo {
            id: self.id,
            kind: self.kind,
            name: self.name.clone(),
            source: self.source.clone(),
            save_dir: self.save_dir.clone(),
            output_path: self.output_path.clone(),
            status: self.status,
            error: self.error.clone(),
            created_at: self.created_at,
            done: self.progress.done(),
            total: self.progress.total(),
            done_units: self.progress.done_units(),
            total_units: self.progress.total_units(),
            connections: self.progress.connections().min(u32::MAX as u64) as u32,
            selecting: self.selecting,
            torrent_files: self.torrent_files.clone(),
        }
    }
}

struct Shared {
    tasks: Vec<TaskRec>,
    pending_selection: HashMap<u64, Vec<usize>>,
    next_id: u64,
    speed_limit: Option<u64>,
    persist_version: u64,
    controls: HashMap<u64, Control>,
    session: Option<Arc<Session>>,
    client: Option<Client>,
    network_proxy: Option<String>,
    network_headers: Vec<String>,
    http_connections: usize,
    max_concurrent: usize,
    bt_trackers: Vec<String>,
    bt_listen_port: Option<u16>,
    bt_peer_limit: Option<usize>,
    loaded: bool,
}

pub struct DownloadManager {
    /// tokio 运行时懒创建：首次真正发起下载任务时才建（含 2 个 worker 线程）。
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    shared: Arc<Mutex<Shared>>,
    limiter: Arc<SpeedLimiter>,
    session_lock: Arc<tokio::sync::Mutex<()>>,
    persist_sibling: Option<PathBuf>,
    persist_fallback: PathBuf,
    last_persist_version: u64,
}

impl Drop for DownloadManager {
    fn drop(&mut self) {
        if let Some(rt) = self
            .runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            rt.shutdown_background();
        }
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn classify_source(src: &str) -> Result<(TaskKind, String, Option<Vec<u8>>), String> {
    if src.starts_with("magnet:") {
        return Ok((
            TaskKind::Magnet,
            magnet_display_name(src).unwrap_or_else(|| "磁力任务".into()),
            None,
        ));
    }
    let p = Path::new(src);
    if p.is_file() && src.to_ascii_lowercase().ends_with(".torrent") {
        let bytes = fs::read(p).map_err(|e| format!("读取种子文件失败：{e}"))?;
        let name = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "种子任务".into());
        return Ok((TaskKind::Torrent, name, Some(bytes)));
    }
    if let Ok(u) = Url::parse(src) {
        if matches!(u.scheme(), "http" | "https") {
            let path_l = u.path().to_ascii_lowercase();
            if path_l.ends_with(".m3u8") {
                return Ok((
                    TaskKind::M3u8,
                    url_basename(&u).unwrap_or_else(|| "视频任务".into()),
                    None,
                ));
            }
            if path_l.ends_with(".torrent") {
                return Ok((
                    TaskKind::Torrent,
                    url_basename(&u).unwrap_or_else(|| "种子任务".into()),
                    None,
                ));
            }
            return Ok((
                TaskKind::Http,
                url_basename(&u).unwrap_or_else(|| "下载任务".into()),
                None,
            ));
        }
        return Err(format!("不支持的链接协议：{}", u.scheme()));
    }
    Err("无法识别的下载源：请输入 http(s) / m3u8 / magnet 链接，或选择 .torrent 种子文件".into())
}

fn build_client(proxy: Option<&str>, headers: &[String]) -> Client {
    let mut builder = Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(HTTP_CONNECT_TIMEOUT_SECS))
        .read_timeout(Duration::from_secs(HTTP_READ_TIMEOUT_SECS))
        .pool_max_idle_per_host(MAX_CONNECTIONS + 2)
        .redirect(reqwest::redirect::Policy::limited(HTTP_REDIRECT_LIMIT));
    if let Some(proxy) = proxy.map(str::trim).filter(|p| !p.is_empty())
        && let Ok(proxy) = reqwest::Proxy::all(proxy)
    {
        builder = builder.proxy(proxy);
    }
    let mut map = HeaderMap::new();
    for line in headers {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let Ok(name) = HeaderName::from_bytes(name.trim().as_bytes()) else {
            continue;
        };
        let Ok(value) = HeaderValue::from_str(value.trim()) else {
            continue;
        };
        map.insert(name, value);
    }
    if !map.is_empty() {
        builder = builder.default_headers(map);
    }
    builder.build().unwrap_or_else(|_| Client::new())
}

fn retry_delay(attempt: usize) -> Duration {
    Duration::from_millis(RETRY_BASE_MS * (1u64 << attempt.min(4)))
}

fn retryable_status(status: StatusCode) -> bool {
    status.is_server_error() || status.as_u16() == 408 || status.as_u16() == 429
}

fn is_reserved_name(stem: &str) -> bool {
    let up = stem.to_ascii_uppercase();
    matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((up.starts_with("COM") || up.starts_with("LPT"))
            && up.len() == 4
            && up.as_bytes()[3].is_ascii_digit())
}

fn sanitize_filename(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() {
        return "download".into();
    }
    if s.chars().count() > MAX_FILENAME_CHARS {
        s = s.chars().take(MAX_FILENAME_CHARS).collect();
    }
    let stem = s.split('.').next().unwrap_or(&s);
    if is_reserved_name(stem) {
        s = format!("_{s}");
    }
    s
}

fn unique_path(dir: &Path, filename: &str) -> PathBuf {
    let first = dir.join(filename);
    if !first.exists() {
        return first;
    }
    let p = Path::new(filename);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(filename);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    for i in 1..MAX_UNIQUE_PATH_ATTEMPTS {
        let cand = dir.join(format!("{stem} ({i}){ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    dir.join(format!("{stem}-{}{ext}", now_secs()))
}

fn percent_decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s)
        .decode_utf8_lossy()
        .to_string()
}

fn url_basename(u: &Url) -> Option<String> {
    let seg = u.path_segments()?.rfind(|s| !s.is_empty())?;
    let decoded = percent_decode(seg);
    let cleaned = sanitize_filename(&decoded);
    if cleaned.is_empty() || cleaned == "download" {
        None
    } else {
        Some(cleaned)
    }
}

fn magnet_display_name(src: &str) -> Option<String> {
    let query = src.split_once('?')?.1;
    for part in query.split('&') {
        if let Some(v) = part.strip_prefix("dn=") {
            let decoded = percent_decode(&v.replace('+', " "));
            let cleaned = sanitize_filename(&decoded);
            if !cleaned.is_empty() && cleaned != "download" {
                return Some(cleaned);
            }
        }
    }
    None
}

fn sidecar_path(output: &Path) -> PathBuf {
    PathBuf::from(format!("{}.osdl", output.display()))
}

fn hls_temp_dir(save_dir: &Path, id: u64) -> PathBuf {
    save_dir.join(format!(".omall_dl_{id}"))
}

/// 规范化为绝对路径并解析最近存在祖先的真实路径（不要求目标存在）。
/// 目标不存在且路径含 `..` 时直接拒绝，避免词法前缀比较被绕过或符号链接解析不一致。
fn resolve_path(path: &Path) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::path::Component;
    if path.as_os_str().is_empty() {
        return None;
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    if let Ok(real) = fs::canonicalize(&abs) {
        return Some(real);
    }
    if abs.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let mut cur = abs.as_path();
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        if let Ok(real) = fs::canonicalize(cur) {
            let mut out = real;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return Some(out);
        }
        let name = cur.file_name()?.to_os_string();
        tail.push(name);
        cur = cur.parent()?;
    }
}

/// 校验目标路径位于保存目录内（解析符号链接后）；越界返回错误。
fn ensure_in_save_dir(path: &Path, save_dir: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("下载路径为空".into());
    }
    if path.file_name().is_none() {
        return Err(format!("下载路径无效：{}", path.display()));
    }
    let dir =
        resolve_path(save_dir).ok_or_else(|| format!("保存目录无效：{}", save_dir.display()))?;
    let real = resolve_path(path).ok_or_else(|| format!("下载路径无效：{}", path.display()))?;
    if real == dir || !real.starts_with(&dir) {
        return Err(format!("拒绝访问保存目录之外的路径：{}", path.display()));
    }
    Ok(())
}

fn safe_delete(path: &Path, save_dir: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("无法访问 {}：{e}", path.display())),
    };
    ensure_in_save_dir(path, save_dir)?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path).map_err(|e| format!("删除目录失败：{e}"))
    } else {
        fs::remove_file(path).map_err(|e| format!("删除文件失败：{e}"))
    }
}

fn safe_temp_dir(save_dir: &Path, id: u64) -> Option<PathBuf> {
    if save_dir.as_os_str().is_empty() {
        return None;
    }
    let dir = hls_temp_dir(save_dir, id);
    ensure_in_save_dir(&dir, save_dir).ok().map(|_| dir)
}

fn default_save_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(profile).join("Downloads");
        if p.parent().is_some() {
            return p;
        }
    }
    Prefs::dir().join("downloads")
}

/// 安全基线只取当前配置中的保存目录（与下载视图默认保存目录一致）。
fn configured_save_dir() -> PathBuf {
    Prefs::load()
        .download_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_save_dir)
}

/// 校验并恢复一条持久化任务；历史路径越界或无法规范化时返回 None（丢弃）。
fn restore_task(p: PersistedTask, base: &Path) -> Option<TaskRec> {
    let dir = resolve_path(Path::new(&p.save_dir))?;
    if !dir.starts_with(base) {
        return None;
    }
    let save_dir = Path::new(&p.save_dir);
    if !p.output_path.trim().is_empty()
        && ensure_in_save_dir(Path::new(&p.output_path), save_dir).is_err()
    {
        return None;
    }
    let mut files = Vec::with_capacity(p.files.len());
    for f in &p.files {
        if f.trim().is_empty() {
            continue;
        }
        ensure_in_save_dir(Path::new(f), save_dir).ok()?;
        files.push(f.clone());
    }
    let progress = Arc::new(Progress::default());
    progress.set_total(p.total);
    progress.set_done(if p.total > 0 {
        p.done.min(p.total)
    } else {
        p.done
    });
    let status = match p.status {
        TaskStatus::Downloading | TaskStatus::Queued => TaskStatus::Paused,
        other => other,
    };
    Some(TaskRec {
        id: p.id,
        kind: p.kind,
        source: p.source,
        name: p.name,
        save_dir: p.save_dir,
        output_path: p.output_path,
        status,
        error: p.error,
        created_at: p.created_at,
        files,
        selecting: false,
        torrent_files: Vec::new(),
        progress,
    })
}

impl DownloadManager {
    pub fn new() -> Self {
        let (persist_sibling, persist_fallback) = persist_paths();
        Self::new_at(persist_sibling, persist_fallback)
    }

    fn new_at(persist_sibling: Option<PathBuf>, persist_fallback: PathBuf) -> Self {
        let shared = Arc::new(Mutex::new(Shared {
            tasks: Vec::new(),
            pending_selection: HashMap::new(),
            next_id: 1,
            speed_limit: None,
            persist_version: 0,
            controls: HashMap::new(),
            session: None,
            client: None,
            network_proxy: None,
            network_headers: Vec::new(),
            http_connections: DEFAULT_CONNECTIONS,
            max_concurrent: 0,
            bt_trackers: Vec::new(),
            bt_listen_port: None,
            bt_peer_limit: None,
            loaded: false,
        }));
        Self {
            runtime: Mutex::new(None),
            shared,
            limiter: Arc::new(SpeedLimiter::new(None)),
            session_lock: Arc::new(tokio::sync::Mutex::new(())),
            persist_sibling,
            persist_fallback,
            last_persist_version: 0,
        }
    }

    /// 首次真正使用下载功能时才读取 downloads.json（启动期不读盘）；返回是否刚刚载入。
    pub fn ensure_loaded(&self) -> bool {
        if lock(&self.shared).loaded {
            return false;
        }
        let loaded = read_persist(&self.persist_sibling, &self.persist_fallback);
        let base = resolve_path(&configured_save_dir());
        let mut s = lock(&self.shared);
        if s.loaded {
            return false;
        }
        let mut tasks = Vec::new();
        let mut max_id = 0u64;
        for p in loaded.tasks {
            max_id = max_id.max(p.id);
            let Some(base) = base.as_deref() else {
                continue;
            };
            let Some(task) = restore_task(p, base) else {
                continue;
            };
            tasks.push(task);
        }
        s.tasks = tasks;
        s.next_id = s.next_id.max(loaded.next_id).max(max_id + 1).max(1);
        if s.persist_version == 0 {
            s.speed_limit = loaded.speed_limit;
            self.limiter.set(s.speed_limit);
        }
        s.loaded = true;
        true
    }

    /// 执行需要 tokio 运行时的任务；运行时在首次真正启动任务时才创建。
    fn with_runtime<R>(&self, f: impl FnOnce(&tokio::runtime::Runtime) -> R) -> Option<R> {
        let mut guard = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("omall-download")
                .enable_all()
                .build()
                .ok()?;
            *guard = Some(rt);
        }
        guard.as_ref().map(f)
    }

    /// 首次真正发起 HTTP/HLS 任务时才构建 reqwest Client（含 TLS 初始化、代理与请求头）。
    fn client(&self) -> Client {
        if let Some(c) = &lock(&self.shared).client {
            return c.clone();
        }
        let (proxy, headers) = {
            let s = lock(&self.shared);
            (s.network_proxy.clone(), s.network_headers.clone())
        };
        let built = build_client(proxy.as_deref(), &headers);
        let mut s = lock(&self.shared);
        if s.client.is_none() {
            s.client = Some(built.clone());
        }
        s.client.clone().unwrap_or(built)
    }

    /// 更新 HTTP/HLS 的代理与默认请求头（Cookie 等作为默认头发送）；延迟到新任务发起时重建客户端。
    pub fn configure_network(&self, proxy: Option<String>, headers: Vec<String>) {
        let mut s = lock(&self.shared);
        s.network_proxy = proxy;
        s.network_headers = headers;
        s.client = None;
    }

    /// 更新下载引擎设置：HTTP/HLS 并发连接数与同时下载任务数上限（0 表示不限制）。
    pub fn configure_engine(&self, connections: usize, max_concurrent: usize) {
        let mut s = lock(&self.shared);
        s.http_connections = clamp_connections(connections);
        s.max_concurrent = max_concurrent;
    }

    /// 更新 BT 设置：自定义 Tracker（对新添加任务生效）、监听端口与对端上限（BT 引擎首次启动时生效）。
    pub fn configure_bt(
        &self,
        trackers: Vec<String>,
        listen_port: Option<u16>,
        peer_limit: Option<usize>,
    ) {
        let mut s = lock(&self.shared);
        s.bt_trackers = trackers;
        s.bt_listen_port = listen_port.filter(|p| *p > 0);
        s.bt_peer_limit = peer_limit.filter(|n| *n > 0);
    }

    pub fn snapshot(&self) -> Vec<TaskInfo> {
        let s = lock(&self.shared);
        s.tasks.iter().rev().map(TaskRec::info).collect()
    }

    /// 任务列表版本号：任务增删/状态变化时递增，用于空闲时跳过整表快照。
    pub fn version(&self) -> u64 {
        lock(&self.shared).persist_version
    }

    pub fn speed_limit(&self) -> Option<u64> {
        lock(&self.shared).speed_limit
    }

    pub fn set_speed_limit(&self, limit: Option<u64>) {
        let limit = limit.filter(|v| *v > 0);
        self.limiter.set(limit);
        let session = {
            let mut s = lock(&self.shared);
            s.speed_limit = limit;
            s.persist_version += 1;
            s.session.clone()
        };
        if let Some(session) = session {
            let bps = limit.and_then(|v| NonZeroU32::new(v.min(u32::MAX as u64) as u32));
            session.ratelimits.set_download_bps(bps);
        }
    }

    fn maybe_persist(&mut self) {
        let dirty_before_load = {
            let s = lock(&self.shared);
            !s.loaded && s.persist_version != self.last_persist_version
        };
        if dirty_before_load {
            self.ensure_loaded();
        }
        let (version, data) = {
            let s = lock(&self.shared);
            if s.persist_version == self.last_persist_version {
                return;
            }
            (
                s.persist_version,
                PersistFile {
                    speed_limit: s.speed_limit,
                    next_id: s.next_id,
                    tasks: s
                        .tasks
                        .iter()
                        .map(|t| PersistedTask {
                            id: t.id,
                            kind: t.kind,
                            source: t.source.clone(),
                            name: t.name.clone(),
                            save_dir: t.save_dir.clone(),
                            output_path: t.output_path.clone(),
                            status: t.status,
                            error: t.error.clone(),
                            created_at: t.created_at,
                            total: t.progress.total(),
                            done: t.progress.done(),
                            files: t.files.clone(),
                        })
                        .collect(),
                },
            )
        };
        let Ok(text) = serde_json::to_string_pretty(&data) else {
            return;
        };
        if let Some(sib) = &self.persist_sibling
            && fs::write(sib, &text).is_ok()
        {
            self.last_persist_version = version;
            return;
        }
        if let Some(dir) = self.persist_fallback.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(&self.persist_fallback, text);
        self.last_persist_version = version;
    }

    /// UI 定时调用：按需把任务状态写入 downloads.json，并调度排队中的任务。
    pub fn poll(&mut self) {
        self.maybe_persist();
        self.pump_queue();
    }

    /// 同时下载任务数达到上限时，后续任务保持“等待中”，空出槽位后按添加顺序自动开始。
    fn pump_queue(&self) {
        loop {
            let next = {
                let s = lock(&self.shared);
                if s.max_concurrent == 0 {
                    return;
                }
                let downloading = s
                    .tasks
                    .iter()
                    .filter(|t| matches!(t.status, TaskStatus::Downloading))
                    .count();
                if downloading >= s.max_concurrent {
                    return;
                }
                let Some(t) = s
                    .tasks
                    .iter()
                    .filter(|t| t.status == TaskStatus::Queued && !t.selecting)
                    .min_by_key(|t| t.id)
                else {
                    return;
                };
                t.id
            };
            self.resume(next);
        }
    }

    pub fn add(&mut self, raw_source: &str, save_dir: &Path) -> Result<u64, String> {
        self.add_with_selection(raw_source, save_dir, None)
    }

    /// 添加下载任务；`selection` 为种子任务的预选文件索引（来自剪贴板确认弹窗）。
    pub fn add_with_selection(
        &mut self,
        raw_source: &str,
        save_dir: &Path,
        selection: Option<&[usize]>,
    ) -> Result<u64, String> {
        self.ensure_loaded();
        let src = raw_source.trim();
        if src.is_empty() {
            return Err("请输入 http(s) / m3u8 / magnet 链接或 .torrent 文件路径".into());
        }
        fs::create_dir_all(save_dir).map_err(|e| format!("创建保存目录失败：{e}"))?;
        let save_dir_str = save_dir.to_string_lossy().to_string();

        let mut stored_source = src.to_string();
        let (kind, initial_name, local_torrent) = classify_source(src)?;

        let id = {
            let mut s = lock(&self.shared);
            let id = s.next_id;
            s.next_id += 1;
            id
        };
        if let Some(bytes) = local_torrent {
            let dir = Prefs::dir().join("downloads_torrents");
            fs::create_dir_all(&dir).map_err(|e| format!("创建种子缓存目录失败：{e}"))?;
            let copy = dir.join(format!("{id}.torrent"));
            fs::write(&copy, bytes).map_err(|e| format!("缓存种子文件失败：{e}"))?;
            stored_source = copy.to_string_lossy().to_string();
        }
        let name = sanitize_filename(&initial_name);
        let progress = Arc::new(Progress::default());
        {
            let mut s = lock(&self.shared);
            s.tasks.push(TaskRec {
                id,
                kind,
                source: stored_source,
                name,
                save_dir: save_dir_str,
                output_path: String::new(),
                status: TaskStatus::Queued,
                error: None,
                created_at: now_secs(),
                files: Vec::new(),
                selecting: false,
                torrent_files: Vec::new(),
                progress,
            });
            if let Some(sel) = selection {
                s.pending_selection.insert(id, sel.to_vec());
            }
            s.persist_version += 1;
        }
        self.resume(id);
        Ok(id)
    }

    pub fn add_torrent_file(&mut self, path: &Path, save_dir: &Path) -> Result<u64, String> {
        self.add(&path.to_string_lossy(), save_dir)
    }

    pub fn resume(&self, id: u64) {
        self.ensure_loaded();
        enum Start {
            Http {
                source: String,
                save_dir: String,
                output: String,
                progress: Arc<Progress>,
                connections: usize,
            },
            Hls {
                source: String,
                save_dir: String,
                output: String,
                progress: Arc<Progress>,
                connections: usize,
            },
            Torrent(Option<Arc<ManagedTorrent>>),
        }
        let start = {
            let mut s = lock(&self.shared);
            let Some(pos) = s.tasks.iter().position(|t| t.id == id) else {
                return;
            };
            if s.tasks[pos].selecting
                || matches!(
                    s.tasks[pos].status,
                    TaskStatus::Downloading | TaskStatus::Completed
                )
            {
                return;
            }
            let limit = s.max_concurrent;
            let downloading = s
                .tasks
                .iter()
                .filter(|t| t.id != id && matches!(t.status, TaskStatus::Downloading))
                .count();
            if limit > 0 && downloading >= limit {
                if s.tasks[pos].status != TaskStatus::Queued {
                    s.tasks[pos].status = TaskStatus::Queued;
                    s.tasks[pos].error = None;
                    s.persist_version += 1;
                }
                return;
            }
            let kind = s.tasks[pos].kind;
            if matches!(kind, TaskKind::Http | TaskKind::M3u8)
                && let Some(Control::Abort(h)) = s.controls.remove(&id)
            {
                h.abort();
            }
            s.tasks[pos].status = TaskStatus::Downloading;
            s.tasks[pos].error = None;
            s.persist_version += 1;
            let source = s.tasks[pos].source.clone();
            let save_dir = s.tasks[pos].save_dir.clone();
            let output = s.tasks[pos].output_path.clone();
            let progress = s.tasks[pos].progress.clone();
            let connections = s.http_connections;
            match kind {
                TaskKind::Http => Start::Http {
                    source,
                    save_dir,
                    output,
                    progress,
                    connections,
                },
                TaskKind::M3u8 => Start::Hls {
                    source,
                    save_dir,
                    output,
                    progress,
                    connections,
                },
                TaskKind::Torrent | TaskKind::Magnet => {
                    let existing = match s.controls.get(&id) {
                        Some(Control::Torrent { handle, .. }) => Some(handle.clone()),
                        _ => None,
                    };
                    Start::Torrent(existing)
                }
            }
        };
        match start {
            Start::Http {
                source,
                save_dir,
                output,
                progress,
                connections,
            } => {
                let shared = self.shared.clone();
                let limiter = self.limiter.clone();
                let client = self.client();
                let Some(join) = self.with_runtime(move |rt| {
                    rt.spawn(run_http_task(
                        shared.clone(),
                        limiter,
                        client,
                        id,
                        source,
                        save_dir,
                        output,
                        progress,
                        connections,
                    ))
                }) else {
                    self.set_failed(id, "下载运行时不可用".into());
                    return;
                };
                let abort = join.abort_handle();
                let mut s = lock(&self.shared);
                if s.tasks.iter().any(|t| t.id == id) {
                    s.controls.insert(id, Control::Abort(abort));
                } else {
                    abort.abort();
                }
            }
            Start::Hls {
                source,
                save_dir,
                output,
                progress,
                connections,
            } => {
                let shared = self.shared.clone();
                let limiter = self.limiter.clone();
                let client = self.client();
                let Some(join) = self.with_runtime(move |rt| {
                    rt.spawn(run_hls_task(
                        shared.clone(),
                        limiter,
                        client,
                        id,
                        source,
                        save_dir,
                        output,
                        progress,
                        connections,
                    ))
                }) else {
                    self.set_failed(id, "下载运行时不可用".into());
                    return;
                };
                let abort = join.abort_handle();
                let mut s = lock(&self.shared);
                if s.tasks.iter().any(|t| t.id == id) {
                    s.controls.insert(id, Control::Abort(abort));
                } else {
                    abort.abort();
                }
            }
            Start::Torrent(Some(handle)) => {
                let session = lock(&self.shared).session.clone();
                if let Some(session) = session {
                    let spawned = self.with_runtime(move |rt| {
                        rt.spawn(async move {
                            let _ = session.unpause(&handle).await;
                        });
                    });
                    if spawned.is_none() {
                        self.set_failed(id, "下载运行时不可用".into());
                    }
                } else {
                    self.set_failed(id, "BT 引擎尚未初始化".into());
                }
            }
            Start::Torrent(None) => {
                let shared = self.shared.clone();
                let session_lock = self.session_lock.clone();
                let Some(join) = self.with_runtime(move |rt| {
                    rt.spawn(run_torrent_add(shared.clone(), session_lock, id))
                }) else {
                    self.set_failed(id, "下载运行时不可用".into());
                    return;
                };
                let abort = join.abort_handle();
                let mut s = lock(&self.shared);
                if s.tasks.iter().any(|t| t.id == id)
                    && !matches!(s.controls.get(&id), Some(Control::Torrent { .. }))
                {
                    s.controls.insert(id, Control::Abort(abort));
                }
            }
        }
    }

    /// 勾选 / 取消种子中的单个文件（元数据就绪、尚未开始时有效）。
    pub fn set_torrent_file_selected(&self, id: u64, index: usize, selected: bool) {
        let mut s = lock(&self.shared);
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id)
            && t.selecting
            && let Some(f) = t.torrent_files.iter_mut().find(|f| f.index == index)
        {
            f.selected = selected;
            s.persist_version += 1;
        }
    }

    pub fn set_all_torrent_files(&self, id: u64, selected: bool) {
        let mut s = lock(&self.shared);
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id)
            && t.selecting
        {
            for f in &mut t.torrent_files {
                f.selected = selected;
            }
            s.persist_version += 1;
        }
    }

    /// 确认种子文件选择后只下载勾选项，然后开始任务。
    pub fn start_torrent_selection(&self, id: u64) -> Result<(), String> {
        let (handle, session, selected) = {
            let mut s = lock(&self.shared);
            let Some(pos) = s.tasks.iter().position(|t| t.id == id) else {
                return Err("任务不存在".into());
            };
            if !s.tasks[pos].selecting {
                return Err("该任务不需要选择文件".into());
            }
            let Some(Control::Torrent { handle, .. }) = s.controls.get(&id).cloned() else {
                return Err("种子尚未就绪，请稍后再试".into());
            };
            let selected: Vec<usize> = s.tasks[pos]
                .torrent_files
                .iter()
                .filter(|f| f.selected)
                .map(|f| f.index)
                .collect();
            if selected.is_empty() {
                return Err("请至少选择一个文件".into());
            }
            let t = &mut s.tasks[pos];
            t.selecting = false;
            t.status = TaskStatus::Downloading;
            t.error = None;
            s.persist_version += 1;
            let session = s.session.clone();
            (handle, session, selected)
        };
        let session = session.ok_or_else(|| "BT 引擎尚未初始化".to_string())?;
        let chosen: HashSet<usize> = selected.into_iter().collect();
        let shared = self.shared.clone();
        let spawned = self.with_runtime(move |rt| {
            rt.spawn(async move {
                let result = session.update_only_files(&handle, &chosen).await;
                if let Err(e) = result {
                    let mut s = lock(&shared);
                    if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
                        t.status = TaskStatus::Failed;
                        t.error = Some(format!("设置下载文件失败：{e}"));
                        s.persist_version += 1;
                    }
                    return;
                }
                let _ = session.unpause(&handle).await;
            });
        });
        if spawned.is_none() {
            return Err("下载运行时不可用".into());
        }
        Ok(())
    }

    fn set_failed(&self, id: u64, err: String) {
        let mut s = lock(&self.shared);
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
            t.status = TaskStatus::Failed;
            t.error = Some(err);
            s.persist_version += 1;
        }
    }

    pub fn pause(&self, id: u64) {
        self.pause_as(id, TaskStatus::Paused);
    }

    pub fn stop(&self, id: u64) {
        self.pause_as(id, TaskStatus::Stopped);
    }

    fn pause_as(&self, id: u64, status: TaskStatus) {
        let control = {
            let mut s = lock(&self.shared);
            let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) else {
                return;
            };
            if !matches!(t.status, TaskStatus::Downloading | TaskStatus::Queued) {
                return;
            }
            t.status = status;
            t.progress.set_connections(0);
            s.persist_version += 1;
            let ctl = s.controls.get(&id).cloned();
            if matches!(ctl, Some(Control::Abort(_))) {
                s.controls.remove(&id);
            }
            ctl
        };
        match control {
            Some(Control::Abort(h)) => h.abort(),
            Some(Control::Torrent { handle, .. }) => {
                let session = lock(&self.shared).session.clone();
                if let Some(session) = session {
                    self.with_runtime(move |rt| {
                        rt.spawn(async move {
                            let _ = session.pause(&handle).await;
                        });
                    });
                }
            }
            None => {}
        }
    }

    pub fn pause_all(&self) {
        let ids: Vec<u64> = self
            .snapshot()
            .into_iter()
            .filter(|t| t.status.is_active())
            .map(|t| t.id)
            .collect();
        for id in ids {
            self.pause(id);
        }
    }

    pub fn resume_all(&self) {
        self.ensure_loaded();
        let ids: Vec<u64> = self
            .snapshot()
            .into_iter()
            .filter(|t| {
                matches!(
                    t.status,
                    TaskStatus::Paused | TaskStatus::Stopped | TaskStatus::Failed
                )
            })
            .map(|t| t.id)
            .collect();
        for id in ids {
            self.resume(id);
        }
    }

    /// 从列表移除任务；`delete_files=true` 时同时删除已下载的文件。
    pub fn delete_task(&self, id: u64, delete_files: bool) -> Result<(), String> {
        if delete_files {
            let (save_dir, output_path, files, kind) = {
                let s = lock(&self.shared);
                let Some(t) = s.tasks.iter().find(|t| t.id == id) else {
                    return Err("任务不存在".into());
                };
                (
                    t.save_dir.clone(),
                    t.output_path.clone(),
                    t.files.clone(),
                    t.kind,
                )
            };
            let save_dir = PathBuf::from(&save_dir);
            if matches!(kind, TaskKind::Http | TaskKind::M3u8) {
                if !output_path.is_empty() {
                    ensure_in_save_dir(Path::new(&output_path), &save_dir)?;
                }
            } else {
                for f in &files {
                    ensure_in_save_dir(Path::new(f), &save_dir)?;
                }
                if !output_path.is_empty() {
                    ensure_in_save_dir(Path::new(&output_path), &save_dir)?;
                }
            }
        }
        let (task, control) = {
            let mut s = lock(&self.shared);
            let Some(pos) = s.tasks.iter().position(|t| t.id == id) else {
                return Err("任务不存在".into());
            };
            let task = s.tasks.remove(pos);
            let control = s.controls.remove(&id);
            s.persist_version += 1;
            (task, control)
        };
        let save_dir = PathBuf::from(&task.save_dir);
        let temp_dir = safe_temp_dir(&save_dir, task.id);
        let sidecar = if task.output_path.is_empty() {
            None
        } else {
            let out = PathBuf::from(&task.output_path);
            ensure_in_save_dir(&out, &save_dir)
                .ok()
                .map(|_| sidecar_path(&out))
        };
        match &control {
            Some(Control::Abort(h)) => {
                h.abort();
                if task.status.is_active() {
                    let out = if delete_files && !task.output_path.is_empty() {
                        Some(task.output_path.clone())
                    } else {
                        None
                    };
                    let temp = temp_dir.clone();
                    let sc = sidecar.clone();
                    self.with_runtime(move |rt| {
                        rt.spawn(async move {
                            // 等待被中止的任务释放文件句柄后再删除（Windows 不允许删除仍被打开的文件）。
                            tokio::time::sleep(Duration::from_millis(STOP_WAIT_MS)).await;
                            if let Some(sc) = sc {
                                let _ = tokio::fs::remove_file(sc).await;
                            }
                            if let Some(temp) = temp {
                                let _ = tokio::fs::remove_dir_all(&temp).await;
                            }
                            if let Some(out) = out
                                && !out.is_empty()
                            {
                                let _ = tokio::fs::remove_file(&out).await;
                            }
                        });
                    });
                    return Ok(());
                }
            }
            Some(Control::Torrent { torrent_id, .. }) => {
                let tid = *torrent_id;
                let session = lock(&self.shared).session.clone();
                if let Some(session) = session {
                    let spawned = self.with_runtime(move |rt| {
                        rt.spawn(async move {
                            let _ = session.delete(TorrentIdOrHash::Id(tid), delete_files).await;
                        });
                    });
                    if spawned.is_some() {
                        if let Some(sc) = sidecar {
                            let _ = fs::remove_file(sc);
                        }
                        if let Some(temp) = &temp_dir {
                            let _ = fs::remove_dir_all(temp);
                        }
                        return Ok(());
                    }
                }
            }
            None => {}
        }
        if let Some(sc) = sidecar {
            let _ = fs::remove_file(sc);
        }
        if let Some(temp) = &temp_dir {
            let _ = fs::remove_dir_all(temp);
        }
        if delete_files {
            match task.kind {
                TaskKind::Http | TaskKind::M3u8 => {
                    if !task.output_path.is_empty() {
                        safe_delete(Path::new(&task.output_path), &save_dir)?;
                    }
                }
                TaskKind::Torrent | TaskKind::Magnet => {
                    for f in &task.files {
                        safe_delete(Path::new(f), &save_dir)?;
                    }
                    if !task.output_path.is_empty() {
                        safe_delete(Path::new(&task.output_path), &save_dir)?;
                    }
                }
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// HTTP 多连接分片下载
// ---------------------------------------------------------------------------

fn finish_download(shared: &Arc<Mutex<Shared>>, id: u64, result: Result<(), String>) {
    let mut s = lock(shared);
    let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) else {
        return;
    };
    if !matches!(t.status, TaskStatus::Downloading | TaskStatus::Queued) {
        return;
    }
    match result {
        Ok(()) => {
            let done = t.progress.done();
            if t.progress.total() == 0 {
                t.progress.set_total(done);
            } else {
                t.progress.set_total(t.progress.total().max(done));
            }
            t.progress.set_done(t.progress.total());
            t.progress.set_connections(0);
            t.status = TaskStatus::Completed;
            t.error = None;
        }
        Err(e) => {
            t.progress.set_connections(0);
            t.status = TaskStatus::Failed;
            t.error = Some(e);
        }
    }
    s.persist_version += 1;
}

// ---------------------------------------------------------------------------
// HLS / m3u8 并发分片 + AES-128 解密
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// BT / 磁力（librqbit）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn classify_and_parse_helpers() {
        assert_eq!(sanitize_filename("a<b>:c?.mp4"), "a_b__c_.mp4");
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(
            magnet_display_name("magnet:?xt=urn:btih:abc&dn=Hello%20World"),
            Some("Hello World".into())
        );
        assert_eq!(parse_content_range_total("bytes 0-0/12345"), Some(12345));
        assert_eq!(
            parse_iv_hex("0x000102030405060708090A0B0C0D0E0F").unwrap()[15],
            0x0f
        );
        let iv = default_iv(258);
        assert_eq!(&iv[14..16], &[1, 2]);
    }

    #[test]
    fn tracker_and_magnet_helpers() {
        let lines = vec![
            " udp://tracker.example.com:80/announce ".to_string(),
            "".into(),
            "https://tracker.example.org/announce".into(),
            "udp://tracker.example.com:80/announce".into(),
        ];
        let parsed = parse_trackers(&lines).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], "udp://tracker.example.com:80/announce");
        assert!(parse_trackers(&["ftp://x/y".into()]).is_err());
        assert!(parse_trackers(&["not a url".into()]).is_err());
        assert_eq!(clamp_connections(0), MIN_CONNECTIONS);
        assert_eq!(clamp_connections(99), MAX_CONNECTIONS);
        assert_eq!(clamp_connections(8), 8);
        let src = "magnet:?xt=urn:btih:ABC&dn=Demo";
        let out = append_magnet_trackers(src, &parsed);
        assert!(
            out.contains("tr=udp%3A%2F%2Ftracker.example.com%3A80%2Fannounce"),
            "{out}"
        );
        assert!(
            out.contains("tr=https%3A%2F%2Ftracker.example.org%2Fannounce"),
            "{out}"
        );
        assert_eq!(append_magnet_trackers(&out, &parsed), out);
        assert_eq!(
            append_magnet_trackers("https://example.com/a.torrent", &parsed),
            "https://example.com/a.torrent"
        );
    }

    #[test]
    fn hls_playlist_and_decrypt_roundtrip() {
        use cbc::cipher::{BlockEncryptMut, KeyIvInit};
        let key = [7u8; 16];
        let iv = default_iv(5);
        let plain = b"hello hls segment data";
        let cipher = cbc::Encryptor::<Aes128>::new_from_slices(&key, &iv).unwrap();
        let mut tmp = plain.to_vec();
        tmp.resize(plain.len() + 16, 0);
        let ct_len = cipher
            .encrypt_padded_mut::<Pkcs7>(&mut tmp, plain.len())
            .unwrap()
            .len();
        tmp.truncate(ct_len);
        let pt = decrypt_hls_segment(tmp, &key, &iv).unwrap();
        assert_eq!(pt, plain);
        assert_eq!(ct_len % 16, 0);

        let base = Url::parse("https://example.com/video/index.m3u8").unwrap();
        let text = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:5\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:4,\nseg0.ts\n#EXTINF:4,\nseg1.ts\n#EXT-X-ENDLIST\n";
        let pl = parse_media_playlist(text, &base).unwrap();
        assert_eq!(pl.segments.len(), 2);
        assert_eq!(pl.segments[0].url, "https://example.com/video/seg0.ts");
        assert_eq!(pl.segments[1].seq, 6);
        assert_eq!(
            pl.segments[0].key.as_ref().unwrap().uri,
            "https://example.com/video/key.bin"
        );

        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=5000\nhigh.m3u8\n";
        let v = parse_master_variants(master, &base);
        assert_eq!(v.len(), 2);
        assert!(v[1].1.ends_with("high.m3u8"));
    }

    /// 极简本地 HTTP 服务：支持 Range 分片的测试文件下载。
    fn spawn_test_server(
        data: Vec<u8>,
        support_range: bool,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let data = Arc::new(data);
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming().take(64) {
                let Ok(mut s) = stream else { continue };
                let data = data.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let n = std::io::Read::read(&mut s, &mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let mut range_start = 0usize;
                    let mut range_end = data.len().saturating_sub(1);
                    let mut has_range = false;
                    if support_range {
                        for line in req.lines() {
                            let low = line.to_ascii_lowercase();
                            if let Some(v) = low.strip_prefix("range: bytes=") {
                                let v = v.trim();
                                let mut parts = v.split('-');
                                if let Some(s0) = parts.next().and_then(|x| x.parse::<usize>().ok())
                                {
                                    range_start = s0.min(data.len().saturating_sub(1));
                                    if let Some(s1) =
                                        parts.next().and_then(|x| x.parse::<usize>().ok())
                                    {
                                        range_end = s1.min(data.len().saturating_sub(1));
                                    }
                                    has_range = true;
                                }
                            }
                        }
                    }
                    let body = &data[range_start..=range_end.min(data.len().saturating_sub(1))];
                    let (status, extra) = if has_range {
                        (
                            "206 Partial Content",
                            format!(
                                "Content-Range: bytes {range_start}-{range_end}/{}\r\n",
                                data.len()
                            ),
                        )
                    } else {
                        ("200 OK", String::new())
                    };
                    let header = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nAccept-Ranges: {}\r\nContent-Disposition: attachment; filename=\"sample.bin\"\r\nConnection: close\r\n{extra}\r\n",
                        body.len(),
                        if support_range { "bytes" } else { "none" }
                    );
                    let _ = std::io::Write::write_all(&mut s, header.as_bytes());
                    let _ = std::io::Write::write_all(&mut s, body);
                });
            }
        });
        (format!("http://{addr}/file"), handle)
    }

    fn spawn_route_server(
        routes: HashMap<String, Vec<u8>>,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let routes = Arc::new(routes);
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming().take(64) {
                let Ok(mut s) = stream else { continue };
                let routes = routes.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let n = std::io::Read::read(&mut s, &mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .to_string();
                    let body = routes.get(&path).cloned();
                    let (status, data): (&str, Vec<u8>) = match body {
                        Some(d) => ("200 OK", d),
                        None => ("404 Not Found", Vec::new()),
                    };
                    let header = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = std::io::Write::write_all(&mut s, header.as_bytes());
                    let _ = std::io::Write::write_all(&mut s, &data);
                });
            }
        });
        (format!("http://{addr}"), handle)
    }

    fn isolated_manager(dir: &Path) -> DownloadManager {
        let file = dir.join("downloads.json");
        DownloadManager::new_at(Some(file.clone()), file)
    }

    /// 可控闸门 HTTP 服务：探针请求（Range: bytes=0-0）立即返回；
    /// 分片请求先发 206 响应头再等待闸门打开，用于验证有效连接数与排队调度。
    fn spawn_gated_server(
        data: Vec<u8>,
    ) -> (
        String,
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    ) {
        use std::sync::atomic::AtomicBool;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let data = Arc::new(data);
        let gate = Arc::new(AtomicBool::new(false));
        let gate_srv = gate.clone();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming().take(128) {
                let Ok(mut s) = stream else { continue };
                let data = data.clone();
                let gate = gate_srv.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let n = std::io::Read::read(&mut s, &mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let mut range_start = 0usize;
                    let mut range_end = data.len().saturating_sub(1);
                    let mut probe = true;
                    for line in req.lines() {
                        let low = line.to_ascii_lowercase();
                        if let Some(v) = low.strip_prefix("range: bytes=") {
                            let v = v.trim();
                            let mut parts = v.split('-');
                            if let Some(s0) = parts.next().and_then(|x| x.parse::<usize>().ok()) {
                                range_start = s0.min(data.len().saturating_sub(1));
                                if let Some(s1) = parts.next().and_then(|x| x.parse::<usize>().ok())
                                {
                                    range_end = s1.min(data.len().saturating_sub(1));
                                }
                                probe = range_start == 0 && range_end == 0;
                            }
                        }
                    }
                    let body = &data[range_start..=range_end.min(data.len().saturating_sub(1))];
                    let header = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nContent-Disposition: attachment; filename=\"gated.bin\"\r\nContent-Range: bytes {range_start}-{range_end}/{}\r\nConnection: close\r\n\r\n",
                        body.len(),
                        data.len()
                    );
                    let _ = std::io::Write::write_all(&mut s, header.as_bytes());
                    if !probe {
                        let deadline = Instant::now() + Duration::from_secs(10);
                        while !gate.load(Ordering::Relaxed) && Instant::now() < deadline {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    }
                    let _ = std::io::Write::write_all(&mut s, body);
                });
            }
        });
        (format!("http://{addr}/gated"), gate, handle)
    }

    #[test]
    fn queue_and_active_connections_with_gated_server() {
        let dir = std::env::temp_dir().join(format!("omall_dl_queue_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let data: Vec<u8> = (0..1024 * 1024 + 123).map(|i| (i % 251) as u8).collect();
        let (url, gate, srv) = spawn_gated_server(data.clone());
        let mut manager = isolated_manager(&dir);
        manager.configure_engine(4, 1);
        let out_dir = dir.join("out");
        let first = manager.add(&url, &out_dir).unwrap();
        let wait_start = Instant::now();
        loop {
            let snap = manager.snapshot();
            let t = snap.iter().find(|t| t.id == first).unwrap();
            if t.connections > 0 && t.connections <= 4 {
                break;
            }
            if wait_start.elapsed() > Duration::from_secs(10) {
                panic!("first task did not establish connections: {t:?}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let second = manager.add(&url, &out_dir).unwrap();
        manager.poll();
        let snap = manager.snapshot();
        assert_eq!(
            snap.iter().find(|t| t.id == second).unwrap().status,
            TaskStatus::Queued
        );
        assert_eq!(
            snap.iter().find(|t| t.id == first).unwrap().status,
            TaskStatus::Downloading
        );
        manager.pause(first);
        gate.store(true, Ordering::Relaxed);
        let wait_start = Instant::now();
        loop {
            manager.poll();
            let snap = manager.snapshot();
            let t = snap.iter().find(|t| t.id == second).unwrap();
            match t.status {
                TaskStatus::Completed => break,
                TaskStatus::Failed => panic!("second task failed: {:?}", t.error),
                _ => {}
            }
            if wait_start.elapsed() > Duration::from_secs(20) {
                panic!("second task not completed: {:?}", t.status);
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let done = manager
            .snapshot()
            .into_iter()
            .find(|t| t.id == second)
            .unwrap();
        assert_eq!(fs::read(&done.output_path).unwrap(), data);
        assert_eq!(done.connections, 0);
        let paused = manager
            .snapshot()
            .into_iter()
            .find(|t| t.id == first)
            .unwrap();
        assert_eq!(paused.status, TaskStatus::Paused);
        assert_eq!(paused.connections, 0);
        drop(manager);
        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }

    fn wait_task(manager: &mut DownloadManager, id: u64, timeout: Duration) -> TaskInfo {
        let start = Instant::now();
        loop {
            manager.poll();
            let snap = manager.snapshot();
            if let Some(t) = snap.into_iter().find(|t| t.id == id)
                && matches!(t.status, TaskStatus::Completed | TaskStatus::Failed)
            {
                return t;
            }
            if start.elapsed() > timeout {
                panic!("timeout waiting task");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn http_chunked_download_and_resume_sidecar() {
        let dir = std::env::temp_dir().join(format!("omall_dl_http_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let data: Vec<u8> = (0..3 * 1024 * 1024 + 12345)
            .map(|i| (i % 251) as u8)
            .collect();
        let (url, srv) = spawn_test_server(data.clone(), true);
        let mut manager = isolated_manager(&dir);
        let out_dir = dir.join("out");
        let id = manager.add(&url, &out_dir).unwrap();
        let t = wait_task(&mut manager, id, Duration::from_secs(20));
        assert_eq!(t.status, TaskStatus::Completed, "{:?}", t.error);
        let output = PathBuf::from(&t.output_path);
        assert_eq!(fs::read(&output).unwrap(), data);
        assert!(!sidecar_path(&output).exists());
        manager.delete_task(id, true).unwrap();
        manager.poll();
        assert!(!output.exists());
        assert!(manager.snapshot().is_empty());
        drop(manager);
        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_single_stream_without_range() {
        let dir = std::env::temp_dir().join(format!("omall_dl_single_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let data: Vec<u8> = vec![0x5a; 300 * 1024];
        let (url, srv) = spawn_test_server(data.clone(), false);
        let mut manager = isolated_manager(&dir);
        let id = manager.add(&url, &dir).unwrap();
        let t = wait_task(&mut manager, id, Duration::from_secs(20));
        assert_eq!(t.status, TaskStatus::Completed, "{:?}", t.error);
        assert_eq!(fs::read(&t.output_path).unwrap(), data);
        drop(manager);
        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pause_resume_and_speed_limit_lifecycle() {
        let dir = std::env::temp_dir().join(format!("omall_dl_life_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let data = vec![1u8; 4 * 1024 * 1024];
        let (url, srv) = spawn_test_server(data.clone(), true);
        let mut manager = isolated_manager(&dir);
        manager.set_speed_limit(Some(256 * 1024));
        let id = manager.add(&url, &dir).unwrap();
        std::thread::sleep(Duration::from_millis(220));
        manager.pause(id);
        std::thread::sleep(Duration::from_millis(150));
        let paused = manager.snapshot().into_iter().find(|t| t.id == id).unwrap();
        assert!(
            matches!(paused.status, TaskStatus::Paused | TaskStatus::Completed),
            "{:?}",
            paused.status
        );
        if paused.status == TaskStatus::Paused {
            manager.set_speed_limit(None);
            manager.resume(id);
        } else {
            manager.set_speed_limit(None);
        }
        let t = wait_task(&mut manager, id, Duration::from_secs(25));
        assert_eq!(t.status, TaskStatus::Completed, "{:?}", t.error);
        assert_eq!(fs::read(&t.output_path).unwrap(), data);
        manager.delete_task(id, false).unwrap();
        drop(manager);
        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hls_aes128_concurrent_download_merge() {
        use cbc::cipher::{BlockEncryptMut, KeyIvInit};
        let dir = std::env::temp_dir().join(format!("omall_dl_hls_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let key = b"0123456789abcdef".to_vec();
        let seg_plain: Vec<Vec<u8>> = vec![
            b"segment-zero-data".to_vec(),
            b"segment-one-payload".to_vec(),
            b"segment-two-content".to_vec(),
        ];
        let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
        for (i, plain) in seg_plain.iter().enumerate() {
            let iv = default_iv(i as u64);
            let cipher = cbc::Encryptor::<Aes128>::new_from_slices(&key, &iv).unwrap();
            let mut buf = plain.clone();
            buf.resize(plain.len() + 16, 0);
            let ct_len = cipher
                .encrypt_padded_mut::<Pkcs7>(&mut buf, plain.len())
                .unwrap()
                .len();
            buf.truncate(ct_len);
            routes.insert(format!("/hls/seg{i}.ts"), buf);
        }
        routes.insert("/hls/key.bin".into(), key.clone());
        let playlist = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXTINF:4,\nseg0.ts\n#EXTINF:4,\nseg1.ts\n#EXTINF:4,\nseg2.ts\n#EXT-X-ENDLIST\n";
        routes.insert("/hls/video.m3u8".into(), playlist.as_bytes().to_vec());
        let (base, srv) = spawn_route_server(routes);
        let url = format!("{base}/hls/video.m3u8");

        let mut manager = isolated_manager(&dir);
        let out_dir = dir.join("out");
        let id = manager.add(&url, &out_dir).unwrap();
        let t = wait_task(&mut manager, id, Duration::from_secs(20));
        assert_eq!(t.status, TaskStatus::Completed, "{:?}", t.error);
        assert_eq!(t.kind, TaskKind::M3u8);
        let output = PathBuf::from(&t.output_path);
        assert!(output.ends_with("video.ts"), "{}", output.display());
        let merged: Vec<u8> = seg_plain.concat();
        assert_eq!(fs::read(&output).unwrap(), merged);
        assert!(!out_dir.join(format!(".omall_dl_{id}")).exists());
        manager.delete_task(id, true).unwrap();
        manager.poll();
        assert!(!output.exists());
        drop(manager);
        drop(srv);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn torrent_file_add_pause_remove_smoke() {
        use librqbit::spawn_utils::BlockingSpawner;
        use librqbit::{CreateTorrentOptions, create_torrent};
        let dir = std::env::temp_dir().join(format!("omall_dl_bt_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src_file = dir.join("hello.txt");
        fs::write(&src_file, b"hello torrent payload").unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let torrent_bytes = rt.block_on(async {
            let spawner = BlockingSpawner::new(1);
            let res = create_torrent(
                &src_file,
                CreateTorrentOptions {
                    name: None,
                    trackers: Vec::new(),
                    piece_length: None,
                },
                &spawner,
            )
            .await
            .unwrap();
            res.as_bytes().unwrap()
        });
        let torrent_path = dir.join("hello.torrent");
        fs::write(&torrent_path, torrent_bytes).unwrap();
        let out_dir = dir.join("out");

        let mut manager = isolated_manager(&dir);
        let id = manager.add_torrent_file(&torrent_path, &out_dir).unwrap();
        let start = Instant::now();
        let mut resolved = None;
        while start.elapsed() < Duration::from_secs(20) {
            manager.poll();
            if let Some(t) = manager.snapshot().into_iter().find(|t| t.id == id) {
                if t.status == TaskStatus::Failed {
                    panic!("torrent failed: {:?}", t.error);
                }
                if !t.output_path.is_empty() && t.name.contains("hello") {
                    resolved = Some(t);
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let info = resolved.expect("torrent metadata did not resolve");
        assert_eq!(info.kind, TaskKind::Torrent);
        manager.pause(id);
        std::thread::sleep(Duration::from_millis(300));
        let paused = manager.snapshot().into_iter().find(|t| t.id == id).unwrap();
        assert_eq!(paused.status, TaskStatus::Paused);
        manager.delete_task(id, true).unwrap();
        manager.poll();
        assert!(manager.snapshot().is_empty());
        drop(manager);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_task_rejects_output_outside_save_dir() {
        let dir = std::env::temp_dir().join(format!("omall_dl_guard_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let save_dir = dir.join("save");
        fs::create_dir_all(&save_dir).unwrap();
        let outside = dir.join("outside.txt");
        fs::write(&outside, b"keep").unwrap();
        let manager = isolated_manager(&dir);
        {
            let mut s = lock(&manager.shared);
            s.next_id = 2;
            s.tasks.push(TaskRec {
                id: 1,
                kind: TaskKind::Http,
                source: String::new(),
                name: "outside.txt".into(),
                save_dir: save_dir.to_string_lossy().to_string(),
                output_path: outside.to_string_lossy().to_string(),
                status: TaskStatus::Completed,
                error: None,
                created_at: 0,
                files: vec![outside.to_string_lossy().to_string()],
                selecting: false,
                torrent_files: Vec::new(),
                progress: Arc::new(Progress::default()),
            });
            s.persist_version += 1;
        }
        let err = manager.delete_task(1, true).unwrap_err();
        assert!(err.contains("保存目录之外"), "{err}");
        assert!(outside.exists());
        assert_eq!(manager.snapshot().len(), 1);
        let _ = manager.delete_task(1, false);
        assert!(outside.exists());
        drop(manager);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_in_save_dir_rejects_dotdot_and_accepts_new_subpaths() {
        let dir = std::env::temp_dir().join(format!("omall_dl_paths_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let save_dir = dir.join("save");
        fs::create_dir_all(save_dir.join("sub")).unwrap();
        let outside = dir.join("outside.txt");
        fs::write(&outside, b"keep").unwrap();
        // 父目录存在：.. 解析后越界
        let escape = save_dir
            .join("sub")
            .join("..")
            .join("..")
            .join("outside.txt");
        assert!(ensure_in_save_dir(&escape, &save_dir).is_err());
        // 父目录不存在：带 .. 的词法路径不再放行
        let missing = save_dir.join("missing").join("..").join("evil.txt");
        assert!(ensure_in_save_dir(&missing, &save_dir).is_err());
        assert!(ensure_in_save_dir(&save_dir, &save_dir).is_err());
        assert!(ensure_in_save_dir(&save_dir.join("ok.txt"), &save_dir).is_ok());
        assert!(ensure_in_save_dir(&save_dir.join("new").join("ok.txt"), &save_dir).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    fn sample_persisted(
        id: u64,
        save_dir: &Path,
        output: String,
        files: Vec<String>,
    ) -> PersistedTask {
        PersistedTask {
            id,
            kind: TaskKind::Http,
            source: "https://example.com/a".into(),
            name: "a.bin".into(),
            save_dir: save_dir.to_string_lossy().to_string(),
            output_path: output,
            status: TaskStatus::Completed,
            error: None,
            created_at: 0,
            total: 10,
            done: 10,
            files,
        }
    }

    #[test]
    fn restore_task_rejects_paths_outside_configured_dir() {
        let dir = std::env::temp_dir().join(format!("omall_dl_restore_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let base = dir.join("base");
        let outside = dir.join("outside");
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let base_canon = fs::canonicalize(&base).unwrap();
        let ok_file = base.join("a.bin");
        let ok_path = ok_file.to_string_lossy().to_string();

        let valid = sample_persisted(1, &base, ok_path.clone(), vec![ok_path.clone()]);
        assert_eq!(restore_task(valid, &base_canon).unwrap().id, 1);

        let bad_dir = sample_persisted(2, &outside, String::new(), Vec::new());
        assert!(restore_task(bad_dir, &base_canon).is_none());

        let evil = outside.join("evil.txt").to_string_lossy().to_string();
        let bad_output = sample_persisted(3, &base, evil.clone(), Vec::new());
        assert!(restore_task(bad_output, &base_canon).is_none());

        let bad_files = sample_persisted(4, &base, String::new(), vec![evil]);
        assert!(restore_task(bad_files, &base_canon).is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hls_playlist_fingerprint_changes_with_source() {
        let base = Url::parse("https://example.com/v/index.m3u8").unwrap();
        let a = parse_media_playlist(
            "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\"\n#EXTINF:4,\nseg0.ts\n#EXTINF:4,\nseg1.ts\n",
            &base,
        )
        .unwrap();
        let b = parse_media_playlist(
            "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\"\n#EXTINF:4,\nseg0.ts\n#EXTINF:4,\nseg1.ts\n",
            &base,
        )
        .unwrap();
        assert_eq!(playlist_fingerprint(&a), playlist_fingerprint(&b));
        let changed_seg = parse_media_playlist(
            "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\"\n#EXTINF:4,\nseg0.ts\n#EXTINF:4,\nseg9.ts\n",
            &base,
        )
        .unwrap();
        assert_ne!(playlist_fingerprint(&a), playlist_fingerprint(&changed_seg));
        let changed_key = parse_media_playlist(
            "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k2.bin\"\n#EXTINF:4,\nseg0.ts\n#EXTINF:4,\nseg1.ts\n",
            &base,
        )
        .unwrap();
        assert_ne!(playlist_fingerprint(&a), playlist_fingerprint(&changed_key));
    }
}
