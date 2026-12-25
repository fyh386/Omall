//! 文件复制引擎：CopyFile2 多文件并行 + 按目标目录分散；失败项回退 std::fs::copy；
//! 可选复制后快速校验（大小 + 修改时间）与崩溃续传日志（JSONL，记录已完成文件，重试相同复制时跳过）。

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const JOURNAL_FILE: &str = "copy_journal.jsonl";
const COPY_THREADS_MAX: usize = 8;
const BIG_FILE_BYTES: u64 = 8 * 1024 * 1024;
const VERIFY_TIME_TOLERANCE_MS: u64 = 2000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 全局复制互斥：同一时刻只允许一个顶层复制任务读写 journal / 临时文件，避免并发覆盖与误删。
static COPY_SERIAL: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug)]
pub struct CopyOptions {
    pub verify: bool,
    pub journal: bool,
    pub journal_file: PathBuf,
}

impl CopyOptions {
    pub fn from_prefs() -> Self {
        let prefs = crate::prefs::Prefs::load();
        #[cfg(test)]
        let (journal, journal_file) = (
            false,
            std::env::temp_dir().join(format!(
                "omall_copy_journal_test_{}.jsonl",
                std::process::id()
            )),
        );
        #[cfg(not(test))]
        let (journal, journal_file) = (
            prefs.copy_journal,
            crate::prefs::Prefs::dir().join(JOURNAL_FILE),
        );
        Self {
            verify: prefs.copy_verify_after,
            journal,
            journal_file,
        }
    }

    /// 恢复上次未完成的复制：强制启用 journal 并使用默认日志路径。
    pub fn resume_default() -> Self {
        let prefs = crate::prefs::Prefs::load();
        Self {
            verify: prefs.copy_verify_after,
            journal: true,
            journal_file: crate::prefs::Prefs::dir().join(JOURNAL_FILE),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct JournalHeader {
    src: String,
    dst: String,
    total: usize,
    started_ms: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "lowercase")]
enum JournalLine {
    Done { dst: String },
    Complete,
}

fn path_key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

struct Journal {
    path: PathBuf,
    writer: Mutex<Option<BufWriter<File>>>,
    done: Mutex<HashSet<String>>,
}

impl Journal {
    /// 打开或续写同一源/目标（且未完成）的日志；已完成或属于其他任务的旧日志被替换。
    fn open(path: &Path, src: &Path, dst: &Path, total: usize) -> Result<Self, String> {
        let key_src = path_key(src);
        let key_dst = path_key(dst);
        let mut done: HashSet<String> = HashSet::new();
        if let Ok(text) = fs::read_to_string(path) {
            let mut lines = text.lines();
            if let Some(hdr) = lines
                .next()
                .and_then(|l| serde_json::from_str::<JournalHeader>(l).ok())
                && path_key(Path::new(&hdr.src)) == key_src
                && path_key(Path::new(&hdr.dst)) == key_dst
            {
                let mut complete = false;
                for line in lines {
                    match serde_json::from_str::<JournalLine>(line) {
                        Ok(JournalLine::Done { dst }) => {
                            done.insert(dst.to_lowercase());
                        }
                        Ok(JournalLine::Complete) => {
                            complete = true;
                            break;
                        }
                        Err(_) => {}
                    }
                }
                if complete {
                    done.clear();
                }
            }
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("创建复制日志目录失败：{e}"))?;
        }
        let header = JournalHeader {
            src: src.to_string_lossy().to_string(),
            dst: dst.to_string_lossy().to_string(),
            total,
            started_ms: now_ms(),
        };
        let mut text =
            serde_json::to_string(&header).map_err(|e| format!("序列化复制日志失败：{e}"))?;
        text.push('\n');
        for d in &done {
            if let Ok(line) = serde_json::to_string(&JournalLine::Done { dst: d.clone() }) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        let tmp = path.with_extension("jsonl.tmp");
        fs::write(&tmp, text).map_err(|e| format!("写入复制日志失败：{e}"))?;
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(&tmp);
            return Err("写入复制日志失败".into());
        }
        let file = OpenOptions::new()
            .append(true)
            .open(path)
            .map_err(|e| format!("打开复制日志失败：{e}"))?;
        Ok(Self {
            path: path.to_path_buf(),
            writer: Mutex::new(Some(BufWriter::new(file))),
            done: Mutex::new(done),
        })
    }

    fn is_done(&self, dst: &Path) -> bool {
        lock(&self.done).contains(&path_key(dst))
    }

    fn mark_done(&self, dst: &Path) {
        let key = path_key(dst);
        if let Ok(line) = serde_json::to_string(&JournalLine::Done { dst: key.clone() }) {
            let mut guard = lock(&self.writer);
            if let Some(w) = guard.as_mut() {
                let _ = w.write_all(line.as_bytes());
                let _ = w.write_all(b"\n");
                let _ = w.flush();
            }
        }
        lock(&self.done).insert(key);
    }

    fn finish(&self) {
        let mut guard = lock(&self.writer);
        if let Some(mut w) = guard.take()
            && let Ok(line) = serde_json::to_string(&JournalLine::Complete)
        {
            let _ = w.write_all(line.as_bytes());
            let _ = w.write_all(b"\n");
            let _ = w.flush();
            let _ = w.get_ref().sync_all();
        }
        drop(guard);
        let _ = fs::remove_file(&self.path);
    }
}

/// 未完成复制日志的可读快照，用于恢复入口与提示。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCopy {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub total: usize,
    pub done: usize,
    pub started_ms: u64,
}

