//! 文件下载引擎：HTTP 多连接 Range 分片（断点信息本地持久化 + 全局令牌桶限速）、
//! HLS/m3u8 并发分片下载与 AES-128-CBC 解密合并、BT/磁力（librqbit：DHT/Tracker/PEX/多对端）。

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aes::Aes128;
use cbc::Decryptor;
use cbc::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use librqbit::api::TorrentIdOrHash;
use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ListenerOptions, ManagedTorrent, Session,
    SessionOptions, TorrentStatsState,
};
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_RANGE, HeaderMap, RANGE};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::task::{AbortHandle, JoinSet};
use url::Url;

use crate::prefs::Prefs;

const HTTP_CONNECTIONS: usize = 8;
const HTTP_CHUNK_MIN: u64 = 256 * 1024;
const HTTP_CHUNK_MAX: u64 = 8 * 1024 * 1024;
const HLS_CONNECTIONS: usize = 8;
const RETRIES: usize = 5;
const RETRY_BASE_MS: u64 = 500;
const MAX_PLAYLIST_BYTES: usize = 16 * 1024 * 1024;
const USER_AGENT: &str = concat!("OneSoft/", env!("CARGO_PKG_VERSION"), " (download)");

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
}

#[derive(Default)]
pub struct Progress {
    done: AtomicU64,
    total: AtomicU64,
    done_units: AtomicU64,
    total_units: AtomicU64,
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
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct PersistedTask {
    id: u64,
    kind: TaskKind,
    source: String,
    name: String,
    save_dir: String,
    #[serde(default)]
    output_path: String,
    status: TaskStatus,
    #[serde(default)]
    error: Option<String>,
    created_at: u64,
    #[serde(default)]
    total: u64,
    #[serde(default)]
    done: u64,
    #[serde(default)]
    files: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct PersistFile {
    #[serde(default)]
    speed_limit: Option<u64>,
    #[serde(default)]
    next_id: u64,
    #[serde(default)]
    tasks: Vec<PersistedTask>,
}

struct Shared {
    tasks: Vec<TaskRec>,
    next_id: u64,
    speed_limit: Option<u64>,
    persist_version: u64,
    controls: HashMap<u64, Control>,
    session: Option<Arc<Session>>,
    client: Client,
}

pub struct DownloadManager {
    runtime: Option<tokio::runtime::Runtime>,
    shared: Arc<Mutex<Shared>>,
    limiter: Arc<SpeedLimiter>,
    session_lock: Arc<tokio::sync::Mutex<()>>,
    persist_sibling: Option<PathBuf>,
    persist_fallback: PathBuf,
    last_persist_version: u64,
}

impl Drop for DownloadManager {
    fn drop(&mut self) {
        if let Some(rt) = self.runtime.take() {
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

fn classify_source(src: &str) -> Result<(TaskKind, String, Option<Vec<u8>>), String> {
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

fn persist_paths() -> (Option<PathBuf>, PathBuf) {
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("downloads.json")));
    (sibling, Prefs::dir().join("downloads.json"))
}

fn read_persist(sibling: &Option<PathBuf>, fallback: &Path) -> PersistFile {
    if let Some(p) = sibling
        && let Ok(text) = fs::read_to_string(p)
        && let Ok(f) = serde_json::from_str::<PersistFile>(&text)
    {
        return f;
    }
    if let Ok(text) = fs::read_to_string(fallback)
        && let Ok(f) = serde_json::from_str::<PersistFile>(&text)
    {
        return f;
    }
    PersistFile::default()
}

fn build_client() -> Client {
    Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .pool_max_idle_per_host(HTTP_CONNECTIONS + 2)
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .unwrap_or_else(|_| Client::new())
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
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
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
    if s.chars().count() > 120 {
        s = s.chars().take(120).collect();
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
    for i in 1..10_000u32 {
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
    let seg = u
        .path_segments()?
        .filter(|s| !s.is_empty())
        .last()?;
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
    save_dir.join(format!(".onesoft_dl_{id}"))
}

fn safe_delete(path: &Path, save_dir: &Path) {
    if path.as_os_str().is_empty() {
        return;
    }
    if path == save_dir {
        return;
    }
    if path.is_dir() {
        if path.starts_with(save_dir) {
            let _ = fs::remove_dir_all(path);
        }
    } else if path.is_file() {
        let _ = fs::remove_file(path);
    }
}

impl DownloadManager {
    pub fn new() -> Self {
        let (persist_sibling, persist_fallback) = persist_paths();
        Self::new_at(persist_sibling, persist_fallback)
    }

    fn new_at(persist_sibling: Option<PathBuf>, persist_fallback: PathBuf) -> Self {
        let loaded = read_persist(&persist_sibling, &persist_fallback);
        let speed_limit = loaded.speed_limit;
        let mut tasks = Vec::new();
        let mut max_id = 0u64;
        for p in loaded.tasks {
            max_id = max_id.max(p.id);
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
            tasks.push(TaskRec {
                id: p.id,
                kind: p.kind,
                source: p.source,
                name: p.name,
                save_dir: p.save_dir,
                output_path: p.output_path,
                status,
                error: p.error,
                created_at: p.created_at,
                files: p.files,
                progress,
            });
        }
        let next_id = loaded.next_id.max(max_id + 1).max(1);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("onesoft-download")
            .enable_all()
            .build()
            .ok();
        let shared = Arc::new(Mutex::new(Shared {
            tasks,
            next_id,
            speed_limit,
            persist_version: 0,
            controls: HashMap::new(),
            session: None,
            client: build_client(),
        }));
        Self {
            runtime,
            shared,
            limiter: Arc::new(SpeedLimiter::new(speed_limit)),
            session_lock: Arc::new(tokio::sync::Mutex::new(())),
            persist_sibling,
            persist_fallback,
            last_persist_version: 0,
        }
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

    /// UI 定时调用：按需把任务状态写入 downloads.json。
    pub fn poll(&mut self) {
        self.maybe_persist();
    }

    pub fn add(&mut self, raw_source: &str, save_dir: &Path) -> Result<u64, String> {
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
                progress,
            });
            s.persist_version += 1;
        }
        self.resume(id);
        Ok(id)
    }

    pub fn add_torrent_file(&mut self, path: &Path, save_dir: &Path) -> Result<u64, String> {
        self.add(&path.to_string_lossy(), save_dir)
    }

    pub fn resume(&self, id: u64) {
        let Some(rt) = self.runtime.as_ref() else {
            self.set_failed(id, "下载运行时不可用".into());
            return;
        };
        enum Start {
            Http { source: String, save_dir: String, output: String, progress: Arc<Progress> },
            Hls { source: String, save_dir: String, output: String, progress: Arc<Progress> },
            Torrent(Option<Arc<ManagedTorrent>>),
        }
        let start = {
            let mut s = lock(&self.shared);
            let Some(pos) = s.tasks.iter().position(|t| t.id == id) else {
                return;
            };
            if matches!(
                s.tasks[pos].status,
                TaskStatus::Downloading | TaskStatus::Completed
            ) {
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
            match kind {
                TaskKind::Http => Start::Http {
                    source,
                    save_dir,
                    output,
                    progress,
                },
                TaskKind::M3u8 => Start::Hls {
                    source,
                    save_dir,
                    output,
                    progress,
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
            Start::Http { source, save_dir, output, progress } => {
                let shared = self.shared.clone();
                let limiter = self.limiter.clone();
                let client = lock(&self.shared).client.clone();
                let join = rt.spawn(run_http_task(
                    shared.clone(), limiter, client, id, source, save_dir, output, progress,
                ));
                let abort = join.abort_handle();
                let mut s = lock(&self.shared);
                if s.tasks.iter().any(|t| t.id == id) {
                    s.controls.insert(id, Control::Abort(abort));
                } else {
                    abort.abort();
                }
            }
            Start::Hls { source, save_dir, output, progress } => {
                let shared = self.shared.clone();
                let limiter = self.limiter.clone();
                let client = lock(&self.shared).client.clone();
                let join = rt.spawn(run_hls_task(
                    shared.clone(), limiter, client, id, source, save_dir, output, progress,
                ));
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
                    rt.spawn(async move {
                        let _ = session.unpause(&handle).await;
                    });
                } else {
                    self.set_failed(id, "BT 引擎尚未初始化".into());
                }
            }
            Start::Torrent(None) => {
                let shared = self.shared.clone();
                let session_lock = self.session_lock.clone();
                let join = rt.spawn(run_torrent_add(shared.clone(), session_lock, id));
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
                if let (Some(rt), Some(session)) = (self.runtime.as_ref(), session) {
                    rt.spawn(async move {
                        let _ = session.pause(&handle).await;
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
        let temp_dir = hls_temp_dir(&save_dir, task.id);
        let sidecar = if task.output_path.is_empty() {
            None
        } else {
            Some(sidecar_path(Path::new(&task.output_path)))
        };
        match &control {
            Some(Control::Abort(h)) => {
                h.abort();
                if task.status.is_active()
                    && let Some(rt) = self.runtime.as_ref()
                {
                    let out = if delete_files {
                        Some(task.output_path.clone())
                    } else {
                        None
                    };
                    let temp = temp_dir.clone();
                    let sc = sidecar.clone();
                    rt.spawn(async move {
                        // 等待被中止的任务释放文件句柄后再删除（Windows 不允许删除仍被打开的文件）。
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        if let Some(sc) = sc {
                            let _ = tokio::fs::remove_file(sc).await;
                        }
                        let _ = tokio::fs::remove_dir_all(&temp).await;
                        if let Some(out) = out
                            && !out.is_empty()
                        {
                            let _ = tokio::fs::remove_file(&out).await;
                        }
                    });
                    return Ok(());
                }
            }
            Some(Control::Torrent { torrent_id, .. }) => {
                let tid = *torrent_id;
                let session = lock(&self.shared).session.clone();
                if let (Some(rt), Some(session)) = (self.runtime.as_ref(), session) {
                    rt.spawn(async move {
                        let _ = session
                            .delete(TorrentIdOrHash::Id(tid), delete_files)
                            .await;
                    });
                    if let Some(sc) = sidecar {
                        let _ = fs::remove_file(sc);
                    }
                    let _ = fs::remove_dir_all(&temp_dir);
                    return Ok(());
                }
            }
            None => {}
        }
        if let Some(sc) = sidecar {
            let _ = fs::remove_file(sc);
        }
        let _ = fs::remove_dir_all(&temp_dir);
        if delete_files {
            match task.kind {
                TaskKind::Http | TaskKind::M3u8 => {
                    if !task.output_path.is_empty() {
                        let _ = fs::remove_file(&task.output_path);
                    }
                }
                TaskKind::Torrent | TaskKind::Magnet => {
                    for f in &task.files {
                        safe_delete(Path::new(f), &save_dir);
                    }
                    if !task.output_path.is_empty() {
                        safe_delete(Path::new(&task.output_path), &save_dir);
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

#[derive(Serialize, Deserialize)]
struct HttpSidecar {
    total: u64,
    chunk_size: u64,
    done: Vec<u64>,
}

fn adaptive_chunk_size(total: u64) -> u64 {
    let target = total / (HTTP_CONNECTIONS as u64 * 4).max(1);
    target.clamp(HTTP_CHUNK_MIN, HTTP_CHUNK_MAX)
}

fn parse_content_range_total(v: &str) -> Option<u64> {
    let slash = v.rfind('/')?;
    let tail = v[slash + 1..].trim();
    if tail == "*" {
        return None;
    }
    tail.parse().ok()
}

fn filename_from_headers(headers: &HeaderMap, final_url: &str) -> Option<String> {
    if let Some(cd) = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
    {
        for part in cd.split(';') {
            let part = part.trim();
            if let Some(v) = part.strip_prefix("filename*=") {
                let v = v.trim_matches('"');
                let decoded = v.splitn(3, '\'').nth(2).unwrap_or(v);
                return Some(percent_decode(decoded));
            }
        }
        for part in cd.split(';') {
            if let Some(v) = part.trim().strip_prefix("filename=") {
                return Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
            }
        }
    }
    Url::parse(final_url).ok().and_then(|u| url_basename(&u))
}

async fn probe_http(
    client: &Client,
    url: &str,
) -> Result<(u64, bool, Option<String>), String> {
    let resp = client
        .get(url)
        .header(RANGE, "bytes=0-0")
        .send()
        .await
        .map_err(|e| format!("连接服务器失败：{e}"))?;
    let status = resp.status();
    let final_url = resp.url().to_string();
    let filename = filename_from_headers(resp.headers(), &final_url);
    if status == StatusCode::PARTIAL_CONTENT {
        let total = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_total)
            .unwrap_or(0);
        drop(resp);
        Ok((total, total > 0, filename))
    } else if status.is_success() {
        let total = resp
            .content_length()
            .or_else(|| {
                resp.headers()
                    .get(reqwest::header::CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse().ok())
            })
            .unwrap_or(0);
        drop(resp);
        Ok((total, false, filename))
    } else {
        Err(format!("服务器返回 HTTP {}", status.as_u16()))
    }
}

struct HttpCtx {
    client: Client,
    limiter: Arc<SpeedLimiter>,
    url: String,
    total: u64,
    chunk_size: u64,
    n_chunks: usize,
    file: Arc<tokio::sync::Mutex<tokio::fs::File>>,
    done: Mutex<Vec<bool>>,
    next: AtomicUsize,
    sidecar: PathBuf,
    progress: Arc<Progress>,
}

fn save_http_sidecar(
    path: &Path,
    total: u64,
    chunk_size: u64,
    done: &[u64],
) -> std::io::Result<()> {
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    let data = HttpSidecar {
        total,
        chunk_size,
        done: done.to_vec(),
    };
    let text = serde_json::to_string(&data)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    fs::write(&tmp, text)?;
    let _ = fs::remove_file(path);
    fs::rename(&tmp, path)
}

async fn write_at(
    file: &tokio::sync::Mutex<tokio::fs::File>,
    offset: u64,
    data: &[u8],
) -> Result<(), String> {
    let mut f = file.lock().await;
    f.seek(std::io::SeekFrom::Start(offset))
        .await
        .map_err(|e| format!("定位写入位置失败：{e}"))?;
    f.write_all(data)
        .await
        .map_err(|e| format!("写入文件失败：{e}"))
}

async fn fetch_chunk_once(
    ctx: &HttpCtx,
    start: u64,
    end_ex: u64,
) -> Result<(), (String, u64)> {
    let len = end_ex - start;
    let resp = ctx
        .client
        .get(&ctx.url)
        .header(RANGE, format!("bytes={}-{}", start, end_ex - 1))
        .send()
        .await
        .map_err(|e| (format!("连接失败：{e}"), 0))?;
    let status = resp.status();
    if !(status == StatusCode::PARTIAL_CONTENT || status.is_success()) {
        return Err((format!("HTTP {}", status.as_u16()), 0));
    }
    if status == StatusCode::OK && len != ctx.total {
        return Err(("服务器不支持 Range 分块下载".to_string(), 0));
    }
    let mut resp = resp;
    let mut written = 0u64;
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if written >= len {
                    break;
                }
                let take = ((len - written) as usize).min(chunk.len());
                let slice = &chunk[..take];
                write_at(&ctx.file, start + written, slice)
                    .await
                    .map_err(|e| (e, written))?;
                ctx.limiter.acquire(slice.len() as u64).await;
                ctx.progress.add_done(slice.len() as u64);
                written += take as u64;
                if written >= len {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => return Err((format!("读取数据失败：{e}"), written)),
        }
    }
    if written < len {
        Err((format!("数据不完整（{written}/{len} 字节）"), written))
    } else {
        Ok(())
    }
}

async fn http_worker(ctx: Arc<HttpCtx>) -> Result<(), String> {
    loop {
        let idx = {
            let done = lock(&ctx.done);
            let mut found = None;
            loop {
                let i = ctx.next.fetch_add(1, Ordering::Relaxed);
                if i >= ctx.n_chunks {
                    break;
                }
                if !done[i] {
                    found = Some(i);
                    break;
                }
            }
            found
        };
        let Some(idx) = idx else {
            return Ok(());
        };
        let start = idx as u64 * ctx.chunk_size;
        let end_ex = (start + ctx.chunk_size).min(ctx.total);
        let mut last_err = String::new();
        let mut ok = false;
        for attempt in 0..=RETRIES {
            match fetch_chunk_once(&ctx, start, end_ex).await {
                Ok(()) => {
                    ok = true;
                    break;
                }
                Err((e, written)) => {
                    if written > 0 {
                        ctx.progress.sub_done(written);
                    }
                    last_err = e;
                    if attempt < RETRIES {
                        tokio::time::sleep(retry_delay(attempt)).await;
                    }
                }
            }
        }
        if !ok {
            return Err(format!("分片 {} 下载失败：{last_err}", idx + 1));
        }
        // 在持有 done 锁时原子更新并写出侧车，避免多线程并发写同一 .tmp 文件或旧快照覆盖新快照。
        let mut d = lock(&ctx.done);
        d[idx] = true;
        let done_list: Vec<u64> = d
            .iter()
            .enumerate()
            .filter_map(|(i, &b)| b.then_some(i as u64))
            .collect();
        save_http_sidecar(&ctx.sidecar, ctx.total, ctx.chunk_size, &done_list)
            .map_err(|e| format!("写入断点信息失败：{e}"))?;
    }
}

async fn run_chunked_http(
    client: &Client,
    limiter: &Arc<SpeedLimiter>,
    url: &str,
    output: &Path,
    total: u64,
    progress: Arc<Progress>,
) -> Result<(), String> {
    let chunk_size = adaptive_chunk_size(total);
    let n_chunks = total.div_ceil(chunk_size) as usize;
    let sidecar = sidecar_path(output);
    let trust_existing = tokio::fs::metadata(output)
        .await
        .map(|m| m.len() == total)
        .unwrap_or(false);
    let mut done = vec![false; n_chunks];
    let mut existing_done = 0u64;
    if trust_existing
        && let Ok(text) = fs::read_to_string(&sidecar)
        && let Ok(sc) = serde_json::from_str::<HttpSidecar>(&text)
        && sc.total == total
        && sc.chunk_size == chunk_size
    {
        for idx in sc.done {
            let i = idx as usize;
            if i < n_chunks && !done[i] {
                done[i] = true;
                existing_done += (total.min((idx + 1) * chunk_size) - idx * chunk_size).max(0);
            }
        }
    }
    let file = tokio::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(output)
        .await
        .map_err(|e| format!("创建目标文件失败：{e}"))?;
    file.set_len(total)
        .await
        .map_err(|e| format!("预分配文件失败：{e}"))?;
    progress.set_total(total);
    progress.set_units(0, 0);
    progress.set_done(existing_done);
    let ctx = Arc::new(HttpCtx {
        client: client.clone(),
        limiter: limiter.clone(),
        url: url.to_string(),
        total,
        chunk_size,
        n_chunks,
        file: Arc::new(tokio::sync::Mutex::new(file)),
        done: Mutex::new(done),
        next: AtomicUsize::new(0),
        sidecar: sidecar.clone(),
        progress: progress.clone(),
    });
    let workers = HTTP_CONNECTIONS.min(n_chunks).max(1);
    let mut set = JoinSet::new();
    for _ in 0..workers {
        let ctx = ctx.clone();
        set.spawn(http_worker(ctx));
    }
    let mut first_err: Option<String> = None;
    while let Some(res) = set.join_next().await {
        match res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
                set.abort_all();
            }
            Err(e) if e.is_cancelled() => {}
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(format!("下载线程异常：{e}"));
                }
                set.abort_all();
            }
        }
    }
    if let Some(e) = first_err {
        return Err(e);
    }
    let _ = tokio::fs::remove_file(&sidecar).await;
    progress.set_done(total);
    Ok(())
}

async fn run_single_http(
    client: &Client,
    limiter: &Arc<SpeedLimiter>,
    url: &str,
    output: &Path,
    total: u64,
    progress: Arc<Progress>,
) -> Result<(), String> {
    let mut last_err = String::new();
    for attempt in 0..=RETRIES {
        let existing = tokio::fs::metadata(output).await.map(|m| m.len()).unwrap_or(0);
        if total > 0 && existing >= total {
            progress.set_total(total);
            progress.set_done(total);
            return Ok(());
        }
        let start = if total > 0 { existing.min(total) } else { existing };
        let mut req = client.get(url);
        if start > 0 {
            req = req.header(RANGE, format!("bytes={start}-"));
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("连接失败：{e}");
                if attempt < RETRIES {
                    tokio::time::sleep(retry_delay(attempt)).await;
                }
                continue;
            }
        };
        let status = resp.status();
        if !(status == StatusCode::PARTIAL_CONTENT || status.is_success()) {
            last_err = format!("HTTP {}", status.as_u16());
            if attempt < RETRIES && retryable_status(status) {
                tokio::time::sleep(retry_delay(attempt)).await;
                continue;
            }
            return Err(last_err);
        }
        let mut file_start = start;
        if status == StatusCode::OK && start > 0 {
            // 服务器忽略 Range，只能从头开始
            file_start = 0;
        }
        let mut opts = tokio::fs::OpenOptions::new();
        opts.create(true).write(true);
        if file_start == 0 {
            opts.truncate(true);
        } else {
            opts.append(true);
        }
        let mut file = match opts.open(output).await {
            Ok(f) => f,
            Err(e) => return Err(format!("打开目标文件失败：{e}")),
        };
        progress.set_total(total);
        progress.set_done(file_start);
        let mut resp = resp;
        let mut failed: Option<String> = None;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = file.write_all(&chunk).await {
                        failed = Some(format!("写入文件失败：{e}"));
                        break;
                    }
                    limiter.acquire(chunk.len() as u64).await;
                    progress.add_done(chunk.len() as u64);
                }
                Ok(None) => break,
                Err(e) => {
                    failed = Some(format!("读取数据失败：{e}"));
                    break;
                }
            }
        }
        let _ = file.flush().await;
        match failed {
            None => {
                let done = progress.done();
                if total == 0 {
                    progress.set_total(done);
                }
                return Ok(());
            }
            Some(e) => {
                last_err = e;
                if attempt < RETRIES {
                    tokio::time::sleep(retry_delay(attempt)).await;
                }
            }
        }
    }
    Err(format!("下载失败：{last_err}"))
}

#[allow(clippy::too_many_arguments)]
async fn run_http_task(
    shared: Arc<Mutex<Shared>>,
    limiter: Arc<SpeedLimiter>,
    client: Client,
    id: u64,
    source: String,
    save_dir: String,
    existing_output: String,
    progress: Arc<Progress>,
) {
    let result = async {
        let (total, accept_ranges, header_name) = probe_http(&client, &source).await?;
        let save_dir_path = PathBuf::from(&save_dir);
        tokio::fs::create_dir_all(&save_dir_path)
            .await
            .map_err(|e| format!("创建保存目录失败：{e}"))?;
        let output = if existing_output.is_empty() {
            let base = sanitize_filename(&header_name.unwrap_or_else(|| "download.bin".into()));
            unique_path(&save_dir_path, &base)
        } else {
            PathBuf::from(&existing_output)
        };
        let name = output
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "下载文件".into());
        {
            let mut s = lock(&shared);
            if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
                if t.output_path != output.to_string_lossy()
                    || t.name != name
                    || t.progress.total() != total
                {
                    t.name = name;
                    t.output_path = output.to_string_lossy().to_string();
                    t.files = vec![output.to_string_lossy().to_string()];
                    t.progress.set_total(total);
                    s.persist_version += 1;
                }
            }
        }
        if accept_ranges && total > 0 {
            run_chunked_http(&client, &limiter, &source, &output, total, progress.clone()).await
        } else {
            run_single_http(&client, &limiter, &source, &output, total, progress.clone()).await
        }
    }
    .await;
    finish_download(&shared, id, result);
}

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
            t.status = TaskStatus::Completed;
            t.error = None;
        }
        Err(e) => {
            t.status = TaskStatus::Failed;
            t.error = Some(e);
        }
    }
    s.persist_version += 1;
}

// ---------------------------------------------------------------------------
// HLS / m3u8 并发分片 + AES-128 解密
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct HlsKey {
    uri: String,
    iv: Option<[u8; 16]>,
}

struct HlsSegment {
    url: String,
    key: Option<Arc<HlsKey>>,
    seq: u64,
}

struct HlsPlaylist {
    segments: Vec<HlsSegment>,
    init_url: Option<String>,
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut parts = Vec::new();
    for c in s.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                cur.push(c);
            }
            ',' if !in_quotes => {
                parts.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    for part in parts {
        if let Some((k, v)) = part.split_once('=') {
            out.push((
                k.trim().to_ascii_uppercase(),
                v.trim().trim_matches('"').to_string(),
            ));
        }
    }
    out
}

fn parse_iv_hex(s: &str) -> Option<[u8; 16]> {
    let h = s.trim().trim_start_matches("0x").trim_start_matches("0X");
    if h.len() > 32 || h.is_empty() {
        return None;
    }
    let padded = format!("{h:0>32}");
    let mut iv = [0u8; 16];
    for i in 0..16 {
        iv[i] = u8::from_str_radix(&padded[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(iv)
}

fn parse_media_playlist(text: &str, base: &Url) -> Result<HlsPlaylist, String> {
    let mut segments = Vec::new();
    let mut init_url: Option<String> = None;
    let mut current_key: Option<Arc<HlsKey>> = None;
    let mut media_sequence: u64 = 0;
    let mut next_seq: Option<u64> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            media_sequence = rest.trim().parse().unwrap_or(0);
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            let attrs = parse_attrs(rest);
            let method = attrs
                .iter()
                .find(|(k, _)| k == "METHOD")
                .map(|(_, v)| v.to_ascii_uppercase())
                .unwrap_or_default();
            if method == "NONE" {
                current_key = None;
            } else if method == "AES-128" {
                let uri = attrs
                    .iter()
                    .find(|(k, _)| k == "URI")
                    .map(|(_, v)| v.clone())
                    .ok_or_else(|| "AES-128 加密缺少密钥 URI".to_string())?;
                let abs = base
                    .join(&uri)
                    .map_err(|e| format!("密钥地址无效：{e}"))?
                    .to_string();
                let iv = attrs
                    .iter()
                    .find(|(k, _)| k == "IV")
                    .and_then(|(_, v)| parse_iv_hex(v));
                current_key = Some(Arc::new(HlsKey { uri: abs, iv }));
            } else {
                return Err(format!("不支持的 HLS 加密方式：{method}"));
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            let attrs = parse_attrs(rest);
            if let Some((_, uri)) = attrs.iter().find(|(k, _)| k == "URI") {
                init_url = Some(
                    base.join(uri)
                        .map_err(|e| format!("初始化分片地址无效：{e}"))?
                        .to_string(),
                );
            }
            continue;
        }
        if line.starts_with("#EXT-X-BYTERANGE") {
            return Err("暂不支持包含 EXT-X-BYTERANGE 的 m3u8 播放列表".into());
        }
        if line.starts_with('#') {
            continue;
        }
        let abs = base
            .join(line)
            .map_err(|e| format!("分片地址无效：{e}"))?
            .to_string();
        let seq = next_seq.unwrap_or(media_sequence + segments.len() as u64);
        next_seq = Some(seq + 1);
        segments.push(HlsSegment {
            url: abs,
            key: current_key.clone(),
            seq,
        });
    }
    Ok(HlsPlaylist {
        segments,
        init_url,
    })
}

fn parse_master_variants(text: &str, base: &Url) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let mut want = false;
    let mut bandwidth = 0u64;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with("#EXT-X-STREAM-INF:") {
            let attrs = parse_attrs(&line["#EXT-X-STREAM-INF:".len()..]);
            bandwidth = attrs
                .iter()
                .find(|(k, _)| k == "BANDWIDTH")
                .and_then(|(_, v)| v.parse().ok())
                .unwrap_or(0);
            want = true;
        } else if want && !line.is_empty() && !line.starts_with('#') {
            if let Ok(abs) = base.join(line) {
                out.push((bandwidth, abs.to_string()));
            }
            want = false;
        }
    }
    out
}

async fn fetch_bytes_once(
    client: &Client,
    limiter: &SpeedLimiter,
    url: &str,
    max_bytes: Option<usize>,
) -> Result<Vec<u8>, String> {
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("连接失败：{e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("读取数据失败：{e}"))? {
        limiter.acquire(chunk.len() as u64).await;
        out.extend_from_slice(&chunk);
        if let Some(max) = max_bytes
            && out.len() > max
        {
            return Err("响应内容过大".into());
        }
    }
    Ok(out)
}

async fn fetch_bytes_with_retry(
    client: &Client,
    limiter: &SpeedLimiter,
    url: &str,
    max_bytes: Option<usize>,
) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for attempt in 0..=RETRIES {
        match fetch_bytes_once(client, limiter, url, max_bytes).await {
            Ok(b) => return Ok(b),
            Err(e) => {
                last = e;
                if attempt < RETRIES {
                    tokio::time::sleep(retry_delay(attempt)).await;
                }
            }
        }
    }
    Err(last)
}

async fn fetch_hls_playlist(
    client: &Client,
    limiter: &SpeedLimiter,
    url: &str,
) -> Result<(HlsPlaylist, String), String> {
    let mut cur = url.to_string();
    for _ in 0..4 {
        let bytes = fetch_bytes_with_retry(client, limiter, &cur, Some(MAX_PLAYLIST_BYTES)).await?;
        let text = String::from_utf8_lossy(&bytes).to_string();
        if text.contains("#EXT-X-STREAM-INF") {
            let base = Url::parse(&cur).map_err(|e| format!("播放列表地址无效：{e}"))?;
            let variants = parse_master_variants(&text, &base);
            let Some((_, best)) = variants.into_iter().max_by_key(|(bw, _)| *bw) else {
                return Err("主播放列表中没有可用的清晰度".into());
            };
            cur = best;
            continue;
        }
        let base = Url::parse(&cur).map_err(|e| format!("播放列表地址无效：{e}"))?;
        let playlist = parse_media_playlist(&text, &base)?;
        if playlist.segments.is_empty() {
            return Err("播放列表中没有分片".into());
        }
        return Ok((playlist, cur));
    }
    Err("播放列表嵌套层级过多".into())
}

fn default_iv(seq: u64) -> [u8; 16] {
    let mut iv = [0u8; 16];
    iv[8..16].copy_from_slice(&seq.to_be_bytes());
    iv
}

fn decrypt_hls_segment(data: Vec<u8>, key: &[u8], iv: &[u8; 16]) -> Result<Vec<u8>, String> {
    let cipher = Decryptor::<Aes128>::new_from_slices(key, iv)
        .map_err(|_| "AES-128 密钥长度错误".to_string())?;
    let mut buf = data;
    let len = {
        let pt = cipher
            .decrypt_padded_mut::<Pkcs7>(&mut buf)
            .map_err(|_| "AES-128 解密失败（密钥/IV 或填充无效）".to_string())?;
        pt.len()
    };
    buf.truncate(len);
    Ok(buf)
}

struct HlsCtx {
    client: Client,
    limiter: Arc<SpeedLimiter>,
    segments: Vec<HlsSegment>,
    pending: Vec<usize>,
    next: AtomicUsize,
    keys: Mutex<HashMap<String, Arc<Vec<u8>>>>,
    temp_dir: PathBuf,
    progress: Arc<Progress>,
}

async fn hls_key(ctx: &HlsCtx, key: &HlsKey) -> Result<Arc<Vec<u8>>, String> {
    if let Some(k) = lock(&ctx.keys).get(&key.uri).cloned() {
        return Ok(k);
    }
    let bytes = fetch_bytes_with_retry(&ctx.client, &ctx.limiter, &key.uri, Some(1024)).await?;
    if bytes.len() != 16 {
        return Err(format!("AES-128 密钥长度异常（{} 字节）", bytes.len()));
    }
    let k = Arc::new(bytes);
    lock(&ctx.keys).insert(key.uri.clone(), k.clone());
    Ok(k)
}

async fn hls_worker(ctx: Arc<HlsCtx>) -> Result<(), String> {
    loop {
        let p = ctx.next.fetch_add(1, Ordering::Relaxed);
        let Some(&idx) = ctx.pending.get(p) else {
            return Ok(());
        };
        let seg = &ctx.segments[idx];
        let mut last_err = String::new();
        let mut data_opt = None;
        for attempt in 0..=RETRIES {
            match fetch_bytes_once(&ctx.client, &ctx.limiter, &seg.url, None).await {
                Ok(data) => {
                    let decrypted = if let Some(key) = &seg.key {
                        let key_bytes = hls_key(&ctx, key).await.map_err(|e| e)?;
                        let iv = key.iv.unwrap_or_else(|| default_iv(seg.seq));
                        decrypt_hls_segment(data, &key_bytes, &iv)
                    } else {
                        Ok(data)
                    };
                    match decrypted {
                        Ok(d) => {
                            data_opt = Some(d);
                            break;
                        }
                        Err(e) => {
                            last_err = e;
                            if attempt < RETRIES {
                                tokio::time::sleep(retry_delay(attempt)).await;
                            }
                        }
                    }
                }
                Err(e) => {
                    last_err = e;
                    if attempt < RETRIES {
                        tokio::time::sleep(retry_delay(attempt)).await;
                    }
                }
            }
        }
        let Some(data) = data_opt else {
            return Err(format!("分片 {} 下载失败：{last_err}", idx + 1));
        };
        let final_path = ctx.temp_dir.join(format!("seg_{idx:06}.bin"));
        let part_path = ctx.temp_dir.join(format!("seg_{idx:06}.part"));
        tokio::fs::write(&part_path, &data)
            .await
            .map_err(|e| format!("写入分片失败：{e}"))?;
        tokio::fs::rename(&part_path, &final_path)
            .await
            .map_err(|e| format!("保存分片失败：{e}"))?;
        ctx.progress.add_done(data.len() as u64);
        ctx.progress.add_unit();
    }
}

fn merge_hls_files(
    temp_dir: &Path,
    output: &Path,
    seg_count: usize,
    has_init: bool,
) -> Result<(), String> {
    if let Some(parent) = output.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(output)
        .map_err(|e| format!("创建输出文件失败：{e}"))?;
    let mut writer = std::io::BufWriter::new(file);
    let mut buf = vec![0u8; 1024 * 1024];
    let mut copy_file = |path: &Path, writer: &mut std::io::BufWriter<fs::File>| -> Result<(), String> {
        let mut f = fs::File::open(path).map_err(|e| format!("读取分片失败：{e}"))?;
        loop {
            let n = f.read(&mut buf).map_err(|e| format!("读取分片失败：{e}"))?;
            if n == 0 {
                break;
            }
            writer
                .write_all(&buf[..n])
                .map_err(|e| format!("合并写盘失败：{e}"))?;
        }
        Ok(())
    };
    if has_init {
        copy_file(&temp_dir.join("init.bin"), &mut writer)?;
    }
    for i in 0..seg_count {
        copy_file(&temp_dir.join(format!("seg_{i:06}.bin")), &mut writer)?;
    }
    writer
        .flush()
        .map_err(|e| format!("合并写盘失败：{e}"))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_hls_task(
    shared: Arc<Mutex<Shared>>,
    limiter: Arc<SpeedLimiter>,
    client: Client,
    id: u64,
    source: String,
    save_dir: String,
    existing_output: String,
    progress: Arc<Progress>,
) {
    let result = async {
        let (playlist, _final_url) =
            fetch_hls_playlist(&client, &limiter, &source).await?;
        let save_dir_path = PathBuf::from(&save_dir);
        tokio::fs::create_dir_all(&save_dir_path)
            .await
            .map_err(|e| format!("创建保存目录失败：{e}"))?;
        let has_init = playlist.init_url.is_some();
        let output = if existing_output.is_empty() {
            let base = Url::parse(&source)
                .ok()
                .and_then(|u| url_basename(&u))
                .map(|n| {
                    let lower = n.to_ascii_lowercase();
                    if lower.ends_with(".m3u8") {
                        n[..n.len() - 5].to_string()
                    } else {
                        n
                    }
                })
                .unwrap_or_else(|| "hls_video".into());
            let base = sanitize_filename(&base);
            let ext = if has_init
                || playlist
                    .segments
                    .first()
                    .map(|s| {
                        let l = s.url.to_ascii_lowercase();
                        l.ends_with(".m4s") || l.ends_with(".mp4") || l.ends_with(".m4a")
                    })
                    .unwrap_or(false)
            {
                ".mp4"
            } else {
                ".ts"
            };
            unique_path(&save_dir_path, &format!("{base}{ext}"))
        } else {
            PathBuf::from(&existing_output)
        };
        let name = output
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "视频文件".into());
        progress.set_total(0);
        progress.set_units(0, playlist.segments.len() as u64);
        {
            let mut s = lock(&shared);
            if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
                if t.output_path != output.to_string_lossy() || t.name != name {
                    t.name = name;
                    t.output_path = output.to_string_lossy().to_string();
                    t.files = vec![output.to_string_lossy().to_string()];
                    s.persist_version += 1;
                }
            }
        }
        let temp_dir = hls_temp_dir(&save_dir_path, id);
        tokio::fs::create_dir_all(&temp_dir)
            .await
            .map_err(|e| format!("创建分片目录失败：{e}"))?;

        if let Some(init_url) = &playlist.init_url {
            let init_path = temp_dir.join("init.bin");
            if !init_path.exists() {
                let bytes =
                    fetch_bytes_with_retry(&client, &limiter, init_url, None).await?;
                let part = temp_dir.join("init.part");
                tokio::fs::write(&part, &bytes)
                    .await
                    .map_err(|e| format!("写入初始化分片失败：{e}"))?;
                tokio::fs::rename(&part, &init_path)
                    .await
                    .map_err(|e| format!("保存初始化分片失败：{e}"))?;
            }
        }

        let mut pending = Vec::new();
        let mut existing_units = 0u64;
        let mut existing_bytes = 0u64;
        for (i, _) in playlist.segments.iter().enumerate() {
            let p = temp_dir.join(format!("seg_{i:06}.bin"));
            match tokio::fs::metadata(&p).await {
                Ok(m) => {
                    existing_units += 1;
                    existing_bytes += m.len();
                }
                Err(_) => pending.push(i),
            }
        }
        progress.set_done(existing_bytes);
        progress.set_units(existing_units, playlist.segments.len() as u64);

        if !pending.is_empty() {
            let ctx = Arc::new(HlsCtx {
                client: client.clone(),
                limiter: limiter.clone(),
                segments: playlist.segments,
                pending,
                next: AtomicUsize::new(0),
                keys: Mutex::new(HashMap::new()),
                temp_dir: temp_dir.clone(),
                progress: progress.clone(),
            });
            let workers = HLS_CONNECTIONS.min(ctx.pending.len()).max(1);
            let mut set = JoinSet::new();
            for _ in 0..workers {
                let ctx = ctx.clone();
                set.spawn(hls_worker(ctx));
            }
            let mut first_err = None;
            while let Some(res) = set.join_next().await {
                match res {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                        set.abort_all();
                    }
                    Err(e) if e.is_cancelled() => {}
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(format!("分片下载线程异常：{e}"));
                        }
                        set.abort_all();
                    }
                }
            }
            if let Some(e) = first_err {
                return Err(e);
            }
        }
        let total_segs = progress.total_units() as usize;
        let temp_clone = temp_dir.clone();
        let output_clone = output.clone();
        tokio::task::spawn_blocking(move || {
            merge_hls_files(&temp_clone, &output_clone, total_segs, has_init)
        })
        .await
        .map_err(|e| format!("合并线程异常：{e}"))??;
        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
        Ok::<(), String>(())
    }
    .await;
    finish_download(&shared, id, result);
}

