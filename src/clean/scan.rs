//! 磁盘空间扫描（空间图数据源）：并行遍历所选磁盘，构建按目录聚合的占用树。
//! 不读取文件内容，只取元数据；跳过符号链接与重解析点；不占用管理员权限。

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::is_reparse;

/// 单次扫描最多创建的目录节点数；超过后更深层目录只聚合大小，不再建节点。
pub const MAX_NODES: u32 = 120_000;
/// 驱动器根以下的目录层级上限（根=0，顶层目录=1）。
const MAX_DEPTH: u8 = 5;
const MAX_WORKERS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileClass {
    Prog,
    Media,
    Doc,
    Archive,
    Cache,
    Other,
    Free,
}

impl FileClass {
    pub fn key(self) -> &'static str {
        match self {
            FileClass::Prog => "prog",
            FileClass::Media => "media",
            FileClass::Doc => "doc",
            FileClass::Archive => "archive",
            FileClass::Cache => "cache",
            FileClass::Other => "other",
            FileClass::Free => "free",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FileClass::Prog => crate::i18n::t("程序与系统"),
            FileClass::Media => crate::i18n::t("图片与视频"),
            FileClass::Doc => crate::i18n::t("文档"),
            FileClass::Archive => crate::i18n::t("压缩包与构建"),
            FileClass::Cache => crate::i18n::t("缓存与临时"),
            FileClass::Other => crate::i18n::t("其他"),
            FileClass::Free => crate::i18n::t("可用空间"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScanNode {
    pub id: u32,
    pub parent: u32,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub files: u64,
    pub kind: FileClass,
    pub children: Vec<u32>,
    pub mtime: u64,
}

#[derive(Debug, Clone)]
pub struct DriveScan {
    pub letter: char,
    pub total: u64,
    /// 已用空间（不含可用空间节点）。
    pub used: u64,
    pub free: u64,
    pub root: u32,
}

#[derive(Debug, Clone, Default)]
pub struct ScanProgress {
    pub items: u64,
    pub bytes: u64,
    pub current: String,
}

#[derive(Debug, Clone)]
pub struct ScanSnapshot {
    pub roots: Vec<DriveScan>,
    pub nodes: Vec<ScanNode>,
    pub items: u64,
    pub elapsed_ms: u64,
    pub selected_drives: Vec<char>,
}

impl ScanSnapshot {
    pub fn node(&self, id: u32) -> Option<&ScanNode> {
        self.nodes.get(id as usize)
    }

    /// 根节点（`None`）返回各驱动器节点；否则返回该目录的子节点。
    pub fn children_of(&self, focus: Option<u32>) -> Vec<u32> {
        match focus {
            None => self.roots.iter().map(|r| r.root).collect(),
            Some(id) => self
                .node(id)
                .map(|n| n.children.clone())
                .unwrap_or_default(),
        }
    }
}

pub enum ScanEvent {
    Progress(ScanProgress),
    Done(Arc<ScanSnapshot>),
    Failed(String),
}

pub fn format_mtime(secs: u64) -> String {
    if secs == 0 {
        return "—".into();
    }
    match time::OffsetDateTime::from_unix_timestamp(secs as i64) {
        Ok(dt) => format!(
            "{:04}-{:02}-{:02}",
            dt.year(),
            u8::from(dt.month()),
            dt.day()
        ),
        Err(_) => "—".into(),
    }
}

fn unix_secs(time: Option<SystemTime>) -> u64 {
    time.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn class_for_file(path: &Path) -> FileClass {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "exe" | "dll" | "msi" | "sys" | "drv" | "ocx" | "com" | "bat" | "cmd" | "ps1" => {
            FileClass::Prog
        }
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "ts" | "jpg" | "jpeg" | "png" | "gif"
        | "webp" | "bmp" | "mp3" | "flac" | "wav" | "aac" | "m4a" => FileClass::Media,
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pdf" | "txt" | "md" | "csv" => {
            FileClass::Doc
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "iso" | "cab" | "bz2" | "lz4"
        | "jar" => FileClass::Archive,
        "log" | "tmp" | "temp" | "db" | "sqlite" => FileClass::Cache,
        _ => FileClass::Other,
    }
}

fn class_dominant(a: Option<(FileClass, u64)>, b: (FileClass, u64)) -> Option<(FileClass, u64)> {
    match a {
        Some((_, size)) if size >= b.1 => a,
        _ => Some(b),
    }
}

struct Counters {
    items: AtomicU64,
    bytes: AtomicU64,
    nodes: AtomicU32,
    current: Mutex<String>,
}

impl Counters {
    fn new() -> Self {
        Self {
            items: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            nodes: AtomicU32::new(0),
            current: Mutex::new(String::new()),
        }
    }

    fn add_item(&self, bytes: u64, path: &Path) {
        let n = self.items.fetch_add(1, Ordering::Relaxed) + 1;
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        if n % 128 == 0
            && let Ok(mut cur) = self.current.lock()
        {
            *cur = path.to_string_lossy().into_owned();
        }
    }

    fn progress(&self) -> ScanProgress {
        ScanProgress {
            items: self.items.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            current: self
                .current
                .lock()
                .map(|s| s.clone())
                .unwrap_or_default(),
        }
    }
}

struct TmpNode {
    name: String,
    path: PathBuf,
    size: u64,
    files: u64,
    kind: FileClass,
    mtime: u64,
    children: Vec<TmpNode>,
}

/// 不建节点的目录聚合（超出深度或节点预算时使用）。
fn aggregate_dir(path: &Path, cancel: &AtomicBool, counters: &Counters) -> (u64, u64) {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut stack = vec![path.to_path_buf()];
    let mut visited = 0u32;
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            visited = visited.wrapping_add(1);
            if visited % 256 == 0 && cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_symlink() || is_reparse(&meta) {
                continue;
            }
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                let len = meta.len();
                bytes += len;
                files += 1;
                counters.add_item(len, &entry.path());
            }
        }
    }
    (bytes, files)
}

