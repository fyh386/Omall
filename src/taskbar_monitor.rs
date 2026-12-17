//! 任务栏监控（无需管理员权限）：后台采样 CPU / 内存 / 网络速率，并在
//! `Shell_TrayWnd` 下创建透明分层子窗口显示两行读数。关闭开关后停止采样线程并移除窗口；
//! 右键监控区域直接关闭监控。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Instant;

#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorConfig {
    pub enabled: bool,
    pub show_cpu: bool,
    pub show_memory: bool,
    pub show_network: bool,
    pub interval_ms: u64,
    pub dark: bool,
    pub font_family: String,
    pub cpu_color: [u8; 3],
    pub memory_color: [u8; 3],
    pub network_color: [u8; 3],
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            show_cpu: true,
            show_memory: true,
            show_network: true,
            interval_ms: 1000,
            dark: true,
            font_family: "Microsoft YaHei UI".into(),
            cpu_color: [0x6E, 0xC8, 0xFF],
            memory_color: [0xBC, 0xAA, 0xFF],
            network_color: [0x7F, 0xE0, 0xC0],
        }
    }
}

impl MonitorConfig {
    pub fn active(&self) -> bool {
        self.enabled && (self.show_cpu || self.show_memory || self.show_network)
    }
}

/// 解析 `#RGB` / `#RRGGBB` 颜色，非法时使用 `fallback`。
pub fn parse_color(raw: &str, fallback: [u8; 3]) -> [u8; 3] {
    let v = raw.trim().trim_start_matches('#');
    let full = if v.len() == 3 {
        v.chars().flat_map(|c| [c, c]).collect::<String>()
    } else if v.len() == 6 {
        v.to_string()
    } else {
        return fallback;
    };
    if !full.chars().all(|c| c.is_ascii_hexdigit()) {
        return fallback;
    }
    let parse = |i: usize| u8::from_str_radix(&full[i..i + 2], 16).unwrap_or(0);
    [parse(0), parse(2), parse(4)]
}

pub struct TaskbarMonitor {
    config: Arc<Mutex<MonitorConfig>>,
    close_requested: Arc<AtomicBool>,
    hwnd: Arc<AtomicIsize>,
    thread: Option<JoinHandle<()>>,
    last_spawn: Option<Instant>,
}

impl TaskbarMonitor {
    pub fn new() -> Self {
        Self {
            config: Arc::new(Mutex::new(MonitorConfig::default())),
            close_requested: Arc::new(AtomicBool::new(false)),
            hwnd: Arc::new(AtomicIsize::new(0)),
            thread: None,
            last_spawn: None,
        }
    }

    /// 同步设置：开启时确保监控线程运行，关闭或全部显示项关闭时停止线程并销毁任务栏窗口。
    pub fn sync(&mut self, config: MonitorConfig) {
        let active = config.active();
        if let Ok(mut c) = self.config.lock() {
            *c = config;
        }
        if active {
            if self.thread.as_ref().is_some_and(|h| h.is_finished()) {
                self.thread = None;
            }
            if self.thread.is_none()
                && self
                    .last_spawn
                    .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(2))
            {
                self.last_spawn = Some(Instant::now());
                self.hwnd.store(0, Ordering::SeqCst);
                let config = self.config.clone();
                let close_requested = self.close_requested.clone();
                let hwnd = self.hwnd.clone();
                self.thread = std::thread::Builder::new()
                    .name("omall-taskbar-monitor".into())
                    .spawn(move || run_monitor(config, close_requested, hwnd))
                    .ok();
            }
        } else {
            self.stop();
        }
    }

    pub fn take_close_request(&self) -> bool {
        self.close_requested.swap(false, Ordering::SeqCst)
    }

    fn stop(&mut self) {
        if let Some(handle) = self.thread.take() {
            let h = self.hwnd.swap(0, Ordering::SeqCst);
            if h != 0 {
                unsafe {
                    PostMessageW(h as *mut std::ffi::c_void, WM_CLOSE, 0, 0);
                }
            }
            let _ = handle.join();
        }
    }
}

impl Drop for TaskbarMonitor {
    fn drop(&mut self) {
        if let Ok(mut c) = self.config.lock() {
            c.enabled = false;
        }
        self.stop();
    }
}

