//! 媒体播放引擎：动态加载 libmpv（mpv 播放内核，FFmpeg 解码，支持硬件解码），
//! 通过 render API 软件后端输出 BGRA 帧供 GPUI 绘制，音频由 mpv 直接输出到系统。

use std::ffi::{CStr, CString, c_char, c_int, c_void};
#[cfg(windows)]
use std::fs::File;
#[cfg(windows)]
use std::io::Write;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[cfg(windows)]
use futures_util::StreamExt;

/// 软件渲染输出帧的最大边长，避免超大视频占用过多 CPU / 内存。
const RENDER_MAX_SIDE: f64 = 1920.0;
const EVENT_POLL_SECS: f64 = 0.02;
const RENDER_WAIT_SECS: Duration = Duration::from_secs(5);

const EVENT_SHUTDOWN: c_int = 1;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_VIDEO_RECONFIG: c_int = 17;
const EVENT_AUDIO_RECONFIG: c_int = 18;
const EVENT_PROPERTY_CHANGE: c_int = 22;

const FORMAT_STRING: c_int = 1;
const FORMAT_FLAG: c_int = 3;
const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;

const RENDER_PARAM_API_TYPE: c_int = 1;
const RENDER_PARAM_SW_SIZE: c_int = 17;
const RENDER_PARAM_SW_FORMAT: c_int = 18;
const RENDER_PARAM_SW_STRIDE: c_int = 19;
const RENDER_PARAM_SW_POINTER: c_int = 20;
const RENDER_UPDATE_FRAME: u64 = 1;

/// libmpv 动态库文件名（平台对应）。
#[cfg(windows)]
pub const MPV_LIB_FILE: &str = "libmpv-2.dll";
#[cfg(target_os = "macos")]
pub const MPV_LIB_FILE: &str = "libmpv.dylib";

/// 是否支持应用内自动下载播放驱动（仅 Windows 有 shinchiro 构建渠道）。
pub fn driver_download_supported() -> bool {
    cfg!(windows)
}

#[cfg(windows)]
const DRIVER_URL_ENV: &str = "OMALL_MPV_DRIVER_URL";
#[cfg(windows)]
const DRIVER_DEFAULT_URL: &str = "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-x86_64-20261210-git-afd386480c.7z";
#[cfg(windows)]
const DRIVER_ARCHIVE_ENTRY: &str = "libmpv-2.dll";
#[cfg(windows)]
const DRIVER_CONNECT_TIMEOUT_SECS: u64 = 15;
#[cfg(windows)]
const DRIVER_READ_TIMEOUT_SECS: u64 = 60;

const PROP_PAUSE: u64 = 1;
const PROP_TIME_POS: u64 = 2;
const PROP_DURATION: u64 = 3;
const PROP_VOLUME: u64 = 4;
const PROP_MUTE: u64 = 5;
const PROP_HWDEC_CURRENT: u64 = 6;
const PROP_VIDEO_CODEC: u64 = 7;
const PROP_AUDIO_CODEC: u64 = 8;
const PROP_WIDTH: u64 = 9;
const PROP_HEIGHT: u64 = 10;
const PROP_EOF_REACHED: u64 = 11;

const OBSERVED: [(u64, &str, c_int); 11] = [
    (PROP_PAUSE, "pause", FORMAT_FLAG),
    (PROP_TIME_POS, "time-pos", FORMAT_DOUBLE),
    (PROP_DURATION, "duration", FORMAT_DOUBLE),
    (PROP_VOLUME, "volume", FORMAT_DOUBLE),
    (PROP_MUTE, "mute", FORMAT_FLAG),
    (PROP_HWDEC_CURRENT, "hwdec-current", FORMAT_STRING),
    (PROP_VIDEO_CODEC, "video-codec", FORMAT_STRING),
    (PROP_AUDIO_CODEC, "audio-codec", FORMAT_STRING),
    (PROP_WIDTH, "width", FORMAT_INT64),
    (PROP_HEIGHT, "height", FORMAT_INT64),
    (PROP_EOF_REACHED, "eof-reached", FORMAT_FLAG),
];

#[repr(C)]
struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
struct MpvRenderContext {
    _private: [u8; 0],
}

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
    playlist_insert_id: i64,
    playlist_insert_num_entries: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpvRenderParam {
    kind: c_int,
    data: *mut c_void,
}

type FnCreate = unsafe extern "C" fn() -> *mut MpvHandle;
type FnInitialize = unsafe extern "C" fn(*mut MpvHandle) -> c_int;
type FnSetOptionString = unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type FnSetPropertyString = unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type FnGetPropertyString = unsafe extern "C" fn(*mut MpvHandle, *const c_char) -> *mut c_char;
type FnFree = unsafe extern "C" fn(*mut c_void);
type FnCommand = unsafe extern "C" fn(*mut MpvHandle, *const *const c_char) -> c_int;
type FnObserveProperty =
    unsafe extern "C" fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int;
type FnWaitEvent = unsafe extern "C" fn(*mut MpvHandle, f64) -> *const MpvEvent;
type FnTerminateDestroy = unsafe extern "C" fn(*mut MpvHandle);
type FnErrorString = unsafe extern "C" fn(c_int) -> *const c_char;
type FnRenderCreate = unsafe extern "C" fn(
    *mut *mut MpvRenderContext,
    *mut MpvHandle,
    *mut MpvRenderParam,
) -> c_int;
type FnRenderSetUpdateCallback =
    unsafe extern "C" fn(*mut MpvRenderContext, extern "C" fn(*mut c_void), *mut c_void);
type FnRenderUpdate = unsafe extern "C" fn(*mut MpvRenderContext) -> u64;
type FnRenderRender =
    unsafe extern "C" fn(*mut MpvRenderContext, *mut MpvRenderParam) -> c_int;
type FnRenderFree = unsafe extern "C" fn(*mut MpvRenderContext);