fn scan_dir(path: PathBuf, name: String, depth: u8, cancel: &AtomicBool, counters: &Counters) -> TmpNode {
    let dir_meta = fs::symlink_metadata(&path).ok();
    let mut mtime = unix_secs(dir_meta.as_ref().and_then(|m| m.modified().ok()));
    let mut size = 0u64;
    let mut files = 0u64;
    let mut children: Vec<TmpNode> = Vec::new();
    let mut dom: Option<(FileClass, u64)> = None;

    if !cancel.load(Ordering::Relaxed)
        && let Ok(rd) = fs::read_dir(&path)
    {
        for entry in rd.flatten() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let child_path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&child_path) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_symlink() || is_reparse(&meta) {
                continue;
            }
            let child_name = entry.file_name().to_string_lossy().to_string();
            if ft.is_dir() {
                let can_node = depth < MAX_DEPTH
                    && counters.nodes.load(Ordering::Relaxed) < MAX_NODES;
                if can_node {
                    counters.nodes.fetch_add(1, Ordering::Relaxed);
                    let child = scan_dir(child_path, child_name, depth + 1, cancel, counters);
                    size += child.size;
                    files += child.files;
                    if child.mtime > mtime {
                        mtime = child.mtime;
                    }
                    dom = class_dominant(dom, (child.kind, child.size.max(1)));
                    children.push(child);
                } else {
                    let (b, f) = aggregate_dir(&child_path, cancel, counters);
                    size += b;
                    files += f;
                    dom = class_dominant(dom, (FileClass::Other, b.max(1)));
                }
            } else if ft.is_file() {
                let len = meta.len();
                size += len;
                files += 1;
                let class = class_for_file(&child_path);
                dom = class_dominant(dom, (class, len.max(1)));
                counters.add_item(len, &child_path);
            }
        }
    }

    TmpNode {
        name,
        path,
        size,
        files,
        kind: dom.map(|(k, _)| k).unwrap_or(FileClass::Other),
        mtime,
        children,
    }
}

fn append_node(nodes: &mut Vec<ScanNode>, parent: u32, tmp: TmpNode) -> u32 {
    let id = nodes.len() as u32;
    nodes.push(ScanNode {
        id,
        parent,
        name: tmp.name,
        path: tmp.path,
        size: tmp.size,
        files: tmp.files,
        kind: tmp.kind,
        children: Vec::new(),
        mtime: tmp.mtime,
    });
    let mut child_ids = Vec::new();
    for child in tmp.children {
        child_ids.push(append_node(nodes, id, child));
    }
    nodes[id as usize].children = child_ids;
    id
}

