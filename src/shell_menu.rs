//! 原生 Shell 右键菜单：通过 IContextMenu 枚举文件 / 文件夹背景菜单并回传纯数据，
//! 由 omall 自绘菜单渲染。每次右键都有独立的 STA 线程创建并持有 IContextMenu，
//! 触发命令时由同一线程按原始命令偏移调用，避免共用线程被单个慢扩展卡死或偏移错位。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use crate::logging;

const BUILD_TIMEOUT_MS: u64 = 4000;

/// 多个 Shell 扩展并非线程安全，同一进程内同一时刻只允许一次菜单创建/枚举；
/// 忙时本次放弃（不影响已打开的菜单，也不会阻塞 UI）。
static BUILDING: AtomicBool = AtomicBool::new(false);

struct BuildGuard;

impl BuildGuard {
    fn acquire() -> Option<Self> {
        if BUILDING
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            Some(Self)
        } else {
            None
        }
    }
}

impl Drop for BuildGuard {
    fn drop(&mut self) {
        BUILDING.store(false, Ordering::SeqCst);
    }
}
/// 菜单对象线程等待点击的最长时间；模型全部释放时通道断开会立即退出。
const INVOKE_WAIT_SECS: u64 = 600;

#[derive(Clone, Debug, Default)]
pub struct ShellMenuEntry {
    pub label: String,
    pub separator: bool,
    pub enabled: bool,
    pub checked: bool,
    /// 相对 IContextMenu 起始命令号的偏移；仅叶子项有值。
    pub command: Option<u32>,
    pub children: Vec<ShellMenuEntry>,
}

#[derive(Clone)]
pub struct ShellMenuModel {
    pub entries: Vec<ShellMenuEntry>,
    pub paths: Vec<PathBuf>,
    pub background: Option<PathBuf>,
    invoker: Option<Sender<u32>>,
}

impl ShellMenuModel {
    /// 在持有 IContextMenu 的原线程上触发对应命令偏移。
    pub fn invoke(&self, command: u32) {
        if let Some(tx) = &self.invoker {
            let _ = tx.send(command);
        }
    }
}

fn spawn_build(
    paths: Vec<PathBuf>,
    background: Option<PathBuf>,
) -> Option<(Receiver<Option<Vec<ShellMenuEntry>>>, Sender<u32>)> {
    let (res_tx, res_rx) = mpsc::channel();
    let (cmd_tx, cmd_rx) = mpsc::channel::<u32>();
    std::thread::Builder::new()
        .name("omall-shell-menu".into())
        .spawn(move || {
            let started = Instant::now();
            let com = imp::init_com();
            let Some(guard) = BuildGuard::acquire() else {
                logging::warn("shell-menu another build in progress, skip");
                if com {
                    imp::uninit_com();
                }
                let _ = res_tx.send(None);
                return;
            };
            let Some(built) = imp::create_menu(&paths, background.as_deref()) else {
                logging::warn(format!(
                    "shell-menu create_menu failed files={} bg={} elapsed={}ms",
                    paths.len(),
                    background.is_some(),
                    started.elapsed().as_millis()
                ));
                drop(guard);
                if com {
                    imp::uninit_com();
                }
                let _ = res_tx.send(None);
                return;
            };
            let entries = built.entries();
            if entries.is_empty() {
                logging::warn(format!(
                    "shell-menu enumerated 0 entries files={} bg={} elapsed={}ms",
                    paths.len(),
                    background.is_some(),
                    started.elapsed().as_millis()
                ));
                drop(built);
                drop(guard);
                if com {
                    imp::uninit_com();
                }
                let _ = res_tx.send(None);
                return;
            }
            logging::info(format!(
                "shell-menu built entries={} files={} bg={} elapsed={}ms",
                entries.len(),
                paths.len(),
                background.is_some(),
                started.elapsed().as_millis()
            ));
            let _ = res_tx.send(Some(entries));
            // 枚举阶段结束即可放锁，等待点击期间不阻塞下一次菜单创建。
            drop(guard);
            if let Ok(offset) = cmd_rx.recv_timeout(Duration::from_secs(INVOKE_WAIT_SECS)) {
                logging::info(format!("shell-menu invoke offset={offset}"));
                imp::invoke_command(&built, offset);
            }
            drop(built);
            if com {
                imp::uninit_com();
            }
        })
        .ok()?;
    Some((res_rx, cmd_tx))
}

