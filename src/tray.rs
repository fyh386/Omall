//! 系统托盘图标：关闭窗口最小化到任务栏通知区域时显示 omall 图标，
//! 左键恢复主窗口，右键菜单可显示主窗口或退出程序（无需管理员权限）。

use std::cell::RefCell;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, IsIconic, LoadIconW, MF_SEPARATOR, MF_STRING,
    MSG, PostMessageW, PostQuitMessage, PostThreadMessageW, RegisterClassExW, SW_RESTORE, SW_SHOW,
    SetForegroundWindow, ShowWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, TranslateMessage, WNDCLASSEXW, WM_CLOSE, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_RBUTTONUP, WM_QUIT, WS_OVERLAPPED,
};

const WM_TRAYICON: u32 = 0x8000 + 1;
const TRAY_ICON_ID: u32 = 1;
const ID_SHOW: u32 = 1;
const ID_EXIT: u32 = 2;
const MAIN_ICON_RESOURCE: usize = 101;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Restore,
    Quit,
}

struct TrayThreadState {
    main_hwnd: Arc<AtomicIsize>,
    events: Sender<TrayEvent>,
}

thread_local! {
    static STATE: RefCell<Option<TrayThreadState>> = const { RefCell::new(None) };
}

pub struct Tray {
    main_hwnd: Arc<AtomicIsize>,
    hwnd: Arc<AtomicIsize>,
    thread_id: Arc<AtomicU32>,
    stop_requested: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    events_rx: Option<Receiver<TrayEvent>>,
}

impl Tray {
    pub fn new() -> Self {
        Self {
            main_hwnd: Arc::new(AtomicIsize::new(0)),
            hwnd: Arc::new(AtomicIsize::new(0)),
            thread_id: Arc::new(AtomicU32::new(0)),
            stop_requested: Arc::new(AtomicBool::new(false)),
            thread: None,
            events_rx: None,
        }
    }

    /// 显示托盘图标并记住主窗口句柄；线程已在运行时直接复用。
    pub fn show(&mut self, main_hwnd: isize) {
        self.main_hwnd.store(main_hwnd, Ordering::SeqCst);
        if self.thread.as_ref().is_some_and(|h| h.is_finished()) {
            self.thread = None;
            self.events_rx = None;
        }
        if self.thread.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let main = self.main_hwnd.clone();
        let hwnd_slot = self.hwnd.clone();
        let tid_slot = self.thread_id.clone();
        // 每次启动使用独立停止标志，避免旧线程未退出时被新线程复用而失效。
        let stop_requested = Arc::new(AtomicBool::new(false));
        self.stop_requested = stop_requested.clone();
        hwnd_slot.store(0, Ordering::SeqCst);
        tid_slot.store(0, Ordering::SeqCst);
        self.events_rx = Some(rx);
        self.thread = std::thread::Builder::new()
            .name("omall-tray".into())
            .spawn(move || run_tray(main, hwnd_slot, tid_slot, stop_requested, tx))
            .ok();
    }

    pub fn poll(&mut self) -> Vec<TrayEvent> {
        let mut out = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.events_rx {
            loop {
                match rx.try_recv() {
                    Ok(ev) => out.push(ev),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if disconnected {
            self.events_rx = None;
        }
        out
    }

    pub fn stop(&mut self) {
        if let Some(handle) = self.thread.take() {
            self.stop_requested.store(true, Ordering::SeqCst);
            let h = self.hwnd.swap(0, Ordering::SeqCst);
            if h != 0 {
                unsafe {
                    PostMessageW(h as HWND, WM_CLOSE, 0, 0);
                }
            } else {
                let tid = self.thread_id.swap(0, Ordering::SeqCst);
                if tid != 0 {
                    unsafe {
                        PostThreadMessageW(tid, WM_QUIT, 0, 0);
                    }
                }
            }
            // 不阻塞 UI 线程：分离线程等待托盘线程退出并释放资源。
            let _ = std::thread::Builder::new()
                .name("omall-tray-join".into())
                .spawn(move || {
                    let _ = handle.join();
                });
        }
        self.events_rx = None;
    }
}

impl Default for Tray {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 从 GPUI 窗口取得原生 Win32 HWND；失败返回 0。
pub fn window_hwnd(window: &gpui_kit::Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return 0;
    };
    match handle.as_raw() {
        RawWindowHandle::Win32(win) => win.hwnd.get() as isize,
        _ => 0,
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn restore_main() {
    let main = STATE.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|st| st.main_hwnd.load(Ordering::SeqCst))
    });
    let events = STATE.with(|cell| cell.borrow().as_ref().map(|st| st.events.clone()));
    let Some(main) = main else {
        return;
    };
    if main != 0 {
        unsafe {
            let h = main as HWND;
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            } else {
                ShowWindow(h, SW_SHOW);
            }
            SetForegroundWindow(h);
        }
        if let Some(tx) = events {
            let _ = tx.send(TrayEvent::Restore);
        }
    }
}

fn send_event(ev: TrayEvent) {
    let events = STATE.with(|cell| cell.borrow().as_ref().map(|st| st.events.clone()));
    if let Some(tx) = events {
        let _ = tx.send(ev);
    }
}

fn show_menu(owner: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let show = wide(crate::i18n::t("显示主窗口"));
        let exit = wide(crate::i18n::t("退出 omall"));
        AppendMenuW(menu, MF_STRING, ID_SHOW as usize, show.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_STRING, ID_EXIT as usize, exit.as_ptr());
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        SetForegroundWindow(owner);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            owner,
            ptr::null(),
        ) as u32;
        DestroyMenu(menu);
        match cmd {
            ID_SHOW => restore_main(),
            ID_EXIT => send_event(TrayEvent::Quit),
            _ => {}
        }
    }
}

fn remove_icon(hwnd: HWND) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_TRAYICON => {
                let mouse = (lparam as u32) & 0xffff;
                if mouse == WM_LBUTTONUP || mouse == WM_LBUTTONDBLCLK {
                    restore_main();
                } else if mouse == WM_RBUTTONUP {
                    show_menu(hwnd);
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                remove_icon(hwnd);
                STATE.with(|cell| {
                    cell.borrow_mut().take();
                });
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn run_tray(
    main_hwnd: Arc<AtomicIsize>,
    hwnd_slot: Arc<AtomicIsize>,
    tid_slot: Arc<AtomicU32>,
    stop_requested: Arc<AtomicBool>,
    events: Sender<TrayEvent>,
) {
    unsafe {
        tid_slot.store(GetCurrentThreadId(), Ordering::SeqCst);
        if stop_requested.load(Ordering::SeqCst) {
            return;
        }
        let hinst = GetModuleHandleW(ptr::null());
        let class_w = wide("OmallTrayWindow");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(tray_wnd_proc),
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
        let title = wide("omall-tray");
        let hwnd = CreateWindowExW(
            0,
            class_w.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        if stop_requested.load(Ordering::SeqCst) {
            DestroyWindow(hwnd);
            return;
        }
        hwnd_slot.store(hwnd as isize, Ordering::SeqCst);
        STATE.with(|cell| {
            *cell.borrow_mut() = Some(TrayThreadState {
                main_hwnd,
                events,
            });
        });

        let mut icon = LoadIconW(hinst, MAIN_ICON_RESOURCE as *const u16);
        if icon.is_null() {
            icon = LoadIconW(ptr::null_mut(), 32512 as *const u16);
        }
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = icon;
        let tip: Vec<u16> = "omall".encode_utf16().take(127).collect();
        for (i, ch) in tip.iter().enumerate() {
            nid.szTip[i] = *ch;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