struct MpvLib {
    _lib: libloading::Library,
    create: FnCreate,
    initialize: FnInitialize,
    set_option_string: FnSetOptionString,
    set_property_string: FnSetPropertyString,
    get_property_string: FnGetPropertyString,
    free: FnFree,
    command: FnCommand,
    observe_property: FnObserveProperty,
    wait_event: FnWaitEvent,
    terminate_destroy: FnTerminateDestroy,
    error_string: FnErrorString,
    render_create: FnRenderCreate,
    render_set_update_callback: FnRenderSetUpdateCallback,
    render_update: FnRenderUpdate,
    render_render: FnRenderRender,
    render_free: FnRenderFree,
}

unsafe fn load_symbol<T: Copy>(lib: &libloading::Library, name: &str) -> Result<T, String> {
    let mut key = Vec::from(name.as_bytes());
    key.push(0);
    let sym = unsafe { lib.get::<T>(&key) }
        .map_err(|e| format!("libmpv 缺少符号 {name}：{e}"))?;
    Ok(*sym)
}

impl MpvLib {
    fn load() -> Result<Self, String> {
        let mut tried: Vec<String> = Vec::new();
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(p) = std::env::var_os("OMALL_MPV_DLL") {
            candidates.push(PathBuf::from(p));
        }
        candidates.extend(mpv_lib_candidates());
        candidates.push(PathBuf::from(MPV_LIB_FILE));

        let mut last_error = String::new();
        for path in candidates {
            if path.is_absolute() && !path.is_file() {
                continue;
            }
            match unsafe { libloading::Library::new(&path) } {
                Ok(lib) => return Self::from_library(lib).map_err(|e| format!("{e}")),
                Err(e) => {
                    tried.push(format!("{}：{e}", path.display()));
                    last_error = e.to_string();
                }
            }
        }
        let detail = if tried.is_empty() {
            last_error
        } else {
            tried.join("；")
        };
        Err(format!("未找到 {MPV_LIB_FILE}（{}）。{detail}", mpv_lib_hint()))
    }

    fn from_library(lib: libloading::Library) -> Result<Self, String> {
        Ok(unsafe {
            Self {
                create: load_symbol(&lib, "mpv_create")?,
                initialize: load_symbol(&lib, "mpv_initialize")?,
                set_option_string: load_symbol(&lib, "mpv_set_option_string")?,
                set_property_string: load_symbol(&lib, "mpv_set_property_string")?,
                get_property_string: load_symbol(&lib, "mpv_get_property_string")?,
                free: load_symbol(&lib, "mpv_free")?,
                command: load_symbol(&lib, "mpv_command")?,
                observe_property: load_symbol(&lib, "mpv_observe_property")?,
                wait_event: load_symbol(&lib, "mpv_wait_event")?,
                terminate_destroy: load_symbol(&lib, "mpv_terminate_destroy")?,
                error_string: load_symbol(&lib, "mpv_error_string")?,
                render_create: load_symbol(&lib, "mpv_render_context_create")?,
                render_set_update_callback: load_symbol(&lib, "mpv_render_context_set_update_callback")?,
                render_update: load_symbol(&lib, "mpv_render_context_update")?,
                render_render: load_symbol(&lib, "mpv_render_context_render")?,
                render_free: load_symbol(&lib, "mpv_render_context_free")?,
                _lib: lib,
            }
        })
    }
}

fn mpv_lib() -> Result<&'static MpvLib, String> {
    // 加载失败不缓存：用户下载驱动后可直接重试。
    static LIB: OnceLock<MpvLib> = OnceLock::new();
    if let Some(lib) = LIB.get() {
        return Ok(lib);
    }
    let loaded = MpvLib::load()?;
    Ok(LIB.get_or_init(|| loaded))
}

/// 未找到 libmpv 时的提示文案。
#[cfg(windows)]
fn mpv_lib_hint() -> &'static str {
    "请将其放在 omall.exe 同目录，或设置环境变量 OMALL_MPV_DLL"
}

#[cfg(target_os = "macos")]
fn mpv_lib_hint() -> &'static str {
    "请将其放入应用包 Frameworks 目录，或安装 mpv（如 brew install mpv）后设置环境变量 OMALL_MPV_DLL=/opt/homebrew/lib/libmpv.dylib"
}

/// 除同名直接加载外的平台候选路径。
fn mpv_lib_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    else {
        return out;
    };
    #[cfg(windows)]
    {
        out.push(dir.join("libmpv-2.dll"));
        out.push(dir.join("mpv").join("libmpv-2.dll"));
    }
    #[cfg(target_os = "macos")]
    {
        const NAMES: &[&str] = &["libmpv.dylib", "libmpv.2.dylib"];
        for name in NAMES {
            out.push(dir.join(name));
            out.push(dir.join("../Frameworks").join(name));
            out.push(dir.join("../Resources").join(name));
        }
        for base in ["/opt/homebrew/lib", "/usr/local/lib"] {
            for name in NAMES {
                out.push(PathBuf::from(base).join(name));
            }
        }
    }
    out
}

#[cfg(windows)]
fn driver_urls() -> Vec<String> {
    match std::env::var(DRIVER_URL_ENV) {
        Ok(raw) if !raw.trim().is_empty() => raw
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        _ => vec![DRIVER_DEFAULT_URL.to_string()],
    }
}

