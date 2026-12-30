//! 文件管理后端：目录枚举、自然排序与筛选、磁盘容量/卷标、文件复制/移动/回收站、
//! 回收站枚举与还原、调用系统默认程序，或交由上层在当前窗口标签页中打开文件。
//! 文件管理交互与界面基于 Arke（Koimsurai/Arke）源码二次开发。

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE, SIZE,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows_sys::Win32::NetworkManagement::WNet::WNetGetConnectionW;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic,
    FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetLogicalDrives, GetVolumeInformationW, WIN32_FIND_DATAW,
};
use windows_sys::Win32::UI::Shell::{
    SHCreateItemFromParsingName, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_TYPENAME,
    SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW, SIIGBF_THUMBNAILONLY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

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
pub enum DriveKind {
    Local,
    Removable,
    Network,
    Optical,
    Other,
}

impl DriveKind {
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
    out.sort_by_key(|a| a.label.to_lowercase());
    out
}

/// 从 .lnk 中提取 `\\server\\share` 目标。快捷方式同时保存 UTF-16 与 ANSI 路径，
/// 这里按两种编码扫描，避免为了几个网络位置引入完整 Shell COM。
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

pub fn is_network_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if is_unc_share(&text) {
        return true;
    }
    let mut chars = text.chars();
    if let (Some(drive), Some(':')) = (chars.next(), chars.next())
        && drive.is_ascii_alphabetic()
    {
        return network_unc(drive.to_ascii_uppercase()).is_some();
    }
    false
}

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
    !server.is_empty() && !share.is_empty() && !t.chars().any(|c| c.is_control())
}

impl DriveInfo {
    pub fn display_name(&self) -> String {
        if self.kind.is_network()
            && self.label.is_empty()
            && let Some(unc) = &self.unc
        {
            return unc.trim_start_matches('\\').to_string();
        }
        format!("{} ({}:)", self.label, self.letter)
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
    let mut ai = a.chars().flat_map(char::to_lowercase).peekable();
    let mut bi = b.chars().flat_map(char::to_lowercase).peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let mut na: Vec<char> = Vec::new();
                    while ai.peek().is_some_and(|c| c.is_ascii_digit()) {
                        if let Some(c) = ai.next() {
                            na.push(c);
                        }
                    }
                    let mut nb: Vec<char> = Vec::new();
                    while bi.peek().is_some_and(|c| c.is_ascii_digit()) {
                        if let Some(c) = bi.next() {
                            nb.push(c);
                        }
                    }
                    let ta_start = na.iter().position(|&c| c != '0').unwrap_or(na.len());
                    let tb_start = nb.iter().position(|&c| c != '0').unwrap_or(nb.len());
                    let ta = &na[ta_start..];
                    let tb = &nb[tb_start..];
                    let ord = ta
                        .len()
                        .cmp(&tb.len())
                        .then_with(|| ta.cmp(tb))
                        .then_with(|| na.len().cmp(&nb.len()));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                } else if ca != cb {
                    return ca.cmp(&cb);
                } else {
                    ai.next();
                    bi.next();
                }
            }
        }
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_os_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// 转为 `\\?\` 长路径前缀的宽字符（不含结尾 NUL），供 FindFirstFileExW / CreateFileW 突破 MAX_PATH。
pub(crate) fn wide_long_path(path: &Path) -> Vec<u16> {
    let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
    if raw.starts_with(&[92, 92, 63, 92]) || !path.is_absolute() {
        return raw;
    }
    let mut out: Vec<u16> = "\\\\?\\".encode_utf16().collect();
    if raw.starts_with(&[92, 92]) {
        out.extend("UNC\\".encode_utf16());
        out.extend_from_slice(&raw[2..]);
    } else {
        out.extend_from_slice(&raw);
    }
    out
}

pub(crate) fn wide_long_null(path: &Path) -> Vec<u16> {
    let mut out = wide_long_path(path);
    out.push(0);
    out
}

fn find_pattern(dir: &Path) -> Vec<u16> {
    let mut out = wide_long_path(dir);
    if !matches!(out.last(), Some(&c) if c == b'\\' as u16 || c == b'/' as u16) {
        out.push(b'\\' as u16);
    }
    out.push(b'*' as u16);
    out.push(0);
    out
}

fn filetime_ticks(ft: &windows_sys::Win32::Foundation::FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

/// 通过 Shell 查询扩展名对应的类型描述（如 "DOCX 文档" / "360压缩 ZIP 文件"）。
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

fn fallback_kind(ext: &str) -> String {
    if ext.is_empty() {
        "文件".into()
    } else {
        format!("{} 文件", ext.to_ascii_uppercase())
    }
}

/// 文件自身带图标（快捷方式、可执行文件、安装包等）的扩展名：优先通过 Shell 读取真实图标。
pub fn has_embedded_icon(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "exe"
            | "msi"
            | "msp"
            | "lnk"
            | "url"
            | "ico"
            | "cur"
            | "scr"
            | "cpl"
            | "dll"
            | "ocx"
            | "com"
            | "pif"
            | "appref-ms"
    )
}