struct ScanTask {
    drive_idx: usize,
    path: PathBuf,
    name: String,
}

struct TaskResult {
    drive_idx: usize,
    node: TmpNode,
}

struct DriveSeed {
    letter: char,
    total: u64,
    free: u64,
    root_extra_bytes: u64,
    root_extra_files: u64,
    root_mtime: u64,
}

/// 启动扫描线程：结果为 `ScanEvent`，进度每 ~120ms 推送一次。
pub fn spawn_scan(drives: Vec<char>, tx: mpsc::Sender<ScanEvent>, cancel: Arc<AtomicBool>) {
    let _ = thread::Builder::new()
        .name("omall-clean-scan".into())
        .spawn(move || run_scan(drives, tx, cancel));
}

fn run_scan(drives: Vec<char>, tx: mpsc::Sender<ScanEvent>, cancel: Arc<AtomicBool>) {
    let started = Instant::now();
    let infos = crate::files::list_drives_detailed();
    let mut seeds: Vec<DriveSeed> = Vec::new();
    let mut tasks: VecDeque<ScanTask> = VecDeque::new();
    let counters = Arc::new(Counters::new());

    for &letter in &drives {
        let Some(info) = infos.iter().find(|d| d.letter.eq_ignore_ascii_case(&letter)) else {
            continue;
        };
        let root = info.root.clone();
        let drive_idx = seeds.len();
        let mut seed = DriveSeed {
            letter: info.letter,
            total: info.total,
            free: info.free,
            root_extra_bytes: 0,
            root_extra_files: 0,
            root_mtime: 0,
        };
        if let Ok(rd) = fs::read_dir(&root) {
            for entry in rd.flatten() {
                let path = entry.path();
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                let ft = meta.file_type();
                if ft.is_symlink() || is_reparse(&meta) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if ft.is_dir() {
                    tasks.push_back(ScanTask {
                        drive_idx,
                        path,
                        name,
                    });
                } else if ft.is_file() {
                    let len = meta.len();
                    seed.root_extra_bytes += len;
                    seed.root_extra_files += 1;
                    counters.add_item(len, &path);
                }
            }
        }
        seeds.push(seed);
    }

    if seeds.is_empty() {
        let _ = tx.send(ScanEvent::Failed(
            crate::i18n::t("未找到可扫描的本地磁盘").to_string(),
        ));
        return;
    }

    if tasks.is_empty() {
        let snapshot = assemble_snapshot(seeds, Vec::new(), &counters, started, &drives);
        let _ = tx.send(ScanEvent::Done(Arc::new(snapshot)));
        return;
    }

    let total_tasks = tasks.len();
    let queue = Arc::new(Mutex::new(tasks));
    let workers = MAX_WORKERS.min(total_tasks).max(1);
    let (res_tx, res_rx) = mpsc::channel::<TaskResult>();

    let mut handles = Vec::new();
    for _ in 0..workers {
        let queue = queue.clone();
        let res_tx = res_tx.clone();
        let cancel = cancel.clone();
        let counters = counters.clone();
        handles.push(
            thread::Builder::new()
                .name("omall-clean-walker".into())
                .spawn(move || loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let task = {
                        let mut guard = queue.lock().unwrap_or_else(|e| e.into_inner());
                        guard.pop_front()
                    };
                    let Some(task) = task else {
                        break;
                    };
                    let node = scan_dir(task.path, task.name, 1, &cancel, &counters);
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    if res_tx
                        .send(TaskResult {
                            drive_idx: task.drive_idx,
                            node,
                        })
                        .is_err()
                    {
                        break;
                    }
                })
                .expect("spawn clean walker"),
        );
    }
    drop(res_tx);

    let mut results: Vec<TaskResult> = Vec::with_capacity(total_tasks);
    let mut last_progress = Instant::now();
    while results.len() < total_tasks {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        match res_rx.recv_timeout(Duration::from_millis(120)) {
            Ok(res) => results.push(res),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if last_progress.elapsed() >= Duration::from_millis(120) {
            let _ = tx.send(ScanEvent::Progress(counters.progress()));
            last_progress = Instant::now();
        }
    }
    for h in handles {
        let _ = h.join();
    }
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let _ = tx.send(ScanEvent::Progress(counters.progress()));
    let snapshot = assemble_snapshot(seeds, results, &counters, started, &drives);
    let _ = tx.send(ScanEvent::Done(Arc::new(snapshot)));
}

