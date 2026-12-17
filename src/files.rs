//! 文件管理后端：目录枚举、自然排序与筛选、磁盘容量/卷标、文件复制/移动/回收站、
//! 回收站枚举与还原、调用系统默认程序，或交由上层在当前窗口标签页中打开文件。
//! 文件管理交互与界面基于 Arke（Koimsurai/Arke）源码二次开发。

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::ptr;
use std::time::SystemTime;
#[cfg(windows)]
use std::time::{Duration, UNIX_EPOCH};

#[cfg(windows)]
use windows_sys::Win32::NetworkManagement::WNet::WNetGetConnectionW;
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetLogicalDrives, GetVolumeInformationW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW,
};

const MAX_UNIQUE_ATTEMPTS: u32 = 10_000;
const MAX_NAME_LEN: usize = 200;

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
    pub created: Option<SystemTime>,
    pub ext: String,
    pub hidden: bool,
    pub kind: String,
}

impl FileEntry {
    pub fn kind_text(&self) -> String {
        if !self.kind.is_empty() {
            return self.kind.clone();
        }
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub enum DriveKind {
    Local,
    Removable,
    Network,
    Optical,
    Other,
}

impl DriveKind {
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn label(self) -> &'static str {
        match self {
            DriveKind::Local => "本地磁盘",
            DriveKind::Removable => "可移动磁盘",
            DriveKind::Network => "网络驱动器",
            DriveKind::Optical => "光驱",
            DriveKind::Other => "磁盘",
        }
    }

    pub fn is_network(self) -> bool {
        self == DriveKind::Network
    }
}

#[derive(Clone, Debug)]
pub struct DriveInfo {
    pub root: PathBuf,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub letter: char,
    pub label: String,
    pub unc: Option<String>,
    pub kind: DriveKind,
    pub free: u64,
    pub total: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NetworkPlace {
    pub label: String,
    pub path: PathBuf,
}

/// 读取 Windows「网络位置」并解析 UNC 目标；与资源管理器 / Arke 的 NetHood 数据源一致。
#[cfg(windows)]
pub fn list_network_places() -> Vec<NetworkPlace> {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Vec::new();
    };
    let root = PathBuf::from(appdata).join("Microsoft\\Windows\\Network Shortcuts");
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<NetworkPlace> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in entries.flatten() {
        let folder = entry.path();
        if !folder.is_dir() {
            continue;
        }
        let lnk = folder.join("target.lnk");
        let Some(target) = shortcut_unc_target(&lnk) else {
            continue;
        };
        let key = target.to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let label = entry.file_name().to_string_lossy().to_string();
        out.push(NetworkPlace {
            label,
            path: PathBuf::from(target),
        });
    }
    out.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()));
    out
}

/// macOS 无「网络位置」（NetHood）概念，网络共享直接挂载在 /Volumes 下。
#[cfg(target_os = "macos")]
pub fn list_network_places() -> Vec<NetworkPlace> {
    Vec::new()
}

/// 从 .lnk 中提取 `\\server\\share` 目标。快捷方式同时保存 UTF-16 与 ANSI 路径，
/// 这里按两种编码扫描，避免为了几个网络位置引入完整 Shell COM。
#[cfg(windows)]
fn shortcut_unc_target(path: &Path) -> Option<String> {
    const MAX_LNK: usize = 256 * 1024;
    let bytes = fs::read(path).ok()?;
    let bytes = &bytes[..bytes.len().min(MAX_LNK)];

    let mut i = 0usize;
    while i + 3 < bytes.len() {
        if bytes[i] == b'\\' && bytes[i + 1] == 0 && bytes[i + 2] == b'\\' && bytes[i + 3] == 0 {
            let mut units = Vec::new();
            let mut j = i;
            while j + 1 < bytes.len() && units.len() < 1024 {
                let unit = u16::from_le_bytes([bytes[j], bytes[j + 1]]);
                if unit == 0 {
                    break;
                }
                units.push(unit);
                j += 2;
            }
            if let Ok(text) = String::from_utf16(&units)
                && is_unc_share(&text)
            {
                return Some(text);
            }
        }
        i += 2;
    }

    let mut start = 0usize;
    while start + 1 < bytes.len() {
        if bytes[start] == b'\\' && bytes[start + 1] == b'\\' {
            let end = bytes[start..]
                .iter()
                .position(|b| *b == 0)
                .map(|n| start + n)
                .unwrap_or(bytes.len());
            let text = crate::encoding::decode_text(&bytes[start..end]);
            let text = text.trim().to_string();
            if is_unc_share(&text) {
                return Some(text);
            }
        }
        start += 1;
    }
    None
}

#[cfg(windows)]
fn is_unc_share(text: &str) -> bool {
    let t = text.trim().trim_end_matches(['\\', '/']);
    let rest = t.strip_prefix("\\\\").or_else(|| t.strip_prefix("//"));
    let Some(rest) = rest else {
        return false;
    };
    let mut parts = rest.split(['\\', '/']).filter(|p| !p.is_empty());
    let Some(server) = parts.next() else {
        return false;
    };
    let Some(share) = parts.next() else {
        return false;
    };
    !server.is_empty()
        && !share.is_empty()
        && !t.chars().any(|c| c.is_control())
}

impl DriveInfo {
    #[cfg(windows)]
    pub fn display_name(&self) -> String {
        if self.kind.is_network() && self.label.is_empty() {
            if let Some(unc) = &self.unc {
                return unc.trim_start_matches('\\').to_string();
            }
        }
        format!("{} ({}:)", self.label, self.letter)
    }

    #[cfg(target_os = "macos")]
    pub fn display_name(&self) -> String {
        self.label.clone()
    }

    pub fn free_label(&self) -> String {
        format_capacity(self.free)
    }

    pub fn used_ratio(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            ((self.total - self.free) as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }
}

pub fn format_capacity(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    let gb = bytes as f64 / GIB;
    if gb >= 10.0 || (gb >= 1.0 && (gb - gb.round()).abs() < 0.05) {
        format!("{gb:.0} GB")
    } else if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / MIB)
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

#[cfg(windows)]
fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn wide_os_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// 通过 Shell 查询扩展名对应的类型描述（如 "DOCX 文档" / "360压缩 ZIP 文件"）。
#[cfg(windows)]
fn shell_type_name(ext: &str) -> Option<String> {
    if ext.is_empty() {
        return Some("文件".into());
    }
    let sample = wide_null(&format!("file.{ext}"));
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let res = unsafe {
        SHGetFileInfoW(
            sample.as_ptr(),
            FILE_ATTRIBUTE_NORMAL,
            &mut info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if res == 0 {
        return None;
    }
    let s = wide_to_string(&info.szTypeName);
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// macOS 暂不查询系统类型描述，统一使用扩展名回退文案。
#[cfg(target_os = "macos")]
fn shell_type_name(ext: &str) -> Option<String> {
    if ext.is_empty() {
        return Some("文件".into());
    }
    Some(fallback_kind(ext))
}

fn fallback_kind(ext: &str) -> String {
    if ext.is_empty() {
        "文件".into()
    } else {
        format!("{} 文件", ext.to_ascii_uppercase())
    }
}

fn make_entry(
    name: String,
    path: PathBuf,
    is_dir: bool,
    is_drive: bool,
    size: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    hidden: bool,
    kind: String,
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
        created,
        ext,
        hidden,
        kind,
    }
}

/// 在后台线程中读取目录（不跟随递归；符号链接目录可进入）。
pub fn list_dir(path: &Path, show_hidden: bool) -> Result<Vec<FileEntry>, String> {
    let read = fs::read_dir(path).map_err(|e| format!("无法读取目录：{e}"))?;
    let mut out = Vec::new();
    let mut kind_cache: HashMap<String, String> = HashMap::new();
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
            || {
                #[cfg(windows)]
                {
                    meta.as_ref()
                        .map(|m| (m.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0)
                        .unwrap_or(false)
                }
                #[cfg(not(windows))]
                {
                    false
                }
            };
        if hidden && !show_hidden {
            continue;
        }
        let size = if is_dir {
            0
        } else {
            meta.as_ref().map(|m| m.len()).unwrap_or(0)
        };
        let modified = meta.as_ref().and_then(|m| m.modified().ok());
        let created = meta.as_ref().and_then(|m| m.created().ok());
        let ext = if is_dir {
            String::new()
        } else {
            p.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
        };
        let kind = if is_dir {
            "文件夹".to_string()
        } else if let Some(k) = kind_cache.get(&ext) {
            k.clone()
        } else {
            let k = shell_type_name(&ext).unwrap_or_else(|| fallback_kind(&ext));
            kind_cache.insert(ext, k.clone());
            k
        };
        out.push(make_entry(
            name, p, is_dir, false, size, modified, created, hidden, kind,
        ));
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
                .kind
                .cmp(&b.kind)
                .then_with(|| natural_cmp(&a.name, &b.name)),
        };
        if asc { ord } else { ord.reverse() }
    });
    v
}

#[cfg(windows)]
fn drive_space(root: &str) -> (u64, u64) {
    let wide = wide_null(root);
    let mut free = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            &mut total,
            &mut total_free,
        )
    };
    if ok != 0 && total > 0 {
        (free, total)
    } else {
        (0, 0)
    }
}

