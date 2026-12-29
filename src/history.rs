//! 文件历史记录：保存在程序同级目录的 history.json（不可写时回退到 %APPDATA%\omall）。

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::prefs::Prefs;

static CLEAR_REQUEST: AtomicBool = AtomicBool::new(false);

/// 本地时间缓存有效期：列表每帧多行格式化时避免重复调用系统本地时区接口。
const LOCAL_NOW_TTL: Duration = Duration::from_secs(1);

thread_local! {
    static LOCAL_NOW_CACHE: Cell<Option<(Instant, time::OffsetDateTime)>> = const { Cell::new(None) };
}

/// 带短 TTL 的当前本地时间缓存；失败时返回 None 由调用方回退。
pub(crate) fn cached_local_now() -> Option<time::OffsetDateTime> {
    LOCAL_NOW_CACHE.with(|cell| {
        let now = Instant::now();
        if let Some((at, odt)) = cell.get()
            && now.duration_since(at) < LOCAL_NOW_TTL
        {
            return Some(odt);
        }
        let odt = time::OffsetDateTime::now_local().ok()?;
        cell.set(Some((now, odt)));
        Some(odt)
    })
}

pub fn request_clear_all() {
    CLEAR_REQUEST.store(true, Ordering::Relaxed);
}

pub fn take_clear_request() -> bool {
    CLEAR_REQUEST.swap(false, Ordering::Relaxed)
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct HistoryEntry {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub opened_at: u64,
}

#[derive(Clone, Default, Serialize, Deserialize, Debug)]
pub struct History {
    #[serde(default)]
    pub entries: Vec<HistoryEntry>,
}

impl History {
    /// 程序同级目录下的 history.json；若已有历史在 %APPDATA% 回退路径则沿用后者。
    fn sibling_file() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("history.json")))
    }

    fn fallback_file() -> PathBuf {
        Prefs::dir().join("history.json")
    }

    pub fn load() -> Self {
        if let Some(path) = Self::sibling_file()
            && let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(history) = serde_json::from_str(&text)
        {
            return history;
        }
        if let Ok(text) = std::fs::read_to_string(Self::fallback_file())
            && let Ok(history) = serde_json::from_str(&text)
        {
            return history;
        }
        Self::default()
    }

    pub fn save(&self) {
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };
        if let Some(path) = Self::sibling_file()
            && std::fs::write(&path, &text).is_ok()
        {
            return;
        }
        let fallback = Self::fallback_file();
        if let Some(dir) = fallback.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(fallback, text);
    }

    pub fn record(&mut self, path: &Path, kind: &str) {
        let path_str = path.to_string_lossy().to_string();
        self.entries.retain(|e| e.path != path_str);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path_str.clone());
        let opened_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.entries.insert(
            0,
            HistoryEntry {
                name,
                path: path_str,
                kind: kind.to_string(),
                opened_at,
            },
        );
        self.entries.truncate(50);
        self.save();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }

    pub fn format_time(secs: u64) -> String {
        static TIME_FMT: std::sync::OnceLock<
            Vec<time::format_description::BorrowedFormatItem<'static>>,
        > = std::sync::OnceLock::new();
        let fmt = TIME_FMT.get_or_init(|| {
            time::format_description::parse_borrowed::<2>("[year]-[month]-[day] [hour]:[minute]")
                .expect("valid time format")
        });
        let Ok(utc) = time::OffsetDateTime::from_unix_timestamp(secs as i64) else {
            return String::new();
        };
        let offset = cached_local_now()
            .map(|now| now.offset())
            .unwrap_or(time::UtcOffset::UTC);
        utc.to_offset(offset)
            .format(fmt.as_slice())
            .unwrap_or_default()
    }
}
