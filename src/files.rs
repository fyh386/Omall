//! 文件管理后端：目录枚举、自然排序与筛选、磁盘/路径操作、调用系统默认程序或在新的 OneSoft 进程中打开文件。
//! 参考 Arke（Koimsurai/Arke）的思路：枚举/排序/筛选放在后台线程，UI 线程只渲染可见行；此处为独立实现。

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortKey {
    Name,
    Modified,
    Size,
    Kind,
}

impl SortKey {
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "名称",
            SortKey::Modified => "修改时间",
            SortKey::Size => "大小",
            SortKey::Kind => "类型",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_drive: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub ext: String,
    pub hidden: bool,
}

impl FileEntry {
    pub fn kind_text(&self) -> String {
        if self.is_drive {
            return "磁盘".into();
        }
        if self.is_dir {
            return "文件夹".into();
        }
        if self.ext.is_empty() {
            return "文件".into();
        }
        format!("{} 文件", self.ext.to_ascii_uppercase())
    }
}

fn natural_cmp(a: &str, b: &str) -> Ordering {
    let a: Vec<char> = a.chars().flat_map(|c| c.to_lowercase()).collect();
    let b: Vec<char> = b.chars().flat_map(|c| c.to_lowercase()).collect();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let si = i;
            while i < a.len() && a[i].is_ascii_digit() {
                i += 1;
            }
            let sj = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let na: String = a[si..i].iter().collect();
            let nb: String = b[sj..j].iter().collect();
            let ta = na.trim_start_matches('0');
            let tb = nb.trim_start_matches('0');
            let ord = ta
                .len()
                .cmp(&tb.len())
                .then_with(|| ta.cmp(tb))
                .then_with(|| na.len().cmp(&nb.len()));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            if a[i] != b[j] {
                return a[i].cmp(&b[j]);
            }
            i += 1;
            j += 1;
        }
    }
    a.len().cmp(&b.len())
}

fn make_entry(
    name: String,
    path: PathBuf,
    is_dir: bool,
    is_drive: bool,
    size: u64,
    modified: Option<SystemTime>,
    hidden: bool,
) -> FileEntry {
    let ext = if is_dir {
        String::new()
    } else {
        path.extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    FileEntry {
        name,
        path,
        is_dir,
        is_drive,
        size,
        modified,
        ext,
        hidden,
    }
}

/// 在后台线程中读取目录（不跟随递归；符号链接目录可进入）。
pub fn list_dir(path: &Path, show_hidden: bool) -> Result<Vec<FileEntry>, String> {
    let read = fs::read_dir(path).map_err(|e| format!("无法读取目录：{e}"))?;
    let mut out = Vec::new();
    for ent in read.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        let p = ent.path();
        let meta = fs::symlink_metadata(&p).ok();
        let mut is_dir = ent.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if !is_dir
            && meta
                .as_ref()
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
        {
            is_dir = fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false);
        }
        let hidden = name.starts_with('.')
            || meta
                .as_ref()
                .map(|m| (m.file_attributes() & 0x2) != 0)
                .unwrap_or(false);
        if hidden && !show_hidden {
            continue;
        }
        let size = if is_dir {
            0
        } else {
            meta.as_ref().map(|m| m.len()).unwrap_or(0)
        };
        let modified = meta.as_ref().and_then(|m| m.modified().ok());
        out.push(make_entry(name, p, is_dir, false, size, modified, hidden));
    }
    Ok(out)
}

/// 在后台线程中执行筛选 + 排序（目录优先；支持自然数字排序）。
pub fn filter_sort(
    entries: &[FileEntry],
    query: &str,
    sort: SortKey,
    asc: bool,
    show_hidden: bool,
) -> Vec<FileEntry> {
    let q = query.trim().to_lowercase();
    let mut v: Vec<FileEntry> = entries
        .iter()
        .filter(|e| (show_hidden || !e.hidden) && (q.is_empty() || e.name.to_lowercase().contains(&q)))
        .cloned()
        .collect();
    v.sort_by(|a, b| {
        let dir_ord = b.is_dir.cmp(&a.is_dir);
        if dir_ord != Ordering::Equal {
            return dir_ord;
        }
        let ord = match sort {
            SortKey::Name => natural_cmp(&a.name, &b.name),
            SortKey::Modified => a.modified.cmp(&b.modified),
            SortKey::Size => a.size.cmp(&b.size),
            SortKey::Kind => a
                .ext
                .cmp(&b.ext)
                .then_with(|| natural_cmp(&a.name, &b.name)),
        };
        if asc { ord } else { ord.reverse() }
    });
    v
}

/// 枚举逻辑磁盘（此电脑）。
pub fn list_drives() -> Vec<FileEntry> {
    let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    let mut out = Vec::new();
    if mask == 0 {
        return out;
    }
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let wide: Vec<u16> = OsStr::new(&root)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let typ = unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(wide.as_ptr()) };
        let label = match typ {
            2 => "可移动磁盘",
            3 => "本地磁盘",
            4 => "网络驱动器",
            5 => "光驱",
            6 => "RAM 磁盘",
            _ => "磁盘",
        };
        let name = format!("{label} ({letter}:)");
        out.push(make_entry(
            name,
            PathBuf::from(root),
            true,
            true,
            0,
            None,
            false,
        ));
    }
    out
}

