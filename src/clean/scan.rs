//! 磁盘空间扫描（空间图数据源）：以目录为粒度的工作队列并行遍历所选磁盘。
//!
//! 设计要点（对齐参考软件的「并行 + 不抢磁盘」思路）：
//! - 每个目录是一个独立任务，所有线程通过共享队列取任务，任何一层的大目录都能被并行处理；
//! - 只取 `DirEntry::metadata()`（Windows 上由目录枚举结果直接给出，不额外打开文件），跳过符号链接与重解析点；
//! - 目录节点只保留到深度 [`MAX_DEPTH`] 且不超过 [`MAX_NODES`] 个；更深的目录仍并行遍历，
//!   其文件体积计入最近的已存储祖先（owner），不因为节点上限退化成单线程递归；
//! - 文件只按大小与扩展名分类，不读取内容、不取修改时间。

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::is_reparse;

/// 单次扫描最多创建的目录节点数；超过后更深层目录仍并行统计体积，但不再建节点。
pub const MAX_NODES: usize = 120_000;
/// 驱动器根以下保留目录节点的最大深度（根=0，顶层目录=1）。
const MAX_DEPTH: u8 = 5;
const MAX_WORKERS: usize = 8;

const KIND_COUNT: usize = 6;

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

fn class_index(class: FileClass) -> usize {
    match class {
        FileClass::Prog => 0,
        FileClass::Media => 1,
        FileClass::Doc => 2,
        FileClass::Archive => 3,
        FileClass::Cache => 4,
        FileClass::Other | FileClass::Free => 5,
    }
}

fn class_from_index(idx: usize) -> FileClass {
    match idx {
        0 => FileClass::Prog,
        1 => FileClass::Media,
        2 => FileClass::Doc,
        3 => FileClass::Archive,
        4 => FileClass::Cache,
        _ => FileClass::Other,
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

    /// 把对单个目录的深入扫描结果（`local` 的根节点为 0）合并进来：替换 `target` 的子节点，
    /// 新节点的 id 追加到本快照末尾并重映射父/子引用。返回新增节点数。
    pub fn merge_subtree(&mut self, target: u32, local: &ScanSnapshot) -> usize {
        if local.nodes.is_empty() || local.nodes.len() <= 1 {
            if let Some(t) = self.nodes.get_mut(target as usize) {
                t.children.clear();
            }
            return 0;
        }
        let base = self.nodes.len() as u32;
        let mut map: Vec<u32> = vec![u32::MAX; local.nodes.len()];
        map[0] = target;
        for (i, slot) in map.iter_mut().enumerate().skip(1) {
            *slot = base + (i as u32 - 1);
        }
        let mut added: Vec<ScanNode> = Vec::with_capacity(local.nodes.len() - 1);
        for (i, n) in local.nodes.iter().enumerate().skip(1) {
            let mut c = n.clone();
            c.id = map[i];
            c.parent = if n.parent == u32::MAX {
                target
            } else {
                map.get(n.parent as usize).copied().unwrap_or(target)
            };
            c.children = n
                .children
                .iter()
                .filter_map(|ch| map.get(*ch as usize).copied().filter(|v| *v != u32::MAX))
                .collect();
            added.push(c);
        }
        let top: Vec<u32> = local.nodes[0]
            .children
            .iter()
            .filter_map(|ch| map.get(*ch as usize).copied().filter(|v| *v != u32::MAX))
            .collect();
        if let Some(t) = self.nodes.get_mut(target as usize) {
            t.children = top;
        } else {
            return 0;
        }
        let count = added.len();
        self.nodes.extend(added);
        count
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

fn class_for_ext(ext: &str) -> FileClass {
    const PROG: &[&str] = &[
        "exe", "dll", "msi", "sys", "drv", "ocx", "com", "bat", "cmd", "ps1",
    ];
    const MEDIA: &[&str] = &[
        "mp4", "mkv", "avi", "mov", "wmv", "flv", "ts", "jpg", "jpeg", "png", "gif", "webp",
        "bmp", "mp3", "flac", "wav", "aac", "m4a",
    ];
    const DOC: &[&str] = &[
        "doc", "docx", "xls", "xlsx", "ppt", "pptx", "pdf", "txt", "md", "csv",
    ];
    const ARCHIVE: &[&str] = &[
        "zip", "7z", "rar", "tar", "gz", "xz", "zst", "iso", "cab", "bz2", "lz4", "jar",
    ];
    const CACHE: &[&str] = &["log", "tmp", "temp", "db", "sqlite"];
    if ext.is_empty() {
        return FileClass::Other;
    }
    if PROG.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        FileClass::Prog
    } else if MEDIA.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        FileClass::Media
    } else if DOC.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        FileClass::Doc
    } else if ARCHIVE.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        FileClass::Archive
    } else if CACHE.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
        FileClass::Cache
    } else {
        FileClass::Other
    }
}