#[cfg(windows)]
fn volume_label(root: &str) -> String {
    let wide = wide_null(root);
    let mut buf = [0u16; 261];
    let ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            0,
        )
    };
    if ok != 0 {
        wide_to_string(&buf)
    } else {
        String::new()
    }
}

#[cfg(windows)]
fn network_unc(letter: char) -> Option<String> {
    let local = wide_null(&format!("{letter}:"));
    let mut buf = vec![0u16; 512];
    let mut len = buf.len() as u32;
    let mut rc = unsafe { WNetGetConnectionW(local.as_ptr(), buf.as_mut_ptr(), &mut len) };
    if rc == 234 && len as usize > buf.len() {
        buf.resize(len as usize + 1, 0);
        len = buf.len() as u32;
        rc = unsafe { WNetGetConnectionW(local.as_ptr(), buf.as_mut_ptr(), &mut len) };
    }
    if rc == 0 {
        let s = wide_to_string(&buf);
        (!s.is_empty()).then_some(s)
    } else {
        None
    }
}

/// 带容量、卷标与类型的磁盘列表（此电脑 / 网络）。
#[cfg(windows)]
pub fn list_drives_detailed() -> Vec<DriveInfo> {
    let mask = unsafe { GetLogicalDrives() };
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
        let wide = wide_null(&root);
        let typ = unsafe { GetDriveTypeW(wide.as_ptr()) };
        let kind = match typ {
            2 => DriveKind::Removable,
            3 => DriveKind::Local,
            4 => DriveKind::Network,
            5 => DriveKind::Optical,
            _ => DriveKind::Other,
        };
        let (free, total) = drive_space(&root);
        let unc = if kind.is_network() {
            network_unc(letter)
        } else {
            None
        };
        let mut label = volume_label(&root);
        if label.trim().is_empty() {
            label = if kind.is_network() {
                unc.clone()
                    .map(|u| u.trim_start_matches('\\').to_string())
                    .unwrap_or_else(|| kind.label().to_string())
            } else {
                kind.label().to_string()
            };
        }
        out.push(DriveInfo {
            root: PathBuf::from(root),
            letter,
            label,
            unc,
            kind,
            free,
            total,
        });
    }
    out
}

#[cfg(target_os = "macos")]
fn disk_usage(root: &Path) -> (u64, u64) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = CString::new(root.as_os_str().as_bytes()) else {
        return (0, 0);
    };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0 {
        let frsize = st.f_frsize as u64;
        ((st.f_bavail as u64) * frsize, (st.f_blocks as u64) * frsize)
    } else {
        (0, 0)
    }
}

/// macOS 卷列表：根卷 + /Volumes 下挂载的宗卷（外置盘 / DMG / 网络共享）。
#[cfg(target_os = "macos")]
pub fn list_drives_detailed() -> Vec<DriveInfo> {
    let mut roots = vec![PathBuf::from("/")];
    if let Ok(rd) = fs::read_dir("/Volumes") {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() {
                roots.push(p);
            }
        }
    }
    roots
        .into_iter()
        .map(|root| {
            let label = if root == Path::new("/") {
                "Macintosh HD".to_string()
            } else {
                root.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "磁盘".into())
            };
            let (free, total) = disk_usage(&root);
            DriveInfo {
                root,
                letter: '/',
                label,
                unc: None,
                kind: DriveKind::Local,
                free,
                total,
            }
        })
        .collect()
}

/// 枚举逻辑磁盘（此电脑）。
#[cfg(test)]
pub fn list_drives() -> Vec<FileEntry> {
    list_drives_detailed()
        .into_iter()
        .map(|d| {
            make_entry(
                d.display_name(),
                d.root,
                true,
                true,
                d.total,
                None,
                None,
                false,
                "磁盘".into(),
            )
        })
        .collect()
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
    if t.len() > MAX_NAME_LEN {
        return Err("名称过长".into());
    }
    #[cfg(windows)]
    {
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
    }
    #[cfg(target_os = "macos")]
    {
        // APFS 仅禁止 '/' 与 NUL；':' 在 Finder 中显示为 '/'，一并拒绝避免混淆
        if t.chars().any(|c| c.is_control() || matches!(c, '/' | ':')) {
            return Err("名称包含非法字符（/ 或 :）".into());
        }
    }
    Ok(t.to_string())
}

#[cfg(test)]
pub fn create_folder(dir: &Path, base: &str) -> Result<PathBuf, String> {
    let base = base.trim();
    let base = if base.is_empty() { "新建文件夹" } else { base };
    let base = validate_new_name(base)?;
    for i in 0..MAX_UNIQUE_ATTEMPTS {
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

#[cfg(test)]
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

fn unique_target(dir: &Path, name: &str, is_dir: bool) -> Result<PathBuf, String> {
    let first = dir.join(name);
    if !first.exists() {
        return Ok(first);
    }
    let p = Path::new(name);
    let (stem, ext) = if is_dir {
        (name.to_string(), None)
    } else {
        (
            p.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| name.to_string()),
            p.extension().map(|e| format!(".{}", e.to_string_lossy())),
        )
    };
    for i in 2..MAX_UNIQUE_ATTEMPTS {
        let cand_name = match &ext {
            Some(ext) => format!("{stem} ({i}){ext}"),
            None => format!("{stem} ({i})"),
        };
        let cand = dir.join(cand_name);
        if !cand.exists() {
            return Ok(cand);
        }
    }
    Err(format!("无法生成唯一目标名称：{name}"))
}

fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("读取 {} 失败：{e}", src.display()))?;
    if meta.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("创建目录 {} 失败：{e}", dst.display()))?;
        for ent in fs::read_dir(src).map_err(|e| format!("读取目录 {} 失败：{e}", src.display()))? {
            let ent = ent.map_err(|e| format!("读取目录项失败：{e}"))?;
            copy_recursive(&ent.path(), &dst.join(ent.file_name()))?;
        }
        Ok(())
    } else {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
        }
        fs::copy(src, dst).map_err(|e| format!("复制 {} 失败：{e}", src.display()))?;
        Ok(())
    }
}

fn copy_into_dir(src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    if !src.exists() {
        return Err(format!("源路径不存在：{}", src.display()));
    }
    if !dest_dir.is_dir() {
        return Err("目标不是文件夹".into());
    }
    if src.is_dir() {
        let s = fs::canonicalize(src).map_err(|e| e.to_string())?;
        let d = fs::canonicalize(dest_dir).map_err(|e| e.to_string())?;
        if d.starts_with(&s) {
            return Err("不能把文件夹复制到它自身或子文件夹中".into());
        }
    }
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| "无法复制磁盘根目录".to_string())?;
    let dest = unique_target(dest_dir, &name, src.is_dir())?;
    copy_recursive(src, &dest)?;
    Ok(dest)
}

fn move_into_dir(src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    if !src.exists() {
        return Err(format!("源路径不存在：{}", src.display()));
    }
    if !dest_dir.is_dir() {
        return Err("目标不是文件夹".into());
    }
    if src.is_dir() {
        let s = fs::canonicalize(src).map_err(|e| e.to_string())?;
        let d = fs::canonicalize(dest_dir).map_err(|e| e.to_string())?;
        if d.starts_with(&s) {
            return Err("不能把文件夹移动到它自身或子文件夹中".into());
        }
    }
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| "无法移动磁盘根目录".to_string())?;
    let dest = unique_target(dest_dir, &name, src.is_dir())?;
    if fs::rename(src, &dest).is_ok() {
        return Ok(dest);
    }
    copy_recursive(src, &dest)?;
    delete_path(src)?;
    Ok(dest)
}

/// 复制文件/文件夹到目标文件夹；重名时自动追加 ` (2)` 等序号。
#[cfg(test)]
pub fn copy_entry(src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    copy_into_dir(src, dest_dir)
}

/// 移动文件/文件夹到目标文件夹；重名时自动追加序号，不覆盖已有文件。
#[cfg(test)]
pub fn move_entry(src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    move_into_dir(src, dest_dir)
}

pub fn copy_many(paths: &[PathBuf], dest_dir: &Path) -> Result<usize, String> {
    for p in paths {
        copy_into_dir(p, dest_dir)?;
    }
    Ok(paths.len())
}

pub fn move_many(paths: &[PathBuf], dest_dir: &Path) -> Result<usize, String> {
    for p in paths {
        move_into_dir(p, dest_dir)?;
    }
    Ok(paths.len())
}