// ---------------------------------------------------------------------------
// BT / 磁力（librqbit）
// ---------------------------------------------------------------------------

async fn ensure_session(
    shared: &Arc<Mutex<Shared>>,
    session_lock: &tokio::sync::Mutex<()>,
) -> Result<Arc<Session>, String> {
    if let Some(s) = lock(shared).session.clone() {
        return Ok(s);
    }
    let _guard = session_lock.lock().await;
    if let Some(s) = lock(shared).session.clone() {
        return Ok(s);
    }
    let speed_limit = lock(shared).speed_limit;
    let default_dir = Prefs::dir().join("downloads");
    let _ = fs::create_dir_all(&default_dir);
    let bps = speed_limit.and_then(|v| NonZeroU32::new(v.min(u32::MAX as u64) as u32));
    let opts = SessionOptions {
        listen: Some(ListenerOptions::default()),
        ratelimits: LimitsConfig {
            upload_bps: None,
            download_bps: bps,
        },
        client_name_and_version: Some(USER_AGENT.to_string()),
        ..Default::default()
    };
    let session = Session::new_with_opts(default_dir, opts)
        .await
        .map_err(|e| format!("初始化 BT 引擎失败：{e}"))?;
    lock(shared).session = Some(session.clone());
    Ok(session)
}

