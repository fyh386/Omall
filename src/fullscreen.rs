//! 窗口真全屏：Win32 下把窗口切为覆盖整个显示器的无边框置顶窗口（覆盖任务栏），
//! 而非仅修改窗口尺寸的“软件全屏”。

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use gpui_kit::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, GetWindowRect, GWL_EXSTYLE, GWL_STYLE, HWND_NOTOPMOST, HWND_TOPMOST,
        IsZoomed, SW_MAXIMIZE, SW_SHOWNORMAL, SWP_FRAMECHANGED, SWP_SHOWWINDOW, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, WS_CAPTION, WS_EX_CLIENTEDGE, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
    };

    #[derive(Clone, Copy)]
    struct Saved {
        style: isize,
        ex_style: isize,
        rect: (i32, i32, i32, i32),
        maximized: bool,
    }

    static SAVED: Mutex<Option<HashMap<isize, Saved>>> = Mutex::new(None);

    fn hwnd(window: &Window) -> Option<HWND> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
            _ => None,
        }
    }

    pub fn is_fullscreen(window: &Window) -> bool {
        let Some(hwnd) = hwnd(window) else {
            return false;
        };
        let key = hwnd as isize;
        SAVED
            .lock()
            .ok()
            .and_then(|map| map.as_ref().map(|m| m.contains_key(&key)))
            .unwrap_or(false)
    }

    pub fn enter(window: &Window) -> bool {
        let Some(hwnd) = hwnd(window) else {
            return false;
        };
        let key = hwnd as isize;
        {
            let Ok(mut guard) = SAVED.lock() else {
                return false;
            };
            let map = guard.get_or_insert_with(HashMap::new);
            if map.contains_key(&key) {
                return true;
            }
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
            let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
            let mut rc = windows_sys::Win32::Foundation::RECT::default();
            unsafe { GetWindowRect(hwnd, &mut rc) };
            let maximized = unsafe { IsZoomed(hwnd) } != 0;
            map.insert(
                key,
                Saved {
                    style,
                    ex_style,
                    rect: (rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top),
                    maximized,
                },
            );
        }
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let ok = unsafe { GetMonitorInfoW(monitor, &mut info) } != 0;
        if !ok {
            exit(window);
            return false;
        }
        let rc = info.rcMonitor;
        let old_style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
        let old_ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        let style = ((old_style
            & !(WS_OVERLAPPEDWINDOW | WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MAXIMIZEBOX
                | WS_MINIMIZEBOX))
            | WS_POPUP
            | WS_VISIBLE) as isize;
        let ex_style = (old_ex & !(WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE)) as isize;
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                rc.left,
                rc.top,
                rc.right - rc.left,
                rc.bottom - rc.top,
                SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
        }
        true
    }

    pub fn exit(window: &Window) -> bool {
        let Some(hwnd) = hwnd(window) else {
            return false;
        };
        let key = hwnd as isize;
        let saved = {
            let Ok(mut guard) = SAVED.lock() else {
                return false;
            };
            guard
                .as_mut()
                .and_then(|map| map.remove(&key))
        };
        let Some(saved) = saved else {
            return false;
        };
        let (x, y, cx, cy) = saved.rect;
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_STYLE, saved.style);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, saved.ex_style);
            SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                x,
                y,
                cx,
                cy,
                SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
            ShowWindow(
                hwnd,
                if saved.maximized { SW_MAXIMIZE } else { SW_SHOWNORMAL },
            );
        }
        true
    }

    pub fn toggle(window: &Window) -> bool {
        if is_fullscreen(window) {
            exit(window);
            false
        } else {
            enter(window)
        }
    }
}

#[cfg(windows)]
pub use imp::{exit, is_fullscreen, toggle};

#[cfg(not(windows))]
pub fn is_fullscreen(window: &gpui_kit::Window) -> bool {
    window.is_fullscreen()
}

#[cfg(not(windows))]
pub fn enter(window: &gpui_kit::Window) -> bool {
    window.toggle_fullscreen();
    true
}

#[cfg(not(windows))]
pub fn exit(window: &gpui_kit::Window) -> bool {
    window.toggle_fullscreen();
    true
}

#[cfg(not(windows))]
pub fn toggle(window: &gpui_kit::Window) -> bool {
    window.toggle_fullscreen();
    window.is_fullscreen()
}
