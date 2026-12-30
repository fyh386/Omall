//! 原生 Shell 右键菜单：通过 IContextMenu 枚举文件 / 文件夹背景菜单并回传纯数据，
//! 由 omall 自绘菜单渲染；枚举在独立 STA 线程完成，触发动词时再起独立线程重建并执行，
//! 避免占用 UI 线程 COM，也避免属性等模态动词阻塞后续菜单生成。

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

const BUILD_TIMEOUT_MS: u64 = 4000;

#[derive(Clone, Debug, Default)]
pub struct ShellMenuEntry {
    pub label: String,
    pub separator: bool,
    pub enabled: bool,
    pub checked: bool,
    /// 相对 IContextMenu 起始命令号的偏移；仅叶子项有值。
    pub command: Option<u32>,
    /// 通过 GetCommandString(GCS_VERBW) 取得的稳定动词标识；优先用它触发，避免重建后偏移错位。
    pub verb: Option<String>,
    pub children: Vec<ShellMenuEntry>,
}

#[derive(Clone, Debug, Default)]
pub struct ShellMenuModel {
    pub entries: Vec<ShellMenuEntry>,
    pub paths: Vec<PathBuf>,
    pub background: Option<PathBuf>,
}

struct BuildRequest {
    paths: Vec<PathBuf>,
    background: Option<PathBuf>,
    reply: Sender<Option<Vec<ShellMenuEntry>>>,
}

fn worker_tx() -> Option<&'static Sender<BuildRequest>> {
    static TX: OnceLock<Option<Sender<BuildRequest>>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<BuildRequest>();
        std::thread::Builder::new()
            .name("omall-shell-menu".into())
            .spawn(move || worker(rx))
            .ok()
            .map(|_| tx)
    })
    .as_ref()
}

fn worker(rx: Receiver<BuildRequest>) {
    imp::init_com();
    while let Ok(req) = rx.recv() {
        let entries = imp::build_entries(&req.paths, req.background.as_deref());
        let _ = req.reply.send(entries);
    }
}

fn request_build(
    paths: &[PathBuf],
    background: Option<PathBuf>,
) -> Option<Receiver<Option<Vec<ShellMenuEntry>>>> {
    let tx = worker_tx()?;
    let (reply_tx, reply_rx) = mpsc::channel();
    tx.send(BuildRequest {
        paths: paths.to_vec(),
        background,
        reply: reply_tx,
    })
    .ok()?;
    Some(reply_rx)
}