// ---------------------------------------------------------------------------
// 复制 / 移动重名冲突与落地规划（对照 Arke explorer/conflicts.rs）
// ---------------------------------------------------------------------------

/// 用户对单个冲突项的选择。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    KeepBoth,
    Replace,
    Skip,
}

impl ConflictChoice {
    pub const ALL: [Self; 3] = [Self::KeepBoth, Self::Replace, Self::Skip];
}

/// 冲突中一侧的文件信息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConflictSide {
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// 一个重名冲突项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub source: PathBuf,
    /// 相对目标文件夹的落地路径（根名或合并文件夹内的 `Docs\a.txt`）。
    pub rel: String,
    pub incoming: ConflictSide,
    pub existing: ConflictSide,
    /// 两侧都是文件且目标修改时间已知时才允许替换。
    pub replaceable: bool,
}

impl Conflict {
    pub fn allows(&self, choice: ConflictChoice) -> bool {
        choice != ConflictChoice::Replace || self.replaceable
    }

    /// 哪一侧更新：Some(true) 传入项更新，Some(false) 目标侧更新，None 相同或未知。
    pub fn incoming_newer(&self) -> Option<bool> {
        let (incoming, existing) = (self.incoming.modified?, self.existing.modified?);
        if incoming == existing {
            None
        } else {
            Some(incoming > existing)
        }
    }
}

#[derive(Clone, Debug)]
struct ScanEntry {
    name: String,
    kind_dir: bool,
    dir_like: bool,
    size: u64,
    modified: Option<SystemTime>,
}

impl ScanEntry {
    fn side(&self) -> ConflictSide {
        ConflictSide {
            is_dir: self.dir_like,
            size: self.size,
            modified: self.modified,
        }
    }
}

const UNKNOWN_SIDE: ConflictSide = ConflictSide {
    is_dir: false,
    size: 0,
    modified: None,
};

fn scan_entry(path: &Path, name: &str) -> Option<ScanEntry> {
    let sm = fs::symlink_metadata(path).ok()?;
    let is_link = sm.file_type().is_symlink();
    let kind_dir = sm.is_dir();
    let dir_like = if kind_dir {
        true
    } else if is_link {
        fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
    } else {
        false
    };
    let (size, modified) = if dir_like {
        (0, sm.modified().ok())
    } else {
        (sm.len(), sm.modified().ok())
    };
    Some(ScanEntry {
        name: name.to_string(),
        kind_dir,
        dir_like,
        size,
        modified,
    })
}

fn path_key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn scan_listing(folder: &Path) -> Option<HashMap<String, ScanEntry>> {
    let mut out = HashMap::new();
    for ent in fs::read_dir(folder).ok()?.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        if let Some(info) = scan_entry(&ent.path(), &name) {
            out.insert(name.to_lowercase(), info);
        }
    }
    Some(out)
}

fn scan_items(folder: &Path) -> Option<Vec<ScanEntry>> {
    let mut out = Vec::new();
    for ent in fs::read_dir(folder).ok()?.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        if let Some(info) = scan_entry(&ent.path(), &name) {
            out.push(info);
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Some(out)
}

fn path_within(child: &Path, parent: &Path) -> bool {
    let (Ok(c), Ok(p)) = (fs::canonicalize(child), fs::canonicalize(parent)) else {
        return false;
    };
    c.starts_with(&p)
}

fn may_enter_folder(source: &Path, target: &Path, existing: &ScanEntry) -> bool {
    if existing.kind_dir {
        return true;
    }
    let Ok(points) = fs::read_link(target) else {
        return false;
    };
    let points = if points.is_relative() {
        target.parent().map(|p| p.join(&points)).unwrap_or(points)
    } else {
        points
    };
    !path_within(&points, source) && !path_within(source, &points)
}

#[derive(Clone, Debug)]
enum TransferNode {
    Free { source: PathBuf, folder: PathBuf },
    Duplicate { source: PathBuf, folder: PathBuf },
    Asked { ix: usize, folder: PathBuf },
    Merge { source: PathBuf, children: Vec<TransferNode> },
}

/// 一次复制/移动的完整扫描结果（在后台线程生成，之后交给冲突对话框或直接落地）。
#[derive(Clone, Debug)]
pub struct TransferScan {
    pub is_move: bool,
    pub sources: Vec<PathBuf>,
    pub dest: PathBuf,
    pub conflicts: Vec<Conflict>,
    pub merges: bool,
    nodes: Vec<TransferNode>,
    taken: HashMap<String, HashSet<String>>,
}

struct TransferScanner {
    conflicts: Vec<Conflict>,
    merges: bool,
    taken: HashMap<String, HashSet<String>>,
}

impl TransferScanner {
    fn ask(&mut self, conflict: Conflict, folder: &Path) -> TransferNode {
        self.conflicts.push(conflict);
        TransferNode::Asked {
            ix: self.conflicts.len() - 1,
            folder: folder.to_path_buf(),
        }
    }

    fn take(&mut self, folder: &Path, name: &str) {
        self.taken
            .entry(path_key(folder))
            .or_default()
            .insert(name.to_lowercase());
    }

    fn meet(
        &mut self,
        source: &Path,
        rel: &str,
        incoming: &ScanEntry,
        existing: &ScanEntry,
        folder: &Path,
    ) -> TransferNode {
        let target = folder.join(&existing.name);
        if incoming.kind_dir && existing.dir_like && may_enter_folder(source, &target, existing) {
            if let (Some(there), Some(inside)) = (scan_listing(&target), scan_items(source)) {
                self.merges = true;
                let children = self.merge(source, &target, rel, &there, &inside);
                return TransferNode::Merge {
                    source: source.to_path_buf(),
                    children,
                };
            }
        }
        let incoming_side = incoming.side();
        let existing_side = existing.side();
        let conflict = Conflict {
            source: source.to_path_buf(),
            rel: rel.to_string(),
            incoming: incoming_side,
            existing: existing_side,
            replaceable: !incoming_side.is_dir
                && !existing_side.is_dir
                && existing_side.modified.is_some(),
        };
        self.ask(conflict, folder)
    }

    fn merge(
        &mut self,
        source: &Path,
        target: &Path,
        rel: &str,
        there: &HashMap<String, ScanEntry>,
        inside: &[ScanEntry],
    ) -> Vec<TransferNode> {
        let key = path_key(target);
        let entry = self.taken.entry(key).or_default();
        for existing in there.values() {
            entry.insert(existing.name.to_lowercase());
        }
        let mut nodes = Vec::with_capacity(inside.len());
        for item in inside {
            let child = source.join(&item.name);
            let child_rel = if rel.is_empty() {
                item.name.clone()
            } else {
                format!("{rel}{}{}", std::path::MAIN_SEPARATOR, item.name)
            };
            match there.get(&item.name.to_lowercase()) {
                None => {
                    self.take(target, &item.name);
                    nodes.push(TransferNode::Free {
                        source: child,
                        folder: target.to_path_buf(),
                    });
                }
                Some(existing) => {
                    nodes.push(self.meet(&child, &child_rel, item, existing, target));
                }
            }
        }
        nodes
    }
}

/// 后台线程调用：扫描目标文件夹中与本次复制/移动冲突的项（含同名文件夹递归合并）。
pub fn scan_transfer(sources: &[PathBuf], dest: &Path, is_move: bool) -> TransferScan {
    let home = path_key(dest);
    let there = scan_listing(dest).unwrap_or_default();
    let mut scanner = TransferScanner {
        conflicts: Vec::new(),
        merges: false,
        taken: HashMap::from([(
            home.clone(),
            there.values().map(|e| e.name.to_lowercase()).collect(),
        )]),
    };
    let mut given: HashMap<String, ConflictSide> = HashMap::new();
    let mut nodes = Vec::new();
    for source in sources {
        let Some(name) = source.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        let own = source
            .parent()
            .is_some_and(|p| path_key(p) == home);
        if own {
            if !is_move {
                nodes.push(TransferNode::Duplicate {
                    source: source.clone(),
                    folder: dest.to_path_buf(),
                });
            }
            continue;
        }
        let entry = scan_entry(source, &name);
        let side = entry.as_ref().map_or(UNKNOWN_SIDE, |e| e.side());
        let key = name.to_lowercase();
        if let Some(earlier) = given.get(&key).copied() {
            let conflict = Conflict {
                source: source.clone(),
                rel: name,
                incoming: side,
                existing: earlier,
                replaceable: false,
            };
            nodes.push(scanner.ask(conflict, dest));
            continue;
        }
        given.insert(key.clone(), side);
        match (there.get(&key), &entry) {
            (None, _) => {
                scanner.take(dest, &name);
                nodes.push(TransferNode::Free {
                    source: source.clone(),
                    folder: dest.to_path_buf(),
                });
            }
            (Some(existing), Some(incoming)) => {
                nodes.push(scanner.meet(source, &name, incoming, existing, dest));
            }
            (Some(existing), None) => {
                let conflict = Conflict {
                    source: source.clone(),
                    rel: name,
                    incoming: side,
                    existing: existing.side(),
                    replaceable: false,
                };
                nodes.push(scanner.ask(conflict, dest));
            }
        }
    }
    TransferScan {
        is_move,
        sources: sources.to_vec(),
        dest: dest.to_path_buf(),
        conflicts: scanner.conflicts,
        merges: scanner.merges,
        nodes,
        taken: scanner.taken,
    }
}

fn free_conflict_name(name: &str, is_dir: bool, names: &HashSet<String>) -> String {
    if !names.contains(&name.to_lowercase()) {
        return name.to_string();
    }
    let p = Path::new(name);
    let (stem, ext) = if is_dir {
        (name.to_string(), None)
    } else {
        (
            p.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| name.to_string()),
            p.extension().map(|e| format!(".{}", e.to_string_lossy())),
        )
    };
    for i in 2..MAX_UNIQUE_ATTEMPTS {
        let cand = match &ext {
            Some(ext) => format!("{stem} ({i}){ext}"),
            None => format!("{stem} ({i})"),
        };
        if !names.contains(&cand.to_lowercase()) {
            return cand;
        }
    }
    format!("{name} (2)")
}