fn class_for_name(name: &OsStr) -> FileClass {
    match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some(ext) => class_for_ext(ext),
        None => FileClass::Other,
    }
}

struct SubDir {
    path: PathBuf,
    name: String,
    mtime: u64,
}

struct WorkItem {
    path: PathBuf,
    depth: u8,
    node_id: Option<u32>,
    owner_id: u32,
    drive_idx: usize,
}

struct WorkerOutcome {
    node_id: Option<u32>,
    owner_id: u32,
    drive_idx: usize,
    depth: u8,
    path: String,
    bytes: u64,
    files: u64,
    kind_bytes: [u64; KIND_COUNT],
    subdirs: Vec<SubDir>,
}

fn process_dir(item: &WorkItem, cancel: &AtomicBool) -> WorkerOutcome {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut kind_bytes = [0u64; KIND_COUNT];
    let mut subdirs: Vec<SubDir> = Vec::new();
    let mut seen = 0u32;
    if let Ok(rd) = fs::read_dir(&item.path) {
        for entry in rd.flatten() {
            seen = seen.wrapping_add(1);
            if seen % 256 == 0 && cancel.load(Ordering::Relaxed) {
                break;
            }
            // Windows：DirEntry::metadata 直接取自目录枚举结果，不跟随符号链接，避免逐项额外 stat。
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_symlink() || is_reparse(&meta) {
                continue;
            }
            let name = entry.file_name();
            if ft.is_dir() {
                subdirs.push(SubDir {
                    path: entry.path(),
                    name: name.to_string_lossy().into_owned(),
                    mtime: unix_secs(meta.modified().ok()),
                });
            } else if ft.is_file() {
                let len = meta.len();
                bytes += len;
                files += 1;
                kind_bytes[class_index(class_for_name(&name))] += len;
            }
        }
    }
    WorkerOutcome {
        node_id: item.node_id,
        owner_id: item.owner_id,
        drive_idx: item.drive_idx,
        depth: item.depth,
        path: item.path.to_string_lossy().into_owned(),
        bytes,
        files,
        kind_bytes,
        subdirs,
    }
}

struct BNode {
    parent: u32,
    name: String,
    path: PathBuf,
    mtime: u64,
    direct_bytes: u64,
    direct_files: u64,
    direct_kind: [u64; KIND_COUNT],
    extra_bytes: u64,
    extra_files: u64,
    extra_kind: [u64; KIND_COUNT],
    children: Vec<u32>,
}

impl BNode {
    fn new(parent: u32, name: String, path: PathBuf, mtime: u64) -> Self {
        Self {
            parent,
            name,
            path,
            mtime,
            direct_bytes: 0,
            direct_files: 0,
            direct_kind: [0; KIND_COUNT],
            extra_bytes: 0,
            extra_files: 0,
            extra_kind: [0; KIND_COUNT],
            children: Vec::new(),
        }
    }
}

struct RootSpec {
    letter: char,
    root: PathBuf,
    total: u64,
    free: u64,
}