#[cfg(windows)]
fn run_monitor(
    config: Arc<Mutex<MonitorConfig>>,
    close_requested: Arc<AtomicBool>,
    hwnd: Arc<AtomicIsize>,
) {
    imp::run_monitor(config, close_requested, hwnd);
}

#[cfg(not(windows))]
fn run_monitor(
    _config: Arc<Mutex<MonitorConfig>>,
    _close_requested: Arc<AtomicBool>,
    _hwnd: Arc<AtomicIsize>,
) {
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{
        FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
        BLENDFUNCTION, BeginPaint, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection,
        CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH, DT_LEFT, DT_SINGLELINE, DT_VCENTER,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, DrawTextW, EndPaint, GetDC, GetTextExtentPoint32W,
        HDC, HFONT, OUT_DEFAULT_PRECIS, PAINTSTRUCT, ReleaseDC, ScreenToClient, SelectObject,
        SetBkMode, SetTextColor, TRANSPARENT, VARIABLE_PITCH,
    };
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_TABLE2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::GetSystemTimes;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW,
        FindWindowW, GW_CHILD, GW_HWNDNEXT, GetClassNameW, GetMessageW,
        GetWindow, GetWindowRect, HTCLIENT, IsWindow, MA_NOACTIVATE, MSG, PostQuitMessage,
        RegisterClassExW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SetTimer, SetWindowPos, ShowWindow, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WM_CLOSE,
        WM_DESTROY, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW,
        WS_CHILD, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_VISIBLE,
    };

    const WM_USER_TIMER: usize = 1;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn rgb(c: [u8; 3]) -> u32 {
        (c[0] as u32) | ((c[1] as u32) << 8) | ((c[2] as u32) << 16)
    }

    #[derive(Clone, Copy)]
    struct Reading {
        cpu: f32,
        mem: f32,
        rx_bps: f64,
        tx_bps: f64,
    }

    #[derive(Clone)]
    struct Segment {
        text: String,
        color: [u8; 3],
    }

    type Rows = [Vec<Segment>; 2];

    struct Sampler {
        cpu_prev: (u64, u64, u64),
        rx_prev: u64,
        tx_prev: u64,
        net_time: Instant,
        has_net: bool,
    }

    fn filetime_u64(ft: &FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
    }

    fn cpu_times() -> Option<(u64, u64, u64)> {
        let idle = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut idle = idle;
        let mut kernel = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut user = kernel;
        if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
            return None;
        }
        Some((
            filetime_u64(&idle),
            filetime_u64(&kernel),
            filetime_u64(&user),
        ))
    }

    fn net_totals() -> (u64, u64) {
        let mut table: *mut MIB_IF_TABLE2 = ptr::null_mut();
        let mut rx = 0u64;
        let mut tx = 0u64;
        unsafe {
            if GetIfTable2(&mut table) == 0 && !table.is_null() {
                let count = (*table).NumEntries as usize;
                let rows = (*table).Table.as_ptr();
                for i in 0..count {
                    let row = &*rows.add(i);
                    if row.OperStatus == IfOperStatusUp && row.Type != IF_TYPE_SOFTWARE_LOOPBACK {
                        rx = rx.saturating_add(row.InOctets);
                        tx = tx.saturating_add(row.OutOctets);
                    }
                }
                FreeMibTable(table as *const c_void);
            }
        }
        (rx, tx)
    }

    fn memory_percent() -> f32 {
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
            0.0
        } else {
            status.dwMemoryLoad as f32
        }
    }

    impl Sampler {
        fn new() -> Self {
            let (rx, tx) = net_totals();
            Self {
                cpu_prev: cpu_times().unwrap_or((0, 0, 0)),
                rx_prev: rx,
                tx_prev: tx,
                net_time: Instant::now(),
                has_net: true,
            }
        }

        fn sample(&mut self) -> Reading {
            let cpu = match cpu_times() {
                Some((idle, kernel, user)) => {
                    let di = idle.saturating_sub(self.cpu_prev.0);
                    let dk = kernel.saturating_sub(self.cpu_prev.1);
                    let du = user.saturating_sub(self.cpu_prev.2);
                    self.cpu_prev = (idle, kernel, user);
                    let total = dk.saturating_add(du);
                    if total == 0 {
                        0.0
                    } else {
                        ((1.0 - di as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
                    }
                }
                None => 0.0,
            };
            let mem = memory_percent();
            let (rx, tx) = net_totals();
            let now = Instant::now();
            let (rx_bps, tx_bps) = if self.has_net && rx >= self.rx_prev && tx >= self.tx_prev {
                let dt = now.duration_since(self.net_time).as_secs_f64().max(0.001);
                (
                    (rx - self.rx_prev) as f64 / dt,
                    (tx - self.tx_prev) as f64 / dt,
                )
            } else {
                (0.0, 0.0)
            };
            self.rx_prev = rx;
            self.tx_prev = tx;
            self.net_time = now;
            self.has_net = true;
            Reading {
                cpu,
                mem,
                rx_bps,
                tx_bps,
            }
        }
    }

    fn format_rate(bps: f64) -> String {
        if bps >= 1024.0 * 1024.0 {
            format!("{:.1} MB/s", bps / (1024.0 * 1024.0))
        } else if bps >= 1024.0 {
            format!("{:.0} KB/s", bps / 1024.0)
        } else {
            format!("{:.0} B/s", bps.max(0.0))
        }
    }

    fn build_rows(cfg: &MonitorConfig, reading: &Reading) -> Rows {
        let mut line1: Vec<Segment> = Vec::new();
        let mut line2: Vec<Segment> = Vec::new();
        if !cfg.show_cpu && !cfg.show_memory && cfg.show_network {
            line1.push(Segment {
                text: format!("↓ {}", format_rate(reading.rx_bps)),
                color: cfg.network_color,
            });
            line2.push(Segment {
                text: format!("↑ {}", format_rate(reading.tx_bps)),
                color: cfg.network_color,
            });
            return [line1, line2];
        }
        if cfg.show_cpu {
            line1.push(Segment {
                text: format!("CPU {:.0}%", reading.cpu),
                color: cfg.cpu_color,
            });
        }
        if cfg.show_memory {
            line2.push(Segment {
                text: format!("内存 {:.0}%", reading.mem),
                color: cfg.memory_color,
            });
        }
        if cfg.show_network {
            line1.push(Segment {
                text: format!("↓ {}", format_rate(reading.rx_bps)),
                color: cfg.network_color,
            });
            line2.push(Segment {
                text: format!("↑ {}", format_rate(reading.tx_bps)),
                color: cfg.network_color,
            });
        }
        [line1, line2]
    }

    fn class_name(hwnd: HWND) -> String {
        let mut buf = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if n <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..n as usize])
        }
    }

    unsafe fn find_descendant(parent: HWND, class: &str) -> Option<HWND> {
        let mut child = unsafe { GetWindow(parent, GW_CHILD) };
        while !child.is_null() {
            if class_name(child).eq_ignore_ascii_case(class) {
                return Some(child);
            }
            if let Some(found) = unsafe { find_descendant(child, class) } {
                return Some(found);
            }
            child = unsafe { GetWindow(child, GW_HWNDNEXT) };
        }
        None
    }

    fn taskbar_geometry() -> Option<(HWND, RECT, i32, i32)> {
        unsafe {
            let taskbar = FindWindowW(wide("Shell_TrayWnd").as_ptr(), ptr::null());
            if taskbar.is_null() {
                return None;
            }
            let mut tb = RECT::default();
            if GetWindowRect(taskbar, &mut tb) == 0 || tb.right <= tb.left {
                return None;
            }
            let tray = FindWindowExW(
                taskbar,
                ptr::null_mut(),
                wide("TrayNotifyWnd").as_ptr(),
                ptr::null(),
            );
            let fallback = tb.right - (tb.bottom - tb.top) * 5;
            let tray_left = if !tray.is_null() {
                let mut tr = RECT::default();
                if GetWindowRect(tray, &mut tr) != 0 {
                    tr.left
                } else {
                    fallback
                }
            } else {
                fallback
            };
            Some((taskbar, tb, tray_left, tb.bottom - tb.top))
        }
    }

    unsafe fn make_font(font_family: &str, height: i32) -> HFONT {
        let face = wide(font_family);
        unsafe {
            CreateFontW(
                -height,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                ANTIALIASED_QUALITY as u32,
                (DEFAULT_PITCH | VARIABLE_PITCH) as u32,
                face.as_ptr(),
            )
        }
    }

    unsafe fn measure_row(hdc: HDC, row: &[Segment], gap: i32) -> i32 {
        let mut total = 0;
        for (i, seg) in row.iter().enumerate() {
            if i > 0 {
                total += gap;
            }
            let w = wide(&seg.text);
            let mut size = SIZE { cx: 0, cy: 0 };
            unsafe {
                GetTextExtentPoint32W(
                    hdc,
                    w.as_ptr(),
                    seg.text.encode_utf16().count() as i32,
                    &mut size,
                );
            }
            total += size.cx;
        }
        total
    }

    unsafe fn render_layered(hwnd: HWND, cfg: &MonitorConfig, rows: &Rows, width: i32, height: i32) {
        if width <= 0 || height <= 0 {
            return;
        }
        unsafe {
            let screen_dc = GetDC(ptr::null_mut());
            if screen_dc.is_null() {
                return;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(ptr::null_mut(), screen_dc);
                return;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = ptr::null_mut();
            let dib = CreateDIBSection(
                mem_dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                ptr::null_mut(),
                0,
            );
            if dib.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(ptr::null_mut(), screen_dc);
                return;
            }
            let old_bmp = SelectObject(mem_dc, dib);
            ptr::write_bytes(bits as *mut u8, 0, (width * height * 4) as usize);

            let scale = (height as f32 / 40.0).clamp(1.0, 3.0);
            let font_h = ((13.0 * scale).round() as i32).max(10);
            let font = make_font(&cfg.font_family, font_h);
            let old_font = SelectObject(mem_dc, font);
            let _ = SetBkMode(mem_dc, TRANSPARENT as i32);

            let pad = (6.0 * scale).round() as i32;
            let gap = (9.0 * scale).round() as i32;
            let half = height / 2;
            let mut ranges: Vec<(i32, i32, i32, i32, [u8; 3])> = Vec::new();
            for (ri, row) in rows.iter().enumerate() {
                let (top, bottom) = if ri == 0 { (0, half) } else { (half, height) };
                let mut x = pad;
                for seg in row {
                    let w = wide(&seg.text);
                    let n = seg.text.encode_utf16().count() as i32;
                    let mut size = SIZE { cx: 0, cy: 0 };
                    GetTextExtentPoint32W(mem_dc, w.as_ptr(), n, &mut size);
                    let seg_w = size.cx;
                    let mut rect = RECT {
                        left: x,
                        top,
                        right: x + seg_w,
                        bottom,
                    };
                    SetTextColor(mem_dc, rgb(seg.color));
                    DrawTextW(
                        mem_dc,
                        w.as_ptr(),
                        n,
                        &mut rect,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                    ranges.push((x, x + seg_w, top, bottom, seg.color));
                    x += seg_w + gap;
                }
            }

            // GDI 在透明（黑）底上画出抗锯齿文字，这里把覆盖率还原为预乘 alpha 通道。
            let pixels = bits as *mut u8;
            for y in 0..height {
                let row_base = (y * width * 4) as usize;
                for x in 0..width {
                    let off = row_base + (x * 4) as usize;
                    let p = pixels.add(off);
                    let b = *p;
                    let g = *p.add(1);
                    let r = *p.add(2);
                    if r == 0 && g == 0 && b == 0 {
                        *p = 0;
                        *p.add(1) = 0;
                        *p.add(2) = 0;
                        // 保留极低 alpha 以命中鼠标（透明区域也可右键关闭）
                        *p.add(3) = 1;
                        continue;
                    }
                    let seg = ranges
                        .iter()
                        .find(|(x0, x1, y0, y1, _)| x >= *x0 && x < *x1 && y >= *y0 && y < *y1)
                        .map(|(_, _, _, _, c)| *c)
                        .unwrap_or(cfg.cpu_color);
                    let mut cov = 0.0f32;
                    if seg[0] > 0 {
                        cov = cov.max(r as f32 / seg[0] as f32);
                    }
                    if seg[1] > 0 {
                        cov = cov.max(g as f32 / seg[1] as f32);
                    }
                    if seg[2] > 0 {
                        cov = cov.max(b as f32 / seg[2] as f32);
                    }
                    let a = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                    *p.add(3) = a.max(1);
                }
            }

            SelectObject(mem_dc, old_font);
            DeleteObject(font);

            let size = SIZE {
                cx: width,
                cy: height,
            };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                screen_dc,
                ptr::null(),
                &size,
                mem_dc,
                &src,
                0,
                &blend,
                ULW_ALPHA,
            );
            SelectObject(mem_dc, old_bmp);
            DeleteObject(dib);
            DeleteDC(mem_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
        }
    }

    struct WindowState {
        config: Arc<Mutex<MonitorConfig>>,
        close_requested: Arc<AtomicBool>,
        sampler: Sampler,
        last_cfg: MonitorConfig,
        last_reading: Reading,
        rows: Rows,
        last_sample: Instant,
        last_pos: Instant,
        reserved_tasks: isize,
    }

    impl WindowState {
        fn new(
            config: Arc<Mutex<MonitorConfig>>,
            close_requested: Arc<AtomicBool>,
            initial: MonitorConfig,
        ) -> Self {
            let reading = Reading {
                cpu: 0.0,
                mem: memory_percent(),
                rx_bps: 0.0,
                tx_bps: 0.0,
            };
            let rows = build_rows(&initial, &reading);
            let now = Instant::now();
            Self {
                config,
                close_requested,
                sampler: Sampler::new(),
                last_cfg: initial,
                last_reading: reading,
                rows,
                last_sample: now,
                last_pos: now.checked_sub(Duration::from_secs(2)).unwrap_or(now),
                reserved_tasks: 0,
            }
        }

        fn cfg(&self) -> MonitorConfig {
            self.config
                .lock()
                .map(|c| c.clone())
                .unwrap_or_default()
        }

        fn reposition_and_render(&mut self, hwnd: HWND, cfg: &MonitorConfig) {
            let Some((taskbar, tb, tray_left, _)) = taskbar_geometry() else {
                return;
            };
            if tb.bottom - tb.top > tb.right - tb.left {
                unsafe {
                    ShowWindow(hwnd, SW_HIDE);
                }
                return;
            }
            let tb_h = (tb.bottom - tb.top).max(24);
            let scale = (tb_h as f32 / 40.0).clamp(1.0, 3.0);
            let gap = (4.0 * scale).round() as i32;
            let pad = (6.0 * scale).round() as i32;
            let seg_gap = (9.0 * scale).round() as i32;
            let width = unsafe {
                let dc = CreateCompatibleDC(ptr::null_mut());
                let mut max_w = 0;
                if !dc.is_null() {
                    let font_h = ((13.0 * scale).round() as i32).max(10);
                    let font = make_font(&cfg.font_family, font_h);
                    let old = SelectObject(dc, font);
                    for row in &self.rows {
                        max_w = max_w.max(measure_row(dc, row, seg_gap));
                    }
                    SelectObject(dc, old);
                    DeleteObject(font);
                    DeleteDC(dc);
                }
                if max_w == 0 {
                    (160.0 * scale) as i32
                } else {
                    max_w + pad * 2
                }
            };
            let width = width.max((48.0 * scale) as i32);
            let x_screen = (tray_left - width - gap).max(tb.left);
            let mut pt = POINT {
                x: x_screen,
                y: tb.top,
            };
            unsafe {
                ScreenToClient(taskbar, &mut pt);
                SetWindowPos(
                    hwnd,
                    ptr::null_mut(),
                    pt.x,
                    pt.y,
                    width,
                    tb_h,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
                );
                if let Some(tasks) = find_descendant(taskbar, "MSTaskSwWClass") {
                    let mut rect = RECT::default();
                    if GetWindowRect(tasks, &mut rect) != 0 {
                        let max_right = tray_left - gap;
                        let desired_right = (x_screen - gap).min(max_right);
                        let new_width = (desired_right - rect.left).max(40);
                        if new_width != rect.right - rect.left {
                            SetWindowPos(
                                tasks,
                                ptr::null_mut(),
                                0,
                                0,
                                new_width,
                                rect.bottom - rect.top,
                                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                            self.reserved_tasks = tasks as isize;
                        }
                    }
                }
            }
            unsafe {
                render_layered(hwnd, cfg, &self.rows, width, tb_h);
            }
        }

        fn restore_taskbar(&mut self) {
            if self.reserved_tasks == 0 {
                return;
            }
            unsafe {
                let tasks = self.reserved_tasks as HWND;
                self.reserved_tasks = 0;
                if IsWindow(tasks) == 0 {
                    return;
                }
                let Some((_, _, tray_left, _)) = taskbar_geometry() else {
                    return;
                };
                let mut rect = RECT::default();
                if GetWindowRect(tasks, &mut rect) == 0 {
                    return;
                }
                let gap = (4 * (rect.bottom - rect.top).max(24) / 40).max(2);
                let desired = (tray_left - gap - rect.left).max(40);
                if desired > rect.right - rect.left {
                    SetWindowPos(
                        tasks,
                        ptr::null_mut(),
                        0,
                        0,
                        desired,
                        rect.bottom - rect.top,
                        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
        }

        fn tick(&mut self, hwnd: HWND) {
            let cfg = self.cfg();
            if !cfg.enabled {
                unsafe {
                    ShowWindow(hwnd, SW_HIDE);
                }
                return;
            }
            let now = Instant::now();
            let mut redraw = false;
            if cfg != self.last_cfg {
                self.last_cfg = cfg.clone();
                self.rows = build_rows(&cfg, &self.last_reading);
                redraw = true;
            }
            let interval = Duration::from_millis(cfg.interval_ms.clamp(250, 60_000));
            if now.duration_since(self.last_sample) >= interval {
                self.last_sample = now;
                self.last_reading = self.sampler.sample();
                self.rows = build_rows(&cfg, &self.last_reading);
                redraw = true;
            }
            if now.duration_since(self.last_pos) >= Duration::from_millis(1000) {
                self.last_pos = now;
                redraw = true;
            }
            if redraw {
                self.reposition_and_render(hwnd, &cfg);
            }
        }
    }

    thread_local! {
        static STATE: RefCell<Option<WindowState>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            match msg {
                WM_NCHITTEST => HTCLIENT as LRESULT,
                WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
                WM_TIMER => {
                    if wparam == WM_USER_TIMER {
                        STATE.with(|cell| {
                            if let Ok(mut b) = cell.try_borrow_mut() {
                                if let Some(st) = b.as_mut() {
                                    st.tick(hwnd);
                                }
                            }
                        });
                    }
                    0
                }
                WM_PAINT => {
                    let mut ps = PAINTSTRUCT::default();
                    BeginPaint(hwnd, &mut ps);
                    EndPaint(hwnd, &ps);
                    0
                }
                WM_RBUTTONUP => {
                    STATE.with(|cell| {
                        if let Ok(b) = cell.try_borrow() {
                            if let Some(st) = b.as_ref() {
                                st.close_requested.store(true, Ordering::SeqCst);
                            }
                        }
                    });
                    ShowWindow(hwnd, SW_HIDE);
                    0
                }
                WM_CLOSE => {
                    DestroyWindow(hwnd);
                    0
                }
                WM_DESTROY => {
                    STATE.with(|cell| {
                        if let Ok(mut b) = cell.try_borrow_mut() {
                            if let Some(st) = b.as_mut() {
                                st.restore_taskbar();
                            }
                        }
                    });
                    PostQuitMessage(0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }

    pub(super) fn run_monitor(
        config: Arc<Mutex<MonitorConfig>>,
        close_requested: Arc<AtomicBool>,
        hwnd_slot: Arc<AtomicIsize>,
    ) {
        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            let class_w = wide("OmallTaskbarMonitor");
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: ptr::null_mut(),
                hCursor: ptr::null_mut(),
                hbrBackground: ptr::null_mut(),
                lpszMenuName: ptr::null(),
                lpszClassName: class_w.as_ptr(),
                hIconSm: ptr::null_mut(),
            };
            RegisterClassExW(&wc);
            let Some((taskbar, _tb, _tray_left, _)) = taskbar_geometry() else {
                return;
            };
            let initial = config.lock().map(|c| c.clone()).unwrap_or_default();
            STATE.with(|cell| {
                *cell.borrow_mut() = Some(WindowState::new(
                    config.clone(),
                    close_requested.clone(),
                    initial,
                ));
            });
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE,
                class_w.as_ptr(),
                wide("omall taskbar monitor").as_ptr(),
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                10,
                10,
                taskbar,
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            if hwnd.is_null() {
                STATE.with(|cell| *cell.borrow_mut() = None);
                return;
            }
            hwnd_slot.store(hwnd as isize, Ordering::SeqCst);
            SetTimer(hwnd, WM_USER_TIMER, 500, None);
            STATE.with(|cell| {
                if let Ok(mut b) = cell.try_borrow_mut() {
                    if let Some(st) = b.as_mut() {
                        st.tick(hwnd);
                    }
                }
            });
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            hwnd_slot.store(0, Ordering::SeqCst);
            STATE.with(|cell| *cell.borrow_mut() = None);
        }
    }
}
