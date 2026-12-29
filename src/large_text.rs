//! 大文本快速查看后端：窗口化按需读取（memory map）+ 后台稀疏行索引（每 64KB 一个换行计数）。
//! 不把整份文件读入内存；只读取当前屏幕可见的行，支持按行号 / 百分比 / 文件首尾极速跳转。

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;

/// 稀疏索引粒度：每 64KB 记录累计换行数（50GB 约 6.4MB 索引）。
const INDEX_BLOCK: usize = 64 * 1024;
/// 后台索引一次处理的字节数（4MB）。
const INDEX_BATCH_BLOCKS: usize = 64;
/// 单行显示读取上限与字符上限，避免超长行撑爆布局。
const MAX_DISPLAY_BYTES: usize = 4096;
const MAX_DISPLAY_CHARS: usize = 2000;
/// 单行向前探测换行的上限，超过视为超长行。
const MAX_LINE_PROBE: usize = 256 * 1024;
/// 估算跳转位置时向前回退找行首的窗口。
const SNAP_BACK: usize = 64 * 1024;
const DEFAULT_AVG_LINE: f64 = 80.0;

pub fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / 1073741824.0)
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / 1048576.0)
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GotoExpr {
    /// 1-based 行号。
    Line(u64),
    /// 相对当前行偏移。
    Relative(i64),
    /// 文件百分比 0–100。
    Percent(f32),
    /// 倒数：`$` = 0（最后一行），`$-N` = 最后一行往前 N 行。
    EndFrom(u64),
}

/// 解析跳转输入：`1234`、`+100`、`-100`、`50%`、`$`、`$-100`。
pub fn parse_goto(raw: &str) -> Option<GotoExpr> {
    let t: String = raw
        .chars()
        .filter(|c| !matches!(c, '_' | ',' | ' '))
        .collect();
    if t.is_empty() {
        return None;
    }
    if let Some(p) = t.strip_suffix('%') {
        let v: f32 = p.parse().ok()?;
        return (0.0..=100.0).contains(&v).then_some(GotoExpr::Percent(v));
    }
    if let Some(rest) = t.strip_prefix('$') {
        if rest.is_empty() {
            return Some(GotoExpr::EndFrom(0));
        }
        let n: u64 = rest.strip_prefix('-')?.parse().ok()?;
        return Some(GotoExpr::EndFrom(n));
    }
    if let Some(rest) = t.strip_prefix('+') {
        let n: i64 = rest.parse().ok()?;
        return Some(GotoExpr::Relative(n));
    }
    if let Some(rest) = t.strip_prefix('-') {
        let n: i64 = rest.parse().ok()?;
        return Some(GotoExpr::Relative(-n));
    }
    let n: u64 = t.parse().ok()?;
    Some(GotoExpr::Line(n))
}

#[derive(Clone, Debug)]
pub struct VisibleLine {
    pub line_no: u64,
    pub text: String,
    pub truncated: bool,
}

pub struct LargeTextDoc {
    pub len: u64,
    file: Option<File>,
    mmap: Option<memmap2::Mmap>,
    /// cp[k] = 前 k*64KB 字节中的换行数；随后台索引逐批增长。
    cp: RwLock<Vec<u64>>,
    done: AtomicBool,
    cancel: AtomicBool,
}