/// 可撤销/重做的文件操作步骤（正向/反向都可执行）。
#[derive(Clone, Debug)]
pub enum FileAction {
    CreateDir(PathBuf),
    CreateFile(PathBuf, Vec<u8>),
    Rename { from: PathBuf, to: PathBuf },
    Copy {
        src: PathBuf,
        dst: PathBuf,
        overwrite: bool,
        expected: Option<ConflictSide>,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
        overwrite: bool,
        expected: Option<ConflictSide>,
    },
    RemoveDirIfEmpty(PathBuf),
}

fn check_replace_expected(dst: &Path, expected: &Option<ConflictSide>) -> Result<(), String> {
    if let Some(exp) = expected {
        let name = dst
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let now = scan_entry(dst, &name)
            .map(|e| e.side())
            .ok_or_else(|| format!("目标在操作前已不存在，无法替换：{}", dst.display()))?;
        if now != *exp {
            return Err(format!(
                "目标在操作前已被修改，已取消替换：{}",
                dst.display()
            ));
        }
    }
    Ok(())
}

impl FileAction {
    pub fn apply(&self, reverse: bool) -> Result<(), String> {
        match self {
            Self::CreateDir(p) => {
                if reverse {
                    delete_path(p)
                } else {
                    fs::create_dir_all(p).map_err(|e| format!("创建文件夹失败：{e}"))
                }
            }
            Self::CreateFile(p, bytes) => {
                if reverse {
                    delete_path(p)
                } else {
                    if let Some(parent) = p.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    fs::write(p, bytes).map_err(|e| format!("写入文件失败：{e}"))
                }
            }
            Self::Rename { from, to } => {
                let (a, b) = if reverse { (to, from) } else { (from, to) };
                if !a.exists() {
                    return Err(format!("源路径不存在：{}", a.display()));
                }
                if b.exists() && a != b {
                    return Err(format!("目标名称已存在：{}", b.display()));
                }
                fs::rename(a, b).map_err(|e| format!("重命名失败：{e}"))
            }
            Self::Copy {
                src,
                dst,
                overwrite,
                expected,
            } => {
                if reverse {
                    delete_path(dst)
                } else {
                    if dst.exists() && dst != src {
                        if *overwrite {
                            check_replace_expected(dst, expected)?;
                            delete_path(dst)?;
                        } else {
                            return Err(format!("目标已存在：{}", dst.display()));
                        }
                    }
                    copy_recursive(src, dst)
                }
            }
            Self::Move {
                from,
                to,
                overwrite,
                expected,
            } => {
                let (a, b, exp) = if reverse {
                    (to, from, &None)
                } else {
                    (from, to, expected)
                };
                if !a.exists() {
                    return Err(format!("源路径不存在：{}", a.display()));
                }
                if b.exists() && a != b {
                    if *overwrite {
                        check_replace_expected(b, exp)?;
                        delete_path(b)?;
                    } else {
                        return Err(format!("目标已存在：{}", b.display()));
                    }
                }
                move_path(a, b)
            }
            Self::RemoveDirIfEmpty(p) => {
                if reverse {
                    fs::create_dir_all(p).map_err(|e| format!("恢复文件夹失败：{e}"))
                } else if p.is_dir() {
                    let empty = fs::read_dir(p).map(|mut rd| rd.next().is_none()).unwrap_or(false);
                    if empty {
                        let _ = fs::remove_dir(p);
                    }
                    Ok(())
                } else {
                    Ok(())
                }
            }
        }
    }
}

/// 冲突项落地结果：按 Arke `settle` 规则把每个冲突的选择转成具体动作。
pub struct SettledTransfer {
    pub actions: Vec<FileAction>,
    pub placed: usize,
    pub skipped: usize,
    pub replaced: usize,
}

struct Settler<'a> {
    scan: &'a TransferScan,
    choices: &'a [ConflictChoice],
    is_move: bool,
    taken: HashMap<String, HashSet<String>>,
    actions: Vec<FileAction>,
    placed: usize,
    skipped: usize,
    replaced: usize,
}

impl Settler<'_> {
    fn place(&mut self, node: &TransferNode) {
        match node {
            TransferNode::Free { source, folder } => {
                let Some(name) = source.file_name().map(|n| n.to_string_lossy().to_string())
                else {
                    return;
                };
                let dst = folder.join(name);
                self.placed += 1;
                if self.is_move {
                    self.actions.push(FileAction::Move {
                        from: source.clone(),
                        to: dst,
                        overwrite: false,
                        expected: None,
                    });
                } else {
                    self.actions.push(FileAction::Copy {
                        src: source.clone(),
                        dst,
                        overwrite: false,
                        expected: None,
                    });
                }
            }
            TransferNode::Duplicate { source, folder } => {
                let Some(name) = source.file_name().map(|n| n.to_string_lossy().to_string())
                else {
                    return;
                };
                let is_dir = source.is_dir();
                let names = self.taken.entry(path_key(folder)).or_default();
                let free = free_conflict_name(&name, is_dir, names);
                names.insert(free.to_lowercase());
                let dst = folder.join(free);
                self.placed += 1;
                self.actions.push(FileAction::Copy {
                    src: source.clone(),
                    dst,
                    overwrite: false,
                    expected: None,
                });
            }
            TransferNode::Asked { ix, folder } => {
                let Some(conflict) = self.scan.conflicts.get(*ix) else {
                    return;
                };
                let choice = self
                    .choices
                    .get(*ix)
                    .copied()
                    .filter(|c| conflict.allows(*c))
                    .unwrap_or(ConflictChoice::KeepBoth);
                let source = &conflict.source;
                let Some(name) = source.file_name().map(|n| n.to_string_lossy().to_string())
                else {
                    return;
                };
                match choice {
                    ConflictChoice::Skip => self.skipped += 1,
                    ConflictChoice::KeepBoth => {
                        let names = self.taken.entry(path_key(folder)).or_default();
                        let free = free_conflict_name(&name, conflict.incoming.is_dir, names);
                        names.insert(free.to_lowercase());
                        let dst = folder.join(free);
                        self.placed += 1;
                        if self.is_move {
                            self.actions.push(FileAction::Move {
                                from: source.clone(),
                                to: dst,
                                overwrite: false,
                                expected: None,
                            });
                        } else {
                            self.actions.push(FileAction::Copy {
                                src: source.clone(),
                                dst,
                                overwrite: false,
                                expected: None,
                            });
                        }
                    }
                    ConflictChoice::Replace => {
                        let dst = folder.join(name);
                        self.placed += 1;
                        self.replaced += 1;
                        if self.is_move {
                            self.actions.push(FileAction::Move {
                                from: source.clone(),
                                to: dst,
                                overwrite: true,
                                expected: Some(conflict.existing),
                            });
                        } else {
                            self.actions.push(FileAction::Copy {
                                src: source.clone(),
                                dst,
                                overwrite: true,
                                expected: Some(conflict.existing),
                            });
                        }
                    }
                }
            }
            TransferNode::Merge { source, children } => {
                for child in children {
                    self.place(child);
                }
                if self.is_move {
                    self.actions.push(FileAction::RemoveDirIfEmpty(source.clone()));
                }
            }
        }
    }
}

/// 把扫描结果与逐项选择落成可执行动作；全部跳过时返回空动作。
pub fn settle_transfer(scan: &TransferScan, choices: &[ConflictChoice]) -> SettledTransfer {
    let mut settler = Settler {
        scan,
        choices,
        is_move: scan.is_move,
        taken: scan.taken.clone(),
        actions: Vec::new(),
        placed: 0,
        skipped: 0,
        replaced: 0,
    };
    for node in &scan.nodes {
        settler.place(node);
    }
    if settler.placed == 0 {
        settler.actions.clear();
    }
    SettledTransfer {
        actions: settler.actions,
        placed: settler.placed,
        skipped: settler.skipped,
        replaced: settler.replaced,
    }
}

