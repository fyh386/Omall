//! 屏幕录制：GDI 逐帧抓取选区原始像素，交给 `windows-capture`（MIT）内置的 Media Foundation
//! 编码器输出 H.264 + MP4（不依赖外部 FFmpeg 可执行文件）。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::screenshot::PRect;

static RECORDING: AtomicBool = AtomicBool::new(false);
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

fn result_slot() -> &'static Mutex<Option<String>> {
    static RESULT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    RESULT.get_or_init(|| Mutex::new(None))
}

/// 最近一次录制结束结果（用于录制浮条在停止后展示）。
pub fn last_result() -> Option<String> {
    result_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn is_recording() -> bool {
    RECORDING.load(Ordering::SeqCst)
}

/// 开始录制选区（物理屏幕坐标，宽高自动取偶数以满足 H.264 要求）。
pub fn start(rect: PRect, fps: u32, bitrate_kbps: u32, save_dir: PathBuf) -> Result<(), String> {
    if is_recording() {
        return Err("正在录制中".into());
    }
    let w = rect.w.max(2) & !1;
    let h = rect.h.max(2) & !1;
    if w < 2 || h < 2 {
        return Err("录制区域过小".into());
    }
    let x = rect.x;
    let y = rect.y;
    let fps = fps.clamp(5, 60);
    let bitrate = bitrate_kbps.clamp(500, 100_000).saturating_mul(1000);
    std::fs::create_dir_all(&save_dir).map_err(|e| format!("创建录制目录失败：{e}"))?;
    let path = crate::screenshot::unique_file_path(&save_dir, "recording", "mp4");
    RECORDING.store(true, Ordering::SeqCst);
    STOP_REQUESTED.store(false, Ordering::SeqCst);
    *result_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
    let thread_path = path.clone();
    let spawned = std::thread::Builder::new()
        .name("omall-record".into())
        .spawn(move || {
            let result = run_recording(x, y, w as u32, h as u32, fps, bitrate, &thread_path);
            RECORDING.store(false, Ordering::SeqCst);
            STOP_REQUESTED.store(false, Ordering::SeqCst);
            match result {
                Ok(()) => {
                    crate::logging::info(format!("录屏已保存：{}", thread_path.display()));
                    let name = thread_path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| thread_path.display().to_string());
                    *result_slot().lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(format!("{} {name}", crate::i18n::t("已保存")));
                }
                Err(err) => {
                    crate::logging::info(format!("录屏失败：{err}"));
                    *result_slot().lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(format!("{}：{err}", crate::i18n::t("录制失败")));
                }
            }
        });
    match spawned {
        Ok(_handle) => {
            crate::logging::info(format!(
                "开始录屏：{w}x{h} @{fps}fps → {}；再次按下录屏快捷键停止",
                path.display()
            ));
            Ok(())
        }
        Err(err) => {
            RECORDING.store(false, Ordering::SeqCst);
            Err(format!("启动录制线程失败：{err}"))
        }
    }
}

/// 请求停止录制；录制线程完成 MP4 封装后发出 Finished/Failed 事件。
pub fn stop() {
    if is_recording() {
        STOP_REQUESTED.store(true, Ordering::SeqCst);
    }
}

/// 退出前调用：停止录制并等待编码收尾（避免留下损坏文件）。
pub fn shutdown() {
    stop();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while is_recording() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(windows)]
fn run_recording(
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    fps: u32,
    bitrate: u32,
    path: &Path,
) -> Result<(), String> {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;
    use std::time::{Duration, Instant};

    use windows_capture::encoder::{
        AudioSettingsBuilder, ContainerSettingsBuilder, VideoEncoder, VideoSettingsBuilder,
        VideoSettingsSubType,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SRCCOPY,
        SelectObject,
    };

    struct GdiFrame {
        screen_dc: HDC,
        mem_dc: HDC,
        dib: HBITMAP,
        old: HGDIOBJ,
        bits: *mut c_void,
    }

    impl Drop for GdiFrame {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.mem_dc, self.old);
                DeleteObject(self.dib);
                DeleteDC(self.mem_dc);
                ReleaseDC(ptr::null_mut(), self.screen_dc);
            }
        }
    }

    unsafe {
        windows_sys::Win32::System::Com::CoInitializeEx(
            ptr::null(),
            windows_sys::Win32::System::Com::COINIT_MULTITHREADED as u32,
        );
    }
    let result = (|| -> Result<(), String> {
        let mut encoder = VideoEncoder::new(
            VideoSettingsBuilder::new(w, h)
                .sub_type(VideoSettingsSubType::H264)
                .frame_rate(fps)
                .bitrate(bitrate),
            AudioSettingsBuilder::default().disabled(true),
            ContainerSettingsBuilder::default(),
            path,
        )
        .map_err(|e| format!("初始化 MP4 编码器失败：{e}"))?;

        let frame = unsafe {
            let screen_dc = GetDC(ptr::null_mut());
            if screen_dc.is_null() {
                return Err("无法获取屏幕画布".into());
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(ptr::null_mut(), screen_dc);
                return Err("无法创建离屏画布".into());
            }
            // 正高度 DIB 自底向上存储（BGRX），与 Media Foundation 采样期望一致。
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: h as i32,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = ptr::null_mut();
            let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            if dib.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(ptr::null_mut(), screen_dc);
                return Err("无法创建录制位图".into());
            }
            let old = SelectObject(mem_dc, dib);
            GdiFrame {
                screen_dc,
                mem_dc,
                dib,
                old,
                bits,
            }
        };

        let frame_len = (w as usize) * (h as usize) * 4;
        let mut pixels = vec![0u8; frame_len];
        let interval = Duration::from_secs_f64(1.0 / fps as f64);
        let started = Instant::now();
        let mut next_deadline = started;
        let mut failure: Option<String> = None;
        while !STOP_REQUESTED.load(Ordering::SeqCst) {
            let blt = unsafe {
                BitBlt(
                    frame.mem_dc,
                    0,
                    0,
                    w as i32,
                    h as i32,
                    frame.screen_dc,
                    x,
                    y,
                    SRCCOPY,
                )
            };
            if blt == 0 {
                failure = Some("录制抓屏失败".into());
                break;
            }
            unsafe {
                let src = std::slice::from_raw_parts(frame.bits as *const u8, frame_len);
                pixels.copy_from_slice(src);
            }
            let timestamp = (started.elapsed().as_nanos() / 100) as i64;
            if let Err(err) = encoder.send_frame_buffer(&pixels, timestamp) {
                failure = Some(format!("写入视频帧失败：{err}"));
                break;
            }
            next_deadline += interval;
            let now = Instant::now();
            if next_deadline > now {
                std::thread::sleep(next_deadline - now);
            } else {
                next_deadline = now;
            }
        }
        drop(frame);
        if let Some(err) = failure {
            return Err(err);
        }
        encoder
            .finish()
            .map_err(|e| format!("完成 MP4 编码失败：{e}"))?;
        Ok(())
    })();
    unsafe {
        windows_sys::Win32::System::Com::CoUninitialize();
    }
    result
}

#[cfg(not(windows))]
fn run_recording(
    _x: i32,
    _y: i32,
    _w: u32,
    _h: u32,
    _fps: u32,
    _bitrate: u32,
    _path: &Path,
) -> Result<(), String> {
    Err("仅支持 Windows".into())
}