impl Drop for LargeTextDoc {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl LargeTextDoc {
    pub fn open(path: &Path) -> Result<Arc<Self>, String> {
        let file = File::open(path).map_err(|e| format!("打开文件失败：{e}"))?;
        let meta = file
            .metadata()
            .map_err(|e| format!("读取文件信息失败：{e}"))?;
        let len = meta.len();
        let mmap = if len > 0 {
            Some(unsafe { memmap2::MmapOptions::new().map(&file) })
                .transpose()
                .map_err(|e| format!("映射文件失败：{e}"))?
        } else {
            None
        };
        let doc = Arc::new(Self {
            len,
            file: (len > 0).then_some(file),
            mmap,
            cp: RwLock::new(vec![0]),
            done: AtomicBool::new(len == 0),
            cancel: AtomicBool::new(false),
        });
        if len > 0 {
            let worker = doc.clone();
            thread::Builder::new()
                .name("omall-text-index".into())
                .spawn(move || worker.index_loop())
                .map_err(|e| format!("启动索引线程失败：{e}"))?;
        }
        Ok(doc)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// 当前文件有效长度：外部截断文件后不超过当前长度，避免访问映射越界页。
    fn effective_len(&self) -> u64 {
        if self.len == 0 {
            return 0;
        }
        match self.file.as_ref().and_then(|f| f.metadata().ok()) {
            Some(meta) => meta.len().min(self.len),
            None => 0,
        }
    }

    fn index_loop(&self) {
        let Some(map) = self.mmap.as_ref() else {
            self.done.store(true, Ordering::Release);
            return;
        };
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            let map_len = self.effective_len().min(map.len() as u64) as usize;
            let n_blocks = (map_len as u64).div_ceil(INDEX_BLOCK as u64) as usize;
            let cp = self.cp.read().unwrap_or_else(|e| e.into_inner());
            let next_block = cp.len() - 1;
            let last_count = *cp.last().unwrap_or(&0);
            drop(cp);
            if next_block >= n_blocks {
                break;
            }
            let end_block = (next_block + INDEX_BATCH_BLOCKS).min(n_blocks);
            let mut cumulative = last_count;
            let mut entries = Vec::with_capacity(end_block - next_block);
            for b in next_block..end_block {
                let start = b * INDEX_BLOCK;
                let end = ((b + 1) * INDEX_BLOCK).min(map_len);
                if end <= start || end > map.len() {
                    break;
                }
                cumulative += memchr::memchr_iter(b'\n', &map[start..end]).count() as u64;
                entries.push(cumulative);
            }
            self.cp
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .extend(entries);
            // 让出 CPU，避免超大 JSON/文本后台索引时与界面绘制争抢导致滚动卡顿。
            std::thread::yield_now();
        }
        if !self.cancel.load(Ordering::Relaxed) {
            self.done.store(true, Ordering::Release);
        }
    }

    pub fn bytes(&self, start: u64, end: u64) -> &[u8] {
        self.slice_with_len(self.effective_len(), start, end)
    }

    fn slice_with_len(&self, len: u64, start: u64, end: u64) -> &[u8] {
        let Some(map) = self.mmap.as_ref() else {
            return &[];
        };
        let len = len.min(map.len() as u64);
        let s = start.min(len) as usize;
        let e = end.min(len) as usize;
        if e <= s { &[] } else { &map[s..e] }
    }

    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    fn indexed_blocks(&self) -> usize {
        self.cp.read().unwrap_or_else(|e| e.into_inner()).len() - 1
    }

    pub fn indexed_bytes(&self) -> u64 {
        (self.indexed_blocks() as u64 * INDEX_BLOCK as u64).min(self.len)
    }

    pub fn indexed_newlines(&self) -> u64 {
        *self
            .cp
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .last()
            .unwrap_or(&0)
    }

    pub fn progress(&self) -> f32 {
        if self.len == 0 {
            1.0
        } else {
            (self.indexed_bytes() as f64 / self.len as f64).clamp(0.0, 1.0) as f32
        }
    }

    /// 索引完成后的总行数（换行数 + 1）。
    pub fn total_lines(&self) -> Option<u64> {
        if self.is_done() {
            Some(self.indexed_newlines() + 1)
        } else {
            None
        }
    }

    fn avg_line_len(&self, cp: &[u64]) -> f64 {
        let blocks = cp.len().saturating_sub(1) as u64;
        let bytes = (blocks * INDEX_BLOCK as u64).min(self.len);
        let newlines = *cp.last().unwrap_or(&0);
        if newlines > 0 {
            bytes.max(1) as f64 / newlines as f64
        } else if bytes > 0 {
            bytes.max(1) as f64
        } else {
            DEFAULT_AVG_LINE
        }
    }

