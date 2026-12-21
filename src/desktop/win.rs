//! Windows 桌面集成：已知文件夹、显示器/工作区、桌面图标隐藏/恢复与崩溃看护、
//! 栅栏窗口样式与 Shell 打开操作。全部使用标准用户权限。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::model::Rect;
use super::store;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Monitor {
    pub id: String,
    pub primary: bool,
    pub work: Rect,
    pub bounds: Rect,
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn wide_os(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// 桌面文件夹（优先 KnownFolder，失败回退 `%USERPROFILE%\Desktop`）。
pub fn desktop_dir() -> PathBuf {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Com::CoTaskMemFree;
        use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath};
        let mut ptr: *mut u16 = std::ptr::null_mut();
        let hr = unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, 0, std::ptr::null_mut(), &mut ptr) };
        if hr >= 0 && !ptr.is_null() {
            let len = unsafe {
                let mut n = 0usize;
                while *ptr.add(n) != 0 {
                    n += 1;
                }
                n
            };
            let path = std::ffi::OsString::from_wide(unsafe { std::slice::from_raw_parts(ptr, len) });
            unsafe { CoTaskMemFree(ptr as *const std::ffi::c_void) };
            let p = PathBuf::from(path);
            if p.is_dir() {
                return p;
            }
        }
    }
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|p| p.join("Desktop"))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 枚举显示器与各自工作区（去除任务栏后的可用区域）。
pub fn monitors() -> Vec<Monitor> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{LPARAM, RECT};
        use windows_sys::Win32::Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

        unsafe extern "system" fn enum_proc(
            hmon: HMONITOR,
            _hdc: HDC,
            _rect: *mut RECT,
            lparam: LPARAM,
        ) -> i32 {
            let list = unsafe { &mut *(lparam as *mut Vec<Monitor>) };
            let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if unsafe { GetMonitorInfoW(hmon, &mut info) } == 0 {
                return 1;
            }
            let idx = list.len() + 1;
            let to_rect = |r: RECT| {
                Rect::new(
                    r.left as f32,
                    r.top as f32,
                    (r.right - r.left) as f32,
                    (r.bottom - r.top) as f32,
                )
            };
            list.push(Monitor {
                id: format!("display{idx}"),
                primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
                work: to_rect(info.rcWork),
                bounds: to_rect(info.rcMonitor),
            });
            1
        }

        let mut list: Vec<Monitor> = Vec::new();
        unsafe {
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(enum_proc),
                &mut list as *mut Vec<Monitor> as LPARAM,
            );
        }
        list.sort_by(|a, b| b.primary.cmp(&a.primary).then_with(|| a.id.cmp(&b.id)));
        return list;
    }
    #[cfg(not(windows))]
    {
        vec![Monitor {
            id: "display1".into(),
            primary: true,
            work: Rect::new(0.0, 0.0, 1280.0, 720.0),
            bounds: Rect::new(0.0, 0.0, 1280.0, 720.0),
        }]
    }
}

/// 主显示器工作区（新栅栏默认落点与布局基准）。
pub fn primary_work_area() -> Rect {
    let list = monitors();
    list.iter()
        .find(|m| m.primary)
        .or_else(|| list.first())
        .map(|m| m.work)
        .unwrap_or_else(|| Rect::new(0.0, 0.0, 1280.0, 720.0))
}

#[cfg(windows)]
fn find_desktop_listview() -> Option<isize> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW};
    let progman = wide("Progman");
    let defview = wide("SHELLDLL_DefView");
    let listview = wide("SysListView32");
    let workerw = wide("WorkerW");
    unsafe {
        let mut shell = FindWindowW(progman.as_ptr(), std::ptr::null());
        if shell.is_null() {
            // 某些桌面环境只有 WorkerW/TopLevel 宿主
            shell = std::ptr::null_mut();
        }
        let mut def = FindWindowExW(shell, std::ptr::null_mut(), defview.as_ptr(), std::ptr::null());
        if def.is_null() {
            // 枚举顶层 WorkerW，寻找挂载 SHELLDLL_DefView 的那个
            let mut worker = std::ptr::null_mut();
            loop {
                worker = FindWindowExW(
                    std::ptr::null_mut(),
                    worker,
                    workerw.as_ptr(),
                    std::ptr::null(),
                );
                if worker.is_null() {
                    break;
                }
                def = FindWindowExW(
                    worker,
                    std::ptr::null_mut(),
                    defview.as_ptr(),
                    std::ptr::null(),
                );
                if !def.is_null() {
                    break;
                }
            }
        }
        if def.is_null() {
            return None;
        }
        let lv = FindWindowExW(def, std::ptr::null_mut(), listview.as_ptr(), std::ptr::null());
        if lv.is_null() {
            None
        } else {
            Some(lv as isize)
        }
    }
}

