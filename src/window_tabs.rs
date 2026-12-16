//! 跨进程 OneSoft 功能窗口的标签栏数据：枚举同标题前缀的可见顶层窗口，供各窗口互相切换。

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, SetForegroundWindow, ShowWindowAsync, SW_RESTORE,
};

pub const TITLE_PREFIX: &str = "OneSoft | ";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OpenWindowTab {
    pub hwnd: isize,
    pub label: String,
    pub pid: u32,
}

pub fn label_from_title(title: &str) -> Option<&str> {
    title
        .strip_prefix(TITLE_PREFIX)
        .map(str::trim)
        .filter(|label| !label.is_empty())
}

pub fn list() -> Vec<OpenWindowTab> {
    let mut out: Vec<OpenWindowTab> = Vec::new();
    unsafe {
        EnumWindows(
            Some(enum_window),
            &mut out as *mut Vec<OpenWindowTab> as LPARAM,
        );
    }
    out.sort_by(|a, b| {
        a.label
            .cmp(&b.label)
            .then_with(|| a.pid.cmp(&b.pid))
            .then_with(|| a.hwnd.cmp(&b.hwnd))
    });
    out
}

pub fn activate(hwnd: isize) {
    let hwnd = hwnd as HWND;
    unsafe {
        ShowWindowAsync(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn enum_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if unsafe { IsWindowVisible(hwnd) } == 0 {
        return 1;
    }
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return 1;
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 0 {
        return 1;
    }
    let title = String::from_utf16_lossy(&buf[..n as usize]);
    let Some(label) = label_from_title(&title) else {
        return 1;
    };
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    let out = unsafe { &mut *(lparam as *mut Vec<OpenWindowTab>) };
    out.push(OpenWindowTab {
        hwnd: hwnd as isize,
        label: label.to_string(),
        pid,
    });
    1
}

#[cfg(test)]
mod tests {
    use super::label_from_title;

    #[test]
    fn enumeration_returns_valid_labels() {
        for tab in super::list() {
            assert!(!tab.label.is_empty());
            assert_ne!(tab.hwnd, 0);
        }
    }

    #[test]
    fn labels_only_function_windows() {
        assert_eq!(label_from_title("OneSoft | Desktop"), Some("Desktop"));
        assert_eq!(label_from_title("OneSoft |  照片.png "), Some("照片.png"));
        assert_eq!(label_from_title("OneSoft | "), None);
        assert_eq!(label_from_title("OneSoft 设置"), None);
        assert_eq!(label_from_title("其他程序"), None);
    }
}