    fn snap_back(&self, off: u64) -> u64 {
        let off = off.min(self.len);
        if off == 0 {
            return 0;
        }
        let start = off.saturating_sub(SNAP_BACK as u64);
        let slice = self.bytes(start, off);
        if let Some(pos) = memchr::memrchr(b'\n', slice) {
            start + pos as u64 + 1
        } else if start == 0 {
            0
        } else {
            off
        }
    }

    /// 第 `line` 行（0 基）的起始字节偏移；索引未覆盖时返回估算位置（已尽力对齐到行首）。
    pub fn line_start(&self, line: u64) -> (u64, bool) {
        if line == 0 {
            return (0, true);
        }
        let (blocks, indexed_nl, indexed_bytes, avg, done) = {
            let cp = self.cp.read().unwrap_or_else(|e| e.into_inner());
            let blocks = cp.len() - 1;
            let indexed_nl = *cp.last().unwrap_or(&0);
            let indexed_bytes = (blocks as u64 * INDEX_BLOCK as u64).min(self.len);
            let avg = self.avg_line_len(&cp);
            (blocks, indexed_nl, indexed_bytes, avg, self.is_done())
        };
        if line <= indexed_nl {
            let cp = self.cp.read().unwrap_or_else(|e| e.into_inner());
            let idx = cp.partition_point(|&c| c < line);
            if idx == 0 || idx >= cp.len() {
                return (self.snap_back(indexed_bytes), false);
            }
            let k = idx - 1;
            let need = line - cp[k];
            drop(cp);
            let block_start = k as u64 * INDEX_BLOCK as u64;
            let block_end = (block_start + INDEX_BLOCK as u64).min(self.len);
            let block = self.bytes(block_start, block_end);
            let mut count = 0u64;
            for pos in memchr::memchr_iter(b'\n', block) {
                count += 1;
                if count == need {
                    return ((block_start + pos as u64 + 1).min(self.len), true);
                }
            }
            let _ = blocks;
            return (block_end.min(self.len), true);
        }
        if done {
            return (self.len, true);
        }
        let extra = line.saturating_sub(indexed_nl) as f64;
        let est = (indexed_bytes as f64 + extra * avg).min(self.len as f64) as u64;
        (self.snap_back(est), false)
    }

    /// 偏移 `off` 所在行号（0 基）及是否精确（索引未覆盖时为估算）。
    pub fn line_of_offset(&self, off: u64) -> (u64, bool) {
        let off = off.min(self.len);
        let cp = self.cp.read().unwrap_or_else(|e| e.into_inner());
        let blocks = cp.len() - 1;
        let k = (off / INDEX_BLOCK as u64) as usize;
        if k < cp.len() {
            let base = cp[k];
            let block_start = k as u64 * INDEX_BLOCK as u64;
            let slice = self.bytes(block_start, off);
            let newlines = memchr::memchr_iter(b'\n', slice).count() as u64;
            return (base + newlines, true);
        }
        let indexed_nl = *cp.last().unwrap_or(&0);
        let indexed_bytes = (blocks as u64 * INDEX_BLOCK as u64).min(self.len);
        let avg = self.avg_line_len(&cp);
        let extra = off.saturating_sub(indexed_bytes) as f64 / avg.max(1.0);
        (indexed_nl + extra as u64, false)
    }

    /// 把行号限制在文件范围内（索引完成后精确，否则按当前估算上限）。
    /// 文件以换行结尾时，末尾的空行不作为顶部滚动位置，避免滚到底时出现空白页。
    pub fn clamp_line(&self, line: u64) -> u64 {
        if let Some(total) = self.total_lines() {
            let last = total.saturating_sub(1);
            let max_top = if last > 0 && self.line_start(last).0 >= self.len {
                last - 1
            } else {
                last
            };
            return line.min(max_top);
        }
        let est_last = self.line_of_offset(self.len).0.max(self.indexed_newlines());
        line.min(est_last)
    }