pub fn plan_unique_folder(dir: &Path, base: &str) -> Result<PathBuf, String> {
    let base = base.trim();
    let base = if base.is_empty() { "新建文件夹" } else { base };
    let base = validate_new_name(base)?;
    unique_target(dir, &base, true)
}

pub fn plan_unique_file(dir: &Path, base: &str) -> Result<PathBuf, String> {
    let base = validate_new_name(base.trim())?;
    unique_target(dir, &base, false)
}

/// 规划重命名动作（校验名称与冲突）；名称未变化返回 None。
pub fn plan_rename(old: &Path, new_name: &str) -> Result<Option<FileAction>, String> {
    let new_name = validate_new_name(new_name)?;
    let parent = old.parent().ok_or_else(|| "无法重命名根目录".to_string())?;
    let target = parent.join(&new_name);
    if target == old {
        return Ok(None);
    }
    if target.exists() {
        return Err("目标名称已存在".into());
    }
    Ok(Some(FileAction::Rename {
        from: old.to_path_buf(),
        to: target,
    }))
}

/// 通过 Windows 脚本宿主创建 .lnk 快捷方式（不依赖额外 COM 绑定）。
#[cfg(windows)]
pub fn create_shortcut(lnk_path: &Path, target: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let script = "$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:OMALL_LNK);$s.TargetPath=$env:OMALL_TGT;$s.Save()";
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("OMALL_LNK", lnk_path)
        .env("OMALL_TGT", target)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000)
        .status()
        .map_err(|e| format!("启动快捷方式创建失败：{e}"))?;
    if status.success() && lnk_path.exists() {
        Ok(())
    } else {
        Err("创建快捷方式失败".into())
    }
}

/// macOS 以符号链接作为快捷方式。
#[cfg(target_os = "macos")]
pub fn create_shortcut(lnk_path: &Path, target: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, lnk_path)
        .map_err(|e| format!("创建快捷方式失败：{e}"))
}

/// 在系统终端（cmd）中打开目录。
#[cfg(windows)]
pub fn open_terminal(dir: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    if !dir.is_dir() {
        return Err("不是文件夹".into());
    }
    let params = format!("/K cd /d \"{}\"", dir.display());
    let verb = wide_null("open");
    let file = wide_null("cmd.exe");
    let params_w = wide_null(&params);
    std::thread::spawn(move || unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params_w.as_ptr(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
    });
    Ok(())
}

/// 在系统终端（Terminal.app）中打开目录。
#[cfg(target_os = "macos")]
pub fn open_terminal(dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err("不是文件夹".into());
    }
    spawn_detached(OsStr::new("open"), &[OsStr::new("-a"), OsStr::new("Terminal"), dir.as_os_str()])
}

/// 在后台线程调用 ShellExecuteW 交给系统接管。
/// 同步调用会进入嵌套消息泵，若发生在 GPUI 事件回调内会重入任务调度，
/// 触发 App 借用 panic（0xc0000409），因此统一放到后台线程执行。
#[cfg(windows)]
pub fn shell_execute_async(verb: &str, target: &OsStr) -> Result<(), String> {
    spawn_shell_execute(verb, target, None)
}

#[cfg(windows)]
fn spawn_shell_execute(verb: &str, target: &OsStr, params: Option<&OsStr>) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    if target.is_empty() {
        return Err("目标路径为空".to_string());
    }
    let verb = wide_null(verb);
    let file = wide_os_null(target);
    let params = params.map(wide_os_null);
    std::thread::spawn(move || unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ref().map(|p| p.as_ptr()).unwrap_or(ptr::null()),
            ptr::null(),
            SW_SHOWNORMAL,
        );
    });
    Ok(())
}

/// 在后台线程用系统 `open` 交给默认程序接管（行为等价于 Windows ShellExecuteW）。
#[cfg(target_os = "macos")]
pub fn shell_execute_async(verb: &str, target: &OsStr) -> Result<(), String> {
    if target.is_empty() {
        return Err("目标路径为空".to_string());
    }
    match verb {
        "open" => spawn_detached(OsStr::new("open"), &[target]),
        "properties" => Err("macOS 暂不支持系统“属性”窗口".into()),
        _ => Err(format!("macOS 暂不支持操作：{verb}")),
    }
}

#[cfg(target_os = "macos")]
fn spawn_detached(program: &OsStr, args: &[&OsStr]) -> Result<(), String> {
    let program = program.to_os_string();
    let args: Vec<std::ffi::OsString> = args.iter().map(|a| a.to_os_string()).collect();
    std::thread::spawn(move || {
        let _ = std::process::Command::new(program).args(args).spawn();
    });
    Ok(())
}

/// 调用系统默认程序打开文件（Windows：资源管理器/ShellExecuteW；macOS：open）。
pub fn open_with_system(path: &Path) -> Result<(), String> {
    shell_execute_async("open", path.as_os_str())
}

/// 在系统文件管理器中打开所在目录并选中目标路径。
#[cfg(windows)]
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("目标路径为空".to_string());
    }
    let mut params = std::ffi::OsString::from("/select,\"");
    params.push(path.as_os_str());
    params.push("\"");
    spawn_shell_execute("open", OsStr::new("explorer.exe"), Some(&params))
}

/// 在 Finder 中打开所在目录并选中目标路径（`open -R`）。
#[cfg(target_os = "macos")]
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("目标路径为空".to_string());
    }
    spawn_detached(OsStr::new("open"), &[OsStr::new("-R"), path.as_os_str()])
}

#[cfg(windows)]
pub fn move_many_to_recycle_bin(paths: &[PathBuf]) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{
        FOF_ALLOWUNDO, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE,
        SHFILEOPSTRUCTW, SHFileOperationW,
    };
    if paths.is_empty() {
        return Ok(());
    }
    for p in paths {
        let wide_len = p.as_os_str().encode_wide().count();
        if wide_len >= 260 {
            return Err(format!(
                "路径过长（{wide_len} 字符），无法移入回收站；请使用永久删除或缩短路径：{}",
                p.display()
            ));
        }
        if p.as_os_str().to_string_lossy().starts_with(r"\\") {
            return Err(format!("网络路径不支持移入回收站：{}", p.display()));
        }
    }
    let mut from: Vec<u16> = Vec::new();
    for p in paths {
        from.extend(p.as_os_str().encode_wide());
        from.push(0);
    }
    from.push(0);
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.pTo = ptr::null();
    // FOF_WANTNUKEWARNING：目标卷不可回收时由系统弹出永久删除确认，避免静默销毁。
    op.fFlags = (FOF_ALLOWUNDO | FOF_WANTNUKEWARNING | FOF_NOERRORUI | FOF_SILENT) as u16;
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(format!("移入回收站失败（错误码 {rc}）"));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err("操作已取消".into());
    }
    Ok(())
}

/// 通过 NSFileManager 把文件移入系统废纸篓。
#[cfg(target_os = "macos")]
pub fn move_many_to_recycle_bin(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let fm = NSFileManager::defaultManager();
    for p in paths {
        let s = NSString::from_str(&p.to_string_lossy());
        let url = NSURL::fileURLWithPath(&s);
        fm.trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|e| format!("移入废纸篓失败（{}）：{}", p.display(), e.localizedDescription()))?;
    }
    Ok(())
}

pub fn delete_path(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("无法访问 {}：{e}", path.display()))?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path).map_err(|e| format!("删除文件夹失败：{e}"))
    } else {
        fs::remove_file(path).map_err(|e| format!("删除文件失败：{e}"))
    }
}

/// 永久删除所选文件/文件夹（不进回收站）。
pub fn permanent_delete_many(paths: &[PathBuf]) -> Result<(), String> {
    for p in paths {
        delete_path(p)?;
    }
    Ok(())
}

