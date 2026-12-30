//! 当前目录变化监听（ReadDirectoryChangesW）：导航到新目录时重绑监听线程，
//! 目录发生变更时通过通道通知 UI 触发后台刷新；网络盘或监听失败时自动回退固定间隔轮询。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;

enum WatchMsg {
    Changed(PathBuf),
    Failed(PathBuf),
}

pub struct DirWatcher {
    tx: Sender<WatchMsg>,
    rx: Receiver<WatchMsg>,
    path: Option<PathBuf>,
    failed_for: Option<PathBuf>,
    stop: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
}

impl DirWatcher {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            path: None,
            failed_for: None,
            stop: None,
            thread: None,
        }
    }

    /// 绑定到新的目录（None 表示解除监听）；返回绑定是否发生变化。
    pub fn set_path(&mut self, path: Option<&Path>) -> bool {
        let desired = path.map(Path::to_path_buf);
        if desired == self.path {
            return false;
        }
        self.stop_current();
        self.path = desired.clone();
        if self.failed_for.as_ref() != desired.as_ref() {
            self.failed_for = None;
        }
        if let Some(dir) = desired {
            if self.failed_for.as_ref() == Some(&dir) {
                return true;
            }
            let stop = Arc::new(AtomicBool::new(false));
            self.stop = Some(stop.clone());
            let tx = self.tx.clone();
            match std::thread::Builder::new()
                .name("omall-dir-watch".into())
                .spawn(move || watch_loop(dir, tx, stop))
            {
                Ok(handle) => self.thread = Some(handle),
                Err(_) => {
                    self.stop = None;
                    self.failed_for = self.path.clone();
                }
            }
        }
        true
    }

    fn stop_current(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(handle) = self.thread.take() {
            let _ = std::thread::Builder::new()
                .name("omall-dir-watch-join".into())
                .spawn(move || {
                    let _ = handle.join();
                });
        }
    }

    /// 当前监听的目录是否可用（用于决定是否回退轮询）。
    pub fn is_active(&self) -> bool {
        self.path.is_some()
            && self.failed_for.as_ref() != self.path.as_ref()
            && self.thread.as_ref().is_some_and(|h| !h.is_finished())
    }

    /// 取出当前目录的变更通知；有事件返回 true。
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        loop {
            match self.rx.try_recv() {
                Ok(WatchMsg::Changed(p)) => {
                    if self.path.as_ref() == Some(&p) {
                        changed = true;
                    }
                }
                Ok(WatchMsg::Failed(p)) => {
                    if self.path.as_ref() == Some(&p) {
                        self.failed_for = Some(p);
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        changed
    }
}

impl Default for DirWatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DirWatcher {
    fn drop(&mut self) {
        self.stop_current();
    }
}

fn watch_loop(dir: PathBuf, tx: Sender<WatchMsg>, stop: Arc<AtomicBool>) {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, GetLastError, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_CREATION, FILE_NOTIFY_CHANGE_DIR_NAME,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
    };
    use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, GetCurrentThread, ResetEvent, SetThreadPriority,
        THREAD_PRIORITY_BELOW_NORMAL, WaitForSingleObject,
    };

    let wide = crate::files::wide_long_null(&dir);
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            // 使用 OVERLAPPED 等待事件时必须带 FILE_FLAG_OVERLAPPED，否则完成事件不会触发。
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let _ = tx.send(WatchMsg::Failed(dir));
        return;
    }
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
    if event.is_null() {
        unsafe { CloseHandle(handle) };
        let _ = tx.send(WatchMsg::Failed(dir));
        return;
    }
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    let filter = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_CREATION
        | FILE_NOTIFY_CHANGE_ATTRIBUTES;
    // 用 u64 数组保证缓冲区 8 字节对齐，按字节长度传给 ReadDirectoryChangesW。
    let mut buf = [0u64; 2048];
    const ERROR_IO_INCOMPLETE: u32 = 996;
    'outer: while !stop.load(Ordering::Relaxed) {
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        unsafe { ResetEvent(event) };
        let mut bytes = 0u32;
        let ok = unsafe {
            ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut std::ffi::c_void,
                (buf.len() * 8) as u32,
                0,
                filter,
                &mut bytes,
                &mut overlapped,
                None,
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_IO_PENDING {
                if !stop.load(Ordering::Relaxed) {
                    let _ = tx.send(WatchMsg::Failed(dir.clone()));
                }
                break;
            }
        }
        // OVERLAPPED 句柄下即使 ReadDirectoryChangesW 返回 TRUE，也可能仍在异步等待；
        // 统一用 GetOverlappedResult 判断是否已完成，未完成再等事件。
        let mut transferred = 0u32;
        let mut completed =
            unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, 0) } != 0;
        if !completed {
            let err = unsafe { GetLastError() };
            if err != ERROR_IO_INCOMPLETE {
                if !stop.load(Ordering::Relaxed) {
                    let _ = tx.send(WatchMsg::Failed(dir.clone()));
                }
                break;
            }
            loop {
                if stop.load(Ordering::Relaxed) {
                    unsafe { CancelIoEx(handle, &overlapped) };
                    let mut dummy = 0u32;
                    unsafe { GetOverlappedResult(handle, &overlapped, &mut dummy, 1) };
                    break 'outer;
                }
                let w = unsafe { WaitForSingleObject(event, 150) };
                if w == WAIT_OBJECT_0 {
                    break;
                }
                if w == WAIT_TIMEOUT {
                    continue;
                }
                break 'outer;
            }
            completed =
                unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, 0) } != 0;
            if !completed {
                let err = unsafe { GetLastError() };
                if err == ERROR_OPERATION_ABORTED || stop.load(Ordering::Relaxed) {
                    break;
                }
                let _ = tx.send(WatchMsg::Failed(dir.clone()));
                break;
            }
        }
        if transferred > 0 {
            let _ = tx.send(WatchMsg::Changed(dir.clone()));
        }
    }
    unsafe {
        CloseHandle(event);
        CloseHandle(handle);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn detects_new_file_and_rename() {
        let dir = std::env::temp_dir().join(format!("omall_watch_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut watcher = DirWatcher::new();
        assert!(watcher.set_path(Some(&dir)));
        assert!(watcher.is_active(), "watcher thread not active");
        std::thread::sleep(Duration::from_millis(150));

        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        let mut saw = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if watcher.poll() {
                saw = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(saw, "watcher did not report file creation");

        // 模拟资源管理器“创建快捷方式”：先写临时文件再改名
        std::fs::write(dir.join("tmp123.tmp"), b"lnk").unwrap();
        let _ = watcher.poll();
        std::fs::rename(dir.join("tmp123.tmp"), dir.join("demo - 快捷方式.lnk")).unwrap();
        let mut saw_rename = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if watcher.poll() {
                saw_rename = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(saw_rename, "watcher did not report rename");
        let _ = watcher.set_path(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