fn assemble_snapshot(
    seeds: Vec<DriveSeed>,
    results: Vec<TaskResult>,
    counters: &Counters,
    started: Instant,
    drives: &[char],
) -> ScanSnapshot {
    let mut nodes: Vec<ScanNode> = Vec::new();
    let mut roots: Vec<DriveScan> = Vec::new();
    let mut grouped: Vec<Vec<TaskResult>> = (0..seeds.len()).map(|_| Vec::new()).collect();
    for res in results {
        if let Some(slot) = grouped.get_mut(res.drive_idx) {
            slot.push(res);
        }
    }
    for (idx, seed) in seeds.into_iter().enumerate() {
        let root_id = nodes.len() as u32;
        nodes.push(ScanNode {
            id: root_id,
            parent: u32::MAX,
            name: format!("{}:", seed.letter),
            path: PathBuf::from(format!("{}:\\", seed.letter)),
            size: 0,
            files: 0,
            kind: FileClass::Other,
            children: Vec::new(),
            mtime: seed.root_mtime,
        });
        let mut child_ids = Vec::new();
        let mut used = seed.root_extra_bytes;
        let mut files = seed.root_extra_files;
        let mut dom: Option<(FileClass, u64)> = None;
        let mut mtime = seed.root_mtime;
        for task_result in grouped.get_mut(idx).map(std::mem::take).unwrap_or_default() {
            let kind = task_result.node.kind;
            let size = task_result.node.size;
            if task_result.node.mtime > mtime {
                mtime = task_result.node.mtime;
            }
            used += size;
            files += task_result.node.files;
            dom = class_dominant(dom, (kind, size.max(1)));
            child_ids.push(append_node(&mut nodes, root_id, task_result.node));
        }
        // 可用空间作为驱动器根的一个子节点（kind = Free），不参与已用空间统计。
        if seed.free > 0 {
            let free_id = nodes.len() as u32;
            nodes.push(ScanNode {
                id: free_id,
                parent: root_id,
                name: crate::i18n::t("可用空间").to_string(),
                path: PathBuf::new(),
                size: seed.free,
                files: 0,
                kind: FileClass::Free,
                children: Vec::new(),
                mtime: 0,
            });
            child_ids.push(free_id);
        }
        {
            let root = &mut nodes[root_id as usize];
            root.children = child_ids;
            root.size = used + seed.free;
            root.files = files;
            root.kind = dom.map(|(k, _)| k).unwrap_or(FileClass::Other);
            root.mtime = mtime;
        }
        let used_bytes = used;
        roots.push(DriveScan {
            letter: seed.letter,
            total: seed.total.max(used_bytes + seed.free),
            used: used_bytes,
            free: seed.free,
            root: root_id,
        });
    }
    ScanSnapshot {
        roots,
        nodes,
        items: counters.items.load(Ordering::Relaxed),
        elapsed_ms: started.elapsed().as_millis() as u64,
        selected_drives: drives.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_dir_aggregates_children_and_files() {
        let root = std::env::temp_dir().join(format!("omall_scan_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("a.bin"), vec![0u8; 1024]).unwrap();
        fs::write(root.join("sub").join("b.mp4"), vec![0u8; 4096]).unwrap();
        let cancel = AtomicBool::new(false);
        let counters = Counters::new();
        let node = scan_dir(root.clone(), "root".into(), 1, &cancel, &counters);
        assert_eq!(node.size, 5120);
        assert_eq!(node.files, 2);
        assert_eq!(node.children.len(), 1);
        assert_eq!(node.children[0].name, "sub");
        assert_eq!(node.kind, FileClass::Media);
        assert_eq!(counters.items.load(Ordering::Relaxed), 2);
        let _ = fs::remove_dir_all(&root);
    }
}
