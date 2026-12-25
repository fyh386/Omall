//! 自定义标题栏窗口：将客户区铺满整个窗口并接管边框命中，去掉 Win10 左右/底部 DWM 黑边。

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT,
        HTBOTTOMRIGHT, HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON, HTRIGHT, HTTOP, HTTOPLEFT,
        HTTOPRIGHT, IsZoomed, NCCALCSIZE_PARAMS, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WM_NCACTIVATE,
        WM_NCCALCSIZE, WM_NCHITTEST, WM_NCPAINT, WM_NCDESTROY, WNDPROC,
    };

    struct FrameState {
        prev: isize,
        edge: i32,
    }

    static STATES: OnceLock<Mutex<HashMap<isize, FrameState>>> = OnceLock::new();

    fn states() -> &'static Mutex<HashMap<isize, FrameState>> {
        STATES.get_or_init(|| Mutex::new(HashMap::new()))
    }

    unsafe extern "system" fn frame_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let state = states()
            .lock()
            .ok()
            .and_then(|m| m.get(&(hwnd as isize)).map(|s| (s.prev, s.edge)));
        let Some((prev, edge)) = state else {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        };
        let prev_proc: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(prev) };
        match msg {
            WM_NCCALCSIZE => {
                let rect_ptr: *mut RECT = if wparam == 0 {
                    lparam as *mut RECT
                } else {
                    unsafe { &raw mut (*(lparam as *mut NCCALCSIZE_PARAMS)).rgrc[0] }
                };
                let saved = if rect_ptr.is_null() {
                    None
                } else {
                    Some(unsafe { *rect_ptr })
                };
                let result = unsafe { CallWindowProcW(prev_proc, hwnd, msg, wparam, lparam) };
                if unsafe { IsZoomed(hwnd) } == 0
                    && let (Some(saved), false) = (saved, rect_ptr.is_null())
                {
                    unsafe { *rect_ptr = saved };
                }
                result
            }
            WM_NCACTIVATE => 1,
            WM_NCPAINT => 0,
            WM_NCDESTROY => {
                let result = unsafe { CallWindowProcW(prev_proc, hwnd, msg, wparam, lparam) };
                if let Ok(mut m) = states().lock() {
                    m.remove(&(hwnd as isize));
                }
                result
            }
            WM_NCHITTEST => {
                let result = unsafe { CallWindowProcW(prev_proc, hwnd, msg, wparam, lparam) };
                if unsafe { IsZoomed(hwnd) } != 0 {
                    return result;
                }
                let hit = result as u32;
                if matches!(hit, HTCLOSE | HTMINBUTTON | HTMAXBUTTON) {
                    return result;
                }
                let mut rect = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
                    return result;
                }
                let x = (lparam & 0xffff) as i16 as i32;
                let y = ((lparam >> 16) & 0xffff) as i16 as i32;
                let on_left = x < rect.left + edge;
                let on_right = x >= rect.right - edge;
                let on_top = y < rect.top + edge;
                let on_bottom = y >= rect.bottom - edge;
                let edge_hit = match (on_top, on_bottom, on_left, on_right) {
                    (true, _, true, _) => HTTOPLEFT,
                    (true, _, _, true) => HTTOPRIGHT,
                    (_, true, true, _) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, _, _, _) => HTTOP,
                    (_, true, _, _) => HTBOTTOM,
                    (_, _, true, _) => HTLEFT,
                    (_, _, _, true) => HTRIGHT,
                    _ => 0,
                };
                if edge_hit != 0 {
                    edge_hit as LRESULT
                } else {
                    result
                }
            }
            _ => unsafe { CallWindowProcW(prev_proc, hwnd, msg, wparam, lparam) },
        }
    }

    pub fn install(hwnd: isize, edge: i32) {
        if hwnd == 0 {
            return;
        }
        let key = hwnd;
        let mut map = match states().lock() {
            Ok(m) => m,
            Err(_) => return,
        };
        if map.contains_key(&key) {
            return;
        }
        let edge = edge.max(4);
        let prev = unsafe {
            SetWindowLongPtrW(
                hwnd as HWND,
                GWLP_WNDPROC,
                frame_proc as *const () as isize,
            )
        };
        if prev == 0 {
            return;
        }
        map.insert(key, FrameState { prev, edge });
        drop(map);
        unsafe {
            SetWindowPos(
                hwnd as HWND,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

#[cfg(windows)]
pub fn install(window: &gpui_kit::Window) {
    let hwnd = crate::tray::window_hwnd(window);
    let scale: f32 = window.scale_factor();
    imp::install(hwnd, (6.0_f32 * scale).round() as i32);
}

#[cfg(not(windows))]
pub fn install(_window: &gpui_kit::Window) {}