/// 提取文件在资源管理器中显示的真实图标，转为 PNG 字节（失败返回 None，由调用方回退内置图标）。
pub fn shell_icon_png(path: &Path) -> Option<Vec<u8>> {
    let wide = wide_os_null(path.as_os_str());
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let res = unsafe {
        SHGetFileInfoW(
            wide.as_ptr(),
            0,
            &mut info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if res == 0 || info.hIcon.is_null() {
        return None;
    }
    let png = icon_to_png(info.hIcon);
    unsafe {
        DestroyIcon(info.hIcon);
    }
    png
}

fn icon_to_png(hicon: HICON) -> Option<Vec<u8>> {
    unsafe {
        let mut ii: ICONINFO = std::mem::zeroed();
        if GetIconInfo(hicon, &mut ii) == 0 {
            return None;
        }
        let result = bitmap_to_png(ii.hbmColor, ii.hbmMask);
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor);
        }
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask);
        }
        result
    }
}

unsafe fn bitmap_to_png(color: HBITMAP, mask: HBITMAP) -> Option<Vec<u8>> {
    unsafe {
        if color.is_null() {
            return None;
        }
        let mut bmp: BITMAP = std::mem::zeroed();
        if GetObjectW(
            color,
            std::mem::size_of::<BITMAP>() as i32,
            &mut bmp as *mut BITMAP as *mut std::ffi::c_void,
        ) == 0
        {
            return None;
        }
        let width = bmp.bmWidth.max(1);
        let height = bmp.bmHeight.max(1);
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width;
        bmi.bmiHeader.biHeight = -height;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        let dc = CreateCompatibleDC(ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let pixel_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        let mut pixels = vec![0u8; pixel_len];
        let lines = GetDIBits(
            dc,
            color,
            0,
            height as u32,
            pixels.as_mut_ptr() as *mut std::ffi::c_void,
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if lines == 0 {
            DeleteDC(dc);
            return None;
        }
        let has_alpha = pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        if !has_alpha {
            let mut masked = false;
            if !mask.is_null() {
                let mut mbmi: BITMAPINFO = std::mem::zeroed();
                mbmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                mbmi.bmiHeader.biWidth = width;
                mbmi.bmiHeader.biHeight = -height;
                mbmi.bmiHeader.biPlanes = 1;
                mbmi.bmiHeader.biBitCount = 1;
                mbmi.bmiHeader.biCompression = BI_RGB;
                let stride = (((width + 31) / 32) * 4) as usize;
                let mut mask_bits = vec![0u8; stride * height as usize];
                let mlines = GetDIBits(
                    dc,
                    mask,
                    0,
                    height as u32,
                    mask_bits.as_mut_ptr() as *mut std::ffi::c_void,
                    &mut mbmi,
                    DIB_RGB_COLORS,
                );
                if mlines != 0 {
                    for y in 0..height as usize {
                        for x in 0..width as usize {
                            let bit = (mask_bits[y * stride + x / 8] >> (7 - (x % 8))) & 1;
                            let idx = (y * width as usize + x) * 4;
                            pixels[idx + 3] = if bit == 1 { 0 } else { 255 };
                        }
                    }
                    masked = true;
                }
            }
            if !masked {
                for p in pixels.as_chunks_mut::<4>().0 {
                    p[3] = 255;
                }
            }
        }
        DeleteDC(dc);
        let mut rgba = vec![0u8; pixels.len()];
        for (src, dst) in pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rgba.chunks_exact_mut(4))
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
        let img = image::RgbaImage::from_raw(width as u32, height as u32, rgba)?;
        Some(crate::samples::encode_png(
            &image::DynamicImage::ImageRgba8(img),
        ))
    }
}

#[repr(C)]
struct IShellItemImageFactoryVtbl {
    query_interface: unsafe extern "system" fn(
        *mut std::ffi::c_void,
        *const windows_sys::core::GUID,
        *mut *mut std::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    get_image: unsafe extern "system" fn(
        *mut std::ffi::c_void,
        SIZE,
        i32,
        *mut HBITMAP,
    ) -> windows_sys::core::HRESULT,
}

const IID_ISHELL_ITEM_IMAGE_FACTORY: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0xBCC18B79_BA16_442F_80C4_8A59C30C463B);

/// 通过 Windows Shell（与资源管理器一致的缩略图提供器）提取视频等文件的缩略图，转为 PNG 字节。
pub fn shell_thumbnail_png(path: &Path) -> Option<Vec<u8>> {
    let wide = wide_os_null(path.as_os_str());
    unsafe {
        let mut factory: *mut std::ffi::c_void = ptr::null_mut();
        let hr = SHCreateItemFromParsingName(
            wide.as_ptr(),
            ptr::null_mut(),
            &IID_ISHELL_ITEM_IMAGE_FACTORY,
            &mut factory,
        );
        if hr < 0 || factory.is_null() {
            return None;
        }
        let vtbl_ptr = *(factory as *const *const IShellItemImageFactoryVtbl);
        if vtbl_ptr.is_null() {
            return None;
        }
        let vtbl = &*vtbl_ptr;
        let mut hbm: HBITMAP = ptr::null_mut();
        let hr = (vtbl.get_image)(
            factory,
            SIZE { cx: 320, cy: 240 },
            SIIGBF_THUMBNAILONLY,
            &mut hbm,
        );
        (vtbl.release)(factory);
        if hr < 0 || hbm.is_null() {
            return None;
        }
        let png = bitmap_to_png(hbm, ptr::null_mut());
        DeleteObject(hbm);
        png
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

/// FindFirstFileExW（FindExInfoBasic + LARGE_FETCH）一次枚举目录，属性/大小/时间来自同一条目录记录，
/// 不再对每个条目额外调用 symlink_metadata。仍返回隐藏项与重解析点，由调用方决定过滤与处理。
#[derive(Clone, Debug)]
pub struct RawDirEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_reparse: bool,
    pub hidden: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
}

fn scan_dir_raw_with(
    path: &Path,
    mut on_entry: impl FnMut(RawDirEntry) -> bool,
) -> Result<(), String> {
    // 先确认目录存在且为目录：空目录的 FindFirstFile 也返回 ERROR_FILE_NOT_FOUND，需区分。
    match fs::metadata(path) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err("无法读取目录：目录名称无效。".into()),
        Err(e) => return Err(format!("无法读取目录：{e}")),
    }
    let pattern = find_pattern(path);
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            pattern.as_ptr(),
            FindExInfoBasic,
            &mut data as *mut WIN32_FIND_DATAW as *mut std::ffi::c_void,
            FindExSearchNameMatch,
            ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let code = unsafe { GetLastError() };
        // 空目录时 FindFirstFile 返回 ERROR_FILE_NOT_FOUND
        if code == ERROR_FILE_NOT_FOUND || code == ERROR_NO_MORE_FILES {
            return Ok(());
        }
        let err = std::io::Error::from_raw_os_error(code as i32);
        return Err(format!("无法读取目录：{err}"));
    }
    loop {
        let name = wide_to_string(&data.cFileName);
        if !name.is_empty() && name != "." && name != ".." {
            let attrs = data.dwFileAttributes;
            let is_dir = attrs & FILE_ATTRIBUTE_DIRECTORY != 0;
            let is_reparse = attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0;
            let hidden = attrs & FILE_ATTRIBUTE_HIDDEN != 0 || name.starts_with('.');
            let size = ((data.nFileSizeHigh as u64) << 32) | data.nFileSizeLow as u64;
            let entry = RawDirEntry {
                path: path.join(&name),
                name,
                is_dir,
                is_reparse,
                hidden,
                size: if is_dir { 0 } else { size },
                modified: filetime_to_system_time(filetime_ticks(&data.ftLastWriteTime)),
                created: filetime_to_system_time(filetime_ticks(&data.ftCreationTime)),
            };
            if !on_entry(entry) {
                unsafe { FindClose(handle) };
                return Ok(());
            }
        }
        let ok = unsafe { FindNextFileW(handle, &mut data) };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            unsafe { FindClose(handle) };
            if code == ERROR_NO_MORE_FILES {
                break;
            }
            let err = std::io::Error::from_raw_os_error(code as i32);
            return Err(format!("无法读取目录：{err}"));
        }
    }
    Ok(())
}

