//! 单实例：首个启动的 omall 持有用户级命名管道并接收后续启动参数；
//! 后续双击文件/启动的进程把请求转发给已有实例后直接退出，避免出现多个窗口。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use crate::assoc::CLI_EXTRACT_FLAG;

/// 后续启动转发给已有窗口的请求（路径与是否解压）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliRequest {
    pub path: Option<PathBuf>,
    pub extract: bool,
}

impl CliRequest {
    pub fn from_args(mut args: impl Iterator<Item = OsString>) -> Self {
        let mut extract = false;
        let mut first = args.next();
        if first.as_ref().and_then(|s| s.to_str()) == Some(CLI_EXTRACT_FLAG) {
            extract = true;
            first = args.next();
        }
        Self {
            path: first.map(PathBuf::from),
            extract,
        }
    }

    pub fn from_env() -> Self {
        Self::from_args(std::env::args_os().skip(1))
    }
}

pub enum Startup {
    /// 当前进程是主实例；`rx` 用于接收后续启动转发来的请求（IPC 不可用时为 None）。
    Primary(Option<Receiver<CliRequest>>),
    /// 请求已转发给已有实例，当前进程应直接退出。
    Forwarded,
}

pub fn startup(request: &CliRequest) -> Startup {
    if let Some(rx) = imp::primary_channel() {
        Startup::Primary(Some(rx))
    } else if imp::forward_request(request) {
        Startup::Forwarded
    } else {
        Startup::Primary(None)
    }
}

fn encode_request(req: &CliRequest) -> Vec<u8> {
    let mut out = Vec::with_capacity(8);
    out.push(u8::from(req.extract));
    match &req.path {
        Some(path) => {
            out.push(1);
            let bytes = path_to_bytes(path);
            out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            out.extend_from_slice(&bytes);
        }
        None => out.push(0),
    }
    out
}

fn decode_request(data: &[u8]) -> Option<CliRequest> {
    let (&flags, rest) = data.split_first()?;
    let extract = flags & 1 != 0;
    let (&has_path, rest) = rest.split_first()?;
    if has_path == 0 {
        return Some(CliRequest {
            path: None,
            extract,
        });
    }
    let len = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
    let body = rest.get(4..4 + len)?;
    Some(CliRequest {
        path: Some(path_from_bytes(body)?),
        extract,
    })
}

fn frame(req: &CliRequest) -> Vec<u8> {
    let body = encode_request(req);
    let mut msg = Vec::with_capacity(4 + body.len());
    msg.extend_from_slice(&(body.len() as u32).to_le_bytes());
    msg.extend_from_slice(&body);
    msg
}