fn torrent_meta(handle: &Arc<ManagedTorrent>) -> (Option<String>, Vec<String>) {
    let name = handle.name();
    let files = handle
        .with_metadata(|m| {
            m.file_infos
                .iter()
                .map(|f| {
                    handle
                        .output_folder()
                        .join(&f.relative_filename)
                        .to_string_lossy()
                        .to_string()
                })
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    (name, files)
}

async fn run_torrent_add(
    shared: Arc<Mutex<Shared>>,
    session_lock: Arc<tokio::sync::Mutex<()>>,
    id: u64,
) {
    let result: Result<(), String> = async {
        let (source, save_dir) = {
            let s = lock(&shared);
            let Some(t) = s.tasks.iter().find(|t| t.id == id) else {
                return Ok(());
            };
            (t.source.clone(), t.save_dir.clone())
        };
        let session = ensure_session(&shared, &session_lock).await?;
        let add = if Path::new(&source).is_file() {
            let bytes = tokio::fs::read(&source)
                .await
                .map_err(|e| format!("读取种子文件失败：{e}"))?;
            AddTorrent::from_bytes(bytes)
        } else {
            AddTorrent::from_url(source.clone())
        };
        let opts = AddTorrentOptions {
            overwrite: true,
            output_folder: Some(save_dir),
            ..Default::default()
        };
        let resp = session
            .add_torrent(add, Some(opts))
            .await
            .map_err(|e| format!("添加种子任务失败：{e}"))?;
        let (torrent_id, handle) = match resp {
            AddTorrentResponse::Added(tid, h)
            | AddTorrentResponse::AlreadyManaged(tid, h) => (tid, h),
            _ => return Err("无法解析种子内容".into()),
        };
        let (name, files) = torrent_meta(&handle);
        let still_exists = {
            let mut s = lock(&shared);
            if let Some(pos) = s.tasks.iter().position(|t| t.id == id) {
                s.controls.insert(
                    id,
                    Control::Torrent {
                        handle: handle.clone(),
                        torrent_id,
                    },
                );
                let t = &mut s.tasks[pos];
                if let Some(n) = name {
                    let sn = sanitize_filename(&n);
                    t.name = sn.clone();
                    if t.output_path.is_empty() {
                        t.output_path = Path::new(&t.save_dir)
                            .join(&sn)
                            .to_string_lossy()
                            .to_string();
                    }
                } else if t.output_path.is_empty() {
                    t.output_path = Path::new(&t.save_dir)
                        .join(&t.name)
                        .to_string_lossy()
                        .to_string();
                }
                if !files.is_empty() {
                    t.files = files;
                }
                t.status = TaskStatus::Downloading;
                t.error = None;
                s.persist_version += 1;
                true
            } else {
                false
            }
        };
        if !still_exists {
            let _ = session
                .delete(TorrentIdOrHash::Id(torrent_id), false)
                .await;
            return Ok(());
        }
        let session_arc = session.clone();
        tokio::spawn(watch_torrent(shared.clone(), id, handle, session_arc));
        Ok(())
    }
    .await;
    if let Err(e) = result {
        let mut s = lock(&shared);
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
            if matches!(t.status, TaskStatus::Downloading | TaskStatus::Queued) {
                t.status = TaskStatus::Failed;
                t.error = Some(e);
                s.persist_version += 1;
            }
        }
        if matches!(s.controls.get(&id), Some(Control::Abort(_))) {
            s.controls.remove(&id);
        }
    }
}

async fn watch_torrent(
    shared: Arc<Mutex<Shared>>,
    id: u64,
    handle: Arc<ManagedTorrent>,
    session: Arc<Session>,
) {
    let mut last_meta_name: Option<String> = None;
    loop {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let exists = lock(&shared).tasks.iter().any(|t| t.id == id);
        if !exists {
            break;
        }
        let (name_opt, files) = torrent_meta(&handle);
        let stats = handle.stats();
        let mut completed_now = false;
        {
            let mut s = lock(&shared);
            let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) else {
                break;
            };
            let mut changed = false;
            if let Some(n) = name_opt
                && last_meta_name.as_deref() != Some(n.as_str())
            {
                let sn = sanitize_filename(&n);
                last_meta_name = Some(n);
                if t.name != sn {
                    t.name = sn.clone();
                    changed = true;
                }
                if t.output_path.is_empty() {
                    t.output_path = Path::new(&t.save_dir)
                        .join(&sn)
                        .to_string_lossy()
                        .to_string();
                    changed = true;
                }
            }
            if !files.is_empty() && t.files != files {
                t.files = files;
                changed = true;
            }
            if stats.total_bytes > 0 {
                t.progress.set_total(stats.total_bytes);
                t.progress
                    .set_done(stats.progress_bytes.min(stats.total_bytes));
            } else {
                t.progress.set_done(stats.progress_bytes);
            }
            t.progress.set_units(0, 0);
            match t.status {
                TaskStatus::Paused | TaskStatus::Stopped | TaskStatus::Completed => {}
                _ => match stats.state {
                    TorrentStatsState::Error => {
                        let err = stats.error.unwrap_or_else(|| "BT 下载错误".into());
                        if t.status != TaskStatus::Failed || t.error.as_deref() != Some(err.as_str())
                        {
                            t.status = TaskStatus::Failed;
                            t.error = Some(err);
                            changed = true;
                        }
                    }
                    _ if stats.finished => {
                        t.status = TaskStatus::Completed;
                        t.error = None;
                        if stats.total_bytes > 0 {
                            t.progress.set_total(stats.total_bytes);
                            t.progress.set_done(stats.total_bytes);
                        }
                        changed = true;
                        completed_now = true;
                    }
                    _ => {
                        if t.status == TaskStatus::Failed {
                            t.status = TaskStatus::Downloading;
                            t.error = None;
                            changed = true;
                        }
                    }
                },
            }
            if changed {
                s.persist_version += 1;
            }
        }
        if completed_now {
            let _ = session.pause(&handle).await;
            break;
        }
    }
}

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
        let dir = std::env::temp_dir().join(format!("onesoft_dl_http_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let data: Vec<u8> = (0..3 * 1024 * 1024 + 12345).map(|i| (i % 251) as u8).collect();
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
        let dir = std::env::temp_dir().join(format!("onesoft_dl_single_{}", std::process::id()));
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
        let dir = std::env::temp_dir().join(format!("onesoft_dl_life_{}", std::process::id()));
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
        let dir = std::env::temp_dir().join(format!("onesoft_dl_hls_{}", std::process::id()));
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
        assert!(!out_dir.join(format!(".onesoft_dl_{id}")).exists());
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
        let dir = std::env::temp_dir().join(format!("onesoft_dl_bt_{}", std::process::id()));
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
}
