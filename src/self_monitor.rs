//! 自身运行监控：后台定时记录 omall 自身进程的 CPU、内存与网络收发（参考 Argus 历史记录思路）。
//! 仅使用标准用户 API（GetProcessTimes / K32GetProcessMemoryInfo）；关闭开关即停止采样线程。
//! 网络字节由应用内各网络出口调用 `add_rx` / `add_tx` 累计（BT、HTTP/HLS、AI、更新检查、媒体内核下载）。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// 采样周期：与 Argus 历史帧一致，每 5 秒记录一帧。
pub const SAMPLE_INTERVAL_MS: u64 = 5_000;
/// 设置页查看时读取的最近记录条数（约 20 分钟）。
pub const VIEW_RECENT_LIMIT: usize = 240;
const RETENTION_DAYS: u64 = 7;
const MAX_RECORDS: usize = 50_000;
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const SLEEP_STEP_MS: u64 = 100;

static RX_BYTES: AtomicU64 = AtomicU64::new(0);
static TX_BYTES: AtomicU64 = AtomicU64::new(0);

/// 记录应用自身收发的网络载荷字节（各网络出口调用；未开启监控时也只做一次原子加）。
pub fn add_rx(bytes: u64) {
    if bytes > 0 {
        RX_BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

pub fn add_tx(bytes: u64) {
    if bytes > 0 {
        TX_BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

fn cumulative() -> (u64, u64) {
    (
        RX_BYTES.load(Ordering::Relaxed),
        TX_BYTES.load(Ordering::Relaxed),
    )
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Unix 毫秒时间戳。
    pub t: u64,
    /// 进程 CPU 占用（全部逻辑核心合计为 100%）。
    pub cpu: f32,
    /// 工作集内存（字节）。
    pub mem: u64,
    /// 私有提交内存（字节）。
    pub private: u64,
    /// 本采样间隔内下行速率（字节/秒）。
    pub rx_bps: f64,
    /// 本采样间隔内上行速率（字节/秒）。
    pub tx_bps: f64,
    /// 应用启动以来累计下行字节。
    pub rx_total: u64,
    /// 应用启动以来累计上行字节。
    pub tx_total: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub count: usize,
    pub avg_cpu: f32,
    pub max_cpu: f32,
    pub peak_mem: u64,
    pub peak_private: u64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub elapsed_secs: f64,
}

pub fn summarize(samples: &[Sample]) -> Summary {
    let mut out = Summary::default();
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
        return out;
    };
    out.count = samples.len();
    let mut sum_cpu = 0f32;
    for s in samples {
        sum_cpu += s.cpu;
        out.max_cpu = out.max_cpu.max(s.cpu);
        out.peak_mem = out.peak_mem.max(s.mem);
        out.peak_private = out.peak_private.max(s.private);
    }
    out.avg_cpu = sum_cpu / samples.len() as f32;
    out.rx_bytes = last.rx_total.saturating_sub(first.rx_total);
    out.tx_bytes = last.tx_total.saturating_sub(first.tx_total);
    out.elapsed_secs = last.t.saturating_sub(first.t) as f64 / 1000.0;
    out
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn file_path() -> PathBuf {
    crate::prefs::Prefs::dir().join("self_monitor.jsonl")
}

fn parse_line(line: &str) -> Option<Sample> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    serde_json::from_str::<Sample>(line).ok()
}

/// 读取记录文件最近 `limit` 条（旧 → 新）；损坏行跳过。
pub fn load_recent_from(path: &Path, limit: usize) -> Vec<Sample> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out: Vec<Sample> = text
        .lines()
        .rev()
        .filter_map(parse_line)
        .take(limit.max(1))
        .collect();
    out.reverse();
    out
}

pub fn load_recent(limit: usize) -> Vec<Sample> {
    load_recent_from(&file_path(), limit)
}

/// 删除全部监控记录；返回是否存在并删除了文件。
pub fn clear_records() -> Result<bool, String> {
    match fs::remove_file(file_path()) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("清空监控记录失败：{e}")),
    }
}