    /// 读取从 `(top_line, top_offset)` 开始的至多 `max_rows` 行，仅解码这些可见行。
    pub fn read_lines(&self, top_line: u64, top_offset: u64, max_rows: usize) -> Vec<VisibleLine> {
        let mut rows = Vec::with_capacity(max_rows.min(256));
        if max_rows == 0 {
            return rows;
        }
        let len = self.effective_len();
        if len == 0 {
            rows.push(VisibleLine {
                line_no: 0,
                text: String::new(),
                truncated: false,
            });
            return rows;
        }
        let mut line_no = top_line;
        let mut offset = top_offset.min(len);
        for i in 0..max_rows {
            if offset >= len {
                if i == 0 {
                    rows.push(VisibleLine {
                        line_no,
                        text: String::new(),
                        truncated: false,
                    });
                }
                break;
            }
            let probe_end = (offset + MAX_LINE_PROBE as u64).min(len);
            let probe = self.slice_with_len(len, offset, probe_end);
            if let Some(pos) = memchr::memchr(b'\n', probe) {
                let content_end = offset + pos as u64;
                let next_offset = content_end + 1;
                let display_end = content_end.min(offset + MAX_DISPLAY_BYTES as u64);
                let raw = self.slice_with_len(len, offset, display_end);
                let mut truncated = content_end > display_end;
                let mut text = crate::encoding::decode_text(raw);
                if display_end == content_end && text.ends_with('\r') {
                    text.pop();
                }
                let text = finalize_line(&text, &mut truncated);
                rows.push(VisibleLine {
                    line_no,
                    text,
                    truncated,
                });
                line_no += 1;
                offset = next_offset;
            } else if probe_end >= len {
                let content_end = len;
                let display_end = content_end.min(offset + MAX_DISPLAY_BYTES as u64);
                let raw = self.slice_with_len(len, offset, display_end);
                let mut truncated = content_end > display_end;
                let text = crate::encoding::decode_text(raw);
                let text = finalize_line(&text, &mut truncated);
                rows.push(VisibleLine {
                    line_no,
                    text,
                    truncated,
                });
                break;
            } else {
                // 超长行：只显示有界前缀，下一行起点优先向稀疏索引查询（避免扫描整行）。
                let display_end = (offset + MAX_DISPLAY_BYTES as u64).min(len);
                let raw = self.slice_with_len(len, offset, display_end);
                let text = crate::encoding::decode_text(raw);
                let mut truncated = true;
                let text = finalize_line(&text, &mut truncated);
                rows.push(VisibleLine {
                    line_no,
                    text,
                    truncated: true,
                });
                let (next, exact) = self.line_start(line_no + 1);
                if exact && next > offset {
                    line_no += 1;
                    offset = next;
                } else {
                    break;
                }
            }
        }
        rows
    }
}

fn finalize_line(text: &str, truncated: &mut bool) -> String {
    let mut out = text.replace('\t', "    ");
    if out.len() > MAX_DISPLAY_CHARS
        && let Some((idx, _)) = out.char_indices().nth(MAX_DISPLAY_CHARS)
    {
        out.truncate(idx);
        *truncated = true;
    }
    if *truncated {
        out.push_str("  …");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_for(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        cond()
    }

    #[test]
    fn parse_goto_forms() {
        assert_eq!(parse_goto("1,234"), Some(GotoExpr::Line(1234)));
        assert_eq!(parse_goto("+100"), Some(GotoExpr::Relative(100)));
        assert_eq!(parse_goto("-25"), Some(GotoExpr::Relative(-25)));
        assert_eq!(parse_goto("50%"), Some(GotoExpr::Percent(50.0)));
        assert_eq!(parse_goto(" 12.5 % "), Some(GotoExpr::Percent(12.5)));
        assert_eq!(parse_goto("$"), Some(GotoExpr::EndFrom(0)));
        assert_eq!(parse_goto("$-100"), Some(GotoExpr::EndFrom(100)));
        assert_eq!(parse_goto("150%"), None);
        assert_eq!(parse_goto("$5"), None);
        assert_eq!(parse_goto("abc"), None);
        assert_eq!(parse_goto(""), None);
    }

    #[test]
    fn sparse_index_lookup_matches_file() {
        let dir = std::env::temp_dir().join(format!("omall_large_text_idx_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.log");
        let mut data = String::new();
        let mut offsets = vec![0u64];
        for i in 0..200_000u64 {
            data.push_str(&format!("line {i:06} payload abcdefghij\n"));
            offsets.push(data.len() as u64);
        }
        std::fs::write(&path, &data).unwrap();
        let doc = LargeTextDoc::open(&path).unwrap();
        assert!(wait_for(|| doc.is_done(), Duration::from_secs(10)));
        assert_eq!(doc.total_lines(), Some(200_001));
        for &line in &[0u64, 1, 2, 65535, 65536, 65537, 131072, 199_998] {
            assert_eq!(
                doc.line_start(line),
                (offsets[line as usize], true),
                "line {line}"
            );
        }
        let probe = offsets[150_000] + 7;
        assert_eq!(doc.line_of_offset(probe), (150_000, true));
        let rows = doc.read_lines(150_000, offsets[150_000], 3);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].line_no, 150_000);
        assert_eq!(rows[0].text, "line 150000 payload abcdefghij");
        assert_eq!(rows[2].text, "line 150002 payload abcdefghij");
        assert!(!rows[0].truncated);
        drop(doc);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn giant_line_is_bounded_and_next_line_visible() {
        let dir =
            std::env::temp_dir().join(format!("omall_large_text_giant_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("giant.txt");
        let mut data = Vec::new();
        data.extend(std::iter::repeat_n(b'A', 700_000));
        data.extend_from_slice(b"\ntail line\r\n");
        std::fs::write(&path, &data).unwrap();
        let doc = LargeTextDoc::open(&path).unwrap();
        assert!(wait_for(|| doc.is_done(), Duration::from_secs(5)));
        assert_eq!(doc.total_lines(), Some(3));
        let rows = doc.read_lines(0, 0, 5);
        assert!(rows.len() >= 2, "rows: {}", rows.len());
        assert!(rows[0].truncated);
        assert!(rows[0].text.len() <= MAX_DISPLAY_CHARS * 4 + 8);
        assert_eq!(rows[1].line_no, 1);
        assert_eq!(rows[1].text, "tail line");
        assert_eq!(doc.line_start(1).0, 700_001);
        assert_eq!(doc.line_start(2).0, 700_012);
        let (line, exact) = doc.line_of_offset(500_000);
        assert!(exact);
        assert_eq!(line, 0);
        drop(doc);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn percent_and_clamp_on_done_index() {
        let dir = std::env::temp_dir().join(format!("omall_large_text_pct_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lines.txt");
        let mut data = String::new();
        for i in 0..1000 {
            data.push_str(&format!("row {i}\n"));
        }
        std::fs::write(&path, &data).unwrap();
        let doc = LargeTextDoc::open(&path).unwrap();
        assert!(wait_for(|| doc.is_done(), Duration::from_secs(5)));
        assert_eq!(doc.clamp_line(10_000), 999);
        let mid = doc.len / 2;
        let (line, exact) = doc.line_of_offset(mid);
        assert!(exact);
        assert!(line > 400 && line < 600);
        let (start, exact) = doc.line_start(line);
        assert!(exact);
        assert!(start <= mid);
        assert_eq!(
            doc.read_lines(line, start, 1)[0].text,
            format!("row {line}")
        );
        drop(doc);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn truncation_after_open_never_reads_past_end() {
        let dir =
            std::env::temp_dir().join(format!("omall_large_text_trunc_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("trunc.log");
        let mut data = String::new();
        for i in 0..20_000u64 {
            data.push_str(&format!("line {i:06} payload\n"));
        }
        std::fs::write(&path, &data).unwrap();
        let doc = LargeTextDoc::open(&path).unwrap();
        assert!(wait_for(|| doc.is_done(), Duration::from_secs(5)));
        let old_offset = data.len() as u64 - 10;
        assert!(!doc.bytes(old_offset, old_offset + 10).is_empty());
        // 外部把文件截断到前若干行，再读取原末尾与开头。
        let keep = 100u64;
        let mut truncated = String::new();
        for i in 0..keep {
            truncated.push_str(&format!("line {i:06} payload\n"));
        }
        let new_len = truncated.len() as u64;
        // Windows 对仍存在映射的文件会拒绝截断（ERROR_USER_MAPPED_FILE），
        // 此时用较短的映射与文件模拟“文件变短”后的读取状态。
        let truncated_on_disk = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|f| f.set_len(new_len))
            .is_ok();
        let doc = if truncated_on_disk {
            doc
        } else {
            let short_path = dir.join("short.log");
            std::fs::write(&short_path, &truncated).unwrap();
            let file = File::open(&short_path).unwrap();
            let mmap = unsafe { memmap2::MmapOptions::new().map(&file).unwrap() };
            Arc::new(LargeTextDoc {
                len: doc.len,
                file: Some(file),
                mmap: Some(mmap),
                cp: RwLock::new(vec![0]),
                done: AtomicBool::new(true),
                cancel: AtomicBool::new(false),
            })
        };
        assert!(doc.bytes(new_len - 5, new_len + 1).len() <= 5);
        assert!(doc.bytes(old_offset, old_offset + 10).is_empty());
        let rows = doc.read_lines(0, 0, 3);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].text, "line 000000 payload");
        let tail = doc.read_lines(keep, new_len, 2);
        assert_eq!(tail.len(), 1);
        assert!(tail[0].text.is_empty());
        let end_rows = doc.read_lines(keep - 1, new_len - 20, 2);
        assert_eq!(end_rows[0].text, format!("line {:06} payload", keep - 1));
        drop(doc);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 可选性能探针：设置 OMALL_TEST_LARGE_TEXT 指向大文件时运行。
    #[test]
    fn probe_configured_large_file() {
        let Some(path) = std::env::var_os("OMALL_TEST_LARGE_TEXT") else {
            return;
        };
        let path = std::path::PathBuf::from(path);
        if !path.is_file() {
            return;
        }
        let t0 = Instant::now();
        let doc = LargeTextDoc::open(&path).unwrap();
        let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let rows = doc.read_lines(0, 0, 50);
        let first_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(rows.len(), 50);
        let t_index = Instant::now();
        assert!(wait_for(|| doc.is_done(), Duration::from_secs(120)));
        let index_ms = t_index.elapsed().as_secs_f64() * 1000.0;
        let total = doc.total_lines().unwrap();
        let t1 = Instant::now();
        let target = total / 2;
        let (off, exact) = doc.line_start(target);
        assert!(exact);
        let rows = doc.read_lines(target, off, 50);
        let jump_us = t1.elapsed().as_secs_f64() * 1_000_000.0;
        assert_eq!(rows[0].line_no, target);
        let t2 = Instant::now();
        let (off_end, exact_end) = doc.line_start(total - 50);
        assert!(exact_end);
        let rows_end = doc.read_lines(total - 50, off_end, 50);
        let tail_us = t2.elapsed().as_secs_f64() * 1_000_000.0;
        assert!(rows_end.len() >= 49 && rows_end[0].line_no == total - 50);
        println!(
            "large text probe: size={} ({:.1} MB) open={:.2}ms first_screen={:.2}ms index={:.1}ms ({:.1} MB/s) lines={} jump_mid={:.1}us jump_end={:.1}us",
            path.display(),
            doc.len as f64 / 1048576.0,
            open_ms,
            first_ms,
            index_ms,
            if index_ms > 0.0 {
                doc.len as f64 / 1048576.0 / (index_ms / 1000.0)
            } else {
                0.0
            },
            total,
            jump_us,
            tail_us
        );
    }
}