/// 调用 Windows“打开方式”对话框选择应用（对照 Arke：以 Unknown 类的 openas 动词启动，
/// 失败时回退 SHOpenWithDialog）。
#[cfg(windows)]
pub fn open_with_dialog(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows_sys::Win32::UI::Shell::{
        OAIF_EXEC, OPENASINFO, SEE_MASK_CLASSNAME, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
        SHOpenWithDialog, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    if path.as_os_str().is_empty() {
        return Err("目标路径为空".to_string());
    }
    let path = path.to_path_buf();
    std::thread::Builder::new()
        .name("omall-open-with".into())
        .spawn(move || unsafe {
            let com = CoInitializeEx(
                ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            );
            let verb = wide_null("openas");
            let class = wide_null("Unknown");
            let file = wide_os_null(path.as_os_str());
            let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask = SEE_MASK_NOASYNC | SEE_MASK_CLASSNAME | SEE_MASK_FLAG_NO_UI;
            info.lpVerb = verb.as_ptr();
            info.lpFile = file.as_ptr();
            info.lpClass = class.as_ptr();
            info.nShow = SW_SHOWNORMAL;
            if ShellExecuteExW(&mut info) == 0 {
                let open_info = OPENASINFO {
                    pcszFile: file.as_ptr(),
                    pcszClass: ptr::null(),
                    oaifInFlags: OAIF_EXEC,
                };
                SHOpenWithDialog(ptr::null_mut(), &open_info);
            }
            if com >= 0 {
                CoUninitialize();
            }
        })
        .map_err(|e| format!("无法启动打开方式：{e}"))?;
    Ok(())
}

/// macOS 没有等价的系统“打开方式”对话框，提示用户在 Finder 中选择应用。
#[cfg(target_os = "macos")]
pub fn open_with_dialog(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("目标路径为空".to_string());
    }
    Err("macOS 暂不支持“打开方式”选择对话框，请在 Finder 中右键选择打开应用".into())
}

/// 系统剪贴板中的文件列表（CF_HDROP）及是否剪切。
pub struct ClipboardFiles {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

#[cfg(windows)]
const CF_HDROP: u32 = 15;
#[cfg(windows)]
const CF_DIB: u32 = 8;
#[cfg(windows)]
const CF_UNICODETEXT: u32 = 13;
#[cfg(windows)]
const DROPEFFECT_COPY: u32 = 1;
#[cfg(windows)]
const DROPEFFECT_MOVE: u32 = 2;

/// macOS 自定义剪贴板类型：标记文件剪贴板中的“剪切”状态。
#[cfg(target_os = "macos")]
const PB_CUT_TYPE: &str = "com.omall.clipboard.cut";

#[cfg(windows)]
fn preferred_drop_effect_format() -> u32 {
    static FMT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *FMT.get_or_init(|| {
        use windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW;
        let name = wide_null("Preferred DropEffect");
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    })
}

#[cfg(windows)]
pub fn clipboard_has_files() -> bool {
    use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
    unsafe { IsClipboardFormatAvailable(CF_HDROP) != 0 }
}

#[cfg(target_os = "macos")]
pub fn clipboard_has_files() -> bool {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL};
    use objc2_foundation::NSArray;
    let pb = NSPasteboard::generalPasteboard();
    // extern static 在 edition 2024 中需要 unsafe 读取
    let file_type = unsafe { NSPasteboardTypeFileURL };
    let types = NSArray::from_slice(&[file_type]);
    pb.availableTypeFromArray(&types).is_some()
}

/// 把文件列表写入 Windows 系统剪贴板（CF_HDROP + Preferred DropEffect），供资源管理器等外部程序粘贴。
#[cfg(windows)]
pub fn set_clipboard_files(paths: &[PathBuf], cut: bool) -> Result<(), String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::DROPFILES;
    if paths.is_empty() {
        return Err("没有可复制的文件".into());
    }
    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(p.as_os_str().encode_wide());
        wide.push(0);
    }
    wide.push(0);
    let header = DROPFILES {
        pFiles: std::mem::size_of::<DROPFILES>() as u32,
        pt: windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
        fNC: 0,
        fWide: 1,
    };
    let header_bytes = unsafe {
        std::slice::from_raw_parts(
            &header as *const DROPFILES as *const u8,
            std::mem::size_of::<DROPFILES>(),
        )
    };
    let wide_bytes: Vec<u8> = wide.iter().flat_map(|u| u.to_le_bytes()).collect();
    let total = header_bytes.len() + wide_bytes.len();
    let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err("无法打开系统剪贴板".into());
        }
        let _ = EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, total);
        if hmem.is_null() {
            CloseClipboard();
            return Err("剪贴板内存分配失败".into());
        }
        let dst = GlobalLock(hmem) as *mut u8;
        if dst.is_null() {
            let _ = GlobalFree(hmem);
            CloseClipboard();
            return Err("剪贴板内存锁定失败".into());
        }
        ptr::copy_nonoverlapping(header_bytes.as_ptr(), dst, header_bytes.len());
        ptr::copy_nonoverlapping(wide_bytes.as_ptr(), dst.add(header_bytes.len()), wide_bytes.len());
        let _ = GlobalUnlock(hmem);
        if SetClipboardData(CF_HDROP, hmem).is_null() {
            let _ = GlobalFree(hmem);
            CloseClipboard();
            return Err("写入文件剪贴板失败".into());
        }
        let eff_mem = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of::<u32>());
        if !eff_mem.is_null() {
            let p = GlobalLock(eff_mem) as *mut u32;
            if !p.is_null() {
                ptr::write_unaligned(p, effect);
                let _ = GlobalUnlock(eff_mem);
                if SetClipboardData(preferred_drop_effect_format(), eff_mem).is_null() {
                    let _ = GlobalFree(eff_mem);
                }
            } else {
                let _ = GlobalFree(eff_mem);
            }
        }
        CloseClipboard();
    }
    Ok(())
}

/// 把文件列表写入 macOS 剪贴板（file-url 对象），剪切状态用自定义类型标记。
#[cfg(target_os = "macos")]
pub fn set_clipboard_files(paths: &[PathBuf], cut: bool) -> Result<(), String> {
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboard, NSPasteboardWriting};
    use objc2_foundation::{NSArray, NSString, NSURL};
    if paths.is_empty() {
        return Err("没有可复制的文件".into());
    }
    let mut urls: Vec<objc2::rc::Retained<ProtocolObject<dyn NSPasteboardWriting>>> =
        Vec::with_capacity(paths.len());
    for p in paths {
        let s = NSString::from_str(&p.to_string_lossy());
        urls.push(ProtocolObject::from_retained(NSURL::fileURLWithPath(&s)));
    }
    let objects = NSArray::from_retained_slice(&urls);
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    if !pb.writeObjects(&objects) {
        return Err("写入文件剪贴板失败".into());
    }
    if cut {
        let key = NSString::from_str(PB_CUT_TYPE);
        pb.setString_forType(&NSString::from_str("1"), &key);
    }
    Ok(())
}

/// 读取系统剪贴板中的文件列表；没有 CF_HDROP 时返回 None。
#[cfg(windows)]
pub fn clipboard_files() -> Result<Option<ClipboardFiles>, String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err("无法打开系统剪贴板".into());
        }
        let result = (|| -> Result<Option<ClipboardFiles>, String> {
            let handle = GetClipboardData(CF_HDROP);
            if handle.is_null() {
                return Ok(None);
            }
            let hdrop = handle as HDROP;
            let count = DragQueryFileW(hdrop, u32::MAX, ptr::null_mut(), 0);
            if count == 0 {
                return Ok(None);
            }
            let mut paths = Vec::with_capacity(count as usize);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, ptr::null_mut(), 0);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len as usize + 1];
                let n = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32);
                if n == 0 {
                    continue;
                }
                paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])));
            }
            if paths.is_empty() {
                return Ok(None);
            }
            let mut cut = false;
            let eff = GetClipboardData(preferred_drop_effect_format());
            if !eff.is_null() {
                let p = GlobalLock(eff) as *const u32;
                if !p.is_null() {
                    let v = ptr::read_unaligned(p);
                    cut = v & DROPEFFECT_MOVE != 0;
                    let _ = GlobalUnlock(eff);
                }
            }
            Ok(Some(ClipboardFiles { paths, cut }))
        })();
        CloseClipboard();
        result
    }
}

#[cfg(target_os = "macos")]
pub fn clipboard_files() -> Result<Option<ClipboardFiles>, String> {
    use objc2::ClassType;
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL};
    use objc2_foundation::{NSArray, NSString, NSURL};
    let pb = NSPasteboard::generalPasteboard();
    let file_type = unsafe { NSPasteboardTypeFileURL };
    let types = NSArray::from_slice(&[file_type]);
    if pb.availableTypeFromArray(&types).is_none() {
        return Ok(None);
    }
    let classes = NSArray::from_slice(&[NSURL::class()]);
    let Some(objects) = (unsafe { pb.readObjectsForClasses_options(&classes, None) }) else {
        return Ok(None);
    };
    let mut paths = Vec::new();
    for obj in objects.iter() {
        if let Some(url) = obj.downcast_ref::<NSURL>()
            && let Some(p) = url.path()
        {
            paths.push(PathBuf::from(p.to_string()));
        }
    }
    if paths.is_empty() {
        return Ok(None);
    }
    let cut = pb
        .stringForType(&NSString::from_str(PB_CUT_TYPE))
        .is_some_and(|v| v.to_string() == "1");
    Ok(Some(ClipboardFiles { paths, cut }))
}