impl PendingCopy {
    /// 重新粘贴同一源到同一目标父目录时，可直接走恢复链路而不再进入冲突改名。
    pub fn matches_paste(&self, sources: &[PathBuf], dest: &Path) -> bool {
        sources.len() == 1
            && path_key(&sources[0]) == path_key(&self.src)
            && self
                .dst
                .parent()
                .is_some_and(|parent| path_key(parent) == path_key(dest))
    }
}

/// 读取未完成复制日志；已完成或不存在时返回 None。
pub fn pending_copy(journal_file: &Path) -> Option<PendingCopy> {
    let text = fs::read_to_string(journal_file).ok()?;
    let mut lines = text.lines();
    let header: JournalHeader = serde_json::from_str(lines.next()?).ok()?;
    let mut done = 0usize;
    for line in lines {
        match serde_json::from_str::<JournalLine>(line) {
            Ok(JournalLine::Done { .. }) => done += 1,
            Ok(JournalLine::Complete) => return None,
            Err(_) => {}
        }
    }
    Some(PendingCopy {
        src: PathBuf::from(header.src),
        dst: PathBuf::from(header.dst),
        total: header.total,
        done,
        started_ms: header.started_ms,
    })
}

/// 读取未完成的复制日志并给出一句提示；已完成或不存在时返回 None。
pub fn interrupted_notice(journal_file: &Path) -> Option<String> {
    let pending = pending_copy(journal_file)?;
    Some(format!(
        "上次复制未完成（已复制 {}/{} 个文件）：{} → {}",
        pending.done,
        pending.total,
        pending.src.display(),
        pending.dst.display()
    ))
}

struct CopyTask {
    src: PathBuf,
    dst: PathBuf,
    size: u64,
    /// 重解析点/符号链接走 std::fs::copy 跟随语义，避免 CopyFile2 复制链接对象本身。
    plain: bool,
}

struct Plan {
    dirs: Vec<PathBuf>,
    files: Vec<CopyTask>,
}

fn plan_tree(src: &Path, dst: &Path) -> Result<Plan, String> {
    let mut dirs = vec![dst.to_path_buf()];
    let mut files = Vec::new();
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((s, d)) = stack.pop() {
        let entries = crate::files::scan_dir_raw(&s)?;
        for ent in entries {
            let d_child = d.join(&ent.name);
            if ent.is_dir && !ent.is_reparse {
                dirs.push(d_child.clone());
                stack.push((ent.path, d_child));
            } else {
                files.push(CopyTask {
                    src: ent.path,
                    dst: d_child,
                    size: ent.size,
                    plain: ent.is_reparse,
                });
            }
        }
    }
    Ok(Plan { dirs, files })
}