#[cfg(windows)]
fn pipe_name() -> Vec<u16> {
    let user = std::env::var("USERNAME").unwrap_or_default();
    let user: String = user
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("\\\\.\\pipe\\omall-instance-{user}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn path_to_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
fn path_from_bytes(bytes: &[u8]) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    if bytes.len() % 2 != 0 {
        return None;
    }
    let wide: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some(PathBuf::from(OsString::from_wide(&wide)))
}

#[cfg(not(windows))]
fn path_to_bytes(path: &Path) -> Vec<u8> {
    path.to_string_lossy().as_bytes().to_vec()
}

#[cfg(not(windows))]
fn path_from_bytes(bytes: &[u8]) -> Option<PathBuf> {
    Some(PathBuf::from(String::from_utf8_lossy(bytes).into_owned()))
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ptr;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ,
        GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile,
        WriteFile,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
    };

    const PIPE_BUF_SIZE: u32 = 8192;
    const PIPE_CONNECT_TIMEOUT_MS: u32 = 2000;
    const PIPE_WAIT_STEP_MS: u32 = 200;
    const MAX_MESSAGE_BYTES: usize = 64 * 1024;

    /// 管道句柄跨线程传递时的 Send 包装（句柄本身只在服务线程内使用）。
    struct SendHandle(HANDLE);
    unsafe impl Send for SendHandle {}

    pub(super) fn primary_channel() -> Option<Receiver<CliRequest>> {
        primary_channel_named(pipe_name())
    }

    fn primary_channel_named(name: Vec<u16>) -> Option<Receiver<CliRequest>> {
        let mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE;
        let pipe_mode =
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                mode,
                pipe_mode,
                1,
                PIPE_BUF_SIZE,
                PIPE_BUF_SIZE,
                0,
                ptr::null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        let handle = SendHandle(handle);
        let spawned = std::thread::Builder::new()
            .name("omall-instance".into())
            .spawn(move || serve(handle, tx));
        if spawned.is_err() {
            return None;
        }
        Some(rx)
    }

    fn serve(handle: SendHandle, tx: mpsc::Sender<CliRequest>) {
        let handle = handle.0;
        loop {
            let connected = unsafe { ConnectNamedPipe(handle, ptr::null_mut()) };
            if connected == 0 {
                let err = unsafe { GetLastError() };
                if err != ERROR_PIPE_CONNECTED && err != ERROR_NO_DATA {
                    break;
                }
            }
            let req = read_request(handle);
            let ack = [u8::from(req.is_some())];
            let written = unsafe { write_all(handle, &ack) };
            if let Some(req) = req {
                if tx.send(req).is_err() {
                    break;
                }
            }
            unsafe { DisconnectNamedPipe(handle) };
            if !written {
                continue;
            }
        }
        unsafe { CloseHandle(handle) };
    }

    fn read_request(handle: HANDLE) -> Option<CliRequest> {
        let mut len_buf = [0u8; 4];
        if !unsafe { read_exact(handle, &mut len_buf) } {
            return None;
        }
        let len = u32::from_le_bytes(len_buf) as usize;
        if len == 0 || len > MAX_MESSAGE_BYTES {
            return None;
        }
        let mut body = vec![0u8; len];
        if !unsafe { read_exact(handle, &mut body) } {
            return None;
        }
        decode_request(&body)
    }

    unsafe fn read_exact(handle: HANDLE, buf: &mut [u8]) -> bool {
        let mut offset = 0usize;
        while offset < buf.len() {
            let mut read = 0u32;
            let ok = unsafe {
                ReadFile(
                    handle,
                    buf[offset..].as_mut_ptr(),
                    (buf.len() - offset) as u32,
                    &mut read,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || read == 0 {
                return false;
            }
            offset += read as usize;
        }
        true
    }

    unsafe fn write_all(handle: HANDLE, buf: &[u8]) -> bool {
        let mut offset = 0usize;
        while offset < buf.len() {
            let mut written = 0u32;
            let ok = unsafe {
                WriteFile(
                    handle,
                    buf[offset..].as_ptr(),
                    (buf.len() - offset) as u32,
                    &mut written,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || written == 0 {
                return false;
            }
            offset += written as usize;
        }
        true
    }

    pub(super) fn forward_request(req: &CliRequest) -> bool {
        forward_named(pipe_name(), &frame(req))
    }

    fn forward_named(name: Vec<u16>, msg: &[u8]) -> bool {
        let mut waited = 0u32;
        loop {
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    ptr::null(),
                    OPEN_EXISTING,
                    0,
                    ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                let ok = unsafe {
                    if !write_all(handle, msg) {
                        false
                    } else {
                        let mut ack = [0u8; 1];
                        read_exact(handle, &mut ack) && ack[0] == 1
                    }
                };
                unsafe { CloseHandle(handle) };
                return ok;
            }
            if unsafe { GetLastError() } != ERROR_PIPE_BUSY || waited >= PIPE_CONNECT_TIMEOUT_MS {
                return false;
            }
            unsafe { WaitNamedPipeW(name.as_ptr(), PIPE_WAIT_STEP_MS) };
            waited += PIPE_WAIT_STEP_MS;
        }
    }

    #[cfg(test)]
    pub(super) fn test_channel(name: &str) -> Option<Receiver<CliRequest>> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        primary_channel_named(wide)
    }

    #[cfg(test)]
    pub(super) fn test_forward(name: &str, req: &CliRequest) -> bool {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        forward_named(wide, &frame(req))
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::time::{Duration, Instant};

    const MAX_MESSAGE_BYTES: usize = 64 * 1024;
    const CONNECT_TIMEOUT_MS: u64 = 2000;
    const CONNECT_STEP_MS: u64 = 100;

    fn socket_path() -> PathBuf {
        let user = std::env::var("USER").unwrap_or_default();
        let user: String = user
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        std::env::temp_dir().join(format!("omall-instance-{user}.sock"))
    }

    pub(super) fn primary_channel() -> Option<Receiver<CliRequest>> {
        primary_channel_at(&socket_path())
    }

    fn primary_channel_at(path: &Path) -> Option<Receiver<CliRequest>> {
        // 已有存活实例时放弃成为主实例；残留的旧 socket 文件清理后重新绑定
        if UnixStream::connect(path).is_ok() {
            return None;
        }
        let _ = std::fs::remove_file(path);
        let listener = UnixListener::bind(path).ok()?;
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("omall-instance".into())
            .spawn(move || serve(listener, tx));
        if spawned.is_err() {
            let _ = std::fs::remove_file(path);
            return None;
        }
        Some(rx)
    }

    fn serve(listener: UnixListener, tx: mpsc::Sender<CliRequest>) {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let req = read_request(&mut stream);
            let ack = [u8::from(req.is_some())];
            if stream.write_all(&ack).is_err() {
                continue;
            }
            let _ = stream.flush();
            if let Some(req) = req {
                if tx.send(req).is_err() {
                    break;
                }
            }
        }
    }

    fn read_request(stream: &mut UnixStream) -> Option<CliRequest> {
        let mut len_buf = [0u8; 4];
        stream.read_exact(&mut len_buf).ok()?;
        let len = u32::from_le_bytes(len_buf) as usize;
        if len == 0 || len > MAX_MESSAGE_BYTES {
            return None;
        }
        let mut body = vec![0u8; len];
        stream.read_exact(&mut body).ok()?;
        decode_request(&body)
    }

    pub(super) fn forward_request(req: &CliRequest) -> bool {
        forward_at(&socket_path(), &frame(req))
    }

    fn forward_at(path: &Path, msg: &[u8]) -> bool {
        let start = Instant::now();
        loop {
            if let Ok(mut stream) = UnixStream::connect(path) {
                let ok = (|| -> std::io::Result<bool> {
                    stream.write_all(msg)?;
                    stream.flush()?;
                    let mut ack = [0u8; 1];
                    stream.read_exact(&mut ack)?;
                    Ok(ack[0] == 1)
                })()
                .unwrap_or(false);
                return ok;
            }
            if start.elapsed() >= Duration::from_millis(CONNECT_TIMEOUT_MS) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(CONNECT_STEP_MS));
        }
    }

    #[cfg(test)]
    pub(super) fn test_channel(path: &Path) -> Option<Receiver<CliRequest>> {
        primary_channel_at(path)
    }

    #[cfg(test)]
    pub(super) fn test_forward(path: &Path, req: &CliRequest) -> bool {
        forward_at(path, &frame(req))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn parses_cli_request() {
        let req = CliRequest::from_args(["x".into()].into_iter());
        assert_eq!(
            req,
            CliRequest {
                path: Some(PathBuf::from("x")),
                extract: false
            }
        );
        let req = CliRequest::from_args([CLI_EXTRACT_FLAG.into(), "a.zip".into()].into_iter());
        assert!(req.extract);
        assert_eq!(req.path, Some(PathBuf::from("a.zip")));
        let req = CliRequest::from_args(std::iter::empty());
        assert_eq!(req, CliRequest::default());
    }

    #[test]
    fn request_codec_roundtrip() {
        for req in [
            CliRequest {
                path: Some(PathBuf::from("C:\\测试\\文件.zip")),
                extract: true,
            },
            CliRequest {
                path: None,
                extract: false,
            },
        ] {
            let data = encode_request(&req);
            assert_eq!(decode_request(&data), Some(req));
        }
        assert_eq!(decode_request(&[0, 1, 9, 0]), None);
    }

    #[cfg(windows)]
    #[test]
    fn forwards_request_to_primary_pipe() {
        let name = format!("\\\\.\\pipe\\omall-test-{}", std::process::id());
        let rx = imp::test_channel(&name).expect("primary pipe");
        let req = CliRequest {
            path: Some(PathBuf::from("C:\\测试\\视频.mp4")),
            extract: false,
        };
        assert!(imp::test_forward(&name, &req));
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)), Ok(req));
        let second = CliRequest {
            path: Some(PathBuf::from("D:\\资料")),
            extract: true,
        };
        assert!(imp::test_forward(&name, &second));
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)), Ok(second));
    }

    #[cfg(all(unix, test))]
    #[test]
    fn forwards_request_to_primary_socket() {
        let path = std::env::temp_dir().join(format!("omall-test-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let rx = imp::test_channel(&path).expect("primary socket");
        let req = CliRequest {
            path: Some(PathBuf::from("/tmp/视频.mp4")),
            extract: false,
        };
        assert!(imp::test_forward(&path, &req));
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)), Ok(req));
        let second = CliRequest {
            path: Some(PathBuf::from("/tmp/资料")),
            extract: true,
        };
        assert!(imp::test_forward(&path, &second));
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)), Ok(second));
        let _ = std::fs::remove_file(&path);
    }
}