/// 同步枚举原生 Shell 上下文菜单（测试用）；paths 为空时使用 background 目录的背景菜单。
pub fn build(paths: &[PathBuf], background: Option<PathBuf>) -> Option<ShellMenuModel> {
    let (res_rx, cmd_tx) = spawn_build(paths.to_vec(), background.clone())?;
    match res_rx.recv_timeout(Duration::from_millis(BUILD_TIMEOUT_MS)) {
        Ok(Some(entries)) if !entries.is_empty() => Some(ShellMenuModel {
            entries,
            paths: paths.to_vec(),
            background,
            invoker: Some(cmd_tx),
        }),
        _ => None,
    }
}

/// 异步枚举：立即返回，结果（可能为 None）通过 done 回传，避免阻塞 UI 渲染。
pub fn build_async(
    paths: Vec<PathBuf>,
    background: Option<PathBuf>,
    done: Sender<Option<ShellMenuModel>>,
) {
    logging::info(format!(
        "shell-menu build_async start files={} bg={} sample={}",
        paths.len(),
        background.is_some(),
        paths
            .first()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
    ));
    let Some((res_rx, cmd_tx)) = spawn_build(paths.clone(), background.clone()) else {
        logging::warn("shell-menu spawn_build failed");
        let _ = done.send(None);
        return;
    };
    let _ = std::thread::Builder::new()
        .name("omall-shell-wait".into())
        .spawn(move || {
            let started = Instant::now();
            let model = match res_rx.recv_timeout(Duration::from_millis(BUILD_TIMEOUT_MS)) {
                Ok(Some(entries)) if !entries.is_empty() => Some(ShellMenuModel {
                    entries,
                    paths,
                    background,
                    invoker: Some(cmd_tx),
                }),
                Ok(_) => {
                    logging::warn(format!(
                        "shell-menu waiter got none elapsed={}ms",
                        started.elapsed().as_millis()
                    ));
                    None
                }
                Err(e) => {
                    logging::warn(format!(
                        "shell-menu wait failed ({e}) timeout={}ms",
                        BUILD_TIMEOUT_MS
                    ));
                    None
                }
            };
            if let Some(model) = &model {
                logging::info(format!(
                    "shell-menu waiter deliver entries={} elapsed={}ms",
                    model.entries.len(),
                    started.elapsed().as_millis()
                ));
            }
            let _ = done.send(model);
        });
}