/// 大文件优先，随后按目标目录轮转交错小文件，降低同目录并发写入争用。
fn order_tasks(tasks: Vec<CopyTask>) -> Vec<CopyTask> {
    let mut big = Vec::new();
    let mut by_folder: HashMap<PathBuf, VecDeque<CopyTask>> = HashMap::new();
    let mut folder_order: Vec<PathBuf> = Vec::new();
    for t in tasks {
        if t.size >= BIG_FILE_BYTES {
            big.push(t);
        } else {
            let dir = t.dst.parent().map(Path::to_path_buf).unwrap_or_default();
            if !by_folder.contains_key(&dir) {
                folder_order.push(dir.clone());
            }
            by_folder.entry(dir).or_default().push_back(t);
        }
    }
    big.sort_by(|a, b| b.size.cmp(&a.size));
    let mut out = big;
    loop {
        let mut any = false;
        for dir in &folder_order {
            if let Some(q) = by_folder.get_mut(dir)
                && let Some(t) = q.pop_front()
            {
                out.push(t);
                any = true;
            }
        }
        if !any {
            break;
        }
    }
    out
}

pub fn copy_path(src: &Path, dst: &Path, opts: &CopyOptions) -> Result<(), String> {
    let _serial = lock(&COPY_SERIAL);
    copy_path_inner(src, dst, opts)
}

/// 显式恢复入口：沿用未完成日志中的源/目标与原目录顺序，跳过已完成文件并补完剩余文件。
pub fn resume_pending_copy(opts: &CopyOptions) -> Result<Option<String>, String> {
    let _serial = lock(&COPY_SERIAL);
    let Some(pending) = pending_copy(&opts.journal_file) else {
        return Ok(None);
    };
    if !pending.src.exists() {
        return Err(format!(
            "上次复制的源已不存在，无法继续：{}",
            pending.src.display()
        ));
    }
    let resume_opts = CopyOptions {
        verify: opts.verify,
        journal: true,
        journal_file: opts.journal_file.clone(),
    };
    copy_path_inner(&pending.src, &pending.dst, &resume_opts)?;
    Ok(Some(format!(
        "已继续上次复制：{} → {}",
        pending.src.display(),
        pending.dst.display()
    )))
}

fn copy_path_inner(src: &Path, dst: &Path, opts: &CopyOptions) -> Result<(), String> {
    let meta =
        fs::symlink_metadata(src).map_err(|e| format!("读取 {} 失败：{e}", src.display()))?;
    if !meta.is_dir() {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("创建目录 {} 失败：{e}", parent.display()))?;
        }
        let _journal = if opts.journal {
            Journal::open(&opts.journal_file, src, dst, 1).ok()
        } else {
            None
        };
        if let Some(j) = _journal.as_ref()
            && j.is_done(dst)
            && file_matches(src, dst)
        {
            j.finish();
            return Ok(());
        }
        let plain = meta.file_type().is_symlink();
        copy_one(src, dst, opts.verify, plain)?;
        if let Some(j) = _journal.as_ref() {
            j.mark_done(dst);
            j.finish();
        }
        return Ok(());
    }
    let plan = plan_tree(src, dst)?;
    for d in &plan.dirs {
        if !d.exists() {
            fs::create_dir_all(d).map_err(|e| format!("创建目录 {} 失败：{e}", d.display()))?;
        }
    }
    let total = plan.files.len();
    let journal = if opts.journal && total > 0 {
        Journal::open(&opts.journal_file, src, dst, total).ok()
    } else {
        None
    };
    let mut remaining = Vec::with_capacity(total);
    for task in plan.files {
        if let Some(j) = journal.as_ref()
            && j.is_done(&task.dst)
            && file_matches(&task.src, &task.dst)
        {
            continue;
        }
        remaining.push(task);
    }
    let tasks = order_tasks(remaining);
    run_tasks(tasks, opts.verify, journal.as_ref())?;
    if let Some(j) = journal.as_ref() {
        j.finish();
    }
    Ok(())
}