/// 移动粘贴完成后：仅当剪贴板仍是同一批“剪切”文件时才清空（避免清掉用户后来复制的东西）。
pub fn finish_move_clipboard(paths: &[PathBuf]) {
    let Ok(Some(clip)) = clipboard_files() else {
        return;
    };
    if !clip.cut || clip.paths.len() != paths.len() {
        return;
    }
    let norm = |p: &Path| p.to_string_lossy().to_lowercase();
    let same = paths.iter().all(|p| clip.paths.iter().any(|q| norm(p) == norm(q)));
    if same {
        clear_clipboard_contents();
    }
}

#[cfg(windows)]
fn clear_clipboard_contents() {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard};
    unsafe {
        if OpenClipboard(ptr::null_mut()) != 0 {
            let _ = EmptyClipboard();
            CloseClipboard();
        }
    }
}

#[cfg(target_os = "macos")]
fn clear_clipboard_contents() {
    use objc2_app_kit::NSPasteboard;
    NSPasteboard::generalPasteboard().clearContents();
}

/// 读取系统剪贴板文本（CF_UNICODETEXT）。
#[cfg(windows)]
pub fn clipboard_text() -> Result<Option<String>, String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err("无法打开系统剪贴板".into());
        }
        let mut out = None;
        let handle = GetClipboardData(CF_UNICODETEXT);
        if !handle.is_null() {
            let p = GlobalLock(handle) as *const u16;
            if !p.is_null() {
                let max_chars = GlobalSize(handle) / std::mem::size_of::<u16>();
                let mut len = 0usize;
                while len < max_chars && ptr::read_unaligned(p.add(len)) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(p, len);
                out = Some(String::from_utf16_lossy(slice));
                let _ = GlobalUnlock(handle);
            }
        }
        CloseClipboard();
        Ok(out)
    }
}

#[cfg(target_os = "macos")]
pub fn clipboard_text() -> Result<Option<String>, String> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    let pb = NSPasteboard::generalPasteboard();
    Ok(pb
        .stringForType(unsafe { NSPasteboardTypeString })
        .map(|s| s.to_string()))
}

/// 读取系统剪贴板图片（CF_DIB）并转为 PNG。
#[cfg(windows)]
pub fn clipboard_image_png() -> Result<Option<Vec<u8>>, String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    let dib = unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err("无法打开系统剪贴板".into());
        }
        let mut data = None;
        let handle = GetClipboardData(CF_DIB);
        if !handle.is_null() {
            let size = GlobalSize(handle);
            let p = GlobalLock(handle) as *const u8;
            if !p.is_null() && size > 0 {
                data = Some(std::slice::from_raw_parts(p, size).to_vec());
                let _ = GlobalUnlock(handle);
            }
        }
        CloseClipboard();
        data
    };
    let Some(dib) = dib else {
        return Ok(None);
    };
    let Some(bmp) = dib_to_bmp(&dib) else {
        return Ok(None);
    };
    let Ok(img) = image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp) else {
        return Ok(None);
    };
    Ok(Some(crate::samples::encode_png(&img)))
}

/// 读取系统剪贴板中的 PNG 数据（Finder“拷贝图像”等提供 public.png 时直接返回）。
#[cfg(target_os = "macos")]
pub fn clipboard_image_png() -> Result<Option<Vec<u8>>, String> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG};
    let pb = NSPasteboard::generalPasteboard();
    let Some(data) = pb.dataForType(unsafe { NSPasteboardTypePNG }) else {
        return Ok(None);
    };
    Ok(Some(data.to_vec()))
}

#[cfg(windows)]
fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let bi_size = u32::from_le_bytes(dib[0..4].try_into().ok()?) as usize;
    if bi_size < 40 || dib.len() < bi_size {
        return None;
    }
    let bit_count = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let clr_used = u32::from_le_bytes(dib[32..36].try_into().ok()?);
    let mut palette = 0usize;
    if bit_count <= 8 {
        let n = if clr_used == 0 { 1usize << bit_count } else { clr_used as usize };
        palette = n * 4;
    } else if compression == 3 && bi_size == 40 {
        palette = 12;
    }
    let offset = 14 + bi_size + palette;
    let file_size = 14 + dib.len();
    if offset > file_size || file_size > u32::MAX as usize {
        return None;
    }
    let mut bmp = Vec::with_capacity(file_size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
    bmp.extend_from_slice(&0u16.to_le_bytes());
    bmp.extend_from_slice(&0u16.to_le_bytes());
    bmp.extend_from_slice(&(offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

/// 写入系统剪贴板文本（用于预览面板“复制路径”）。
#[cfg(windows)]
pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err("无法打开系统剪贴板".into());
        }
        let _ = EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            CloseClipboard();
            return Err("剪贴板内存分配失败".into());
        }
        let dst = GlobalLock(hmem) as *mut u16;
        if dst.is_null() {
            CloseClipboard();
            return Err("剪贴板内存锁定失败".into());
        }
        ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
        let _ = GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            CloseClipboard();
            return Err("写入系统剪贴板失败".into());
        }
        CloseClipboard();
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::NSString;
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    let s = NSString::from_str(text);
    if pb.setString_forType(&s, unsafe { NSPasteboardTypeString }) {
        Ok(())
    } else {
        Err("写入系统剪贴板失败".into())
    }
}

/// 回收站中的一个项目（Windows 解析 $Recycle.Bin 下的 $I / $R 文件对；macOS 为 ~/.Trash 条目）。
#[derive(Clone, Debug)]
pub struct RecycleItem {
    pub name: String,
    pub original_path: PathBuf,
    pub deleted: Option<SystemTime>,
    pub size: u64,
    pub is_dir: bool,
    pub kind: String,
    pub r_path: PathBuf,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub i_path: PathBuf,
}

#[cfg(windows)]
fn filetime_to_system_time(ft: u64) -> Option<SystemTime> {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    if ft <= EPOCH_DIFF_100NS {
        return None;
    }
    let secs = (ft - EPOCH_DIFF_100NS) / 10_000_000;
    let nanos = ((ft - EPOCH_DIFF_100NS) % 10_000_000) * 100;
    Some(UNIX_EPOCH + Duration::new(secs, nanos as u32))
}