pub fn scan_dir_raw(path: &Path) -> Result<Vec<RawDirEntry>, String> {
    let mut out = Vec::new();
    scan_dir_raw_with(path, |entry| {
        out.push(entry);
        true
    })?;
    Ok(out)
}

fn convert_raw_entries(
    path: &Path,
    show_hidden: bool,
    mut on_entry: impl FnMut(FileEntry) -> bool,
) -> Result<(), String> {
    let mut kind_cache: HashMap<String, String> = HashMap::new();
    scan_dir_raw_with(path, |ent| {
        if ent.hidden && !show_hidden {
            return true;
        }
        let mut is_dir = ent.is_dir;
        if !is_dir && ent.is_reparse {
            is_dir = fs::metadata(&ent.path).map(|m| m.is_dir()).unwrap_or(false);
        }
        let ext = if is_dir {
            String::new()
        } else {
            ent.path
                .extension()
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
        on_entry(make_entry(
            ent.name,
            ent.path,
            is_dir,
            false,
            if is_dir { 0 } else { ent.size },
            ent.modified,
            ent.created,
            ent.hidden,
            kind,
        ))
    })
}

/// 在后台线程中读取目录（不跟随递归；符号链接目录可进入）。
pub fn list_dir(path: &Path, show_hidden: bool) -> Result<Vec<FileEntry>, String> {
    let mut out = Vec::new();
    convert_raw_entries(path, show_hidden, |entry| {
        out.push(entry);
        true
    })?;
    Ok(out)
}

/// 边枚举边按批回调：大目录/网络目录可在全部枚举完成前先显示已读到的条目。
/// 回调返回 false 会立即停止枚举（页面已切换或接收端关闭）。
pub fn list_dir_batched(
    path: &Path,
    show_hidden: bool,
    batch_size: usize,
    mut on_batch: impl FnMut(Vec<FileEntry>) -> bool,
) -> Result<Vec<FileEntry>, String> {
    let mut out = Vec::new();
    let mut batch = Vec::new();
    let batch_size = batch_size.max(1);
    let mut last_emit = Instant::now();
    let mut cancelled = false;
    let mut emitted = false;
    convert_raw_entries(path, show_hidden, |entry| {
        out.push(entry.clone());
        batch.push(entry);
        if batch.len() >= batch_size || last_emit.elapsed() >= Duration::from_millis(80) {
            let send = std::mem::take(&mut batch);
            if !on_batch(send) {
                cancelled = true;
                return false;
            }
            emitted = true;
            last_emit = Instant::now();
        }
        true
    })?;
    if cancelled {
        return Ok(out);
    }
    if emitted && !batch.is_empty() {
        let _ = on_batch(batch);
    }
    Ok(out)
}

/// 不区分大小写的包含判断；ASCII 走无需分配的字节比较，非 ASCII 回退小写化。
fn contains_icase(hay: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if hay.is_ascii() && needle_lower.is_ascii() {
        let h = hay.as_bytes();
        let n = needle_lower.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        return h
            .windows(n.len())
            .any(|w| w.iter().zip(n).all(|(a, b)| a.to_ascii_lowercase() == *b));
    }
    hay.to_lowercase().contains(needle_lower)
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
        .filter(|e| (show_hidden || !e.hidden) && contains_icase(&e.name, &q))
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

fn drive_space(root: &str) -> (u64, u64) {
    let wide = wide_null(root);
    let mut free = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut total_free) };
    if ok != 0 && total > 0 {
        (free, total)
    } else {
        (0, 0)
    }
}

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
    if t.chars().any(|c| {
        c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    }) {
        return Err("名称包含非法字符（< > : \" / \\ | ? *）".into());
    }
    if t.ends_with(['.', ' ']) {
        return Err("名称不能以点或空格结尾".into());
    }
    let stem = t.split('.').next().unwrap_or(t).to_ascii_uppercase();
    // Windows 也保留上标数字设备名 COM¹/²/³、LPT¹/²/³。
    let reserved_digit = |c: char| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³');
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.chars().count() == 4
            && stem.chars().nth(3).is_some_and(reserved_digit))
    {
        return Err("名称是 Windows 保留设备名".into());
    }
    Ok(t.to_string())
}