#[cfg(windows)]
mod imp {
    use super::ShellMenuEntry;
    use std::path::{Path, PathBuf};
    use std::ptr;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
        CoUninitialize, IBindCtx,
    };
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        CMF_NORMAL, CMINVOKECOMMANDINFO, IContextMenu, ILFindLastID, IShellFolder,
        SHGetDesktopFolder,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW,
        MFS_CHECKED, MFS_DISABLED, MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING,
        MIIM_SUBMENU, SW_SHOWNORMAL,
    };
    use windows::core::{PCSTR, PCWSTR, PWSTR};

    use crate::logging;

    const ID_CMD_FIRST: u32 = 0x100;
    const ID_CMD_LAST: u32 = 0x7FFF;

    pub(super) struct BuiltMenu {
        menu: IContextMenu,
        hmenu: HMENU,
        id_cmd_first: u32,
    }

    impl BuiltMenu {
        pub(super) fn entries(&self) -> Vec<ShellMenuEntry> {
            enumerate(self.hmenu, self.id_cmd_first, 0)
        }
    }

    impl Drop for BuiltMenu {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyMenu(self.hmenu);
            }
        }
    }

    pub(super) fn init_com() -> bool {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        hr.is_ok()
    }

    pub(super) fn uninit_com() {
        unsafe { CoUninitialize() };
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn parse_pidl(desktop: &IShellFolder, path: &Path) -> Option<*mut ITEMIDLIST> {
        let wide_path = wide(&path.to_string_lossy());
        let mut pidl: *mut ITEMIDLIST = ptr::null_mut();
        let mut attrs = 0u32;
        let ctx: Option<&IBindCtx> = None;
        let res = unsafe {
            desktop.ParseDisplayName(
                HWND(ptr::null_mut()),
                ctx,
                PCWSTR(wide_path.as_ptr()),
                None,
                &mut pidl,
                &mut attrs,
            )
        };
        if let Err(ref e) = res {
            logging::warn(format!(
                "shell-menu ParseDisplayName failed path={} err={e}",
                path.display()
            ));
        }
        if res.is_err() || pidl.is_null() {
            None
        } else {
            Some(pidl)
        }
    }

    fn free_pidl(pidl: *mut ITEMIDLIST) {
        unsafe { CoTaskMemFree(Some(pidl as *const core::ffi::c_void)) };
    }

    fn create_context_menu(paths: &[PathBuf], background: Option<&Path>) -> Option<IContextMenu> {
        let desktop = match unsafe { SHGetDesktopFolder() } {
            Ok(d) => d,
            Err(e) => {
                logging::warn(format!("shell-menu SHGetDesktopFolder failed err={e}"));
                return None;
            }
        };
        let ctx: Option<&IBindCtx> = None;
        if paths.is_empty() {
            let dir = background?;
            let dir_pidl = parse_pidl(&desktop, dir)?;
            let bound: windows::core::Result<IShellFolder> =
                unsafe { desktop.BindToObject(dir_pidl, ctx) };
            free_pidl(dir_pidl);
            let dir_folder = match bound {
                Ok(f) => f,
                Err(e) => {
                    logging::warn(format!(
                        "shell-menu BindToObject(bg) failed dir={} err={e}",
                        dir.display()
                    ));
                    return None;
                }
            };
            let menu: IContextMenu =
                match unsafe { dir_folder.CreateViewObject(HWND(ptr::null_mut())) } {
                    Ok(m) => m,
                    Err(e) => {
                        logging::warn(format!("shell-menu CreateViewObject failed err={e}"));
                        return None;
                    }
                };
            return Some(menu);
        }
        let parent = match paths.first().and_then(|p| p.parent()) {
            Some(parent) => parent,
            None => {
                logging::warn("shell-menu no parent directory");
                return None;
            }
        };
        if paths.iter().any(|p| p.parent() != Some(parent)) {
            logging::warn("shell-menu paths span multiple parents");
            return None;
        }
        let parent_pidl = parse_pidl(&desktop, parent)?;
        let bound: windows::core::Result<IShellFolder> =
            unsafe { desktop.BindToObject(parent_pidl, ctx) };
        free_pidl(parent_pidl);
        let folder = match bound {
            Ok(f) => f,
            Err(e) => {
                logging::warn(format!(
                    "shell-menu BindToObject(parent) failed dir={} err={e}",
                    parent.display()
                ));
                return None;
            }
        };
        let mut full: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
        let mut child: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
        for path in paths {
            let Some(pidl) = parse_pidl(&desktop, path) else {
                for p in full {
                    free_pidl(p);
                }
                return None;
            };
            full.push(pidl);
            let last = unsafe { ILFindLastID(pidl) };
            child.push(last as *const ITEMIDLIST);
        }
        let result: windows::core::Result<IContextMenu> =
            unsafe { folder.GetUIObjectOf(HWND(ptr::null_mut()), &child, None) };
        for p in full {
            free_pidl(p);
        }
        match result {
            Ok(menu) => Some(menu),
            Err(e) => {
                logging::warn(format!(
                    "shell-menu GetUIObjectOf failed count={} err={e}",
                    child.len()
                ));
                None
            }
        }
    }

    pub(super) fn create_menu(paths: &[PathBuf], background: Option<&Path>) -> Option<BuiltMenu> {
        let menu = create_context_menu(paths, background)?;
        let hmenu = unsafe { CreatePopupMenu().ok()? };
        let ok = unsafe { menu.QueryContextMenu(hmenu, 0, ID_CMD_FIRST, ID_CMD_LAST, CMF_NORMAL) }
            .ok()
            .is_ok();
        if !ok {
            logging::warn("shell-menu QueryContextMenu failed");
            unsafe {
                let _ = DestroyMenu(hmenu);
            }
            return None;
        }
        Some(BuiltMenu {
            menu,
            hmenu,
            id_cmd_first: ID_CMD_FIRST,
        })
    }

    fn enumerate(hmenu: HMENU, id_first: u32, depth: u32) -> Vec<ShellMenuEntry> {
        if depth > 4 {
            return Vec::new();
        }
        let count = unsafe { GetMenuItemCount(Some(hmenu)) };
        let mut out = Vec::new();
        for pos in 0..count.max(0) as u32 {
            let mut mii = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_STRING | MIIM_SUBMENU,
                ..Default::default()
            };
            let mut buf = [0u16; 512];
            mii.dwTypeData = PWSTR(buf.as_mut_ptr());
            mii.cch = buf.len() as u32;
            if unsafe { GetMenuItemInfoW(hmenu, pos, true, &mut mii) }.is_err() {
                continue;
            }
            if mii.fType.0 & MFT_SEPARATOR.0 != 0 {
                out.push(ShellMenuEntry {
                    separator: true,
                    ..Default::default()
                });
                continue;
            }
            let text_len = (mii.cch as usize).min(buf.len());
            let raw = String::from_utf16_lossy(&buf[..text_len]);
            let label = raw.replace('&', "").trim().to_string();
            if label.is_empty() {
                continue;
            }
            let state = mii.fState.0;
            let enabled = state & MFS_DISABLED.0 == 0;
            let checked = state & MFS_CHECKED.0 != 0;
            let children = if !mii.hSubMenu.0.is_null() {
                enumerate(mii.hSubMenu, id_first, depth + 1)
            } else {
                Vec::new()
            };
            let command = if children.is_empty() {
                Some(mii.wID.wrapping_sub(id_first))
            } else {
                None
            };
            out.push(ShellMenuEntry {
                label,
                separator: false,
                enabled,
                checked,
                command,
                children,
            });
        }
        out
    }

    pub(super) fn invoke_command(built: &BuiltMenu, command: u32) {
        let info = CMINVOKECOMMANDINFO {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
            fMask: 0,
            hwnd: HWND(ptr::null_mut()),
            lpVerb: PCSTR(command as usize as *const u8),
            lpParameters: PCSTR(ptr::null()),
            lpDirectory: PCSTR(ptr::null()),
            nShow: SW_SHOWNORMAL.0,
            dwHotKey: 0,
            hIcon: windows::Win32::Foundation::HANDLE(ptr::null_mut()),
        };
        let _ = unsafe { built.menu.InvokeCommand(&info) };
    }
}