/// 从公网开源渠道下载 libmpv-2.dll 并写入 omall.exe 同目录，返回驱动路径。
#[cfg(windows)]
pub fn download_driver(progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法定位 omall.exe：{e}"))?;
    let dir = exe
        .parent()
        .ok_or_else(|| "无法定位 omall.exe 所在目录".to_string())?
        .to_path_buf();
    let pid = std::process::id();
    let archive = std::env::temp_dir().join(format!("omall-mpv-driver-{pid}.7z"));
    let result = (|| -> Result<PathBuf, String> {
        let mut last_err = String::new();
        let mut ok = false;
        for url in driver_urls() {
            progress(0, 0);
            match download_to_file(&url, &archive, progress) {
                Ok(()) => {
                    ok = true;
                    break;
                }
                Err(e) => last_err = e,
            }
        }
        if !ok {
            return Err(format!("下载失败：{last_err}"));
        }
        let target = dir.join(DRIVER_ARCHIVE_ENTRY);
        let staged = dir.join(format!(".libmpv-2.dll.tmp-{pid}"));
        if let Err(e) = extract_driver_dll(&archive, &staged) {
            let _ = std::fs::remove_file(&staged);
            return Err(e);
        }
        if let Err(e) = std::fs::rename(&staged, &target) {
            let _ = std::fs::remove_file(&staged);
            return Err(format!("写入失败（{}）：{e}", target.display()));
        }
        Ok(target)
    })();
    let _ = std::fs::remove_file(&archive);
    result
}

/// macOS 无对应的官方驱动下载渠道，随应用包附带 libmpv.dylib。
#[cfg(target_os = "macos")]
pub fn download_driver(_progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, String> {
    Err(format!(
        "未找到 {MPV_LIB_FILE}：{}",
        mpv_lib_hint()
    ))
}

#[cfg(windows)]
fn extract_driver_dll(archive: &Path, staged: &Path) -> Result<(), String> {
    let mut reader = sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty())
        .map_err(|e| format!("解压失败：{e}"))?;
    let mut found = false;
    let mut expected = 0u64;
    let mut write_err: Option<String> = None;
    let scanned = reader.for_each_entries(|entry, data| {
        if entry.name.replace('\\', "/") != DRIVER_ARCHIVE_ENTRY {
            return Ok(true);
        }
        found = true;
        expected = entry.size;
        let mut file = match File::create(staged) {
            Ok(f) => f,
            Err(e) => {
                write_err = Some(format!("写入失败（{}）：{e}", staged.display()));
                return Err(sevenz_rust2::Error::from(std::io::Error::other("写入驱动失败")));
            }
        };
        if let Err(e) = std::io::copy(data, &mut file) {
            write_err = Some(format!("解压写入失败：{e}"));
            return Err(sevenz_rust2::Error::from(e));
        }
        Ok(true)
    });
    if let Some(msg) = write_err {
        return Err(msg);
    }
    scanned.map_err(|e| format!("解压失败：{e}"))?;
    if !found {
        return Err("压缩包内未找到 libmpv-2.dll".into());
    }
    let written = std::fs::metadata(staged)
        .map_err(|e| format!("读取解压结果失败：{e}"))?
        .len();
    if expected > 0 && written != expected {
        return Err(format!("解压数据不完整：{written}/{expected} 字节"));
    }
    Ok(())
}

#[cfg(windows)]
fn download_to_file(
    url: &str,
    dest: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("创建下载运行时失败：{e}"))?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .user_agent(concat!("omall/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(DRIVER_CONNECT_TIMEOUT_SECS))
            .read_timeout(Duration::from_secs(DRIVER_READ_TIMEOUT_SECS))
            .build()
            .map_err(|e| format!("创建客户端失败：{e}"))?;
        let resp = client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("连接失败：{e}"))?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let total = resp.content_length().unwrap_or(0);
        let mut file = File::create(dest).map_err(|e| format!("创建临时文件失败：{e}"))?;
        let mut stream = resp.bytes_stream();
        let mut done = 0u64;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("下载中断：{e}"))?;
            file.write_all(&chunk)
                .map_err(|e| format!("写入临时文件失败：{e}"))?;
            done += chunk.len() as u64;
            progress(done, total);
        }
        file.flush().map_err(|e| format!("写入临时文件失败：{e}"))?;
        Ok(())
    })
}