fn append_sample_to(path: &Path, sample: &Sample) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string(sample)
        && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path)
    {
        let _ = file.write_all(text.as_bytes());
        let _ = file.write_all(b"\n");
    }
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > MAX_FILE_BYTES {
        compact_file(path, now_unix_ms());
    }
}

/// 按保留天数与条数上限裁剪记录文件（先写临时文件再替换）。
fn compact_file(path: &Path, now_ms: u64) {
    compact_file_with(path, now_ms, RETENTION_DAYS, MAX_RECORDS);
}

fn compact_file_with(path: &Path, now_ms: u64, retention_days: u64, max_records: usize) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let cutoff = now_ms.saturating_sub(retention_days * 86_400_000);
    let mut kept: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && parse_line(line).is_some_and(|s| s.t >= cutoff))
        .collect();
    if kept.len() > max_records {
        let drop_n = kept.len() - max_records;
        kept.drain(..drop_n);
    }
    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    let tmp = path.with_extension("jsonl.tmp");
    if fs::write(&tmp, out).is_ok() && fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

#[cfg(windows)]
fn cpu_count() -> usize {
    use windows_sys::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};
    (unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) } as usize).max(1)
}

#[cfg(windows)]
fn process_cpu_ticks() -> Option<u64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut creation = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exit = creation;
    let mut kernel = creation;
    let mut user = creation;
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return None;
    }
    let ticks = |ft: &FILETIME| ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;
    Some(ticks(&kernel).saturating_add(ticks(&user)))
}

#[cfg(windows)]
fn process_memory() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            counters.cb,
        )
    };
    if ok == 0 {
        return None;
    }
    Some((counters.WorkingSetSize as u64, counters.PrivateUsage as u64))
}