/// 规范化路径为绝对路径（不解析符号链接，尽量保留用户看到的路径）。
pub fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("路径无效：{e}"))
}

pub fn validate_new_name(name: &str) -> Result<String, String> {
    let t = name.trim();
    if t.is_empty() || t == "." || t == ".." {
        return Err("名称不能为空".into());
    }
    if t.len() > 200 {
        return Err("名称过长".into());
    }
    if t.chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
    {
        return Err("名称包含非法字符（< > : \" / \\ | ? *）".into());
    }
    if t.ends_with(['.', ' ']) {
        return Err("名称不能以点或空格结尾".into());
    }
    let stem = t.split('.').next().unwrap_or(t).to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit())
    {
        return Err("名称是 Windows 保留设备名".into());
    }
    Ok(t.to_string())
}

pub fn create_folder(dir: &Path, base: &str) -> Result<PathBuf, String> {
    let base = base.trim();
    let base = if base.is_empty() { "新建文件夹" } else { base };
    let base = validate_new_name(base)?;
    for i in 0..10_000u32 {
        let name = if i == 0 {
            base.clone()
        } else {
            format!("{base} ({i})")
        };
        let cand = dir.join(&name);
        if !cand.exists() {
            fs::create_dir(&cand).map_err(|e| format!("创建文件夹失败：{e}"))?;
            return Ok(cand);
        }
    }
    Err("无法生成唯一文件夹名称".into())
}

pub fn rename_entry(old: &Path, new_name: &str) -> Result<PathBuf, String> {
    let new_name = validate_new_name(new_name)?;
    let parent = old.parent().ok_or_else(|| "无法重命名根目录".to_string())?;
    let target = parent.join(&new_name);
    if target == old {
        return Ok(target);
    }
    if target.exists() {
        return Err("目标名称已存在".into());
    }
    fs::rename(old, &target).map_err(|e| format!("重命名失败：{e}"))?;
    Ok(target)
}

/// 调用 Windows 默认程序打开文件（资源管理器/ShellExecuteW）。
pub fn open_with_system(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if res as isize <= 32 {
        Err(format!("无法用系统默认程序打开（ShellExecute 错误码 {}）", res as isize))
    } else {
        Ok(())
    }
}

/// 为 OneSoft 管理的格式启动一个新的 OneSoft 进程窗口（多进程）。
pub fn spawn_viewer_window(path: &Path) -> Result<u32, String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径：{e}"))?;
    let child = std::process::Command::new(exe)
        .arg(path)
        .spawn()
        .map_err(|e| format!("启动新窗口失败：{e}"))?;
    Ok(child.id())
}

/// 将文件/文件夹移入回收站（可撤销；不弹系统确认框）。
pub fn move_to_recycle_bin(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{
        FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE,
        SHFileOperationW, SHFILEOPSTRUCTW,
    };
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    wide.push(0);
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = wide.as_ptr();
    op.pTo = ptr::null();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16;
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(format!("移入回收站失败（错误码 {rc}）"));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err("操作已取消".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_filter_sort_and_ops() {
        let dir = std::env::temp_dir().join(format!("onesoft_files_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(dir.join("b_sub")).unwrap();
        fs::write(dir.join("file10.txt"), b"ten").unwrap();
        fs::write(dir.join("file2.txt"), b"two!").unwrap();
        fs::write(dir.join("pic.png"), b"png").unwrap();
        fs::write(dir.join(".hidden"), b"h").unwrap();

        let raw = list_dir(&dir, false).unwrap();
        assert_eq!(raw.len(), 4);
        let all_raw = list_dir(&dir, true).unwrap();
        assert_eq!(all_raw.len(), 5);
        let sorted = filter_sort(&raw, "", SortKey::Name, true, false);
        assert!(sorted[0].is_dir);
        let names: Vec<&str> = sorted.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["b_sub", "file2.txt", "file10.txt", "pic.png"]);

        let q = filter_sort(&raw, "FILE", SortKey::Name, true, false);
        assert_eq!(q.len(), 2);
        let by_size = filter_sort(&raw, ".txt", SortKey::Size, true, false);
        assert_eq!(by_size[0].name, "file10.txt");

        let with_hidden = filter_sort(&all_raw, "", SortKey::Name, true, true);
        assert!(with_hidden.iter().any(|e| e.name == ".hidden"));

        let nf = create_folder(&dir, "新建文件夹").unwrap();
        assert!(nf.is_dir());
        let nf2 = create_folder(&dir, "新建文件夹").unwrap();
        assert_ne!(nf, nf2);
        let renamed = rename_entry(&nf, "renamed").unwrap();
        assert!(renamed.exists());
        assert!(rename_entry(&renamed, "a/b").is_err());
        assert!(rename_entry(&renamed, "").is_err());
        assert!(rename_entry(&renamed, "renamed").is_ok());

        let drives = list_drives();
        assert!(!drives.is_empty());
        assert!(drives.iter().all(|d| d.is_drive && d.is_dir));

        let _ = fs::remove_dir_all(&dir);
    }
}
