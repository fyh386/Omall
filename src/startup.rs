//! 启动耗时基线打点：仅当设置环境变量 `OMALL_STARTUP_LOG=<文件路径>` 时写入时间戳
//! （毫秒，自进程进入 main 起），未设置时全部为空操作，不影响正常启动。

use std::io::Write;
use std::sync::OnceLock;
use std::time::Instant;

static ENABLED: OnceLock<bool> = OnceLock::new();
static T0: OnceLock<Instant> = OnceLock::new();

pub fn enabled() -> bool {
    *ENABLED.get_or_init(|| std::env::var_os("OMALL_STARTUP_LOG").is_some())
}

fn write(label: &str, detail: &str) {
    let Some(path) = std::env::var_os("OMALL_STARTUP_LOG") else {
        return;
    };
    let t0 = *T0.get_or_init(Instant::now);
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        if detail.is_empty() {
            let _ = writeln!(f, "{ms:8.1} ms  {label}");
        } else {
            let _ = writeln!(f, "{ms:8.1} ms  {label}  {detail}");
        }
    }
}

/// 记录一个启动阶段时间戳。
pub fn mark(label: &str) {
    if enabled() {
        write(label, "");
    }
}

/// 记录带补充信息（功能 key / pid 等）的启动阶段时间戳。
pub fn mark_detail(label: &str, detail: &str) {
    if enabled() {
        write(label, detail);
    }
}