/// 扫描任务执行：每个根目录是一个初始任务，所有线程共享队列。
/// 取消时返回 `None`；`tx_fail` 仅在没有任何可扫描根目录时用于回报错误。
fn scan_roots(
    specs: Vec<RootSpec>,
    cancel: Arc<AtomicBool>,
    progress: Option<&dyn Fn(ScanProgress)>,
    tx_fail: Option<&mpsc::Sender<ScanEvent>>,
) -> Option<ScanSnapshot> {
    let started = Instant::now();
    let mut nodes: Vec<BNode> = Vec::new();
    let mut initial: Vec<WorkItem> = Vec::new();
    let mut seeds: Vec<(char, u64, u64, u32)> = Vec::new();
    for spec in specs {
        let root_meta = fs::symlink_metadata(&spec.root).ok();
        let mtime = unix_secs(root_meta.as_ref().and_then(|m| m.modified().ok()));
        let root_id = nodes.len() as u32;
        let drive_idx = seeds.len();
        nodes.push(BNode::new(
            u32::MAX,
            format!("{}:", spec.letter),
            spec.root.clone(),
            mtime,
        ));
        initial.push(WorkItem {
            path: spec.root,
            depth: 0,
            node_id: Some(root_id),
            owner_id: root_id,
            drive_idx,
        });
        seeds.push((spec.letter, spec.total, spec.free, root_id));
    }
    if seeds.is_empty() {
        if let Some(tx) = tx_fail {
            let _ = tx.send(ScanEvent::Failed(
                crate::i18n::t("未找到可扫描的本地磁盘").to_string(),
            ));
        }
        return None;
    }

    let initial_count = initial.len();
    let queue: Arc<(Mutex<VecDeque<WorkItem>>, Condvar)> =
        Arc::new((Mutex::new(initial.into_iter().collect()), Condvar::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let (out_tx, out_rx) = mpsc::channel::<WorkerOutcome>();

    let workers = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, MAX_WORKERS);
    let mut handles = Vec::new();
    for _ in 0..workers {
        let queue = queue.clone();
        let stop = stop.clone();
        let cancel = cancel.clone();
        let out_tx = out_tx.clone();
        handles.push(
            thread::Builder::new()
                .name("omall-clean-walker".into())
                .spawn(move || loop {
                    if cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let item = {
                        let (lock, cv) = &*queue;
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed) {
                                break None;
                            }
                            if let Some(it) = guard.pop_front() {
                                break Some(it);
                            }
                            let (g, _) = cv
                                .wait_timeout(guard, Duration::from_millis(50))
                                .unwrap_or_else(|e| e.into_inner());
                            guard = g;
                        }
                    };
                    let Some(item) = item else {
                        break;
                    };
                    let out = process_dir(&item, &cancel);
                    if out_tx.send(out).is_err() {
                        break;
                    }
                })
                .expect("spawn clean walker"),
        );
    }
    drop(out_tx);

    let mut pending = initial_count;
    let mut items_total = 0u64;
    let mut bytes_total = 0u64;
    let mut current = String::new();
    let mut last_progress = Instant::now();

    while pending > 0 {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        match out_rx.recv_timeout(Duration::from_millis(120)) {
            Ok(out) => {
                pending -= 1;
                items_total += out.files;
                bytes_total += out.bytes;
                current = out.path;
                if let Some(nid) = out.node_id {
                    let node = &mut nodes[nid as usize];
                    node.direct_bytes += out.bytes;
                    node.direct_files += out.files;
                    for i in 0..KIND_COUNT {
                        node.direct_kind[i] += out.kind_bytes[i];
                    }
                } else {
                    let owner = &mut nodes[out.owner_id as usize];
                    owner.extra_bytes += out.bytes;
                    owner.extra_files += out.files;
                    for i in 0..KIND_COUNT {
                        owner.extra_kind[i] += out.kind_bytes[i];
                    }
                }
                let child_depth = out.depth.saturating_add(1);
                let mut new_items: Vec<WorkItem> = Vec::with_capacity(out.subdirs.len());
                for sub in out.subdirs {
                    let can_store = out.node_id.is_some()
                        && child_depth <= MAX_DEPTH
                        && nodes.len() < MAX_NODES;
                    let (node_id, owner_id) = if can_store {
                        let parent = out.node_id.unwrap_or(out.owner_id);
                        let cid = nodes.len() as u32;
                        nodes.push(BNode::new(
                            parent,
                            sub.name,
                            sub.path.clone(),
                            sub.mtime,
                        ));
                        nodes[parent as usize].children.push(cid);
                        (Some(cid), cid)
                    } else {
                        (None, out.node_id.unwrap_or(out.owner_id))
                    };
                    new_items.push(WorkItem {
                        path: sub.path,
                        depth: child_depth,
                        node_id,
                        owner_id,
                        drive_idx: out.drive_idx,
                    });
                }
                if !new_items.is_empty() {
                    pending += new_items.len();
                    let (lock, cv) = &*queue;
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    guard.extend(new_items);
                    cv.notify_all();
                }
                if last_progress.elapsed() >= Duration::from_millis(120) {
                    if let Some(cb) = progress {
                        cb(ScanProgress {
                            items: items_total,
                            bytes: bytes_total,
                            current: current.clone(),
                        });
                    }
                    last_progress = Instant::now();
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if last_progress.elapsed() >= Duration::from_millis(120) {
                    if let Some(cb) = progress {
                        cb(ScanProgress {
                            items: items_total,
                            bytes: bytes_total,
                            current: current.clone(),
                        });
                    }
                    last_progress = Instant::now();
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    stop.store(true, Ordering::Relaxed);
    {
        let (lock, cv) = &*queue;
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        cv.notify_all();
    }
    for h in handles {
        let _ = h.join();
    }
    if cancel.load(Ordering::Relaxed) {
        return None;
    }

    // 自底向上汇总：子节点 id 一定大于父节点 id（按创建顺序追加），逆序遍历即可。
    let mut sizes = vec![0u64; nodes.len()];
    let mut files = vec![0u64; nodes.len()];
    let mut kinds: Vec<[u64; KIND_COUNT]> = vec![[0; KIND_COUNT]; nodes.len()];
    for id in (0..nodes.len()).rev() {
        let n = &nodes[id];
        let mut kb = n.direct_kind;
        let mut sz = n.direct_bytes + n.extra_bytes;
        let mut fl = n.direct_files + n.extra_files;
        for i in 0..KIND_COUNT {
            kb[i] += n.extra_kind[i];
        }
        for &c in &n.children {
            sz += sizes[c as usize];
            fl += files[c as usize];
            for i in 0..KIND_COUNT {
                kb[i] += kinds[c as usize][i];
            }
        }
        sizes[id] = sz;
        files[id] = fl;
        kinds[id] = kb;
    }

    let mut out_nodes: Vec<ScanNode> = nodes
        .iter()
        .enumerate()
        .map(|(id, n)| {
            let kb = kinds[id];
            let mut best = 0usize;
            for i in 1..KIND_COUNT {
                if kb[i] > kb[best] {
                    best = i;
                }
            }
            ScanNode {
                id: id as u32,
                parent: n.parent,
                name: n.name.clone(),
                path: n.path.clone(),
                size: sizes[id],
                files: files[id],
                kind: class_from_index(best),
                children: n.children.clone(),
                mtime: n.mtime,
            }
        })
        .collect();

    let mut roots: Vec<DriveScan> = Vec::with_capacity(seeds.len());
    for (letter, total, free, root_id) in seeds {
        let used = sizes[root_id as usize];
        if free > 0 {
            let free_id = out_nodes.len() as u32;
            out_nodes.push(ScanNode {
                id: free_id,
                parent: root_id,
                name: crate::i18n::t("可用空间").to_string(),
                path: PathBuf::new(),
                size: free,
                files: 0,
                kind: FileClass::Free,
                children: Vec::new(),
                mtime: 0,
            });
            out_nodes[root_id as usize].children.push(free_id);
            out_nodes[root_id as usize].size = used + free;
        }
        roots.push(DriveScan {
            letter,
            total: total.max(used + free),
            used,
            free,
            root: root_id,
        });
    }

    Some(ScanSnapshot {
        roots,
        nodes: out_nodes,
        items: items_total,
        elapsed_ms: started.elapsed().as_millis() as u64,
        selected_drives: Vec::new(),
    })
}

/// 启动扫描线程：结果为 `ScanEvent`，进度每 ~120ms 推送一次。
pub fn spawn_scan(drives: Vec<char>, tx: mpsc::Sender<ScanEvent>, cancel: Arc<AtomicBool>) {
    let _ = thread::Builder::new()
        .name("omall-clean-scan".into())
        .spawn(move || {
            let infos = crate::files::list_drives_detailed();
            let mut specs = Vec::new();
            for letter in &drives {
                if let Some(info) = infos.iter().find(|d| d.letter.eq_ignore_ascii_case(letter))
                {
                    specs.push(RootSpec {
                        letter: info.letter,
                        root: info.root.clone(),
                        total: info.total,
                        free: info.free,
                    });
                }
            }
            let mut snapshot = match scan_roots(
                specs,
                cancel,
                Some(&|p| {
                    let _ = tx.send(ScanEvent::Progress(p));
                }),
                Some(&tx),
            ) {
                Some(s) => s,
                None => return,
            };
            snapshot.selected_drives = drives;
            let _ = tx.send(ScanEvent::Done(Arc::new(snapshot)));
        });
}

/// 按需深入扫描单个目录（空间图双击文件夹时调用）：深度与节点预算与整盘扫描一致，
/// 但只遍历该目录子树，结果交给 `ScanSnapshot::merge_subtree` 并入主快照。
pub fn spawn_deep_scan(dir: PathBuf, tx: mpsc::Sender<ScanEvent>, cancel: Arc<AtomicBool>) {
    let _ = thread::Builder::new()
        .name("omall-clean-deep".into())
        .spawn(move || {
            let specs = vec![RootSpec {
                letter: 'D',
                root: dir,
                total: 0,
                free: 0,
            }];
            let snapshot = match scan_roots(
                specs,
                cancel,
                Some(&|p| {
                    let _ = tx.send(ScanEvent::Progress(p));
                }),
                None,
            ) {
                Some(s) => s,
                None => return,
            };
            let _ = tx.send(ScanEvent::Done(Arc::new(snapshot)));
        });
}

#[cfg(test)]
fn scan_test_root(root: &Path) -> ScanSnapshot {
    let specs = vec![RootSpec {
        letter: 'T',
        root: root.to_path_buf(),
        total: 0,
        free: 0,
    }];
    let cancel = Arc::new(AtomicBool::new(false));
    let mut snap = scan_roots(specs, cancel, None, None).expect("snapshot");
    snap.selected_drives = vec!['T'];
    snap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_aggregates_children_and_files() {
        let root = std::env::temp_dir().join(format!("omall_scan_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("a.bin"), vec![0u8; 1024]).unwrap();
        fs::write(root.join("sub").join("b.mp4"), vec![0u8; 4096]).unwrap();
        let snap = scan_test_root(&root);
        assert_eq!(snap.roots.len(), 1);
        let root_node = snap.node(snap.roots[0].root).unwrap();
        assert_eq!(root_node.size, 5120);
        assert_eq!(root_node.files, 2);
        assert_eq!(snap.items, 2);
        let sub_id = root_node
            .children
            .iter()
            .copied()
            .find(|id| snap.node(*id).map(|n| n.name == "sub").unwrap_or(false))
            .expect("sub node");
        let sub = snap.node(sub_id).unwrap();
        assert_eq!(sub.size, 4096);
        assert_eq!(sub.kind, FileClass::Media);
        assert_eq!(sub.parent, root_node.id);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn deep_directories_are_counted_without_stored_nodes() {
        let root = std::env::temp_dir().join(format!("omall_scan_deep_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut cur = root.clone();
        for i in 0..9 {
            cur = cur.join(format!("d{i}"));
        }
        fs::create_dir_all(&cur).unwrap();
        fs::write(cur.join("deep.bin"), vec![0u8; 2048]).unwrap();
        let snap = scan_test_root(&root);
        let root_node = snap.node(snap.roots[0].root).unwrap();
        assert_eq!(root_node.size, 2048);
        assert_eq!(root_node.files, 1);
        // 超过 MAX_DEPTH 的目录不建节点：根 + d0..d4 共 1 + MAX_DEPTH 个节点
        assert_eq!(snap.nodes.len(), 1 + MAX_DEPTH as usize);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn merge_subtree_appends_and_remaps_children() {
        let root = std::env::temp_dir().join(format!("omall_merge_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("target").join("a").join("b")).unwrap();
        fs::write(root.join("target").join("a").join("b").join("x.bin"), vec![0u8; 2048]).unwrap();
        let mut snap = scan_test_root(&root);
        let target_id = snap
            .nodes
            .iter()
            .find(|n| n.name == "target")
            .expect("target node")
            .id;
        // 模拟初始扫描因深度/节点预算没有保留它的子节点
        snap.nodes[target_id as usize].children.clear();
        let before = snap.nodes.len();
        let local = scan_test_root(&root.join("target"));
        let added = snap.merge_subtree(target_id, &local);
        assert_eq!(added, local.nodes.len() - 1);
        assert_eq!(snap.nodes.len(), before + added);
        let target = snap.node(target_id).unwrap();
        assert!(!target.children.is_empty());
        for &cid in &target.children {
            let child = snap.node(cid).unwrap();
            assert_eq!(child.parent, target_id);
            assert!(cid as usize >= before);
        }
        let a = snap
            .nodes
            .iter()
            .find(|n| n.parent == target_id && n.name == "a")
            .expect("a under target");
        let b = snap
            .nodes
            .iter()
            .find(|n| n.parent == a.id && n.name == "b")
            .expect("b under a");
        assert_eq!(b.size, 2048);
        // 重复合并同一目录不应让 id 互相污染：清空后再次合并仍得到有效子树
        snap.nodes[target_id as usize].children.clear();
        let again = snap.merge_subtree(target_id, &local);
        assert_eq!(again, added);
        assert!(!snap.node(target_id).unwrap().children.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore]
    fn bench_scan_real_drive() {
        let target = std::env::var("OMALL_BENCH_ROOT").unwrap_or_else(|_| "C:\\".to_string());
        let specs = vec![RootSpec {
            letter: 'C',
            root: PathBuf::from(&target),
            total: 0,
            free: 0,
        }];
        let cancel = Arc::new(AtomicBool::new(false));
        let snap = scan_roots(specs, cancel, None, None).expect("snapshot");
        println!(
            "bench root={} items={} nodes={} bytes={} elapsed_ms={}",
            target,
            snap.items,
            snap.nodes.len(),
            snap.roots.first().map(|r| r.used).unwrap_or(0),
            snap.elapsed_ms
        );
    }
}