#[cfg(windows)]
fn decode_utf16_bytes(bytes: &[u8], max_chars: usize) -> String {
    let mut units = Vec::new();
    for chunk in bytes.chunks_exact(2).take(max_chars) {
        let u = u16::from_le_bytes([chunk[0], chunk[1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

#[cfg(windows)]
fn parse_recycle_info(bytes: &[u8]) -> Option<(PathBuf, u64, Option<SystemTime>)> {
    if bytes.len() < 28 {
        return None;
    }
    let version = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
    let size = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    let ft = u64::from_le_bytes(bytes[16..24].try_into().ok()?);
    let deleted = filetime_to_system_time(ft);
    let path_text = if version >= 2 {
        let len = u32::from_le_bytes(bytes[24..28].try_into().ok()?) as usize;
        let path_bytes = bytes.get(28..)?;
        decode_utf16_bytes(path_bytes, len.min(32767))
    } else {
        let path_bytes = bytes.get(24..24 + 520).or_else(|| bytes.get(24..))?;
        decode_utf16_bytes(path_bytes, 260)
    };
    let path_text = path_text.trim_end_matches('\0').to_string();
    if path_text.is_empty() {
        return None;
    }
    Some((PathBuf::from(path_text), size, deleted))
}

#[cfg(windows)]
pub fn list_recycle_bin() -> Vec<RecycleItem> {
    let mut out = Vec::new();
    for drive in list_drives_detailed() {
        if matches!(drive.kind, DriveKind::Network | DriveKind::Optical) {
            continue;
        }
        let bin = drive.root.join("$Recycle.Bin");
        let Ok(subs) = fs::read_dir(&bin) else {
            continue;
        };
        for sub in subs.flatten() {
            let sub_path = sub.path();
            if !fs::metadata(&sub_path).map(|m| m.is_dir()).unwrap_or(false) {
                continue;
            }
            let Ok(items) = fs::read_dir(&sub_path) else {
                continue;
            };
            for ent in items.flatten() {
                let fname = ent.file_name().to_string_lossy().to_string();
                let Some(rest) = fname.strip_prefix("$I") else {
                    continue;
                };
                if rest.is_empty() {
                    continue;
                }
                let i_path = ent.path();
                let r_path = sub_path.join(format!("$R{rest}"));
                let Ok(bytes) = fs::read(&i_path) else {
                    continue;
                };
                let Some((original_path, size, deleted)) = parse_recycle_info(&bytes) else {
                    continue;
                };
                if !r_path.exists() {
                    continue;
                }
                let meta = fs::symlink_metadata(&r_path).ok();
                let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                let mut actual_size = size;
                if actual_size == 0
                    && let Some(m) = &meta
                    && !is_dir
                {
                    actual_size = m.len();
                }
                let ext = if is_dir {
                    String::new()
                } else {
                    original_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase()
                };
                let kind = if is_dir {
                    "文件夹".into()
                } else {
                    shell_type_name(&ext).unwrap_or_else(|| fallback_kind(&ext))
                };
                let name = original_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| fname.clone());
                out.push(RecycleItem {
                    name,
                    original_path,
                    deleted,
                    size: actual_size,
                    is_dir,
                    kind,
                    r_path,
                    i_path,
                });
            }
        }
    }
    out.sort_by(|a, b| b.deleted.cmp(&a.deleted));
    out
}

/// macOS 废纸篓（~/.Trash）。系统不记录原路径，original_path 留空、还原不可用。
#[cfg(target_os = "macos")]
pub fn list_recycle_bin() -> Vec<RecycleItem> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let Ok(rd) = fs::read_dir(home.join(".Trash")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let p = ent.path();
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        let is_dir = meta.is_dir();
        let ext = if is_dir {
            String::new()
        } else {
            p.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
        };
        let kind = if is_dir {
            "文件夹".into()
        } else {
            shell_type_name(&ext).unwrap_or_else(|| fallback_kind(&ext))
        };
        out.push(RecycleItem {
            name,
            original_path: PathBuf::new(),
            deleted: meta.modified().ok(),
            size: if is_dir { 0 } else { meta.len() },
            is_dir,
            kind,
            r_path: p,
            i_path: PathBuf::new(),
        });
    }
    out.sort_by(|a, b| b.deleted.cmp(&a.deleted));
    out
}

fn move_path(src: &Path, dest: &Path) -> Result<(), String> {
    if fs::rename(src, dest).is_ok() {
        return Ok(());
    }
    copy_recursive(src, dest)?;
    delete_path(src)
}

#[cfg(windows)]
pub fn restore_recycle_item(item: &RecycleItem) -> Result<PathBuf, String> {
    let parent = item
        .original_path
        .parent()
        .ok_or_else(|| "无法还原到盘符根目录以外".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("创建原目录失败：{e}"))?;
    let dest = if item.original_path.exists() {
        let name = item
            .original_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| item.name.clone());
        unique_target(parent, &name, item.is_dir)?
    } else {
        item.original_path.clone()
    };
    move_path(&item.r_path, &dest)?;
    let _ = fs::remove_file(&item.i_path);
    Ok(dest)
}

#[cfg(windows)]
pub fn delete_recycle_item(item: &RecycleItem) -> Result<(), String> {
    delete_path(&item.r_path)?;
    let _ = std::fs::remove_file(&item.i_path);
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn restore_recycle_item(_item: &RecycleItem) -> Result<PathBuf, String> {
    Err("macOS 系统废纸篓不记录原位置，暂不支持还原到原目录".into())
}

#[cfg(target_os = "macos")]
pub fn delete_recycle_item(item: &RecycleItem) -> Result<(), String> {
    delete_path(&item.r_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_filter_sort_and_ops() {
        let dir = std::env::temp_dir().join(format!("omall_files_test_{}", std::process::id()));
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
        let txt = sorted.iter().find(|e| e.name == "file2.txt").unwrap();
        assert!(txt.created.is_some());
        assert!(!txt.kind.is_empty());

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

    #[test]
    fn copy_move_auto_rename_and_delete() {
        let root = std::env::temp_dir().join(format!("omall_files_ops_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a.txt"), b"hello").unwrap();
        fs::write(src.join("sub/b.txt"), b"world").unwrap();

        let copied = copy_entry(&src, &dst).unwrap();
        assert!(copied.join("a.txt").exists());
        assert!(copied.join("sub/b.txt").exists());
        assert!(copy_entry(&src, &src).is_err());

        let copied2 = copy_entry(&src, &dst).unwrap();
        assert_ne!(copied, copied2);
        assert!(copied2.file_name().unwrap().to_string_lossy().contains("(2)"));
        assert_eq!(fs::read(copied.join("a.txt")).unwrap(), b"hello");

        let moved = move_entry(&src.join("a.txt"), &dst).unwrap();
        assert!(!src.join("a.txt").exists());
        assert!(moved.exists());
        assert_eq!(fs::read(&moved).unwrap(), b"hello");

        delete_path(&dst).unwrap();
        assert!(!dst.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn shell_type_names_drive_capacity_and_recycle_probe() {
        let kind = shell_type_name("docx").unwrap_or_default();
        assert!(!kind.is_empty(), "DOCX type name should resolve via shell");
        let drives = list_drives_detailed();
        assert!(!drives.is_empty());
        assert!(drives.iter().any(|d| d.total > 0));
        let _ = list_recycle_bin();
    }

    #[cfg(windows)]
    #[test]
    fn parses_network_shortcut_targets() {
        let root = std::env::temp_dir().join(format!("omall_net_lnk_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let lnk = root.join("target.lnk");
        let unc = "\\\\nas\\docs";
        let mut bytes = vec![0u8; 76];
        for unit in unc.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes.extend_from_slice(&[0, 0]);
        fs::write(&lnk, bytes).unwrap();
        assert_eq!(shortcut_unc_target(&lnk).as_deref(), Some(unc));
        assert!(!is_unc_share("\\nas"));
        assert!(is_unc_share("\\\\nas\\docs"));
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn parses_recycle_info_v2() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&2u64.to_le_bytes());
        bytes.extend_from_slice(&1234u64.to_le_bytes());
        bytes.extend_from_slice(&0u64.to_le_bytes());
        let path: Vec<u16> = "C:\\temp\\demo.txt".encode_utf16().collect();
        bytes.extend_from_slice(&(path.len() as u32).to_le_bytes());
        for u in &path {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        let (p, size, _) = parse_recycle_info(&bytes).unwrap();
        assert_eq!(p, PathBuf::from("C:\\temp\\demo.txt"));
        assert_eq!(size, 1234);
        assert_eq!(format_capacity(30 * 1024 * 1024 * 1024), "30 GB");
    }

    #[test]
    fn conflict_scan_settle_and_apply_follows_arke_rules() {
        let root = std::env::temp_dir().join(format!("omall_conflict_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dest = root.join("dest");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(src.join("a.txt"), b"new").unwrap();
        fs::write(dest.join("a.txt"), b"old").unwrap();

        let scan = scan_transfer(&[src.join("a.txt")], &dest, false);
        assert_eq!(scan.conflicts.len(), 1);
        assert_eq!(scan.conflicts[0].rel, "a.txt");
        assert!(scan.conflicts[0].replaceable);

        let skip = settle_transfer(&scan, &[ConflictChoice::Skip]);
        assert!(skip.actions.is_empty());
        assert_eq!(skip.skipped, 1);

        let keep = settle_transfer(&scan, &[ConflictChoice::KeepBoth]);
        assert_eq!(keep.actions.len(), 1);
        keep.actions[0].apply(false).unwrap();
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"old");
        assert_eq!(fs::read(dest.join("a (2).txt")).unwrap(), b"new");

        let scan = scan_transfer(&[src.join("a.txt")], &dest, false);
        let replace = settle_transfer(&scan, &[ConflictChoice::Replace]);
        replace.actions[0].apply(false).unwrap();
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"new");

        // 文件对文件夹不可替换：即使给了 Replace 也回落为 KeepBoth
        fs::create_dir_all(dest.join("b")).unwrap();
        fs::write(src.join("b"), b"file").unwrap();
        let scan = scan_transfer(&[src.join("b")], &dest, false);
        assert!(!scan.conflicts[0].replaceable);
        assert!(!scan.conflicts[0].allows(ConflictChoice::Replace));
        let fallback = settle_transfer(&scan, &[ConflictChoice::Replace]);
        fallback.actions[0].apply(false).unwrap();
        assert_eq!(fs::read(dest.join("b (2)")).unwrap(), b"file");

        // 同名文件夹递归合并并列出内部冲突
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(dest.join("sub")).unwrap();
        fs::write(src.join("sub").join("x.txt"), b"x").unwrap();
        fs::write(src.join("sub").join("y.txt"), b"newy").unwrap();
        fs::write(dest.join("sub").join("y.txt"), b"oldy").unwrap();
        let scan = scan_transfer(&[src.join("sub")], &dest, false);
        assert!(scan.merges);
        assert_eq!(scan.conflicts.len(), 1);
        assert_eq!(
            scan.conflicts[0].rel,
            format!("sub{}y.txt", std::path::MAIN_SEPARATOR)
        );
        let settled = settle_transfer(&scan, &[ConflictChoice::KeepBoth]);
        for a in &settled.actions {
            a.apply(false).unwrap();
        }
        assert_eq!(fs::read(dest.join("sub").join("x.txt")).unwrap(), b"x");
        assert_eq!(fs::read(dest.join("sub").join("y (2).txt")).unwrap(), b"newy");
        let _ = fs::remove_dir_all(&root);
    }
}