#[cfg(windows)]
fn run_sampler(stop: Arc<AtomicBool>) {
    if fs::metadata(file_path()).is_ok_and(|m| m.len() > 0) {
        compact_file(&file_path(), now_unix_ms());
    }
    let cpus = cpu_count().max(1) as f64;
    let path = file_path();
    let mut prev_ticks = process_cpu_ticks();
    let mut prev_wall = Instant::now();
    let (mut prev_rx, mut prev_tx) = cumulative();
    while !stop.load(Ordering::Relaxed) {
        let mut slept = 0u64;
        while slept < SAMPLE_INTERVAL_MS && !stop.load(Ordering::Relaxed) {
            let step = SLEEP_STEP_MS.min(SAMPLE_INTERVAL_MS - slept);
            std::thread::sleep(Duration::from_millis(step));
            slept += step;
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let now_wall = Instant::now();
        let dt = now_wall.duration_since(prev_wall).as_secs_f64();
        let ticks = process_cpu_ticks();
        let cpu = match (ticks, prev_ticks) {
            (Some(cur), Some(prev)) if dt > 0.0 => {
                let delta_secs = cur.saturating_sub(prev) as f64 / 10_000_000.0;
                (delta_secs / (dt * cpus) * 100.0) as f32
            }
            _ => 0.0,
        };
        if ticks.is_some() {
            prev_ticks = ticks;
        }
        prev_wall = now_wall;
        let (rx, tx) = cumulative();
        let rx_bps = if dt > 0.0 {
            rx.saturating_sub(prev_rx) as f64 / dt
        } else {
            0.0
        };
        let tx_bps = if dt > 0.0 {
            tx.saturating_sub(prev_tx) as f64 / dt
        } else {
            0.0
        };
        prev_rx = rx;
        prev_tx = tx;
        let (mem, private) = process_memory().unwrap_or((0, 0));
        let sample = Sample {
            t: now_unix_ms(),
            cpu: cpu.clamp(0.0, 100.0),
            mem,
            private,
            rx_bps,
            tx_bps,
            rx_total: rx,
            tx_total: tx,
        };
        append_sample_to(&path, &sample);
    }
}

#[cfg(not(windows))]
fn run_sampler(_stop: Arc<AtomicBool>) {}

pub struct SelfMonitor {
    enabled: bool,
    stop: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
}

impl SelfMonitor {
    pub fn new() -> Self {
        Self {
            enabled: false,
            stop: None,
            thread: None,
        }
    }

    /// 同步开关：开启时启动采样线程并裁剪过期记录，关闭时通知线程在 100ms 内退出。
    pub fn sync(&mut self, enabled: bool) {
        if enabled == self.enabled {
            return;
        }
        self.enabled = enabled;
        if enabled {
            if self.thread.as_ref().is_some_and(|h| h.is_finished()) {
                self.thread = None;
            }
            if self.thread.is_none() {
                let stop = Arc::new(AtomicBool::new(false));
                self.stop = Some(stop.clone());
                match std::thread::Builder::new()
                    .name("omall-self-monitor".into())
                    .spawn(move || run_sampler(stop))
                {
                    Ok(handle) => self.thread = Some(handle),
                    Err(_) => self.stop = None,
                }
            }
        } else {
            self.stop_thread();
        }
    }

    fn stop_thread(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(handle) = self.thread.take() {
            let _ = std::thread::Builder::new()
                .name("omall-self-monitor-join".into())
                .spawn(move || {
                    let _ = handle.join();
                });
        }
    }
}

impl Default for SelfMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SelfMonitor {
    fn drop(&mut self) {
        self.stop_thread();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t: u64, cpu: f32, mem: u64, rx_total: u64, tx_total: u64) -> Sample {
        Sample {
            t,
            cpu,
            mem,
            private: mem / 2,
            rx_bps: 100.0,
            tx_bps: 10.0,
            rx_total,
            tx_total,
        }
    }

    #[test]
    fn summarize_computes_totals_and_peaks() {
        let samples = vec![
            sample(1_000, 1.0, 100, 500, 50),
            sample(6_000, 3.0, 300, 900, 80),
            sample(11_000, 2.0, 200, 1_200, 120),
        ];
        let sum = summarize(&samples);
        assert_eq!(sum.count, 3);
        assert!((sum.avg_cpu - 2.0).abs() < 1e-4);
        assert!((sum.max_cpu - 3.0).abs() < 1e-4);
        assert_eq!(sum.peak_mem, 300);
        assert_eq!(sum.peak_private, 150);
        assert_eq!(sum.rx_bytes, 700);
        assert_eq!(sum.tx_bytes, 70);
        assert!((sum.elapsed_secs - 10.0).abs() < 1e-6);
        assert_eq!(summarize(&[]), Summary::default());
    }

    #[test]
    fn load_recent_skips_broken_lines_and_limits() {
        let dir = std::env::temp_dir().join(format!("omall_self_monitor_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("self_monitor.jsonl");
        let mut text = String::new();
        for i in 1..=5u64 {
            text.push_str(&serde_json::to_string(&sample(i * 1000, 1.0, i, i, i)).unwrap());
            text.push('\n');
        }
        text.push_str("not-json\n");
        fs::write(&path, text).unwrap();
        let rows = load_recent_from(&path, 3);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].mem, 3);
        assert_eq!(rows[2].mem, 5);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compact_file_drops_old_and_excess_records() {
        let dir =
            std::env::temp_dir().join(format!("omall_self_monitor_c_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("self_monitor.jsonl");
        let now = 10 * 86_400_000u64;
        let mut text = String::new();
        text.push_str(&serde_json::to_string(&sample(now - 8 * 86_400_000, 1.0, 1, 1, 1)).unwrap());
        text.push('\n');
        for i in 0..5u64 {
            let s = sample(now - i * 1000, 1.0, i + 10, 1, 1);
            text.push_str(&serde_json::to_string(&s).unwrap());
            text.push('\n');
        }
        fs::write(&path, text).unwrap();
        compact_file_with(&path, now, 7, 3);
        let rows = load_recent_from(&path, 10);
        assert_eq!(rows.len(), 3);
        // 过期首条已丢弃，按条数上限保留文件中最后 3 条
        assert_eq!(rows[0].mem, 12);
        assert_eq!(rows[2].mem, 14);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn process_queries_report_current_process() {
        assert!(cpu_count() >= 1);
        assert!(process_cpu_ticks().is_some());
        let (mem, private) = process_memory().expect("process memory counters");
        assert!(mem > 0);
        assert!(private > 0);
    }
}