#[cfg(not(windows))]
mod imp {
    use super::ShellMenuEntry;
    use std::path::{Path, PathBuf};

    pub(super) struct BuiltMenu;

    impl BuiltMenu {
        pub(super) fn entries(&self) -> Vec<ShellMenuEntry> {
            Vec::new()
        }
    }

    pub(super) fn init_com() -> bool {
        false
    }
    pub(super) fn uninit_com() {}
    pub(super) fn create_menu(_paths: &[PathBuf], _background: Option<&Path>) -> Option<BuiltMenu> {
        None
    }
    pub(super) fn invoke_command(_built: &BuiltMenu, _command: u32) {}
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn builds_shell_menu_for_temp_file_without_panicking() {
        let dir = std::env::temp_dir().join(format!("omall_shell_menu_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("demo.txt");
        let _ = std::fs::write(&file, b"demo");
        // 某些受限环境下 Shell 不可用，返回 None 也视为通过；重点是不崩溃且能拿到条目结构。
        if let Some(model) = super::build(&[file.clone()], None) {
            assert!(!model.entries.is_empty());
            assert_eq!(model.paths, vec![file.clone()]);
        }
        if let Some(model) = super::build(&[], Some(dir.clone())) {
            assert!(!model.entries.is_empty());
            assert_eq!(model.background, Some(dir.clone()));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_shell_menu_for_manifest_path_and_async() {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        if let Some(model) = super::build(&[manifest.clone()], None) {
            assert!(!model.entries.is_empty());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        super::build_async(vec![manifest], None, tx);
        match rx.recv_timeout(std::time::Duration::from_secs(8)) {
            Ok(Some(model)) => assert!(!model.entries.is_empty()),
            Ok(None) => {}
            Err(e) => panic!("async shell menu result not delivered: {e}"),
        }
    }
}
