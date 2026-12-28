//! 文件占用查询与解除：使用 Windows Restart Manager（rstrtmgr.dll），仅需标准用户权限。
//! 只查询/关闭实际占用选中文件（文件夹则检查其中的文件）的进程，不结束无关进程。

use std::path::{Path, PathBuf};

pub const MAX_FILES: usize = 400;
pub const MAX_DIRS: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHolder {
    pub pid: u32,
    pub start_low: u32,
    pub start_high: u32,
    pub app_name: String,
    pub service: String,
    pub kind: i32,
}

impl FileHolder {
    pub fn display_name(&self) -> String {
        let app = self.app_name.trim();
        if !app.is_empty() {
            return app.to_string();
        }
        let service = self.service.trim();
        if !service.is_empty() {
            return service.to_string();
        }
        exe_name(self.pid).unwrap_or_else(|| format!("PID {}", self.pid))
    }

    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            1 | 2 => crate::i18n::t("应用"),
            3 => crate::i18n::t("服务"),
            4 => crate::i18n::t("资源管理器"),
            5 => crate::i18n::t("控制台"),
            1000 => crate::i18n::t("关键进程"),
            _ => crate::i18n::t("其他"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct LockReport {
    pub holders: Vec<FileHolder>,
    pub files_checked: usize,
    pub unchecked: usize,
    pub truncated: bool,
}

impl LockReport {
    pub fn is_empty(&self) -> bool {
        self.holders.is_empty()
    }
}

fn wide_null(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn collect_files(paths: &[PathBuf]) -> Result<(Vec<PathBuf>, bool), String> {
    let mut files = Vec::new();
    let mut dirs_seen = 0usize;
    let mut truncated = false;
    for path in paths {
        if !path.exists() {
            return Err(format!("路径不存在：{}", path.display()));
        }
        let meta = std::fs::symlink_metadata(path).map_err(|e| format!("读取路径失败：{e}"))?;
        if meta.is_dir() && !meta.file_type().is_symlink() {
            let mut stack = vec![path.clone()];
            while let Some(dir) = stack.pop() {
                if dirs_seen >= MAX_DIRS || files.len() >= MAX_FILES {
                    truncated = true;
                    break;
                }
                dirs_seen += 1;
                let Ok(rd) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for entry in rd.flatten() {
                    if files.len() >= MAX_FILES {
                        truncated = true;
                        break;
                    }
                    let Ok(kind) = entry.file_type() else {
                        continue;
                    };
                    if kind.is_symlink() {
                        continue;
                    }
                    if kind.is_dir() {
                        if dirs_seen + stack.len() < MAX_DIRS {
                            stack.push(entry.path());
                        } else {
                            truncated = true;
                        }
                    } else {
                        files.push(entry.path());
                    }
                }
            }
        } else {
            files.push(path.clone());
            if files.len() >= MAX_FILES {
                truncated = true;
                break;
            }
        }
    }
    Ok((files, truncated))
}

fn exe_name(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
    };
    unsafe { CloseHandle(handle) };
    if ok == 0 || len == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    Path::new(&full)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

#[cfg(windows)]
mod native {
    use std::path::PathBuf;
    use std::ptr;

    use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::System::RestartManager::{
        CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RM_UNIQUE_PROCESS, RmEndSession, RmForceShutdown,
        RmGetList, RmRegisterResources, RmShutdown, RmShutdownOnlyRegistered, RmStartSession,
    };
    use windows_sys::core::{PCWSTR, PWSTR};

    use super::{FileHolder, LockReport, collect_files, wide_null};

    struct Session(u32);

    impl Session {
        fn start() -> Result<Self, String> {
            let mut handle = 0u32;
            let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
            let code = unsafe { RmStartSession(&mut handle, 0, key.as_mut_ptr() as PWSTR) };
            if code == ERROR_SUCCESS {
                Ok(Self(handle))
            } else {
                Err(format!("无法启动 Restart Manager 会话（错误码 {code}）"))
            }
        }

        fn register_files(&self, files: &[PathBuf]) -> Result<(), u32> {
            let wide: Vec<Vec<u16>> = files.iter().map(|p| wide_null(p)).collect();
            let names: Vec<PCWSTR> = wide.iter().map(|w| w.as_ptr()).collect();
            let code = unsafe {
                RmRegisterResources(
                    self.0,
                    names.len() as u32,
                    names.as_ptr(),
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                )
            };
            if code == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(code)
            }
        }

        fn register_processes(&self, targets: &[RM_UNIQUE_PROCESS]) -> Result<(), u32> {
            let code = unsafe {
                RmRegisterResources(
                    self.0,
                    0,
                    ptr::null(),
                    targets.len() as u32,
                    targets.as_ptr(),
                    0,
                    ptr::null(),
                )
            };
            if code == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(code)
            }
        }

        fn list(&self) -> Result<Vec<RM_PROCESS_INFO>, u32> {
            let mut infos: Vec<RM_PROCESS_INFO> = Vec::new();
            for _ in 0..5 {
                let mut needed = 0u32;
                let mut count = infos.len() as u32;
                let mut reasons = 0u32;
                let ptr = if infos.is_empty() {
                    ptr::null_mut()
                } else {
                    infos.as_mut_ptr()
                };
                let code = unsafe { RmGetList(self.0, &mut needed, &mut count, ptr, &mut reasons) };
                if code == ERROR_MORE_DATA {
                    infos.resize(needed as usize + 4, RM_PROCESS_INFO::default());
                    continue;
                }
                if code == ERROR_SUCCESS {
                    infos.truncate(count as usize);
                    return Ok(infos);
                }
                return Err(code);
            }
            Err(ERROR_MORE_DATA)
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            unsafe {
                let _ = RmEndSession(self.0);
            }
        }
    }

    fn query_files(files: &[PathBuf]) -> Result<Vec<RM_PROCESS_INFO>, u32> {
        let session = Session::start().map_err(|_| 1u32)?;
        session.register_files(files)?;
        session.list()
    }

    fn query_split(files: &[PathBuf], out: &mut Vec<RM_PROCESS_INFO>, unchecked: &mut usize) {
        if files.is_empty() {
            return;
        }
        match query_files(files) {
            Ok(infos) => out.extend(infos),
            Err(_) if files.len() == 1 => *unchecked += 1,
            Err(_) => {
                let mid = files.len() / 2;
                query_split(&files[..mid], out, unchecked);
                query_split(&files[mid..], out, unchecked);
            }
        }
    }

    fn rm_text(units: &[u16]) -> String {
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end]).trim().to_string()
    }

    fn holder_from(info: &RM_PROCESS_INFO) -> FileHolder {
        FileHolder {
            pid: info.Process.dwProcessId,
            start_low: info.Process.ProcessStartTime.dwLowDateTime,
            start_high: info.Process.ProcessStartTime.dwHighDateTime,
            app_name: rm_text(&info.strAppName),
            service: rm_text(&info.strServiceShortName),
            kind: info.ApplicationType,
        }
    }

    pub fn find_holders(paths: &[PathBuf]) -> Result<LockReport, String> {
        let (files, truncated) = collect_files(paths)?;
        if files.is_empty() {
            return Ok(LockReport {
                truncated,
                ..Default::default()
            });
        }
        let mut infos = Vec::new();
        let mut unchecked = 0usize;
        query_split(&files, &mut infos, &mut unchecked);
        let own = std::process::id();
        let mut holders: Vec<FileHolder> = Vec::new();
        for info in &infos {
            let pid = info.Process.dwProcessId;
            if pid == 0 || pid == own {
                continue;
            }
            let holder = holder_from(info);
            if holders.iter().any(|h| {
                h.pid == holder.pid
                    && h.start_low == holder.start_low
                    && h.start_high == holder.start_high
            }) {
                continue;
            }
            holders.push(holder);
        }
        holders.sort_by(|a, b| a.pid.cmp(&b.pid));
        Ok(LockReport {
            holders,
            files_checked: files.len().saturating_sub(unchecked),
            unchecked,
            truncated,
        })
    }

    pub fn unlock_holders(paths: &[PathBuf]) -> Result<usize, String> {
        let (files, _) = collect_files(paths)?;
        if files.is_empty() {
            return Ok(0);
        }
        let mut infos = Vec::new();
        let mut unchecked = 0usize;
        query_split(&files, &mut infos, &mut unchecked);
        let own = std::process::id();
        let mut targets: Vec<RM_UNIQUE_PROCESS> = Vec::new();
        for info in &infos {
            let pid = info.Process.dwProcessId;
            if pid == 0 || pid == own {
                continue;
            }
            if targets.iter().any(|t| {
                t.dwProcessId == pid
                    && t.ProcessStartTime.dwLowDateTime
                        == info.Process.ProcessStartTime.dwLowDateTime
                    && t.ProcessStartTime.dwHighDateTime
                        == info.Process.ProcessStartTime.dwHighDateTime
            }) {
                continue;
            }
            targets.push(info.Process);
        }
        if targets.is_empty() {
            return Ok(0);
        }
        let session = Session::start()?;
        if let Err(code) = session.register_processes(&targets) {
            return Err(format!("注册占用进程失败（错误码 {code}）"));
        }
        let listed = session
            .list()
            .map_err(|code| format!("读取占用进程失败（错误码 {code}）"))?;
        if listed.iter().any(|item| {
            !targets.iter().any(|t| {
                t.dwProcessId == item.Process.dwProcessId
                    && t.ProcessStartTime.dwLowDateTime
                        == item.Process.ProcessStartTime.dwLowDateTime
                    && t.ProcessStartTime.dwHighDateTime
                        == item.Process.ProcessStartTime.dwHighDateTime
            })
        }) {
            return Err("解除占用已中止：占用进程列表发生变化，请重新检查".into());
        }
        let flags = (RmForceShutdown | RmShutdownOnlyRegistered) as u32;
        let code = unsafe { RmShutdown(session.0, flags, None) };
        if code == ERROR_SUCCESS {
            Ok(targets.len())
        } else {
            Err(format!(
                "解除占用失败（错误码 {code}）；占用进程可能属于系统服务或受保护进程，需要管理员权限或手动关闭"
            ))
        }
    }
}

#[cfg(windows)]
pub fn find_holders(paths: &[PathBuf]) -> Result<LockReport, String> {
    native::find_holders(paths)
}

#[cfg(windows)]
pub fn unlock_holders(paths: &[PathBuf]) -> Result<usize, String> {
    native::unlock_holders(paths)
}

#[cfg(not(windows))]
pub fn find_holders(_paths: &[PathBuf]) -> Result<LockReport, String> {
    Err("当前平台不支持文件占用查询".into())
}

#[cfg(not(windows))]
pub fn unlock_holders(_paths: &[PathBuf]) -> Result<usize, String> {
    Err("当前平台不支持解除文件占用".into())
}
