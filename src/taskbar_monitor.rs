//! 任务栏监控（无需管理员权限）：后台采样 CPU / 内存 / 网络速率，并在
//! `Shell_TrayWnd` 下创建无焦点子窗口显示两行读数。关闭开关后停止采样线程并移除窗口；
//! 右键监控区域可选择关闭。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Instant;

#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

#[derive(Clone, Copy, Debug)]
pub struct MonitorConfig {
    pub enabled: bool,
    pub show_cpu: bool,
    pub show_memory: bool,
    pub show_network: bool,
    pub interval_ms: u64,
    pub dark: bool,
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
        }
    }
}

impl MonitorConfig {
    pub fn active(&self) -> bool {
        self.enabled && (self.show_cpu || self.show_memory || self.show_network)
    }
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

    use windows_sys::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap,
        CreateCompatibleDC, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH,
        DT_LEFT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect,
        InvalidateRect, OUT_DEFAULT_PRECIS, PAINTSTRUCT, ScreenToClient, SelectObject, SetBkMode,
        SetTextColor, SRCCOPY, TRANSPARENT, VARIABLE_PITCH,
    };
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_TABLE2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::GetSystemTimes;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, FindWindowExW, FindWindowW, GW_CHILD, GW_HWNDNEXT, GetClassNameW,
        GetClientRect, GetCursorPos, GetMessageW, GetParent, GetWindow, GetWindowRect, IsWindow,
        LWA_ALPHA, MF_STRING, MSG, PostQuitMessage, RegisterClassExW, SW_HIDE,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetForegroundWindow,
        SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_CLOSE, WM_DESTROY, WM_PAINT,
        WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_CHILD, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_VISIBLE,
    };

    const WM_USER_TIMER: usize = 1;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    struct Reading {
        cpu: f32,
        mem: f32,
        rx_bps: f64,
        tx_bps: f64,
    }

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
                    if row.OperStatus == IfOperStatusUp
                        && row.Type != IF_TYPE_SOFTWARE_LOOPBACK
                    {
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

    fn build_lines(cfg: &MonitorConfig, reading: &Reading) -> (String, String) {
        if !cfg.show_cpu && !cfg.show_memory && cfg.show_network {
            return (
                format!("↓ {}", format_rate(reading.rx_bps)),
                format!("↑ {}", format_rate(reading.tx_bps)),
            );
        }
        let mut line1: Vec<String> = Vec::new();
        let mut line2: Vec<String> = Vec::new();
        if cfg.show_cpu {
            line1.push(format!("CPU {:.0}%", reading.cpu));
        }
        if cfg.show_memory {
            line2.push(format!("内存 {:.0}%", reading.mem));
        }
        if cfg.show_network {
            line1.push(format!("↓ {}", format_rate(reading.rx_bps)));
            line2.push(format!("↑ {}", format_rate(reading.tx_bps)));
        }
        (line1.join("  "), line2.join("  "))
    }

    fn window_width(cfg: &MonitorConfig, scale: f32) -> i32 {
        let mut logical = 14.0f32;
        if cfg.show_cpu || cfg.show_memory {
            logical += 70.0;
        }
        if cfg.show_network {
            logical += 108.0;
        }
        (logical * scale).round().max(48.0) as i32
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

    fn taskbar_geometry() -> Option<(HWND, RECT, i32)> {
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
            Some((taskbar, tb, tray_left))
        }
    }

    struct WindowState {
        config: Arc<Mutex<MonitorConfig>>,
        close_requested: Arc<AtomicBool>,
        sampler: Sampler,
        line1: String,
        line2: String,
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
            let (line1, line2) = build_lines(&initial, &reading);
            let now = Instant::now();
            Self {
                config,
                close_requested,
                sampler: Sampler::new(),
                line1,
                line2,
                last_sample: now,
                last_pos: now
                    .checked_sub(Duration::from_secs(2))
                    .unwrap_or(now),
                reserved_tasks: 0,
            }
        }

        fn cfg(&self) -> MonitorConfig {
            self.config.lock().map(|c| *c).unwrap_or_default()
        }

        fn reposition(&mut self, hwnd: HWND) {
            let cfg = self.cfg();
            let Some((taskbar, tb, tray_left)) = taskbar_geometry() else {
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
            let width = window_width(&cfg, scale);
            let gap = (4.0 * scale).round() as i32;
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
                    SWP_NOACTIVATE | SWP_NOZORDER,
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
                let Some((_taskbar, _tb, tray_left)) = taskbar_geometry() else {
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
            if now.duration_since(self.last_pos) >= Duration::from_millis(1000) {
                self.last_pos = now;
                self.reposition(hwnd);
            }
            let interval = Duration::from_millis(cfg.interval_ms.clamp(250, 60_000));
            if now.duration_since(self.last_sample) >= interval {
                self.last_sample = now;
                let reading = self.sampler.sample();
                let (l1, l2) = build_lines(&cfg, &reading);
                self.line1 = l1;
                self.line2 = l2;
                unsafe {
                    InvalidateRect(hwnd, ptr::null(), 0);
                }
            }
        }
    }

    thread_local! {
        static STATE: RefCell<Option<WindowState>> = const { RefCell::new(None) };
    }

    unsafe fn paint(hwnd: HWND) {
        let Some((dark, line1, line2)) = STATE.with(|cell| {
            cell.try_borrow().ok().and_then(|b| {
                b.as_ref()
                    .map(|st| (st.cfg().dark, st.line1.clone(), st.line2.clone()))
            })
        }) else {
            return;
        };
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            GetClientRect(hwnd, &mut rc);
            let (w, h) = (rc.right.max(1), rc.bottom.max(1));
            let mem = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, w, h);
            let old_bmp = SelectObject(mem, bmp);

            let (bg, color1, color2) = if dark {
                (rgb(26, 28, 34), rgb(110, 200, 255), rgb(188, 170, 255))
            } else {
                (rgb(243, 243, 243), rgb(0, 102, 170), rgb(72, 56, 160))
            };
            let brush = CreateSolidBrush(bg);
            FillRect(mem, &rc, brush);
            DeleteObject(brush);

            let _ = SetBkMode(mem, TRANSPARENT as i32);
            let scale = (h as f32 / 40.0).clamp(1.0, 3.0);
            let font_h = -((13.0 * scale).round() as i32).max(10);
            let face = wide("Microsoft YaHei UI");
            let font = CreateFontW(
                font_h,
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
                CLEARTYPE_QUALITY as u32,
                (DEFAULT_PITCH | VARIABLE_PITCH) as u32,
                face.as_ptr(),
            );
            let old_font = SelectObject(mem, font);
            let pad = (5.0 * scale).round() as i32;
            let half = h / 2;

            let mut r1 = RECT {
                left: pad,
                top: 0,
                right: w - pad,
                bottom: half,
            };
            let w1 = wide(&line1);
            SetTextColor(mem, color1);
            DrawTextW(
                mem,
                w1.as_ptr(),
                -1,
                &mut r1,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            let mut r2 = RECT {
                left: pad,
                top: half,
                right: w - pad,
                bottom: h,
            };
            let w2 = wide(&line2);
            SetTextColor(mem, color2);
            DrawTextW(
                mem,
                w2.as_ptr(),
                -1,
                &mut r2,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );

            BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old_font);
            DeleteObject(font);
            SelectObject(mem, old_bmp);
            DeleteObject(bmp);
            DeleteDC(mem);
            EndPaint(hwnd, &ps);
        }
    }

    unsafe fn show_close_menu(hwnd: HWND) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let label = wide("关闭任务栏监控");
            AppendMenuW(menu, MF_STRING, 1, label.as_ptr());
            let mut pt = POINT::default();
            GetCursorPos(&mut pt);
            let parent = GetParent(hwnd);
            if !parent.is_null() {
                SetForegroundWindow(parent);
            }
            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                hwnd,
                ptr::null(),
            );
            DestroyMenu(menu);
            if cmd == 1 {
                STATE.with(|cell| {
                    if let Ok(b) = cell.try_borrow() {
                        if let Some(st) = b.as_ref() {
                            st.close_requested.store(true, Ordering::SeqCst);
                        }
                    }
                });
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            match msg {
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
                    paint(hwnd);
                    0
                }
                WM_RBUTTONUP => {
                    show_close_menu(hwnd);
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
            let Some((taskbar, _tb, _tray_left)) = taskbar_geometry() else {
                return;
            };
            let initial = config.lock().map(|c| *c).unwrap_or_default();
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
            let _ = SetLayeredWindowAttributes(hwnd, 0, 235, LWA_ALPHA);
            hwnd_slot.store(hwnd as isize, Ordering::SeqCst);
            SetTimer(hwnd, WM_USER_TIMER, 500, None);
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