fn file_matches(src: &Path, dst: &Path) -> bool {
    let (Ok(sm), Ok(dm)) = (fs::metadata(src), fs::metadata(dst)) else {
        return false;
    };
    sm.len() == dm.len()
}

fn run_tasks(tasks: Vec<CopyTask>, verify: bool, journal: Option<&Journal>) -> Result<(), String> {
    if tasks.is_empty() {
        return Ok(());
    }
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(COPY_THREADS_MAX);
    if workers <= 1 || tasks.len() <= 1 {
        for t in tasks {
            copy_one(&t.src, &t.dst, verify, t.plain)?;
            if let Some(j) = journal {
                j.mark_done(&t.dst);
            }
        }
        return Ok(());
    }
    let queue = Mutex::new(VecDeque::from(tasks));
    let failed = AtomicBool::new(false);
    let first_err: Mutex<Option<String>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    if failed.load(Ordering::Relaxed) {
                        break;
                    }
                    let next = { lock(&queue).pop_front() };
                    let Some(task) = next else {
                        break;
                    };
                    if let Err(e) = copy_one(&task.src, &task.dst, verify, task.plain) {
                        let mut slot = lock(&first_err);
                        if slot.is_none() {
                            *slot = Some(e);
                        }
                        failed.store(true, Ordering::Relaxed);
                        break;
                    }
                    if let Some(j) = journal {
                        j.mark_done(&task.dst);
                    }
                }
            });
        }
    });
    match lock(&first_err).take() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

fn copy_one(src: &Path, dst: &Path, verify: bool, plain: bool) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if plain {
        fs::copy(src, dst).map_err(|e| format!("复制 {} 失败：{e}", src.display()))?;
    } else if let Err(hr) = copy_file2(src, dst) {
        // 失败项回退系统引擎（改造前的 std::fs::copy 路径）
        fs::copy(src, dst).map_err(|e| {
            format!(
                "复制 {} 失败：{e}（CopyFile2 错误 0x{:08X}）",
                src.display(),
                hr as u32
            )
        })?;
    }
    if verify {
        verify_copy(src, dst)?;
    }
    Ok(())
}

fn copy_file2(src: &Path, dst: &Path) -> Result<(), i32> {
    use windows_sys::Win32::Storage::FileSystem::{
        COPY_FILE_NO_BUFFERING, COPYFILE2_EXTENDED_PARAMETERS, CopyFile2,
    };
    let src_w = crate::files::wide_long_null(src);
    let dst_w = crate::files::wide_long_null(dst);
    let size = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    let flags = if size >= BIG_FILE_BYTES {
        COPY_FILE_NO_BUFFERING
    } else {
        0
    };
    let params = COPYFILE2_EXTENDED_PARAMETERS {
        dwSize: std::mem::size_of::<COPYFILE2_EXTENDED_PARAMETERS>() as u32,
        dwCopyFlags: flags,
        ..Default::default()
    };
    let mut hr = unsafe { CopyFile2(src_w.as_ptr(), dst_w.as_ptr(), &params) };
    if hr < 0 && flags != 0 {
        // 部分介质不支持无缓冲复制，退回普通模式再试一次
        let plain = COPYFILE2_EXTENDED_PARAMETERS {
            dwSize: std::mem::size_of::<COPYFILE2_EXTENDED_PARAMETERS>() as u32,
            dwCopyFlags: 0,
            ..Default::default()
        };
        hr = unsafe { CopyFile2(src_w.as_ptr(), dst_w.as_ptr(), &plain) };
    }
    if hr >= 0 { Ok(()) } else { Err(hr) }
}