pub fn create_folder(dir: &Path, base: &str) -> Result<PathBuf, String> {
    let base = base.trim();
    let base = if base.is_empty() {
        "新建文件夹"
    } else {
        base
    };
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

/// 判断两个路径是否指向同一文件（Windows 下大小写不敏感，`foo` 与 `Foo` 为同一文件）。
fn same_file_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

pub fn rename_entry(old: &Path, new_name: &str) -> Result<PathBuf, String> {
    let new_name = validate_new_name(new_name)?;
    let parent = old.parent().ok_or_else(|| "无法重命名根目录".to_string())?;
    let target = parent.join(&new_name);
    if target == old {
        return Ok(target);
    }
    if target.exists() && !same_file_path(old, &target) {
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
    let opts = crate::file_copy::CopyOptions::from_prefs();
    crate::file_copy::copy_path(src, dst, &opts)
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
pub fn copy_entry(src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    copy_into_dir(src, dest_dir)
}

/// 移动文件/文件夹到目标文件夹；重名时自动追加序号，不覆盖已有文件。
pub fn move_entry(src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    move_into_dir(src, dest_dir)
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

/// 路径比较键：Windows 文件系统大小写不敏感。
pub(crate) fn path_key(p: &Path) -> String {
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
    out.sort_by_key(|a| a.name.to_lowercase());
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
    Free {
        source: PathBuf,
        folder: PathBuf,
    },
    Duplicate {
        source: PathBuf,
        folder: PathBuf,
    },
    Asked {
        ix: usize,
        folder: PathBuf,
    },
    Merge {
        source: PathBuf,
        children: Vec<TransferNode>,
    },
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
        if incoming.kind_dir
            && existing.dir_like
            && may_enter_folder(source, &target, existing)
            && let (Some(there), Some(inside)) = (scan_listing(&target), scan_items(source))
        {
            self.merges = true;
            let children = self.merge(source, &target, rel, &there, &inside);
            return TransferNode::Merge {
                source: source.to_path_buf(),
                children,
            };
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
                format!("{}\\{}", rel, item.name)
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
        let own = source.parent().is_some_and(|p| path_key(p) == home);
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
    Rename {
        from: PathBuf,
        to: PathBuf,
    },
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

/// 生成同目录备份路径，用于替换冲突时暂存被覆盖的原目标。
fn replacement_backup_path(dst: &Path) -> Result<PathBuf, String> {
    let parent = dst
        .parent()
        .ok_or_else(|| "无法替换磁盘根目录".to_string())?;
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| "无效的目标路径".to_string())?;
    let is_dir = fs::symlink_metadata(dst)
        .map(|m| m.is_dir())
        .unwrap_or(false);
    unique_target(parent, &format!(".omall-backup-{name}"), is_dir)
}

/// 覆盖替换目标：先把旧目标改名备份，写入失败则清理半成品并恢复旧目标，成功后再删备份。
fn replace_target(
    dst: &Path,
    expected: &Option<ConflictSide>,
    write: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if !dst.exists() {
        return write();
    }
    check_replace_expected(dst, expected)?;
    let backup = replacement_backup_path(dst)?;
    fs::rename(dst, &backup).map_err(|e| format!("无法备份原文件（可能被占用）：{e}"))?;
    match write() {
        Ok(()) => {
            let _ = delete_path(&backup);
            Ok(())
        }
        Err(err) => {
            if dst.exists() {
                let _ = delete_path(dst);
            }
            match fs::rename(&backup, dst) {
                Ok(()) => Err(err),
                Err(restore_err) => Err(format!(
                    "{err}；恢复原文件失败：{restore_err}（原文件已备份到 {}）",
                    backup.display()
                )),
            }
        }
    }
}

/// 顺序执行一组文件动作（正向/反向），供 UI 与流程级测试共用同一执行出口。
pub fn apply_actions(actions: &[FileAction], reverse: bool) -> Result<(), String> {
    if reverse {
        for action in actions.iter().rev() {
            action.apply(true)?;
        }
    } else {
        for action in actions {
            action.apply(false)?;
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
                if b.exists() && a != b && !same_file_path(a, b) {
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
                } else if dst.exists() && dst != src {
                    if *overwrite {
                        replace_target(dst, expected, || copy_recursive(src, dst))
                    } else {
                        Err(format!("目标已存在：{}", dst.display()))
                    }
                } else {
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
                        replace_target(b, exp, || move_path(a, b))
                    } else {
                        Err(format!("目标已存在：{}", b.display()))
                    }
                } else {
                    move_path(a, b)
                }
            }
            Self::RemoveDirIfEmpty(p) => {
                if reverse {
                    fs::create_dir_all(p).map_err(|e| format!("恢复文件夹失败：{e}"))
                } else if p.is_dir() {
                    let empty = fs::read_dir(p)
                        .map(|mut rd| rd.next().is_none())
                        .unwrap_or(false);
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
                let Some(name) = source.file_name().map(|n| n.to_string_lossy().to_string()) else {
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
                let Some(name) = source.file_name().map(|n| n.to_string_lossy().to_string()) else {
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
                let Some(name) = source.file_name().map(|n| n.to_string_lossy().to_string()) else {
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
                    self.actions
                        .push(FileAction::RemoveDirIfEmpty(source.clone()));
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
    let base = if base.is_empty() {
        "新建文件夹"
    } else {
        base
    };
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
    if target.exists() && !same_file_path(old, &target) {
        return Err("目标名称已存在".into());
    }
    Ok(Some(FileAction::Rename {
        from: old.to_path_buf(),
        to: target,
    }))
}

/// 通过 Windows 脚本宿主创建 .lnk 快捷方式（不依赖额外 COM 绑定）。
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

/// 在系统终端（PowerShell）中打开目录。
pub fn open_terminal(dir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    if !dir.is_dir() {
        return Err("不是文件夹".into());
    }
    // 目录通过环境变量传给 PowerShell，避免路径拼进命令行被 cmd/shell 展开或注入。
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NoExit",
            "-Command",
            "Set-Location -LiteralPath $env:OMALL_TERMINAL_DIR",
        ])
        .env("OMALL_TERMINAL_DIR", dir)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map_err(|e| format!("打开终端失败：{e}"))?;
    Ok(())
}

/// 打开系统“属性”对话框。`ShellExecuteW("properties")` 不带 `SEE_MASK_INVOKEIDLIST`
/// 会返回 SE_ERR_NOASSOC（31）且不弹窗，因此改用 `SHObjectProperties` 并传入所属窗口。
#[cfg(windows)]
pub fn show_properties(path: &Path, owner: isize) -> Result<(), String> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Shell::{SHOP_FILEPATH, SHObjectProperties};
    if path.as_os_str().is_empty() {
        return Err("目标路径为空".to_string());
    }
    let target = wide_os_null(path.as_os_str());
    let hwnd: HWND = if owner == 0 {
        ptr::null_mut()
    } else {
        owner as HWND
    };
    let ok =
        unsafe { SHObjectProperties(hwnd, SHOP_FILEPATH as u32, target.as_ptr(), ptr::null()) };
    if ok != 0 {
        Ok(())
    } else {
        Err(format!(
            "打开属性窗口失败（错误码 {}）",
            std::io::Error::last_os_error()
        ))
    }
}

#[cfg(not(windows))]
pub fn show_properties(_path: &Path, _owner: isize) -> Result<(), String> {
    Err("当前平台不支持系统属性窗口".into())
}

/// 在后台线程调用 ShellExecuteW 交给系统接管。
/// 同步调用会进入嵌套消息泵，若发生在 GPUI 事件回调内会重入任务调度，
/// 触发 App 借用 panic（0xc0000409），因此统一放到后台线程执行。
pub fn shell_execute_async(verb: &str, target: &OsStr) -> Result<(), String> {
    spawn_shell_execute(verb, target, None)
}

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

/// 调用 Windows 默认程序打开文件（资源管理器/ShellExecuteW）。
pub fn open_with_system(path: &Path) -> Result<(), String> {
    shell_execute_async("open", path.as_os_str())
}

/// 在系统资源管理器中打开所在目录并选中目标路径。
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("目标路径为空".to_string());
    }
    let mut params = std::ffi::OsString::from("/select,\"");
    params.push(path.as_os_str());
    params.push("\"");
    spawn_shell_execute("open", OsStr::new("explorer.exe"), Some(&params))
}

/// 回收站可用性检查：仅本地固定/可移动磁盘且存在 $Recycle.Bin 才允许“移入回收站”，
/// 避免在无回收站的卷上被系统静默永久删除或弹出不可见的确认框。
fn recycle_bin_ready(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    let Some(root) = path.ancestors().last().map(Path::to_path_buf) else {
        return Err("无法确定目标磁盘".into());
    };
    let wide = wide_null(&root.to_string_lossy());
    let typ = unsafe { GetDriveTypeW(wide.as_ptr()) };
    if typ != DRIVE_FIXED && typ != DRIVE_REMOVABLE {
        return Err(format!(
            "该位置不支持回收站，请使用「永久删除」：{}",
            path.display()
        ));
    }
    if !root.join("$Recycle.Bin").is_dir() {
        return Err(format!(
            "目标磁盘未启用回收站，已拒绝静默永久删除；请使用「永久删除」：{}",
            path.display()
        ));
    }
    Ok(())
}

pub fn move_many_to_recycle_bin(paths: &[PathBuf]) -> Result<(), String> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW, SHFileOperationW,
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
        recycle_bin_ready(p)?;
    }
    let mut from: Vec<u16> = Vec::new();
    for p in paths {
        from.extend(p.as_os_str().encode_wide());
        from.push(0);
    }
    from.push(0);
    // SHFileOperation 在 STA 线程里调用最稳妥；无回收站的情况下 WANTNUKEWARNING 会在
    // 后台线程弹不可见确认框导致永久阻塞，已在上面通过 recycle_bin_ready 预检排除。
    let com = unsafe {
        CoInitializeEx(
            ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    let result = (|| {
        let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        op.pTo = ptr::null();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOERRORUI | FOF_SILENT) as u16;
        let rc = unsafe { SHFileOperationW(&mut op) };
        if rc != 0 {
            return Err(format!("移入回收站失败（错误码 {rc}）"));
        }
        if op.fAnyOperationsAborted != 0 {
            return Err("操作已取消".into());
        }
        Ok(())
    })();
    if com >= 0 {
        unsafe { CoUninitialize() };
    }
    result
}

pub fn delete_path(path: &Path) -> Result<(), String> {
    let meta =
        fs::symlink_metadata(path).map_err(|e| format!("无法访问 {}：{e}", path.display()))?;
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
pub fn open_with_dialog(path: &Path) -> Result<(), String> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{
        OAIF_EXEC, OPENASINFO, SEE_MASK_CLASSNAME, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
        SHELLEXECUTEINFOW, SHOpenWithDialog, ShellExecuteExW,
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

/// 系统剪贴板中的文件列表（CF_HDROP）及是否剪切。
pub struct ClipboardFiles {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

const CF_HDROP: u32 = 15;
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;

fn preferred_drop_effect_format() -> u32 {
    static FMT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *FMT.get_or_init(|| {
        use windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW;
        let name = wide_null("Preferred DropEffect");
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    })
}

pub fn clipboard_has_files() -> bool {
    use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
    unsafe { IsClipboardFormatAvailable(CF_HDROP) != 0 }
}

/// 把文件列表写入 Windows 系统剪贴板（CF_HDROP + Preferred DropEffect），供资源管理器等外部程序粘贴。
pub fn set_clipboard_files(paths: &[PathBuf], cut: bool) -> Result<(), String> {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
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
    let effect = if cut {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    };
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
        ptr::copy_nonoverlapping(
            wide_bytes.as_ptr(),
            dst.add(header_bytes.len()),
            wide_bytes.len(),
        );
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
    crate::clipboard::note_self_write();
    Ok(())
}

/// 读取系统剪贴板中的文件列表；没有 CF_HDROP 时返回 None。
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

/// 移动粘贴完成后：仅当剪贴板仍是同一批“剪切”文件时才清空（避免清掉用户后来复制的东西）。
pub fn finish_move_clipboard(paths: &[PathBuf]) {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard};
    let Ok(Some(clip)) = clipboard_files() else {
        return;
    };
    if !clip.cut || clip.paths.len() != paths.len() {
        return;
    }
    let norm = |p: &Path| p.to_string_lossy().to_lowercase();
    let same = paths
        .iter()
        .all(|p| clip.paths.iter().any(|q| norm(p) == norm(q)));
    if same {
        unsafe {
            if OpenClipboard(ptr::null_mut()) != 0 {
                let _ = EmptyClipboard();
                CloseClipboard();
            }
        }
    }
}

/// 读取系统剪贴板文本（CF_UNICODETEXT）。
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

/// 读取系统剪贴板图片（CF_DIB）并转为 PNG。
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
        let n = if clr_used == 0 {
            1usize << bit_count
        } else {
            clr_used as usize
        };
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
pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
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
    crate::clipboard::note_self_write();
    Ok(())
}

/// 把 PNG 图片写入系统剪贴板（转 CF_DIB 32 位 BGRA），供其他程序粘贴。
pub fn set_clipboard_image_png(png: &[u8]) -> Result<(), String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    let img = image::load_from_memory(png).map_err(|e| format!("图片解码失败：{e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    if w == 0 || h == 0 || w > 32767 || h > 32767 {
        return Err("图片尺寸无效".into());
    }
    let size_image = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "图片过大".to_string())?;
    if size_image > 512 * 1024 * 1024 {
        return Err("图片过大，无法写入剪贴板".into());
    }
    let mut dib = Vec::with_capacity(40 + size_image);
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(w as i32).to_le_bytes());
    dib.extend_from_slice(&(h as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&(size_image as u32).to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    for y in (0..h).rev() {
        for x in 0..w {
            let p = rgba.get_pixel(x, y).0;
            dib.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err("无法打开系统剪贴板".into());
        }
        let _ = EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, dib.len());
        if hmem.is_null() {
            CloseClipboard();
            return Err("剪贴板内存分配失败".into());
        }
        let dst = GlobalLock(hmem) as *mut u8;
        if dst.is_null() {
            let _ = windows_sys::Win32::Foundation::GlobalFree(hmem);
            CloseClipboard();
            return Err("剪贴板内存锁定失败".into());
        }
        ptr::copy_nonoverlapping(dib.as_ptr(), dst, dib.len());
        let _ = GlobalUnlock(hmem);
        if SetClipboardData(CF_DIB, hmem).is_null() {
            let _ = windows_sys::Win32::Foundation::GlobalFree(hmem);
            CloseClipboard();
            return Err("写入图片剪贴板失败".into());
        }
        CloseClipboard();
    }
    crate::clipboard::note_self_write();
    Ok(())
}

/// 回收站中的一个项目（解析 $Recycle.Bin 下的 $I / $R 文件对）。
#[derive(Clone, Debug)]
pub struct RecycleItem {
    pub name: String,
    pub original_path: PathBuf,
    pub deleted: Option<SystemTime>,
    pub size: u64,
    pub is_dir: bool,
    pub kind: String,
    pub r_path: PathBuf,
    pub i_path: PathBuf,
}

fn filetime_to_system_time(ft: u64) -> Option<SystemTime> {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    if ft <= EPOCH_DIFF_100NS {
        return None;
    }
    let secs = (ft - EPOCH_DIFF_100NS) / 10_000_000;
    let nanos = ((ft - EPOCH_DIFF_100NS) % 10_000_000) * 100;
    Some(UNIX_EPOCH + Duration::new(secs, nanos as u32))
}

fn decode_utf16_bytes(bytes: &[u8], max_chars: usize) -> String {
    let mut units = Vec::new();
    for chunk in bytes.as_chunks::<2>().0.iter().take(max_chars) {
        let u = u16::from_le_bytes([chunk[0], chunk[1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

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

fn move_path(src: &Path, dest: &Path) -> Result<(), String> {
    if fs::rename(src, dest).is_ok() {
        return Ok(());
    }
    if let Err(e) = copy_recursive(src, dest) {
        let _ = delete_path(dest);
        return Err(e);
    }
    delete_path(src)
}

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

pub fn delete_recycle_item(item: &RecycleItem) -> Result<(), String> {
    delete_path(&item.r_path)?;
    let _ = fs::remove_file(&item.i_path);
    Ok(())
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
        assert!(
            copied2
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains("(2)")
        );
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

    #[test]
    fn list_dir_batched_emits_all_entries_in_batches() {
        let root = std::env::temp_dir().join(format!("omall_batch_dir_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for i in 0..7 {
            fs::write(root.join(format!("f{i}.txt")), b"x").unwrap();
        }
        let mut batches = Vec::new();
        let raw = list_dir_batched(&root, true, 2, |batch| {
            batches.push(batch.len());
            true
        })
        .unwrap();
        assert_eq!(raw.len(), 7);
        assert!(batches.len() >= 3);
        assert_eq!(batches.iter().sum::<usize>(), 7);
        let _ = fs::remove_dir_all(&root);
    }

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
        assert_eq!(scan.conflicts[0].rel, "sub\\y.txt");
        let settled = settle_transfer(&scan, &[ConflictChoice::KeepBoth]);
        apply_actions(&settled.actions, false).unwrap();
        assert_eq!(fs::read(dest.join("sub").join("x.txt")).unwrap(), b"x");
        assert_eq!(
            fs::read(dest.join("sub").join("y (2).txt")).unwrap(),
            b"newy"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replace_failure_restores_original_target() {
        let root = std::env::temp_dir().join(format!("omall_replace_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let dst = root.join("a.txt");
        fs::write(&dst, b"old").unwrap();

        // 写入失败：原目标必须恢复
        let err = replace_target(&dst, &None, || Err("模拟写入失败".into())).unwrap_err();
        assert!(err.contains("模拟写入失败"));
        assert_eq!(fs::read(&dst).unwrap(), b"old");

        // 半成品写入后失败：清理半成品并恢复原目标
        let err = replace_target(&dst, &None, || {
            fs::write(&dst, b"partial").unwrap();
            Err("boom".into())
        })
        .unwrap_err();
        assert_eq!(err, "boom");
        assert_eq!(fs::read(&dst).unwrap(), b"old");

        // 成功：替换为目标新内容且不残留备份
        replace_target(&dst, &None, || {
            fs::write(&dst, b"new").map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        let leftovers: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".omall-backup-")
            })
            .collect();
        assert!(leftovers.is_empty());

        // Copy 覆盖失败（源不存在）时原目标不被删除
        let missing = root.join("missing.txt");
        let action = FileAction::Copy {
            src: missing,
            dst: dst.clone(),
            overwrite: true,
            expected: None,
        };
        assert!(action.apply(false).is_err());
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn case_only_rename_is_allowed() {
        let root = std::env::temp_dir().join(format!("omall_case_rename_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let file = root.join("foo.txt");
        fs::write(&file, b"x").unwrap();

        let action = plan_rename(&file, "Foo.txt").unwrap().unwrap();
        action.apply(false).unwrap();
        let names: Vec<String> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["Foo.txt".to_string()]);

        action.apply(true).unwrap();
        let names: Vec<String> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["foo.txt".to_string()]);

        // 真正同名的其他文件仍应拒绝
        fs::write(root.join("bar.txt"), b"y").unwrap();
        assert!(plan_rename(&root.join("foo.txt"), "bar.txt").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn flow_mixed_multi_item_paste_applies_user_choices() {
        let root = std::env::temp_dir().join(format!("omall_flow_mixed_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dest = root.join("dest");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(dest.join("sub")).unwrap();
        fs::write(src.join("free.txt"), b"free").unwrap();
        fs::write(src.join("dup.txt"), b"newdup").unwrap();
        fs::write(src.join("keep.txt"), b"newkeep").unwrap();
        fs::write(src.join("sub").join("x.txt"), b"newx").unwrap();
        fs::write(src.join("sub").join("y.txt"), b"newy").unwrap();
        fs::write(dest.join("dup.txt"), b"olddup").unwrap();
        fs::write(dest.join("keep.txt"), b"oldkeep").unwrap();
        fs::write(dest.join("sub").join("x.txt"), b"oldx").unwrap();

        let sources = vec![
            src.join("free.txt"),
            src.join("dup.txt"),
            src.join("keep.txt"),
            src.join("sub"),
        ];
        let scan = scan_transfer(&sources, &dest, false);
        assert_eq!(scan.conflicts.len(), 3);
        let choices: Vec<ConflictChoice> = scan
            .conflicts
            .iter()
            .map(|c| match c.rel.as_str() {
                "dup.txt" => ConflictChoice::Skip,
                "keep.txt" => ConflictChoice::KeepBoth,
                "sub\\x.txt" => ConflictChoice::Replace,
                other => panic!("unexpected conflict {other}"),
            })
            .collect();
        let settled = settle_transfer(&scan, &choices);
        assert_eq!(settled.skipped, 1);
        assert_eq!(settled.replaced, 1);
        assert_eq!(settled.placed, 4);
        apply_actions(&settled.actions, false).unwrap();

        assert_eq!(fs::read(dest.join("free.txt")).unwrap(), b"free");
        assert_eq!(fs::read(dest.join("dup.txt")).unwrap(), b"olddup");
        assert!(!dest.join("dup (2).txt").exists());
        assert_eq!(fs::read(dest.join("keep.txt")).unwrap(), b"oldkeep");
        assert_eq!(fs::read(dest.join("keep (2).txt")).unwrap(), b"newkeep");
        assert_eq!(fs::read(dest.join("sub").join("x.txt")).unwrap(), b"newx");
        assert_eq!(fs::read(dest.join("sub").join("y.txt")).unwrap(), b"newy");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn flow_multi_subitem_paste_failure_stops_and_retry_succeeds() {
        let root = std::env::temp_dir().join(format!("omall_flow_retry_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dest = root.join("dest");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(src.join("a.txt"), b"newA").unwrap();
        fs::write(src.join("b.txt"), b"newB").unwrap();
        let sources = vec![src.join("a.txt"), src.join("b.txt")];

        let scan = scan_transfer(&sources, &dest, false);
        let settled = settle_transfer(&scan, &[]);
        assert_eq!(settled.actions.len(), 2);
        // 决策完成后目标被其他程序占用：真实执行路径必须报错并停止后续动作
        fs::write(dest.join("a.txt"), b"blocker").unwrap();
        let err = apply_actions(&settled.actions, false).unwrap_err();
        assert!(err.contains("目标已存在"));
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"blocker");
        assert!(!dest.join("b.txt").exists());

        // 解决冲突后重试同一任务：走真实扫描 → 决策 → 执行链路
        fs::remove_file(dest.join("a.txt")).unwrap();
        let retry = scan_transfer(&sources, &dest, false);
        assert!(retry.conflicts.is_empty());
        let settled = settle_transfer(&retry, &[]);
        apply_actions(&settled.actions, false).unwrap();
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"newA");
        assert_eq!(fs::read(dest.join("b.txt")).unwrap(), b"newB");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn flow_replace_failure_restores_target_and_retry_succeeds() {
        let root = std::env::temp_dir().join(format!("omall_flow_replace_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        let dest = root.join("dest");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(src.join("a.txt"), b"new").unwrap();
        fs::write(dest.join("a.txt"), b"old").unwrap();
        let sources = vec![src.join("a.txt")];

        let scan = scan_transfer(&sources, &dest, false);
        assert_eq!(scan.conflicts.len(), 1);
        assert!(scan.conflicts[0].replaceable);
        let settled = settle_transfer(&scan, &[ConflictChoice::Replace]);
        // 决策后源文件消失：替换写入失败时必须恢复原目标且无备份残留
        fs::remove_file(src.join("a.txt")).unwrap();
        assert!(apply_actions(&settled.actions, false).is_err());
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"old");
        let leftovers = fs::read_dir(&dest)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with(".omall-backup-")
            })
            .count();
        assert_eq!(leftovers, 0);

        // 源恢复后重试 Replace：目标被正确替换
        fs::write(src.join("a.txt"), b"new").unwrap();
        let scan = scan_transfer(&sources, &dest, false);
        let settled = settle_transfer(&scan, &[ConflictChoice::Replace]);
        apply_actions(&settled.actions, false).unwrap();
        assert_eq!(fs::read(dest.join("a.txt")).unwrap(), b"new");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn flow_duplicate_incoming_sources_get_distinct_names() {
        let root = std::env::temp_dir().join(format!("omall_flow_dupname_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let a = root.join("a");
        let b = root.join("b");
        let dest = root.join("dest");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::create_dir_all(&dest).unwrap();
        fs::write(a.join("same.txt"), b"fromA").unwrap();
        fs::write(b.join("same.txt"), b"fromB").unwrap();
        let sources = vec![a.join("same.txt"), b.join("same.txt")];

        let scan = scan_transfer(&sources, &dest, false);
        assert_eq!(scan.conflicts.len(), 1);
        let settled = settle_transfer(&scan, &[ConflictChoice::KeepBoth]);
        apply_actions(&settled.actions, false).unwrap();
        assert_eq!(fs::read(dest.join("same.txt")).unwrap(), b"fromA");
        assert_eq!(fs::read(dest.join("same (2).txt")).unwrap(), b"fromB");
        let _ = fs::remove_dir_all(&root);
    }
}