fn error_text(lib: &MpvLib, code: c_int) -> String {
    unsafe {
        let p = (lib.error_string)(code);
        if p.is_null() {
            format!("mpv 错误码 {code}")
        } else {
            format!("{}（{code}）", CStr::from_ptr(p).to_string_lossy())
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum HwMode {
    /// 硬件解码优先（auto-safe），不可用时自动回退软件解码。
    #[default]
    Auto,
    /// 强制软件解码。
    Software,
}

impl HwMode {
    fn mpv_value(self) -> &'static str {
        match self {
            HwMode::Auto => "auto-safe",
            HwMode::Software => "no",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct MediaSnapshot {
    pub loaded: bool,
    pub pause: bool,
    pub eof: bool,
    pub time_pos: f64,
    pub duration: f64,
    pub volume: f64,
    pub mute: bool,
    pub hwdec_current: String,
    pub video_codec: String,
    pub audio_codec: String,
    pub width: i64,
    pub height: i64,
    pub error: Option<String>,
    pub hw_mode: HwMode,
}

impl Default for MediaSnapshot {
    fn default() -> Self {
        Self {
            loaded: false,
            pause: false,
            eof: false,
            time_pos: 0.0,
            duration: 0.0,
            volume: 100.0,
            mute: false,
            hwdec_current: String::new(),
            video_codec: String::new(),
            audio_codec: String::new(),
            width: 0,
            height: 0,
            error: None,
            hw_mode: HwMode::Auto,
        }
    }
}

pub struct FrameData {
    pub seq: u64,
    pub width: u32,
    pub height: u32,
    /// BGRA 像素（alpha 已补齐为 255）。
    pub bgra: Vec<u8>,
}

struct Shared {
    snap: MediaSnapshot,
    render_size: (i32, i32),
}

impl Shared {
    fn new() -> Self {
        Self {
            snap: MediaSnapshot::default(),
            render_size: (0, 0),
        }
    }
}

struct FrameSlot {
    seq: u64,
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

impl FrameSlot {
    fn new() -> Self {
        Self {
            seq: 0,
            width: 0,
            height: 0,
            bgra: Vec::new(),
        }
    }
}

#[derive(Default)]
struct RenderWake {
    dirty: Mutex<bool>,
    ready: Condvar,
}

fn lock_shared(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

fn lock_frame(frame: &Mutex<FrameSlot>) -> std::sync::MutexGuard<'_, FrameSlot> {
    frame.lock().unwrap_or_else(|e| e.into_inner())
}

fn lock_wake(wake: &RenderWake) -> std::sync::MutexGuard<'_, bool> {
    wake.dirty.lock().unwrap_or_else(|e| e.into_inner())
}

// libmpv handle 本身线程安全；渲染上下文仅由渲染线程独占；实例创建完成后整体移交给 UI 线程使用与释放。
unsafe impl Send for MediaEngine {}

pub struct MediaEngine {
    lib: &'static MpvLib,
    handle: *mut MpvHandle,
    shared: Arc<Mutex<Shared>>,
    frame: Arc<Mutex<FrameSlot>>,
    current_path: Mutex<Option<String>>,
    wake: Arc<RenderWake>,
    stopping: Arc<AtomicBool>,
    render_thread: Option<JoinHandle<()>>,
    event_thread: Option<JoinHandle<()>>,
}

impl MediaEngine {
    pub fn new() -> Result<Self, String> {
        Self::create(false)
    }

    fn create(headless_audio: bool) -> Result<Self, String> {
        let lib = mpv_lib()?;
        let handle = unsafe { (lib.create)() };
        if handle.is_null() {
            return Err("mpv_create 失败".into());
        }
        let init = (|| -> Result<(), String> {
            let mut options: Vec<(&str, &str)> = vec![
                ("vo", "libmpv"),
                ("hwdec", "auto-safe"),
                ("audio-display", "no"),
                ("osc", "no"),
                ("input-default-bindings", "no"),
                ("input-vo-keyboard", "no"),
                ("terminal", "no"),
                ("msg-level", "all=warn"),
                ("keep-open", "yes"),
                ("idle", "yes"),
                ("force-window", "no"),
                ("volume-max", "100"),
            ];
            if headless_audio {
                options.push(("ao", "null"));
            }
            for (name, value) in options {
                let c_name = CString::new(name).map_err(|e| e.to_string())?;
                let c_value = CString::new(value).map_err(|e| e.to_string())?;
                let rc = unsafe {
                    (lib.set_option_string)(handle, c_name.as_ptr(), c_value.as_ptr())
                };
                if rc < 0 {
                    return Err(format!(
                        "设置 mpv 选项 {name} 失败：{}",
                        error_text(lib, rc)
                    ));
                }
            }
            let rc = unsafe { (lib.initialize)(handle) };
            if rc < 0 {
                return Err(format!("初始化 mpv 失败：{}", error_text(lib, rc)));
            }
            for (id, name, format) in OBSERVED {
                let c_name = CString::new(name).map_err(|e| e.to_string())?;
                let rc = unsafe { (lib.observe_property)(handle, id, c_name.as_ptr(), format) };
                if rc < 0 {
                    return Err(format!(
                        "监听属性 {name} 失败：{}",
                        error_text(lib, rc)
                    ));
                }
            }
            Ok(())
        })();
        if let Err(e) = init {
            unsafe { (lib.terminate_destroy)(handle) };
            return Err(e);
        }

        let shared = Arc::new(Mutex::new(Shared::new()));
        let frame = Arc::new(Mutex::new(FrameSlot::new()));
        let wake = Arc::new(RenderWake::default());
        let stopping = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel::<Result<(), String>>(1);

        let render_thread = {
            let shared = shared.clone();
            let frame = frame.clone();
            let wake = wake.clone();
            let stopping = stopping.clone();
            let handle_addr = handle as usize;
            thread::Builder::new()
                .name("omall-mpv-render".into())
                .spawn(move || {
                    render_thread_main(
                        lib,
                        handle_addr as *mut MpvHandle,
                        shared,
                        frame,
                        wake,
                        stopping,
                        tx,
                    );
                })
                .map_err(|e| {
                    unsafe { (lib.terminate_destroy)(handle) };
                    format!("启动视频渲染线程失败：{e}")
                })?
        };

        match rx.recv_timeout(RENDER_WAIT_SECS) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                stopping.store(true, Ordering::SeqCst);
                {
                    let mut d = lock_wake(&wake);
                    *d = true;
                    wake.ready.notify_all();
                }
                let _ = render_thread.join();
                unsafe { (lib.terminate_destroy)(handle) };
                return Err(e);
            }
            Err(e) => {
                stopping.store(true, Ordering::SeqCst);
                {
                    let mut d = lock_wake(&wake);
                    *d = true;
                    wake.ready.notify_all();
                }
                let _ = render_thread.join();
                unsafe { (lib.terminate_destroy)(handle) };
                return Err(format!("等待视频渲染器初始化超时：{e}"));
            }
        }

        let event_thread = {
            let shared = shared.clone();
            let stopping_ev = stopping.clone();
            let handle_addr = handle as usize;
            match thread::Builder::new()
                .name("omall-mpv-events".into())
                .spawn(move || {
                    event_thread_main(lib, handle_addr as *mut MpvHandle, shared, stopping_ev);
                }) {
                Ok(t) => t,
                Err(e) => {
                    stopping.store(true, Ordering::SeqCst);
                    {
                        let mut d = lock_wake(&wake);
                        *d = true;
                        wake.ready.notify_all();
                    }
                    let _ = render_thread.join();
                    unsafe { (lib.terminate_destroy)(handle) };
                    return Err(format!("启动播放事件线程失败：{e}"));
                }
            }
        };

        Ok(Self {
            lib,
            handle,
            shared,
            frame,
            current_path: Mutex::new(None),
            wake,
            stopping,
            render_thread: Some(render_thread),
            event_thread: Some(event_thread),
        })
    }

    pub fn snapshot(&self) -> MediaSnapshot {
        lock_shared(&self.shared).snap.clone()
    }

    pub fn frame_generation(&self) -> u64 {
        lock_frame(&self.frame).seq
    }

    /// 帧号变化时返回最新帧；纯音频或加载新文件时返回宽高为 0 的空帧用于清屏。
    pub fn latest_frame(&self, last_gen: u64) -> Option<FrameData> {
        let slot = lock_frame(&self.frame);
        if slot.seq == last_gen {
            return None;
        }
        let expected = slot.width as usize * slot.height as usize * 4;
        let bgra = if expected > 0 && slot.bgra.len() >= expected {
            slot.bgra[..expected].to_vec()
        } else {
            Vec::new()
        };
        Some(FrameData {
            seq: slot.seq,
            width: slot.width,
            height: slot.height,
            bgra,
        })
    }

    pub fn load(&self, path: &Path) -> Result<(), String> {
        let path_str = path.to_string_lossy().to_string();
        {
            let mut s = lock_shared(&self.shared);
            let prev = &s.snap;
            s.snap = MediaSnapshot {
                volume: prev.volume,
                mute: prev.mute,
                hw_mode: prev.hw_mode,
                ..Default::default()
            };
            s.render_size = (0, 0);
        }
        {
            let mut slot = lock_frame(&self.frame);
            slot.seq = slot.seq.wrapping_add(1);
            slot.width = 0;
            slot.height = 0;
        }
        match self.run_command(&["loadfile", &path_str, "replace"]) {
            Ok(()) => {
                *self.current_path.lock().unwrap_or_else(|e| e.into_inner()) = Some(path_str);
                Ok(())
            }
            Err(e) => {
                lock_shared(&self.shared).snap.error = Some(format!("无法打开媒体：{e}"));
                Err(e)
            }
        }
    }

    pub fn toggle_pause(&self) {
        let snap = self.snapshot();
        if !snap.loaded && snap.error.is_none() {
            return;
        }
        if snap.eof {
            let _ = self.run_command(&["seek", "0", "absolute"]);
            let _ = self.set_property("pause", "no");
        } else if snap.pause {
            let _ = self.set_property("pause", "no");
        } else {
            let _ = self.set_property("pause", "yes");
        }
    }

    /// 停止播放：回到开头并暂停，保留文件以便再次播放。
    pub fn stop(&self) {
        let _ = self.set_property("pause", "yes");
        let _ = self.run_command(&["seek", "0", "absolute"]);
    }

    pub fn seek(&self, seconds: f64) {
        let secs = seconds.max(0.0);
        let pos = format!("{secs:.3}");
        let _ = self.run_command(&["seek", &pos, "absolute"]);
    }

    pub fn set_volume(&self, volume: f64) {
        let v = volume.clamp(0.0, 100.0);
        let _ = self.set_property("volume", &format!("{v:.0}"));
    }

    pub fn set_speed(&self, speed: f64) {
        let v = speed.clamp(0.25, 4.0);
        let _ = self.set_property("speed", &format!("{v:.2}"));
    }

    pub fn add_subtitle(&self, path: &Path) -> Result<(), String> {
        let path_str = path.to_string_lossy().to_string();
        self.run_command(&["sub-add", &path_str])
    }

    pub fn toggle_mute(&self) {
        let mute = self.snapshot().mute;
        let _ = self.set_property("mute", if mute { "no" } else { "yes" });
    }

    pub fn set_hw_mode(&self, mode: HwMode) -> Result<(), String> {
        let prev = {
            let mut s = lock_shared(&self.shared);
            let prev = s.snap.hw_mode;
            s.snap.hw_mode = mode;
            prev
        };
        self.set_property("hwdec", mode.mpv_value())?;
        if prev != mode {
            let (loaded, width, pos, paused, eof) = {
                let s = lock_shared(&self.shared);
                (
                    s.snap.loaded,
                    s.snap.width,
                    s.snap.time_pos,
                    s.snap.pause,
                    s.snap.eof,
                )
            };
            // mpv 的 hwdec 在解码器初始化时生效：重新载入当前文件以重建解码器，保留位置与暂停状态。
            if loaded
                && width > 0
                && let Some(path) = self
                    .current_path
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            {
                let start = if eof { 0.0 } else { pos.max(0.0) };
                let keep_paused = paused || eof;
                // 不写 pause=no：避免文件级选项在重载尚未完成时覆盖用户随后的暂停/停止操作。
                let options = if keep_paused {
                    format!("start={start:.3},pause=yes")
                } else {
                    format!("start={start:.3}")
                };
                self.run_command(&["loadfile", &path, "replace", "-1", &options])?;
            }
        }
        Ok(())
    }

    pub fn toggle_hw_mode(&self) -> Result<HwMode, String> {
        let next = match self.snapshot().hw_mode {
            HwMode::Auto => HwMode::Software,
            HwMode::Software => HwMode::Auto,
        };
        self.set_hw_mode(next)?;
        Ok(next)
    }

    fn run_command(&self, args: &[&str]) -> Result<(), String> {
        let mut owned = Vec::with_capacity(args.len());
        for arg in args {
            owned.push(CString::new(*arg).map_err(|_| "参数包含非法字符".to_string())?);
        }
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(ptr::null());
        let rc = unsafe { (self.lib.command)(self.handle, ptrs.as_ptr()) };
        if rc < 0 {
            Err(error_text(self.lib, rc))
        } else {
            Ok(())
        }
    }

    fn set_property(&self, name: &str, value: &str) -> Result<(), String> {
        let c_name = CString::new(name).map_err(|_| "属性名包含非法字符".to_string())?;
        let c_value = CString::new(value).map_err(|_| "属性值包含非法字符".to_string())?;
        let rc = unsafe {
            (self.lib.set_property_string)(self.handle, c_name.as_ptr(), c_value.as_ptr())
        };
        if rc < 0 {
            Err(error_text(self.lib, rc))
        } else {
            Ok(())
        }
    }
}

impl Drop for MediaEngine {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        {
            let mut d = lock_wake(&self.wake);
            *d = true;
            self.wake.ready.notify_all();
        }
        if let Some(t) = self.render_thread.take() {
            let _ = t.join();
        }
        let quit = b"quit\0";
        let args = [quit.as_ptr() as *const c_char, ptr::null()];
        unsafe {
            let _ = (self.lib.command)(self.handle, args.as_ptr());
        }
        if let Some(t) = self.event_thread.take() {
            let _ = t.join();
        }
        unsafe {
            (self.lib.terminate_destroy)(self.handle);
        }
    }
}

fn render_dims(width: i64, height: i64) -> (i32, i32) {
    if width <= 0 || height <= 0 {
        return (0, 0);
    }
    let scale = (RENDER_MAX_SIDE / width.max(height) as f64).min(1.0);
    let rw = (((width as f64 * scale).round() as i32) & !1).max(2);
    let rh = (((height as f64 * scale).round() as i32) & !1).max(2);
    (rw, rh)
}

fn get_prop_string(lib: &MpvLib, handle: *mut MpvHandle, name: &str) -> Option<String> {
    let c_name = CString::new(name).ok()?;
    let p = unsafe { (lib.get_property_string)(handle, c_name.as_ptr()) };
    if p.is_null() {
        return None;
    }
    let value = unsafe { CStr::from_ptr(p) }.to_string_lossy().to_string();
    unsafe { (lib.free)(p as *mut c_void) };
    Some(value)
}

struct MediaInfo {
    duration: Option<f64>,
    width: i64,
    height: i64,
    video_codec: String,
    audio_codec: String,
    hwdec_current: String,
}

fn query_info(lib: &MpvLib, handle: *mut MpvHandle) -> MediaInfo {
    MediaInfo {
        duration: get_prop_string(lib, handle, "duration").and_then(|v| v.parse().ok()),
        width: get_prop_string(lib, handle, "width")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        height: get_prop_string(lib, handle, "height")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        video_codec: get_prop_string(lib, handle, "video-codec").unwrap_or_default(),
        audio_codec: get_prop_string(lib, handle, "audio-codec").unwrap_or_default(),
        hwdec_current: get_prop_string(lib, handle, "hwdec-current").unwrap_or_default(),
    }
}

fn event_thread_main(
    lib: &'static MpvLib,
    handle: *mut MpvHandle,
    shared: Arc<Mutex<Shared>>,
    stopping: Arc<AtomicBool>,
) {
    while !stopping.load(Ordering::SeqCst) {
        let ev = unsafe { (lib.wait_event)(handle, EVENT_POLL_SECS) };
        if ev.is_null() {
            continue;
        }
        let ev = unsafe { &*ev };
        match ev.event_id {
            0 => {}
            EVENT_SHUTDOWN => break,
            EVENT_FILE_LOADED | EVENT_VIDEO_RECONFIG | EVENT_AUDIO_RECONFIG => {
                let info = query_info(lib, handle);
                let mut s = lock_shared(&shared);
                if ev.event_id == EVENT_FILE_LOADED {
                    s.snap.loaded = true;
                    s.snap.error = None;
                    s.snap.eof = false;
                }
                if let Some(d) = info.duration {
                    s.snap.duration = d;
                }
                s.snap.width = info.width;
                s.snap.height = info.height;
                s.snap.video_codec = info.video_codec;
                s.snap.audio_codec = info.audio_codec;
                s.snap.hwdec_current = info.hwdec_current;
                s.render_size = render_dims(info.width, info.height);
            }
            EVENT_PROPERTY_CHANGE => {
                if ev.data.is_null() {
                    continue;
                }
                let prop = unsafe { &*(ev.data as *const MpvEventProperty) };
                if prop.format == 0 || prop.data.is_null() {
                    continue;
                }
                match ev.reply_userdata {
                    PROP_PAUSE => {
                        if let Some(v) = read_flag(prop.data) {
                            lock_shared(&shared).snap.pause = v;
                        }
                    }
                    PROP_TIME_POS => {
                        if let Some(v) = read_f64(prop.data) {
                            lock_shared(&shared).snap.time_pos = v;
                        }
                    }
                    PROP_DURATION => {
                        if let Some(v) = read_f64(prop.data) {
                            lock_shared(&shared).snap.duration = v;
                        }
                    }
                    PROP_VOLUME => {
                        if let Some(v) = read_f64(prop.data) {
                            lock_shared(&shared).snap.volume = v;
                        }
                    }
                    PROP_MUTE => {
                        if let Some(v) = read_flag(prop.data) {
                            lock_shared(&shared).snap.mute = v;
                        }
                    }
                    PROP_HWDEC_CURRENT => {
                        let v = read_string(prop.data).unwrap_or_default();
                        lock_shared(&shared).snap.hwdec_current = v;
                    }
                    PROP_VIDEO_CODEC => {
                        let v = read_string(prop.data).unwrap_or_default();
                        lock_shared(&shared).snap.video_codec = v;
                    }
                    PROP_AUDIO_CODEC => {
                        let v = read_string(prop.data).unwrap_or_default();
                        lock_shared(&shared).snap.audio_codec = v;
                    }
                    PROP_WIDTH | PROP_HEIGHT => {
                        let mut s = lock_shared(&shared);
                        if let Some(v) = read_i64(prop.data) {
                            if ev.reply_userdata == PROP_WIDTH {
                                s.snap.width = v;
                            } else {
                                s.snap.height = v;
                            }
                            s.render_size = render_dims(s.snap.width, s.snap.height);
                        }
                    }
                    PROP_EOF_REACHED => {
                        if let Some(v) = read_flag(prop.data) {
                            lock_shared(&shared).snap.eof = v;
                        }
                    }
                    _ => {}
                }
            }
            EVENT_END_FILE => {
                if ev.data.is_null() {
                    continue;
                }
                let end = unsafe { &*(ev.data as *const MpvEventEndFile) };
                // reason: 0=eof, 1=stop, 2=quit, 3=error, 4=redirect
                if end.reason == 3 {
                    let msg = format!("无法播放该文件：{}", error_text(lib, end.error));
                    let mut s = lock_shared(&shared);
                    s.snap.error = Some(msg);
                    s.snap.loaded = false;
                    s.snap.pause = true;
                } else if end.reason == 0 {
                    lock_shared(&shared).snap.eof = true;
                }
            }
            _ => {}
        }
    }
}

fn read_flag(data: *mut c_void) -> Option<bool> {
    if data.is_null() {
        None
    } else {
        Some(unsafe { *(data as *const c_int) } != 0)
    }
}

fn read_i64(data: *mut c_void) -> Option<i64> {
    if data.is_null() {
        None
    } else {
        Some(unsafe { *(data as *const i64) })
    }
}

fn read_f64(data: *mut c_void) -> Option<f64> {
    if data.is_null() {
        None
    } else {
        Some(unsafe { *(data as *const f64) })
    }
}

fn read_string(data: *mut c_void) -> Option<String> {
    if data.is_null() {
        return None;
    }
    let ptr = unsafe { *(data as *const *const c_char) };
    if ptr.is_null() {
        return None;
    }
    Some(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().to_string())
}

extern "C" fn on_frame_update(cb_ctx: *mut c_void) {
    if cb_ctx.is_null() {
        return;
    }
    let wake = unsafe { &*(cb_ctx as *const RenderWake) };
    let mut dirty = lock_wake(wake);
    *dirty = true;
    wake.ready.notify_all();
}

extern "C" fn noop_update(_cb_ctx: *mut c_void) {}

#[allow(clippy::too_many_arguments)]
fn render_thread_main(
    lib: &'static MpvLib,
    handle: *mut MpvHandle,
    shared: Arc<Mutex<Shared>>,
    frame: Arc<Mutex<FrameSlot>>,
    wake: Arc<RenderWake>,
    stopping: Arc<AtomicBool>,
    tx: mpsc::SyncSender<Result<(), String>>,
) {
    let mut rctx: *mut MpvRenderContext = ptr::null_mut();
    let api = b"sw\0";
    let mut params = [
        MpvRenderParam {
            kind: RENDER_PARAM_API_TYPE,
            data: api.as_ptr() as *mut c_void,
        },
        MpvRenderParam {
            kind: 0,
            data: ptr::null_mut(),
        },
    ];
    let rc = unsafe { (lib.render_create)(&mut rctx, handle, params.as_mut_ptr()) };
    if rc < 0 || rctx.is_null() {
        let _ = tx.send(Err(format!(
            "创建视频渲染器失败：{}",
            error_text(lib, rc)
        )));
        return;
    }
    let wake_ptr = Arc::as_ptr(&wake) as *mut c_void;
    unsafe { (lib.render_set_update_callback)(rctx, on_frame_update, wake_ptr) };
    let _ = tx.send(Ok(()));

    let mut scratch: Vec<u8> = Vec::new();
    loop {
        let stop_now;
        {
            let mut dirty = lock_wake(&wake);
            while !*dirty && !stopping.load(Ordering::SeqCst) {
                dirty = wake.ready.wait(dirty).unwrap_or_else(|e| e.into_inner());
            }
            stop_now = stopping.load(Ordering::SeqCst);
            *dirty = false;
        }
        if stop_now {
            break;
        }
        let flags = unsafe { (lib.render_update)(rctx) };
        if flags & RENDER_UPDATE_FRAME == 0 {
            continue;
        }
        let (rw, rh) = lock_shared(&shared).render_size;
        if rw < 2 || rh < 2 {
            continue;
        }
        let stride = rw as usize * 4;
        let len = stride * rh as usize;
        if scratch.len() < len {
            scratch.resize(len, 0);
        }
        let mut size = [rw, rh];
        let format = b"bgr0\0";
        let mut stride_value: usize = stride;
        let ptr_value = scratch.as_mut_ptr() as *mut c_void;
        let mut render_params = [
            MpvRenderParam {
                kind: RENDER_PARAM_SW_SIZE,
                data: size.as_mut_ptr() as *mut c_void,
            },
            MpvRenderParam {
                kind: RENDER_PARAM_SW_FORMAT,
                data: format.as_ptr() as *mut c_void,
            },
            MpvRenderParam {
                kind: RENDER_PARAM_SW_STRIDE,
                data: &mut stride_value as *mut usize as *mut c_void,
            },
            MpvRenderParam {
                kind: RENDER_PARAM_SW_POINTER,
                data: ptr_value,
            },
            MpvRenderParam {
                kind: 0,
                data: ptr::null_mut(),
            },
        ];
        let rc = unsafe { (lib.render_render)(rctx, render_params.as_mut_ptr()) };
        if rc < 0 {
            continue;
        }
        // BGR0 的第 4 字节未定义，GPUI 按 alpha 混合，统一补成不透明。
        for px in scratch[..len].chunks_exact_mut(4) {
            px[3] = 255;
        }
        let mut slot = lock_frame(&frame);
        std::mem::swap(&mut slot.bgra, &mut scratch);
        slot.seq = slot.seq.wrapping_add(1);
        slot.width = rw as u32;
        slot.height = rh as u32;
    }

    unsafe {
        (lib.render_set_update_callback)(rctx, noop_update, ptr::null_mut());
        (lib.render_free)(rctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn dll_available() -> bool {
        std::env::var_os("OMALL_MPV_DLL")
            .map(|p| PathBuf::from(p).is_file())
            .unwrap_or(false)
    }

    fn wait_for(mut cond: impl FnMut() -> bool, timeout: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if cond() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        cond()
    }

    fn write_pcm_wav(path: &Path, seconds: u32) {
        let sample_rate = 8000u32;
        let samples = sample_rate * seconds;
        let data_len = samples * 2;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..samples {
            let t = i as f32 / sample_rate as f32;
            let v = ((t * 440.0 * std::f32::consts::TAU).sin() * 8000.0) as i16;
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn render_dims_keeps_aspect_and_caps_size() {
        assert_eq!(render_dims(0, 0), (0, 0));
        assert_eq!(render_dims(640, 360), (640, 360));
        assert_eq!(render_dims(2560, 1440), (1920, 1080));
        assert_eq!(render_dims(1920, 1080), (1920, 1080));
        let (w, h) = render_dims(1000, 563);
        assert!(w <= 1000 && h <= 564);
    }

    /// 需要设置 OMALL_TEST_DRIVER_DOWNLOAD=1 时运行（联网）：验证从公网渠道下载并解出 libmpv-2.dll。
    #[cfg(windows)]
    #[test]
    fn downloads_driver_from_public_channel() {
        if std::env::var_os("OMALL_TEST_DRIVER_DOWNLOAD").is_none() {
            return;
        }
        let mut ticks = 0u32;
        let dll = download_driver(&mut |_, _| ticks += 1).unwrap();
        assert!(dll.is_file(), "driver not written: {}", dll.display());
        let size = std::fs::metadata(&dll).unwrap().len();
        assert!(size > 50 * 1024 * 1024, "driver too small: {size}");
        assert!(ticks > 0);
        let engine = MediaEngine::create(true);
        assert!(engine.is_ok(), "engine load failed: {:?}", engine.err());
        drop(engine);
        let _ = std::fs::remove_file(&dll);
    }

    #[test]
    fn mpv_decodes_generated_wav_audio() {
        if !dll_available() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("omall_media_test_wav_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        write_pcm_wav(&wav, 2);

        let engine = MediaEngine::create(true).unwrap();
        engine.load(&wav).unwrap();
        assert!(
            wait_for(
                || {
                    let s = engine.snapshot();
                    s.loaded && s.duration > 1.5 && !s.audio_codec.is_empty()
                },
                Duration::from_secs(5)
            ),
            "audio file did not load: {:?}",
            engine.snapshot()
        );
        let snap = engine.snapshot();
        assert!(snap.error.is_none());
        assert_eq!(snap.width, 0);
        assert!(snap.duration > 1.5 && snap.duration < 2.5);
        assert!(wait_for(|| engine.snapshot().time_pos > 0.1, Duration::from_secs(3)));
        engine.set_volume(35.0);
        assert!(wait_for(|| (engine.snapshot().volume - 35.0).abs() < 1.0, Duration::from_secs(2)));
        engine.toggle_mute();
        assert!(wait_for(|| engine.snapshot().mute, Duration::from_secs(2)));
        engine.stop();
        assert!(wait_for(|| engine.snapshot().pause, Duration::from_secs(2)));
        drop(engine);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 需要设置 OMALL_TEST_VIDEO 指向一个视频文件时运行，验证视频解码、帧输出与软硬解切换。
    #[test]
    fn mpv_decodes_video_frames_and_hw_toggle() {
        let Some(video) = std::env::var_os("OMALL_TEST_VIDEO").map(PathBuf::from) else {
            return;
        };
        if !dll_available() || !video.is_file() {
            return;
        }
        let engine = MediaEngine::create(true).unwrap();
        engine.load(&video).unwrap();
        assert!(
            wait_for(
                || {
                    let s = engine.snapshot();
                    s.loaded && s.width > 0 && s.height > 0 && !s.video_codec.is_empty()
                },
                Duration::from_secs(8)
            ),
            "video did not load: {:?}",
            engine.snapshot()
        );
        let mut last_gen = 0;
        let mut got_frame = None;
        assert!(
            wait_for(
                || {
                    if let Some(f) = engine.latest_frame(last_gen) {
                        last_gen = f.seq;
                        if f.width > 0 && f.height > 0 {
                            got_frame = Some(f);
                            return true;
                        }
                    }
                    false
                },
                Duration::from_secs(5)
            ),
            "no video frame rendered: {:?}",
            engine.snapshot()
        );
        let frame = got_frame.unwrap();
        assert_eq!(frame.bgra.len(), frame.width as usize * frame.height as usize * 4);
        assert!(frame.bgra.chunks_exact(4).take(1024).all(|px| px[3] == 255));
        assert!(frame.bgra[..frame.bgra.len().min(4096)].iter().any(|b| *b != 0));

        let first_mode = engine.snapshot().hw_mode;
        let next = engine.toggle_hw_mode().unwrap();
        assert_ne!(first_mode, next);
        if next == HwMode::Software {
            assert!(
                wait_for(|| engine.snapshot().hwdec_current == "no", Duration::from_secs(5)),
                "software mode not applied: {:?}",
                engine.snapshot()
            );
        }
        engine.toggle_hw_mode().unwrap();
        assert!(
            wait_for(
                || {
                    let s = engine.snapshot();
                    s.hw_mode == HwMode::Auto && !s.hwdec_current.is_empty()
                },
                Duration::from_secs(5)
            ),
            "auto mode decoder did not recover: {:?}",
            engine.snapshot()
        );

        // 暂停状态下切换解码模式：重载文件后应保持暂停且实际解码器生效。
        engine.stop();
        assert!(wait_for(|| engine.snapshot().pause, Duration::from_secs(3)));
        let mode = engine.toggle_hw_mode().unwrap();
        assert_eq!(mode, HwMode::Software);
        assert!(
            wait_for(
                || {
                    let s = engine.snapshot();
                    s.hwdec_current == "no" && s.pause
                },
                Duration::from_secs(5)
            ),
            "paused software toggle failed: {:?}",
            engine.snapshot()
        );
        let mode = engine.toggle_hw_mode().unwrap();
        assert_eq!(mode, HwMode::Auto);
        assert!(
            wait_for(
                || {
                    let s = engine.snapshot();
                    s.hw_mode == HwMode::Auto && s.pause && !s.hwdec_current.is_empty()
                },
                Duration::from_secs(5)
            ),
            "paused auto toggle failed: {:?}",
            engine.snapshot()
        );
        drop(engine);
    }
}