/// 系统桌面图标层之外、同样负责绘制桌面图标的第三方桌面整理覆盖窗口类名（如 360 桌面整理）。
const DESKTOP_OVERLAY_CLASSES: &[&str] = &["360DirectUICls"];

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
struct IconsState {
    parent_pid: u32,
    hidden: bool,
    updated: u64,
    /// 隐藏前 Explorer 桌面图标层是否可见；退出时仅恢复本应用隐藏过的层。
    #[serde(default = "default_true")]
    restore_explorer: bool,
    /// 隐藏前第三方桌面覆盖层是否可见。
    #[serde(default = "default_true")]
    restore_overlays: bool,
}

#[cfg(windows)]
fn find_overlay_windows() -> Vec<isize> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW};
    let mut out = Vec::new();
    unsafe {
        let progman = FindWindowW(wide("Progman").as_ptr(), std::ptr::null());
        let workerw_cls = wide("WorkerW");
        for cls in DESKTOP_OVERLAY_CLASSES {
            let cls_w = wide(cls);
            let mut top = std::ptr::null_mut();
            loop {
                top = FindWindowExW(std::ptr::null_mut(), top, cls_w.as_ptr(), std::ptr::null());
                if top.is_null() {
                    break;
                }
                if !out.contains(&(top as isize)) {
                    out.push(top as isize);
                }
            }
            let mut hosts = Vec::new();
            if !progman.is_null() {
                hosts.push(progman);
            }
            let mut worker = std::ptr::null_mut();
            loop {
                worker = FindWindowExW(
                    std::ptr::null_mut(),
                    worker,
                    workerw_cls.as_ptr(),
                    std::ptr::null(),
                );
                if worker.is_null() {
                    break;
                }
                hosts.push(worker);
            }
            for host in hosts {
                let mut child = std::ptr::null_mut();
                loop {
                    child = FindWindowExW(host, child, cls_w.as_ptr(), std::ptr::null());
                    if child.is_null() {
                        break;
                    }
                    if !out.contains(&(child as isize)) {
                        out.push(child as isize);
                    }
                }
            }
        }
    }
    out
}

#[cfg(windows)]
fn is_window_visible(hwnd: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    hwnd != 0 && unsafe { IsWindowVisible(hwnd as *mut std::ffi::c_void) } != 0
}

#[cfg(windows)]
fn show_icon_window(hwnd: isize, show: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE, SW_SHOW};
    if hwnd != 0 {
        unsafe {
            ShowWindow(
                hwnd as *mut std::ffi::c_void,
                if show { SW_SHOW } else { SW_HIDE },
            );
        }
    }
}

#[cfg(windows)]
fn apply_restore_state(state: &IconsState) {
    if state.restore_explorer
        && let Some(lv) = find_desktop_listview()
    {
        show_icon_window(lv, true);
    }
    if state.restore_overlays {
        for h in find_overlay_windows() {
            show_icon_window(h, true);
        }
    }
}

fn icons_state_path() -> PathBuf {
    store::dir().join("icons_state.json")
}