/// 同步枚举原生 Shell 上下文菜单（测试用）；paths 为空时使用 background 目录的背景菜单。
pub fn build(paths: &[PathBuf], background: Option<PathBuf>) -> Option<ShellMenuModel> {
    let reply_rx = request_build(paths, background.clone())?;
    match reply_rx.recv_timeout(Duration::from_millis(BUILD_TIMEOUT_MS)) {
        Ok(Some(entries)) if !entries.is_empty() => Some(ShellMenuModel {
            entries,
            paths: paths.to_vec(),
            background,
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
    let Some(reply_rx) = request_build(&paths, background.clone()) else {
        let _ = done.send(None);
        return;
    };
    let _ = std::thread::Builder::new()
        .name("omall-shell-wait".into())
        .spawn(move || {
            let model = match reply_rx.recv_timeout(Duration::from_millis(BUILD_TIMEOUT_MS)) {
                Ok(Some(entries)) if !entries.is_empty() => Some(ShellMenuModel {
                    entries,
                    paths,
                    background,
                }),
                _ => None,
            };
            let _ = done.send(model);
        });
}

/// 触发原生命令：在独立 STA 线程重建同一上下文并触发；优先使用稳定动词，其次命令偏移。
pub fn invoke(
    paths: Vec<PathBuf>,
    background: Option<PathBuf>,
    command: u32,
    verb: Option<String>,
) {
    let _ = std::thread::Builder::new()
        .name("omall-shell-invoke".into())
        .spawn(move || {
            imp::init_com();
            if let Some(menu) = imp::create_menu(&paths, background.as_deref()) {
                match verb {
                    Some(v) if !v.is_empty() && v.is_ascii() => imp::invoke_verb(&menu, &v),
                    _ => imp::invoke_command(&menu, command),
                }
            }
        });
}

#[cfg(windows)]
mod imp {
    use super::ShellMenuEntry;
    use std::path::{Path, PathBuf};
    use std::ptr;

    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, IBindCtx,
    };
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        CMF_NORMAL, CMINVOKECOMMANDINFO, GCS_VERBW, IContextMenu, ILFindLastID, IShellFolder,
        SHGetDesktopFolder,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW,
        MFS_CHECKED, MFS_DISABLED, MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING,
        MIIM_SUBMENU, SW_SHOWNORMAL,
    };
    use windows::core::{PCSTR, PCWSTR, PSTR, PWSTR};

    const ID_CMD_FIRST: u32 = 0x100;
    const ID_CMD_LAST: u32 = 0x7FFF;

    pub(super) struct BuiltMenu {
        menu: IContextMenu,
        hmenu: HMENU,
        id_cmd_first: u32,
    }

    impl Drop for BuiltMenu {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyMenu(self.hmenu);
            }
        }
    }

    pub(super) fn init_com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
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
        let desktop = unsafe { SHGetDesktopFolder().ok()? };
        let ctx: Option<&IBindCtx> = None;
        if paths.is_empty() {
            let dir = background?;
            let dir_pidl = parse_pidl(&desktop, dir)?;
            let bound: windows::core::Result<IShellFolder> =
                unsafe { desktop.BindToObject(dir_pidl, ctx) };
            free_pidl(dir_pidl);
            let dir_folder = bound.ok()?;
            let menu: IContextMenu =
                unsafe { dir_folder.CreateViewObject(HWND(ptr::null_mut())) }.ok()?;
            return Some(menu);
        }
        let parent = paths.first()?.parent()?;
        if paths.iter().any(|p| p.parent() != Some(parent)) {
            return None;
        }
        let parent_pidl = parse_pidl(&desktop, parent)?;
        let bound: windows::core::Result<IShellFolder> =
            unsafe { desktop.BindToObject(parent_pidl, ctx) };
        free_pidl(parent_pidl);
        let folder = bound.ok()?;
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
        result.ok()
    }

    pub(super) fn create_menu(paths: &[PathBuf], background: Option<&Path>) -> Option<BuiltMenu> {
        let menu = create_context_menu(paths, background)?;
        let hmenu = unsafe { CreatePopupMenu().ok()? };
        let ok = unsafe { menu.QueryContextMenu(hmenu, 0, ID_CMD_FIRST, ID_CMD_LAST, CMF_NORMAL) }
            .ok()
            .is_ok();
        if !ok {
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

    pub(super) fn build_entries(
        paths: &[PathBuf],
        background: Option<&Path>,
    ) -> Option<Vec<ShellMenuEntry>> {
        let built = create_menu(paths, background)?;
        let entries = enumerate(&built.menu, built.hmenu, built.id_cmd_first, 0);
        if entries.is_empty() {
            None
        } else {
            Some(entries)
        }
    }

    fn command_verb(menu: &IContextMenu, offset: u32) -> Option<String> {
        let mut buf = [0u16; 256];
        let ok = unsafe {
            menu.GetCommandString(
                offset as usize,
                GCS_VERBW,
                None,
                PSTR(buf.as_mut_ptr() as *mut u8),
                buf.len() as u32,
            )
        };
        if ok.is_err() {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let verb = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        (!verb.is_empty()).then_some(verb)
    }

    fn enumerate(
        menu: &IContextMenu,
        hmenu: HMENU,
        id_first: u32,
        depth: u32,
    ) -> Vec<ShellMenuEntry> {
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
                enumerate(menu, mii.hSubMenu, id_first, depth + 1)
            } else {
                Vec::new()
            };
            let (command, verb) = if children.is_empty() {
                let offset = mii.wID.wrapping_sub(id_first);
                (Some(offset), command_verb(menu, offset))
            } else {
                (None, None)
            };
            out.push(ShellMenuEntry {
                label,
                separator: false,
                enabled,
                checked,
                command,
                verb,
                children,
            });
        }
        out
    }

    pub(super) fn invoke_verb(built: &BuiltMenu, verb: &str) {
        let Ok(cverb) = std::ffi::CString::new(verb) else {
            return;
        };
        let info = CMINVOKECOMMANDINFO {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
            fMask: 0,
            hwnd: HWND(ptr::null_mut()),
            lpVerb: PCSTR(cverb.as_ptr() as *const u8),
            lpParameters: PCSTR(ptr::null()),
            lpDirectory: PCSTR(ptr::null()),
            nShow: SW_SHOWNORMAL.0,
            dwHotKey: 0,
            hIcon: windows::Win32::Foundation::HANDLE(ptr::null_mut()),
        };
        let _ = unsafe { built.menu.InvokeCommand(&info) };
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

    pub(super) fn init_com() {}
    pub(super) fn create_menu(_paths: &[PathBuf], _background: Option<&Path>) -> Option<BuiltMenu> {
        None
    }
    pub(super) fn build_entries(
        _paths: &[PathBuf],
        _background: Option<&Path>,
    ) -> Option<Vec<ShellMenuEntry>> {
        None
    }
    pub(super) fn invoke_verb(_built: &BuiltMenu, _verb: &str) {}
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
}