fn verify_copy(src: &Path, dst: &Path) -> Result<(), String> {
    let sm = fs::metadata(src).map_err(|e| format!("校验失败：读取源 {}：{e}", src.display()))?;
    let dm = fs::metadata(dst).map_err(|e| format!("校验失败：读取目标 {}：{e}", dst.display()))?;
    if sm.len() != dm.len() {
        return Err(format!(
            "复制校验失败：{} 大小不一致（{} / {}）",
            dst.display(),
            dm.len(),
            sm.len()
        ));
    }
    if let (Ok(st), Ok(dt)) = (sm.modified(), dm.modified()) {
        let diff = match dt.duration_since(st) {
            Ok(d) => d,
            Err(e) => e.duration(),
        };
        if diff > Duration::from_millis(VERIFY_TIME_TOLERANCE_MS) {
            return Err(format!("复制校验失败：{} 修改时间不一致", dst.display()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(dir: &Path, verify: bool, journal: bool) -> CopyOptions {
        CopyOptions {
            verify,
            journal,
            journal_file: dir.join(JOURNAL_FILE),
        }
    }

    #[test]
    fn parallel_copy_tree_preserves_content_and_cleans_journal() {
        let root = std::env::temp_dir().join(format!("omall_copy_eng_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dst = root.join("dst");
        for i in 0..6 {
            fs::create_dir_all(src.join(format!("d{i}"))).unwrap();
            for j in 0..5 {
                fs::write(src.join(format!("d{i}/f{j}.txt")), format!("{i}-{j}")).unwrap();
            }
        }
        fs::write(src.join("big.bin"), vec![7u8; 9 * 1024 * 1024]).unwrap();
        let o = opts(&root, true, true);
        copy_path(&src, &dst, &o).unwrap();
        assert_eq!(fs::read(dst.join("d3/f4.txt")).unwrap(), b"3-4");
        assert_eq!(
            fs::read(dst.join("big.bin")).unwrap().len(),
            9 * 1024 * 1024
        );
        assert!(!o.journal_file.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn journal_skips_completed_files_on_retry() {
        let root = std::env::temp_dir().join(format!("omall_copy_j_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), b"aaa").unwrap();
        fs::write(src.join("b.txt"), b"bbb").unwrap();
        let o = opts(&root, false, true);
        // 手工构造已完成 a.txt 的未完成日志
        let header = JournalHeader {
            src: src.to_string_lossy().to_string(),
            dst: dst.to_string_lossy().to_string(),
            total: 2,
            started_ms: 1,
        };
        let done = JournalLine::Done {
            dst: path_key(&dst.join("a.txt")),
        };
        let text = format!(
            "{}\n{}\n",
            serde_json::to_string(&header).unwrap(),
            serde_json::to_string(&done).unwrap()
        );
        fs::write(&o.journal_file, text).unwrap();
        assert!(interrupted_notice(&o.journal_file).is_some());
        // 预先放好 a.txt（与源同大小），b.txt 未完成 → 重试只复制 b.txt
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("a.txt"), b"AAA").unwrap();
        copy_path(&src, &dst, &o).unwrap();
        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"AAA");
        assert_eq!(fs::read(dst.join("b.txt")).unwrap(), b"bbb");
        assert!(!o.journal_file.exists());
        assert!(interrupted_notice(&o.journal_file).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pending_copy_resume_skips_completed_and_never_renames() {
        let root = std::env::temp_dir().join(format!("omall_copy_resume_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), b"aaa").unwrap();
        fs::write(src.join("b.txt"), b"bbb").unwrap();
        let o = opts(&root, false, true);
        let header = JournalHeader {
            src: src.to_string_lossy().to_string(),
            dst: dst.to_string_lossy().to_string(),
            total: 2,
            started_ms: 1,
        };
        let done = JournalLine::Done {
            dst: path_key(&dst.join("a.txt")),
        };
        fs::write(
            &o.journal_file,
            format!(
                "{}\n{}\n",
                serde_json::to_string(&header).unwrap(),
                serde_json::to_string(&done).unwrap()
            ),
        )
        .unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("a.txt"), b"AAA").unwrap();

        let pending = pending_copy(&o.journal_file).expect("pending copy snapshot");
        assert_eq!(pending.total, 2);
        assert_eq!(pending.done, 1);
        assert!(pending.matches_paste(std::slice::from_ref(&src), &root));
        assert!(!pending.matches_paste(&[src.join("other")], &root));

        let msg = resume_pending_copy(&o).unwrap().expect("resumed");
        assert!(msg.contains("已继续上次复制"));
        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"AAA");
        assert_eq!(fs::read(dst.join("b.txt")).unwrap(), b"bbb");
        assert!(!dst.join("a (2).txt").exists());
        assert!(!o.journal_file.exists());
        assert!(pending_copy(&o.journal_file).is_none());
        assert!(resume_pending_copy(&o).unwrap().is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn copy_failure_keeps_journal_then_resume_recovers() {
        let root =
            std::env::temp_dir().join(format!("omall_copy_failresume_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), b"aaa").unwrap();
        fs::write(src.join("b.txt"), b"bbb").unwrap();
        fs::create_dir_all(dst.join("b.txt")).unwrap(); // 目标同名目录制造真实复制失败
        let o = opts(&root, false, true);

        let err = copy_path(&src, &dst, &o).unwrap_err();
        assert!(!err.is_empty());
        assert!(o.journal_file.exists());
        let pending = pending_copy(&o.journal_file).expect("journal kept after failure");
        assert_eq!(pending.src, src);
        assert_eq!(pending.dst, dst);
        assert!(interrupted_notice(&o.journal_file).is_some());

        fs::remove_dir_all(dst.join("b.txt")).unwrap();
        let msg = resume_pending_copy(&o).unwrap().expect("resume result");
        assert!(msg.contains("已继续上次复制"));
        assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"aaa");
        assert_eq!(fs::read(dst.join("b.txt")).unwrap(), b"bbb");
        assert!(!o.journal_file.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn concurrent_copies_serialize_shared_journal() {
        use std::sync::{Arc, Barrier};
        let root = std::env::temp_dir().join(format!("omall_copy_serial_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src_a = root.join("src_a");
        let src_b = root.join("src_b");
        let dst_a = root.join("dst_a");
        let dst_b = root.join("dst_b");
        for (src, tag) in [(&src_a, "a"), (&src_b, "b")] {
            fs::create_dir_all(src).unwrap();
            for i in 0..12 {
                fs::write(src.join(format!("{tag}-{i}.txt")), format!("{tag}-{i}")).unwrap();
            }
        }
        let journal_file = root.join("shared_journal.jsonl");
        let opts_a = CopyOptions {
            verify: false,
            journal: true,
            journal_file: journal_file.clone(),
        };
        let opts_b = CopyOptions {
            verify: false,
            journal: true,
            journal_file: journal_file.clone(),
        };
        let barrier = Arc::new(Barrier::new(3));
        let b1 = barrier.clone();
        let b2 = barrier.clone();
        let t1 = {
            let (src_a, dst_a, opts_a) = (src_a.clone(), dst_a.clone(), opts_a.clone());
            std::thread::spawn(move || {
                b1.wait();
                copy_path(&src_a, &dst_a, &opts_a)
            })
        };
        let t2 = {
            let (src_b, dst_b, opts_b) = (src_b.clone(), dst_b.clone(), opts_b.clone());
            std::thread::spawn(move || {
                b2.wait();
                copy_path(&src_b, &dst_b, &opts_b)
            })
        };
        barrier.wait();
        assert!(t1.join().unwrap().is_ok());
        assert!(t2.join().unwrap().is_ok());
        assert_eq!(fs::read(dst_a.join("a-0.txt")).unwrap(), b"a-0");
        assert_eq!(fs::read(dst_b.join("b-11.txt")).unwrap(), b"b-11");
        assert!(!journal_file.exists());
        assert!(pending_copy(&journal_file).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn verify_rejects_size_mismatch() {
        let root = std::env::temp_dir().join(format!("omall_copy_v_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let a = root.join("a.bin");
        let b = root.join("b.bin");
        fs::write(&a, b"12345").unwrap();
        fs::write(&b, b"123").unwrap();
        assert!(verify_copy(&a, &b).is_err());
        fs::write(&b, b"12345").unwrap();
        assert!(verify_copy(&a, &b).is_ok());
        let _ = fs::remove_dir_all(&root);
    }
}
