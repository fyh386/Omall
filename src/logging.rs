//! 轻量运行日志：写入 `%APPDATA%\omall\logs\omall.log`，供设置 → 常规 → 数据与缓存查看与删除。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const LOG_DIR_NAME: &str = "logs";
const LOG_FILE_NAME: &str = "omall.log";
/// 日志上限：超过后保留后半段，避免无限增长。
const LOG_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// 设置页最多展示的最近行数。
const LOG_TAIL_LINES: usize = 500;

static WRITE_LOCK: Mutex<()> = Mutex::new(());

pub fn dir() -> PathBuf {
    crate::prefs::Prefs::dir().join(LOG_DIR_NAME)
}

pub fn file() -> PathBuf {
    dir().join(LOG_FILE_NAME)
}

pub fn info(message: impl AsRef<str>) {
    write("INFO", message);
}

pub fn warn(message: impl AsRef<str>) {
    write("WARN", message);
}

fn write(level: &str, message: impl AsRef<str>) {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = file();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = trim_if_needed(&path);
    let body = message.as_ref().replace(['\r', '\n'], " ");
    let line = format!("{} [{}] {}\n", timestamp(), level, body);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
}

fn timestamp() -> String {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

fn trim_if_needed(path: &Path) -> std::io::Result<()> {
    let len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if len <= LOG_MAX_BYTES {
        return Ok(());
    }
    let bytes = fs::read(path)?;
    let mid = bytes.len() / 2;
    let start = bytes[mid..]
        .iter()
        .position(|&b| b == b'\n')
        .map(|i| mid + i + 1)
        .unwrap_or(mid);
    // 先写同目录临时文件再替换，避免截断写盘中途崩溃留下半截日志。
    let tmp = path.with_extension("log.tmp");
    fs::write(&tmp, &bytes[start..])?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// 读取最近 `max_lines` 行日志内容。
pub fn tail_lines(max_lines: usize) -> String {
    let Ok(bytes) = fs::read(file()) else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    let mut out = lines[start..].join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

pub fn tail() -> String {
    tail_lines(LOG_TAIL_LINES)
}

/// 删除日志文件；返回是否存在并已删除。
pub fn clear() -> Result<bool, String> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = file();
    if !path.exists() {
        return Ok(false);
    }
    fs::remove_file(&path).map_err(|e| format!("删除日志失败：{e}"))?;
    Ok(true)
}