fn read_icons_state() -> Option<IconsState> {
    let text = std::fs::read_to_string(icons_state_path()).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_icons_state(state: &IconsState) {
    let dir = store::dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(text) = serde_json::to_string(state) {
        let _ = std::fs::write(icons_state_path(), text);
    }
}

/// 当前是否由本应用（当前进程）隐藏了 Windows 桌面图标；
/// 若发现上一个进程遗留的隐藏状态，先按原状态恢复，避免孤儿状态导致退出时无法还原。
pub fn icons_hidden_by_us() -> bool {
    let Some(state) = read_icons_state() else {
        return false;
    };
    if !state.hidden {
        return false;
    }
    if state.parent_pid == std::process::id() {
        return true;
    }
    restore_desktop_icons();
    false
}

/// 隐藏 Windows 桌面图标层（Explorer 桌面列表 + 360 桌面整理等覆盖层）并写入恢复状态；
/// 首次隐藏时拉起崩溃看护子进程。只隐藏打开栅栏功能期间仍可见的层。
pub fn hide_desktop_icons(parent_pid: u32) -> Result<(), String> {
    #[cfg(windows)]
    {
        let lv = find_desktop_listview();
        let overlays = find_overlay_windows();
        if lv.is_none() && overlays.is_empty() {
            return Err("未找到 Windows 桌面图标窗口".into());
        }
        let already = read_icons_state().is_some_and(|s| s.hidden);
        let restore_explorer = lv.is_some_and(is_window_visible);
        let restore_overlays = overlays.iter().any(|h| is_window_visible(*h));
        if let Some(lv) = lv {
            show_icon_window(lv, false);
        }
        for h in overlays {
            show_icon_window(h, false);
        }
        write_icons_state(&IconsState {
            parent_pid,
            hidden: true,
            updated: store::now_secs(),
            restore_explorer,
            restore_overlays,
        });
        if !already {
            spawn_watchdog();
        }
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        let _ = parent_pid;
        Err("仅支持 Windows".into())
    }
}

/// 运行中兜底：桌面图标层被 Explorer/360 重新显示时再次隐藏。
pub fn rehide_desktop_icons() {
    #[cfg(windows)]
    {
        if let Some(lv) = find_desktop_listview()
            && is_window_visible(lv)
        {
            show_icon_window(lv, false);
        }
        for h in find_overlay_windows() {
            if is_window_visible(h) {
                show_icon_window(h, false);
            }
        }
    }
}

/// 恢复 Windows 桌面图标（仅当状态记录显示由本应用隐藏过时执行）。
pub fn restore_desktop_icons() {
    let Some(state) = read_icons_state() else {
        return;
    };
    #[cfg(windows)]
    if state.hidden {
        apply_restore_state(&state);
    }
    let _ = state;
    let _ = std::fs::remove_file(icons_state_path());
}

/// 强制显示 Windows 桌面图标（设置页「修复桌面图标」与恢复流程共用）。
pub fn force_show_desktop_icons() {
    #[cfg(windows)]
    {
        if let Some(lv) = find_desktop_listview() {
            show_icon_window(lv, true);
        }
        for h in find_overlay_windows() {
            show_icon_window(h, true);
        }
    }
    let _ = std::fs::remove_file(icons_state_path());
}

/// Windows 桌面图标窗口当前是否可见（无法定位时返回 None）。
pub fn desktop_icons_visible() -> Option<bool> {
    #[cfg(windows)]
    {
        let lv = find_desktop_listview()?;
        Some(is_window_visible(lv))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    if pid == 0 {
        return false;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return false;
        }
        let state = WaitForSingleObject(handle, 0);
        CloseHandle(handle);
        state == WAIT_TIMEOUT
    }
}

fn spawn_watchdog() {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let _ = Command::new(exe)
        .arg("--desktop-watchdog")
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// 命令行入口：`omall.exe --desktop-watchdog` 时进入崩溃看护循环，返回 true 表示本进程已接管。
/// 父进程退出而桌面图标仍处于隐藏状态时自动恢复，随后退出。
pub fn run_watchdog_from_args() -> bool {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if !args.iter().skip(1).any(|a| a == "--desktop-watchdog") {
        return false;
    }
    loop {
        let Some(state) = read_icons_state() else {
            return true;
        };
        if !state.hidden {
            return true;
        }
        if !process_alive(state.parent_pid) {
            restore_desktop_icons();
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

/// 桌面栅栏窗口样式：`WS_EX_TOOLWINDOW`（不占任务栏/Alt+Tab）、去掉置顶并压到普通窗口下方，
/// 让栅栏贴在桌面上而不是遮挡其他应用（GPUI PopUp 窗口默认带 TOPMOST）。
pub fn apply_fence_window_style(hwnd: isize) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, HWND_BOTTOM, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, GWL_STYLE,
            WS_BORDER, WS_CAPTION, WS_CLIPSIBLINGS, WS_DLGFRAME, WS_EX_APPWINDOW,
            WS_EX_DLGMODALFRAME, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_WINDOWEDGE,
            WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
        };
        if hwnd == 0 {
            return;
        }
        let h = hwnd as *mut std::ffi::c_void;
        unsafe {
            // 记录去掉系统边框前的客户区屏幕矩形，去边框后把窗口收紧回该矩形，保持视觉尺寸不变。
            let mut wr = windows_sys::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let mut cr = windows_sys::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let mut origin = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
            let mut client_screen: Option<(i32, i32, i32, i32)> = None;
            if windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(h, &mut wr) != 0
                && windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(h, &mut cr) != 0
                && cr.right > 0
                && cr.bottom > 0
                && windows_sys::Win32::Graphics::Gdi::ClientToScreen(h, &mut origin) != 0
            {
                client_screen = Some((origin.x, origin.y, cr.right, cr.bottom));
            }
            // 去掉 GPUI PopUp 默认带上的 WS_CAPTION/WS_EX_WINDOWEDGE 等系统边框，只保留无边框弹层。
            let style = GetWindowLongPtrW(h, GWL_STYLE);
            let drop = (WS_CAPTION
                | WS_THICKFRAME
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_BORDER
                | WS_DLGFRAME) as isize;
            let style = (style & !drop) | WS_POPUP as isize | WS_CLIPSIBLINGS as isize;
            SetWindowLongPtrW(h, GWL_STYLE, style);
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let ex = (ex | WS_EX_TOOLWINDOW as isize)
                & !(WS_EX_APPWINDOW as isize)
                & !(WS_EX_TOPMOST as isize)
                & !(WS_EX_WINDOWEDGE as isize)
                & !(WS_EX_DLGMODALFRAME as isize);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
            if let Some((x, y, w, hh)) = client_screen {
                SetWindowPos(
                    h,
                    HWND_BOTTOM,
                    x,
                    y,
                    w,
                    hh,
                    SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            } else {
                SetWindowPos(
                    h,
                    HWND_BOTTOM,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
    }
}

/// 用系统默认程序打开文件/文件夹。
pub fn open_path(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let file = wide_os(path.as_os_str());
        let verb = wide("open");
        let ret = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (ret as isize) > 32 {
            Ok(())
        } else {
            Err(format!("无法打开：{}", path.display()))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("仅支持 Windows".into())
    }
}

/// 在资源管理器中定位并选中目标。
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut param = std::ffi::OsString::from("/select,\"");
        param.push(path.as_os_str());
        param.push("\"");
        Command::new("explorer.exe")
            .arg(param)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("打开资源管理器失败：{e}"))
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("仅支持 Windows".into())
    }
}

/// 删除到回收站（复用文件管理现有实现）。
pub fn recycle(paths: &[PathBuf]) -> Result<(), String> {
    crate::files::move_many_to_recycle_bin(paths)
}

/// 直接设置窗口屏幕矩形（物理像素），非阻塞；用于手动标题栏拖动与右下角缩放，避免在 GPUI 回调里进入系统模态循环。
pub fn set_window_rect(hwnd: isize, x: i32, y: i32, w: i32, h: i32) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
        };
        if hwnd == 0 {
            return;
        }
        unsafe {
            SetWindowPos(
                hwnd as *mut std::ffi::c_void,
                std::ptr::null_mut(),
                x,
                y,
                w.max(1),
                h.max(1),
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, x, y, w, h);
    }
}

/// 窗口屏幕矩形（物理像素）：left, top, right, bottom。
pub fn window_rect(hwnd: isize) -> Option<(i32, i32, i32, i32)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
        if hwnd == 0 {
            return None;
        }
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if unsafe { GetWindowRect(hwnd as *mut std::ffi::c_void, &mut r) } == 0 {
            return None;
        }
        Some((r.left, r.top, r.right, r.bottom))
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        None
    }
}

/// 鼠标左键当前是否按下（跨窗口拖拽结束时判断释放用）。
pub fn left_button_down() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        (unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } as u16 & 0x8000) != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 屏幕光标位置（物理像素）。
pub fn cursor_pos() -> Option<(i32, i32)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut pt = POINT { x: 0, y: 0 };
        if unsafe { GetCursorPos(&mut pt) } == 0 {
            return None;
        }
        Some((pt.x, pt.y))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_dir_and_monitors_are_detected() {
        let dir = desktop_dir();
        assert!(!dir.as_os_str().is_empty());
        let monitors = monitors();
        assert!(!monitors.is_empty());
        assert!(monitors.iter().any(|m| m.primary));
        assert!(monitors.iter().all(|m| m.bounds.w > 0.0 && m.bounds.h > 0.0));
        let work = primary_work_area();
        assert!(work.w > 0.0 && work.h > 0.0);
    }
}
