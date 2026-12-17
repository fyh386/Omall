//! 压缩包后端：查看、解压与新建（zip / 7z / tar / tar.gz / tar.xz / tar.zst / tar.bz2 及单文件 gz/xz/zst/bz2）。
//! 安全约束：路径穿越 / 绝对路径 / 重复路径 / 设备名一律拒绝；链接不创建；解压前检查条目数、
//! 单文件与总大小、压缩比上限，并在流式写出时按实际字节再次校验，防止 zip bomb 与越界写入。

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// 加密压缩包未提供密码 / 密码错误时的哨兵错误文案，UI 据此弹出密码输入框重试。
pub const PW_NEEDED: &str = "需要密码";
pub const PW_WRONG: &str = "密码错误";

pub fn is_password_error(msg: &str) -> bool {
    msg == PW_NEEDED || msg == PW_WRONG
}

fn password_error(had_password: bool) -> String {
    if had_password {
        PW_WRONG.into()
    } else {
        PW_NEEDED.into()
    }
}

fn map_zip_err(e: zip::result::ZipError, had_password: bool, context: &str) -> String {
    match &e {
        zip::result::ZipError::InvalidPassword => password_error(had_password),
        zip::result::ZipError::UnsupportedArchive(msg)
            if *msg == zip::result::ZipError::PASSWORD_REQUIRED =>
        {
            password_error(had_password)
        }
        _ => format!("{context}：{e}"),
    }
}

fn map_sevenz_err(e: sevenz_rust2::Error, had_password: bool, context: &str) -> String {
    match &e {
        sevenz_rust2::Error::PasswordRequired | sevenz_rust2::Error::MaybeBadPassword(_) => {
            password_error(had_password)
        }
        _ => format!("{context}：{e}"),
    }
}

fn map_rar_err(e: rar_rs::RarError, had_password: bool, context: &str) -> String {
    match e.code() {
        rar_rs::ErrorCode::Encrypted | rar_rs::ErrorCode::WrongPassword => {
            password_error(had_password)
        }
        _ => format!("{context}：{e}"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveItem {
    pub name: String,
    pub path: String,
    pub index: Option<usize>,
    pub size: u64,
    pub compressed: Option<u64>,
    pub is_dir: bool,
}

/// 把归档内路径拆分为显示用层级片段（同时兼容 `/` 与 `\`）。
pub fn normalize_segments(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in name.replace('\\', "/").split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        out.push(part.to_string());
    }
    out
}

/// 规范化当前目录前缀：根目录为空串，其余带尾部 `/`。
pub fn normalize_dir(path: &str) -> String {
    let segs = normalize_segments(path);
    if segs.is_empty() {
        String::new()
    } else {
        format!("{}/", segs.join("/"))
    }
}

/// 列出当前目录的直接子项：目录（含由深层文件隐式推导出的文件夹）优先并按名称排序。
pub fn list_children(doc: &ArchiveDoc, current_dir: &str) -> Vec<ArchiveItem> {
    let prefix = normalize_segments(current_dir);
    let mut dirs: HashMap<String, ArchiveItem> = HashMap::new();
    let mut files: HashMap<String, ArchiveItem> = HashMap::new();
    for entry in &doc.entries {
        let segs = normalize_segments(&entry.name);
        if segs.len() <= prefix.len() {
            continue;
        }
        if !segs.iter().zip(prefix.iter()).all(|(a, b)| a == b) {
            continue;
        }
        let rel_len = segs.len() - prefix.len();
        let child_name = segs[prefix.len()].clone();
        let mut child_segs = prefix.clone();
        child_segs.push(child_name.clone());
        let child_path = child_segs.join("/");
        let is_dir_entry = entry.is_dir || entry.name.ends_with('/') || entry.name.ends_with('\\');
        if rel_len > 1 || is_dir_entry {
            let item = dirs.entry(child_path.clone()).or_insert(ArchiveItem {
                name: child_name,
                path: child_path.clone(),
                index: None,
                size: 0,
                compressed: None,
                is_dir: true,
            });
            if rel_len == 1 && is_dir_entry && item.index.is_none() {
                item.index = Some(entry.index);
            }
        } else {
            files.insert(
                child_path.clone(),
                ArchiveItem {
                    name: child_name,
                    path: child_path,
                    index: Some(entry.index),
                    size: entry.size,
                    compressed: entry.compressed,
                    is_dir: false,
                },
            );
        }
    }
    let mut items: Vec<ArchiveItem> = dirs.into_values().chain(files.into_values()).collect();
    items.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    items
}

pub const MAX_ENTRIES: usize = 10_000;
pub const MAX_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;
pub const MAX_ENTRY_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_RATIO: u64 = 200;
const RATIO_FLOOR_BYTES: u64 = 16 * 1024 * 1024;
pub const PREVIEW_TEXT_BYTES: u64 = 64 * 1024;
pub const PREVIEW_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarGz,
    TarXz,
    TarZst,
    TarBz2,
    Gz,
    Xz,
    Zst,
    Bz2,
}

impl Format {
    pub fn detect(file_name: &str) -> Option<Format> {
        let n = file_name.to_ascii_lowercase();
        let pick = if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
            Format::TarGz
        } else if n.ends_with(".tar.xz") || n.ends_with(".txz") {
            Format::TarXz
        } else if n.ends_with(".tar.zst") || n.ends_with(".tzst") {
            Format::TarZst
        } else if n.ends_with(".tar.bz2") || n.ends_with(".tbz2") {
            Format::TarBz2
        } else if n.ends_with(".zip") {
            Format::Zip
        } else if n.ends_with(".7z") {
            Format::SevenZ
        } else if n.ends_with(".rar") {
            Format::Rar
        } else if n.ends_with(".tar") {
            Format::Tar
        } else if n.ends_with(".gz") {
            Format::Gz
        } else if n.ends_with(".xz") {
            Format::Xz
        } else if n.ends_with(".zst") {
            Format::Zst
        } else if n.ends_with(".bz2") {
            Format::Bz2
        } else {
            return None;
        };
        Some(pick)
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "ZIP",
            Format::SevenZ => "7Z",
            Format::Rar => "RAR",
            Format::Tar => "TAR",
            Format::TarGz | Format::Gz => "GZIP",
            Format::TarXz | Format::Xz => "XZ",
            Format::TarZst | Format::Zst => "ZSTD",
            Format::TarBz2 | Format::Bz2 => "BZIP2",
        }
    }

    fn is_single(self) -> bool {
        matches!(self, Format::Gz | Format::Xz | Format::Zst | Format::Bz2)
    }
}

#[derive(Clone, Debug)]
pub struct EntryInfo {
    pub index: usize,
    pub name: String,
    pub size: u64,
    pub compressed: Option<u64>,
    pub is_dir: bool,
}

#[derive(Clone, Debug)]
pub struct ArchiveDoc {
    pub format: Format,
    pub entries: Vec<EntryInfo>,
    pub total_size: u64,
    /// 是否包含加密条目（预览/解压需要密码）。
    pub encrypted: bool,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct ExtractSummary {
    pub files: usize,
    pub bytes: u64,
    pub skipped: usize,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct CreateSummary {
    pub files: usize,
    pub bytes: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PreviewKind {
    Text,
    Image,
    Other,
}

pub fn preview_kind(name: &str) -> PreviewKind {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if crate::views::is_image_ext(&ext) {
        PreviewKind::Image
    } else if crate::views::is_text_preview_ext(&ext) {
        PreviewKind::Text
    } else {
        PreviewKind::Other
    }
}

fn file_name_string(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn detect_for_path(path: &Path) -> Result<Format, String> {
    Format::detect(&file_name_string(path))
        .ok_or_else(|| "不支持的压缩格式（支持 zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / gz / xz / zst / bz2）".to_string())
}

fn single_entry_name(file_name: &str) -> String {
    let lower = file_name.to_ascii_lowercase();
    if let Some(stripped) = file_name.get(..lower.len().saturating_sub(3))
        && lower.ends_with(".gz")
    {
        return stripped.to_string();
    }
    Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| file_name.to_string())
}

fn open_reader(path: &Path, fmt: Format) -> Result<Box<dyn Read>, String> {
    let file = File::open(path).map_err(|e| format!("打开文件失败：{e}"))?;
    let reader: Box<dyn Read> = match fmt {
        Format::Tar => Box::new(BufReader::new(file)),
        Format::TarGz | Format::Gz => Box::new(flate2::read::GzDecoder::new(BufReader::new(file))),
        Format::TarXz | Format::Xz => Box::new(lzma_rust2::XzReader::new(BufReader::new(file), true)),
        Format::TarZst | Format::Zst => {
            Box::new(ruzstd::decoding::StreamingDecoder::new(BufReader::new(file)).map_err(|e| format!("zstd 解码失败：{e}"))?)
        }
        Format::TarBz2 | Format::Bz2 => Box::new(bzip2_rs::DecoderReader::new(BufReader::new(file))),
        Format::Zip | Format::SevenZ | Format::Rar => {
            return Err("内部错误：非流式格式".into());
        }
    };
    Ok(reader)
}

struct RarEntryMeta {
    id: rar_rs::EntryId,
    name: String,
    size: u64,
    compressed: u64,
    is_dir: bool,
    encrypted: bool,
}

fn open_rar_reader(
    path: &Path,
    password: Option<&str>,
) -> Result<rar_rs::ArchiveReader, String> {
    let pwd = password.filter(|p| !p.is_empty());
    let mut opts = rar_rs::OpenOptions::new();
    if let Some(p) = pwd {
        opts = opts.password(p);
    }
    rar_rs::ArchiveReader::open_with(path, opts).map_err(|e| map_rar_err(e, pwd.is_some(), "RAR 解析失败"))
}

fn rar_entries(reader: &rar_rs::ArchiveReader) -> Vec<RarEntryMeta> {
    reader
        .entries()
        .map(|r| {
            let id = r.id();
            let m = r.metadata();
            RarEntryMeta {
                id,
                name: m.name().replace('\\', "/"),
                size: if m.is_dir() { 0 } else { m.size() },
                compressed: if m.is_dir() { 0 } else { m.compressed_size() },
                is_dir: m.is_dir(),
                encrypted: m.is_encrypted(),
            }
        })
        .collect()
}

fn rar_entry_infos(metas: &[RarEntryMeta]) -> Vec<EntryInfo> {
    metas
        .iter()
        .enumerate()
        .map(|(i, m)| EntryInfo {
            index: i,
            name: m.name.clone(),
            size: m.size,
            compressed: if m.is_dir { None } else { Some(m.compressed) },
            is_dir: m.is_dir,
        })
        .collect()
}

struct LimitSink {
    data: Vec<u8>,
    limit: u64,
    hit: bool,
}

impl io::Write for LimitSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let room = self.limit.saturating_sub(self.data.len() as u64);
        if room == 0 {
            self.hit = true;
            return Err(io::Error::new(io::ErrorKind::WriteZero, "preview limit"));
        }
        let take = (buf.len() as u64).min(room) as usize;
        self.data.extend_from_slice(&buf[..take]);
        if take < buf.len() {
            self.hit = true;
            return Err(io::Error::new(io::ErrorKind::WriteZero, "preview limit"));
        }
        Ok(take)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn read_rar_capped(
    path: &Path,
    index: usize,
    limit: u64,
    password: Option<&str>,
) -> Result<Vec<u8>, String> {
    let pwd = password.filter(|p| !p.is_empty());
    let mut reader = open_rar_reader(path, pwd)?;
    let metas = rar_entries(&reader);
    let Some(meta) = metas.get(index) else {
        return Err("条目不存在".into());
    };
    if meta.is_dir {
        return Err("条目不是文件".into());
    }
    let id = meta.id;
    let mut sink = LimitSink {
        data: Vec::new(),
        limit,
        hit: false,
    };
    let opts = rar_rs::ExtractOptions {
        safe_paths: true,
        skip_links: true,
        ..Default::default()
    };
    let result = reader.copy_entry_to_with_options(id, &mut sink, opts);
    if sink.hit {
        return Ok(sink.data);
    }
    result.map_err(|e| map_rar_err(e, pwd.is_some(), "RAR 读取失败"))?;
    Ok(sink.data)
}

fn validate_limits(entries: &[EntryInfo]) -> Result<u64, String> {
    if entries.len() > MAX_ENTRIES {
        return Err(format!("条目数量超过安全上限（{MAX_ENTRIES}）"));
    }
    let mut total = 0u64;
    for e in entries {
        if e.is_dir {
            continue;
        }
        if e.size > MAX_ENTRY_BYTES {
            return Err(format!("单个条目超过安全上限：{}", e.name));
        }
        total = total
            .checked_add(e.size)
            .ok_or_else(|| "解压总大小溢出".to_string())?;
        if total > MAX_TOTAL_BYTES {
            return Err("解压总大小超过安全上限".into());
        }
        if let Some(c) = e.compressed
            && e.size > RATIO_FLOOR_BYTES
            && c > 0
            && e.size / c > MAX_RATIO
        {
            return Err(format!("疑似压缩炸弹（压缩比过高）：{}", e.name));
        }
    }
    Ok(total)
}

pub fn list(path: &Path, password: Option<&str>) -> Result<ArchiveDoc, String> {
    let file_name = file_name_string(path);
    let fmt = detect_for_path(path)?;
    if fmt.is_single() {
        let compressed = fs::metadata(path).ok().map(|m| m.len());
        return Ok(ArchiveDoc {
            format: fmt,
            entries: vec![EntryInfo {
                index: 0,
                name: single_entry_name(&file_name),
                size: 0,
                compressed,
                is_dir: false,
            }],
            total_size: 0,
            encrypted: false,
        });
    }
    match fmt {
        Format::Zip => {
            let file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
            let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("ZIP 解析失败：{e}"))?;
            if zip.len() > MAX_ENTRIES {
                return Err(format!("条目数量超过安全上限（{MAX_ENTRIES}）"));
            }
            let mut entries = Vec::with_capacity(zip.len());
            let mut encrypted = false;
            for i in 0..zip.len() {
                let f = zip
                    .by_index_raw(i)
                    .map_err(|e| format!("读取第 {} 项失败：{e}", i + 1))?;
                let name = crate::encoding::decode_filename(f.name_raw());
                let is_dir = f.is_dir();
                if f.encrypted() {
                    encrypted = true;
                }
                entries.push(EntryInfo {
                    index: i,
                    name,
                    size: if is_dir { 0 } else { f.size() },
                    compressed: if is_dir { None } else { Some(f.compressed_size()) },
                    is_dir,
                });
            }
            let total_size = validate_limits(&entries)?;
            Ok(ArchiveDoc {
                format: fmt,
                entries,
                total_size,
                encrypted,
            })
        }
        Format::Rar => {
            let reader = open_rar_reader(path, password)?;
            let metas = rar_entries(&reader);
            if metas.len() > MAX_ENTRIES {
                return Err(format!("条目数量超过安全上限（{MAX_ENTRIES}）"));
            }
            let entries = rar_entry_infos(&metas);
            let encrypted = metas.iter().any(|m| m.encrypted);
            let total_size = validate_limits(&entries)?;
            Ok(ArchiveDoc {
                format: fmt,
                entries,
                total_size,
                encrypted,
            })
        }
        Format::SevenZ => {
            let pwd = password.filter(|p| !p.is_empty());
            let pw = sevenz_rust2::Password::from(pwd.unwrap_or(""));
            let archive = sevenz_rust2::Archive::open_with_password(path, &pw)
                .map_err(|e| map_sevenz_err(e, pwd.is_some(), "7Z 解析失败"))?;
            if archive.files.len() > MAX_ENTRIES {
                return Err(format!("条目数量超过安全上限（{MAX_ENTRIES}）"));
            }
            let encrypted = (0..archive.files.len()).any(|i| archive.is_file_encrypted(i));
            let entries: Vec<EntryInfo> = archive
                .files
                .iter()
                .enumerate()
                .map(|(i, f)| EntryInfo {
                    index: i,
                    name: f.name.clone(),
                    size: if f.is_directory { 0 } else { f.size },
                    compressed: if f.has_stream {
                        Some(f.compressed_size)
                    } else {
                        None
                    },
                    is_dir: f.is_directory,
                })
                .collect();
            let total_size = validate_limits(&entries)?;
            Ok(ArchiveDoc {
                format: fmt,
                entries,
                total_size,
                encrypted,
            })
        }
        _ => {
            let reader = open_reader(path, fmt)?;
            let mut tar = tar::Archive::new(reader);
            let mut entries = Vec::new();
            let mut shown = 0usize;
            for entry in tar.entries().map_err(|e| format!("TAR 解析失败：{e}"))? {
                let entry = entry.map_err(|e| format!("TAR 解析失败：{e}"))?;
                let et = entry.header().entry_type();
                if !(et.is_file() || et.is_dir()) {
                    continue;
                }
                if shown >= MAX_ENTRIES {
                    return Err(format!("条目数量超过安全上限（{MAX_ENTRIES}）"));
                }
                let name = crate::encoding::decode_filename(&entry.path_bytes());
                let is_dir = et.is_dir();
                let size = if is_dir {
                    0
                } else {
                    entry.header().size().unwrap_or(0)
                };
                entries.push(EntryInfo {
                    index: shown,
                    name,
                    size,
                    compressed: None,
                    is_dir,
                });
                shown += 1;
            }
            let total_size = validate_limits(&entries)?;
            Ok(ArchiveDoc {
                format: fmt,
                entries,
                total_size,
                encrypted: false,
            })
        }
    }
}

fn read_capped(reader: &mut dyn Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    while (out.len() as u64) < limit {
        let want = ((limit - out.len() as u64).min(buf.len() as u64)) as usize;
        let n = reader
            .read(&mut buf[..want])
            .map_err(|e| format!("读取失败：{e}"))?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

pub fn read_entry_capped(
    path: &Path,
    index: usize,
    limit: u64,
    password: Option<&str>,
) -> Result<Vec<u8>, String> {
    let fmt = detect_for_path(path)?;
    if fmt.is_single() {
        if index != 0 {
            return Err("条目不存在".into());
        }
        let mut reader = open_reader(path, fmt)?;
        return read_capped(&mut reader, limit);
    }
    match fmt {
        Format::Zip => {
            let pwd = password.filter(|p| !p.is_empty());
            let file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
            let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("ZIP 解析失败：{e}"))?;
            let encrypted = zip
                .by_index_raw(index)
                .map_err(|e| map_zip_err(e, pwd.is_some(), "读取条目失败"))?
                .encrypted();
            let mut f = if encrypted {
                let Some(p) = pwd else {
                    return Err(PW_NEEDED.into());
                };
                zip.by_index_decrypt(index, p.as_bytes())
                    .map_err(|e| map_zip_err(e, true, "读取条目失败"))?
            } else {
                zip.by_index(index)
                    .map_err(|e| map_zip_err(e, pwd.is_some(), "读取条目失败"))?
            };
            read_capped(&mut f, limit)
        }
        Format::Rar => read_rar_capped(path, index, limit, password),
        Format::SevenZ => {
            let pwd = password.filter(|p| !p.is_empty());
            let pw = sevenz_rust2::Password::from(pwd.unwrap_or(""));
            let mut reader = sevenz_rust2::ArchiveReader::open(path, pw)
                .map_err(|e| map_sevenz_err(e, pwd.is_some(), "7Z 打开失败"))?;
            let mut data = Vec::new();
            let mut found = false;
            let mut idx = 0usize;
            reader
                .for_each_entries_with_decision(|_entry, r| {
                    if idx == index {
                        data = read_capped(r, limit)
                            .map_err(|msg| sevenz_rust2::Error::from(io::Error::other(msg)))?;
                        found = true;
                        idx += 1;
                        Ok(sevenz_rust2::EntryDecision::Stop)
                    } else if idx > index {
                        Ok(sevenz_rust2::EntryDecision::Stop)
                    } else {
                        idx += 1;
                        Ok(sevenz_rust2::EntryDecision::Continue)
                    }
                })
                .map_err(|e| map_sevenz_err(e, pwd.is_some(), "7Z 读取失败"))?;
            if found {
                Ok(data)
            } else {
                Err("条目不存在".into())
            }
        }
        _ => {
            let reader = open_reader(path, fmt)?;
            let mut tar = tar::Archive::new(reader);
            let mut shown = 0usize;
            for entry in tar.entries().map_err(|e| format!("TAR 解析失败：{e}"))? {
                let mut entry = entry.map_err(|e| format!("TAR 解析失败：{e}"))?;
                let et = entry.header().entry_type();
                if !(et.is_file() || et.is_dir()) {
                    continue;
                }
                if shown == index {
                    return read_capped(&mut entry, limit);
                }
                shown += 1;
            }
            Err("条目不存在".into())
        }
    }
}

/// 将归档内路径规范化为安全的相对路径；越界、绝对路径、非法字符、Windows 设备名一律拒绝。
fn safe_rel_path(name: &str) -> Result<PathBuf, String> {
    let normalized = name.replace('\\', "/");
    if normalized.is_empty() {
        return Err("空路径".into());
    }
    if normalized.starts_with('/') {
        return Err(format!("拒绝绝对路径：{name}"));
    }
    let mut out = PathBuf::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(format!("拒绝越界路径：{name}"));
        }
        if part.contains(':')
            || part
                .chars()
                .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return Err(format!("拒绝非法字符路径：{name}"));
        }
        if part.ends_with(' ') || part.ends_with('.') {
            return Err(format!("拒绝可疑路径：{name}"));
        }
        let upper = part.to_ascii_uppercase();
        let stem = upper.split('.').next().unwrap_or("");
        if matches!(stem, "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit())
        {
            return Err(format!("拒绝设备名路径：{name}"));
        }
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        return Err(format!("无效路径：{name}"));
    }
    Ok(out)
}

struct ExtractCtx<'a> {
    root: PathBuf,
    seen: HashSet<String>,
    summary: ExtractSummary,
    cancel: &'a AtomicBool,
}

impl<'a> ExtractCtx<'a> {
    fn new(root: PathBuf, cancel: &'a AtomicBool) -> Self {
        Self {
            root,
            seen: HashSet::new(),
            summary: ExtractSummary::default(),
            cancel,
        }
    }

    fn plan_rel(&mut self, name: &str) -> Result<PathBuf, String> {
        let rel = safe_rel_path(name)?;
        let key = rel.to_string_lossy().replace('\\', "/").to_lowercase();
        if !self.seen.insert(key) {
            return Err(format!("压缩包包含重复路径：{name}"));
        }
        Ok(rel)
    }

    fn with_output(
        &mut self,
        rel: &Path,
        write_fn: impl FnOnce(&mut dyn io::Write) -> Result<(), String>,
    ) -> Result<(), String> {
        ensure_not_cancelled(self.cancel)?;
        if self.summary.files >= MAX_ENTRIES {
            return Err(format!("解压文件数量超过安全上限（{MAX_ENTRIES}）"));
        }
        let full = self.root.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&full)
            .map_err(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    format!("目标文件已存在，拒绝覆盖：{}", rel.display())
                } else {
                    format!("创建文件失败：{e}")
                }
            })?;
        struct BoundedWriter<'a> {
            file: &'a mut File,
            written: u64,
            total_before: u64,
            hit: bool,
        }
        impl io::Write for BoundedWriter<'_> {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                let room_entry = MAX_ENTRY_BYTES.saturating_sub(self.written);
                let room_total = MAX_TOTAL_BYTES
                    .saturating_sub(self.total_before.saturating_add(self.written));
                let room = room_entry.min(room_total);
                if room == 0 {
                    self.hit = true;
                    return Err(io::Error::new(io::ErrorKind::WriteZero, "limit"));
                }
                let take = (buf.len() as u64).min(room) as usize;
                self.file.write_all(&buf[..take])?;
                self.written += take as u64;
                if take < buf.len() {
                    self.hit = true;
                    return Err(io::Error::new(io::ErrorKind::WriteZero, "limit"));
                }
                Ok(take)
            }

            fn flush(&mut self) -> io::Result<()> {
                self.file.flush()
            }
        }
        let (result, written, hit) = {
            let mut out = BoundedWriter {
                file: &mut file,
                written: 0,
                total_before: self.summary.bytes,
                hit: false,
            };
            let res = write_fn(&mut out);
            (res, out.written, out.hit)
        };
        if hit || result.is_err() {
            drop(file);
            let _ = fs::remove_file(&full);
            if hit {
                return Err("超过解压大小安全上限（疑似压缩炸弹）".into());
            }
            return Err(result.err().unwrap_or_else(|| "写入失败".into()));
        }
        if let Err(e) = file.flush() {
            return Err(format!("写入失败：{e}"));
        }
        self.summary.files += 1;
        self.summary.bytes += written;
        Ok(())
    }

    fn write_stream(&mut self, rel: &Path, reader: &mut dyn Read) -> Result<(), String> {
        let mut buf = [0u8; 32 * 1024];
        self.with_output(rel, |out| {
            loop {
                ensure_not_cancelled(self.cancel)?;
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| format!("解压数据读取失败：{e}"))?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])
                    .map_err(|e| format!("写入失败：{e}"))?;
            }
            Ok(())
        })
    }
}

fn sevenz_err(msg: String) -> sevenz_rust2::Error {
    sevenz_rust2::Error::from(io::Error::other(msg))
}

const EXTRACT_CANCELLED: &str = "已取消解压";

fn ensure_not_cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err(EXTRACT_CANCELLED.into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
pub fn extract(path: &Path, dest: &Path) -> Result<ExtractSummary, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    extract_impl(path, dest, None, &cancel, None)
}

/// 只解压归档内指定条目（文件本身，或目录及其全部子项）。
#[cfg(test)]
pub fn extract_entry(path: &Path, dest: &Path, entry: &str) -> Result<ExtractSummary, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    extract_impl(path, dest, Some(entry), &cancel, None)
}

/// 统一的解压成功提示文案（压缩包视图、文件管理右键、CLI 三处入口共用）。
pub fn extract_summary_message(sum: ExtractSummary, dest: &Path) -> String {
    let mut msg = format!(
        "已解压 {} 个文件到 {}（{}）",
        sum.files,
        dest.display(),
        crate::views::format_size(sum.bytes.min(usize::MAX as u64) as usize)
    );
    if sum.skipped > 0 {
        msg.push_str(&format!("，跳过 {} 个特殊条目", sum.skipped));
    }
    msg
}

/// 统一的解压服务：按 `entry` 选择整包或单条目解压，并生成提示文案。
pub fn extract_to_message(
    path: &Path,
    dest: &Path,
    entry: Option<&str>,
    cancel: &Arc<AtomicBool>,
    password: Option<&str>,
) -> Result<String, String> {
    let sum = match entry {
        Some(entry) => extract_impl(path, dest, Some(entry), cancel, password)?,
        None => extract_impl(path, dest, None, cancel, password)?,
    };
    Ok(extract_summary_message(sum, dest))
}

fn in_selection(name: &str, only: Option<&str>) -> bool {
    let Some(only) = only else {
        return true;
    };
    let name = name.replace('\\', "/");
    let only = only.replace('\\', "/");
    let only = only.trim_end_matches('/');
    name == only || name.starts_with(&format!("{only}/"))
}

fn create_staging_dir(dest: &Path) -> Result<PathBuf, String> {
    let base = format!(".omall_extract_{}", std::process::id());
    for i in 0..1000u32 {
        let cand = dest.join(format!("{base}_{i}"));
        match fs::create_dir(&cand) {
            Ok(()) => return Ok(cand),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("创建解压临时目录失败：{e}")),
        }
    }
    Err("无法创建解压临时目录".into())
}

fn collect_staging(
    root: &Path,
    rel: &Path,
    dirs: &mut Vec<PathBuf>,
    files: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), String> {
    let dir = if rel.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .map_err(|e| format!("读取解压临时目录失败：{e}"))?
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let child_rel = rel.join(entry.file_name());
        let ft = entry
            .file_type()
            .map_err(|e| format!("读取临时条目类型失败：{e}"))?;
        if ft.is_dir() {
            dirs.push(child_rel.clone());
            collect_staging(root, &child_rel, dirs, files)?;
        } else if ft.is_file() {
            files.push((child_rel, entry.path()));
        }
    }
    Ok(())
}

/// 把临时目录内已完整解出的条目移入目标目录；任何冲突或失败都会回滚已移动文件。
fn commit_staging(staging: &Path, dest: &Path) -> Result<(), String> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<(PathBuf, PathBuf)> = Vec::new();
    collect_staging(staging, Path::new(""), &mut dirs, &mut files)?;
    for rel in &dirs {
        let target = dest.join(rel);
        if target.exists() && !target.is_dir() {
            return Err(format!("目标已存在同名文件，拒绝覆盖：{}", rel.display()));
        }
    }
    for (rel, _) in &files {
        if dest.join(rel).exists() {
            return Err(format!("目标文件已存在，拒绝覆盖：{}", rel.display()));
        }
    }
    let mut moved: Vec<PathBuf> = Vec::new();
    let mut made_dirs: Vec<PathBuf> = Vec::new();
    let result = (|| -> Result<(), String> {
        for rel in &dirs {
            let target = dest.join(rel);
            if !target.exists() {
                fs::create_dir(&target).map_err(|e| format!("创建目录失败：{e}"))?;
                made_dirs.push(target);
            }
        }
        for (rel, src) in &files {
            let target = dest.join(rel);
            fs::rename(src, &target).map_err(|e| format!("写入文件失败：{e}"))?;
            moved.push(target);
        }
        Ok(())
    })();
    if let Err(e) = result {
        for p in moved.iter().rev() {
            let _ = fs::remove_file(p);
        }
        for p in made_dirs.iter().rev() {
            let _ = fs::remove_dir(p);
        }
        return Err(e);
    }
    Ok(())
}

fn extract_impl(
    path: &Path,
    dest: &Path,
    only: Option<&str>,
    cancel: &Arc<AtomicBool>,
    password: Option<&str>,
) -> Result<ExtractSummary, String> {
    ensure_not_cancelled(cancel)?;
    let fmt = detect_for_path(path)?;
    fs::create_dir_all(dest).map_err(|e| format!("创建目标目录失败：{e}"))?;
    let staging = create_staging_dir(dest)?;
    let result = extract_into(path, fmt, &staging, only, cancel, password);
    let summary = match result {
        Ok(summary) => summary,
        Err(e) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    if let Err(e) = commit_staging(&staging, dest) {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }
    let _ = fs::remove_dir_all(&staging);
    Ok(summary)
}

fn extract_into(
    path: &Path,
    fmt: Format,
    root: &Path,
    only: Option<&str>,
    cancel: &Arc<AtomicBool>,
    password: Option<&str>,
) -> Result<ExtractSummary, String> {
    ensure_not_cancelled(cancel)?;
    let mut ctx = ExtractCtx::new(root.to_path_buf(), cancel);

    match fmt {
        Format::Gz | Format::Xz | Format::Zst | Format::Bz2 => {
            let name = single_entry_name(&file_name_string(path));
            if !in_selection(&name, only) {
                return Err(format!("未找到要解压的条目：{name}"));
            }
            let rel = ctx.plan_rel(&name)?;
            let mut reader = open_reader(path, fmt)?;
            ctx.write_stream(&rel, &mut reader)?;
        }
        Format::Zip => {
            let pwd = password.filter(|p| !p.is_empty());
            let file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
            let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("ZIP 解析失败：{e}"))?;
            if zip.len() > MAX_ENTRIES {
                return Err(format!("条目数量超过安全上限（{MAX_ENTRIES}）"));
            }
            let mut metas = Vec::with_capacity(zip.len());
            for i in 0..zip.len() {
                let f = zip.by_index_raw(i).map_err(|e| format!("读取条目失败：{e}"))?;
                let name = crate::encoding::decode_filename(f.name_raw());
                metas.push(EntryInfo {
                    index: i,
                    name,
                    size: if f.is_dir() { 0 } else { f.size() },
                    compressed: if f.is_dir() { None } else { Some(f.compressed_size()) },
                    is_dir: f.is_dir(),
                });
            }
            validate_limits(&metas)?;
            let mut plan: Vec<(usize, PathBuf, bool, bool)> = Vec::new();
            for meta in &metas {
                if !in_selection(&meta.name, only) {
                    continue;
                }
                let f = zip.by_index_raw(meta.index).map_err(|e| format!("读取条目失败：{e}"))?;
                if f.is_symlink() {
                    ctx.summary.skipped += 1;
                    continue;
                }
                let encrypted = f.encrypted();
                let rel = ctx.plan_rel(&meta.name)?;
                plan.push((meta.index, rel, meta.is_dir, encrypted));
            }
            for (index, rel, is_dir, encrypted) in plan {
                ensure_not_cancelled(cancel)?;
                if is_dir {
                    fs::create_dir_all(ctx.root.join(&rel)).map_err(|e| format!("创建目录失败：{e}"))?;
                } else {
                    let mut f = if encrypted {
                        let Some(p) = pwd else {
                            return Err(PW_NEEDED.into());
                        };
                        zip.by_index_decrypt(index, p.as_bytes())
                            .map_err(|e| map_zip_err(e, true, "读取条目失败"))?
                    } else {
                        zip.by_index(index)
                            .map_err(|e| map_zip_err(e, pwd.is_some(), "读取条目失败"))?
                    };
                    ctx.write_stream(&rel, &mut f)?;
                }
            }
        }
        Format::Rar => {
            let pwd = password.filter(|p| !p.is_empty());
            let mut reader = open_rar_reader(path, pwd)?;
            let metas = rar_entries(&reader);
            let entries = rar_entry_infos(&metas);
            validate_limits(&entries)?;
            let mut ids: Vec<rar_rs::EntryId> = Vec::new();
            let mut dirs: Vec<PathBuf> = Vec::new();
            for meta in &metas {
                if !in_selection(&meta.name, only) {
                    continue;
                }
                let rel = ctx.plan_rel(&meta.name)?;
                if meta.is_dir {
                    dirs.push(rel);
                } else {
                    ids.push(meta.id);
                }
            }
            for rel in &dirs {
                fs::create_dir_all(ctx.root.join(rel))
                    .map_err(|e| format!("创建目录失败：{e}"))?;
            }
            if !ids.is_empty() {
                match ctx.root.to_str() {
                    Some(root_str) => {
                        let opts = rar_rs::ExtractOptions {
                            safe_paths: true,
                            skip_links: true,
                            max_unpacked_bytes: Some(MAX_ENTRY_BYTES),
                            max_total_unpacked_bytes: Some(MAX_TOTAL_BYTES),
                            ..Default::default()
                        }
                        .with_cancel(cancel.clone());
                        let report = reader
                            .extract_ids_with_options(&ids, root_str, opts)
                            .map_err(|e| map_rar_err(e, pwd.is_some(), "RAR 解压失败"))?;
                        ctx.summary.files += report.written_count();
                        for p in report.written() {
                            ctx.summary.bytes += fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                        }
                    }
                    None => {
                        return Err("解压目标路径无效".into());
                    }
                }
            }
        }
        Format::SevenZ => {
            let pwd = password.filter(|p| !p.is_empty());
            let pw = sevenz_rust2::Password::from(pwd.unwrap_or(""));
            let archive = sevenz_rust2::Archive::open_with_password(path, &pw)
                .map_err(|e| map_sevenz_err(e, pwd.is_some(), "7Z 解析失败"))?;
            if archive.files.len() > MAX_ENTRIES {
                return Err(format!("条目数量超过安全上限（{MAX_ENTRIES}）"));
            }
            let metas: Vec<EntryInfo> = archive
                .files
                .iter()
                .enumerate()
                .map(|(i, f)| EntryInfo {
                    index: i,
                    name: f.name.clone(),
                    size: if f.is_directory { 0 } else { f.size },
                    compressed: if f.is_directory { None } else { Some(f.compressed_size) },
                    is_dir: f.is_directory,
                })
                .collect();
            validate_limits(&metas)?;
            let mut actions: Vec<Option<(PathBuf, bool)>> = Vec::with_capacity(archive.files.len());
            for f in &archive.files {
                if !in_selection(&f.name, only) {
                    actions.push(None);
                    continue;
                }
                if f.is_anti_item {
                    actions.push(None);
                    continue;
                }
                if f.has_windows_attributes && f.windows_attributes & 0x400 != 0 {
                    ctx.summary.skipped += 1;
                    actions.push(None);
                    continue;
                }
                let rel = ctx.plan_rel(&f.name)?;
                actions.push(Some((rel, f.is_directory)));
            }
            let mut reader = sevenz_rust2::ArchiveReader::open(path, pw)
                .map_err(|e| map_sevenz_err(e, pwd.is_some(), "7Z 打开失败"))?;
            let mut idx = 0usize;
            reader
                .for_each_entries(|_entry, data| {
                    ensure_not_cancelled(cancel.as_ref()).map_err(sevenz_err)?;
                    let action = actions.get(idx).cloned().flatten();
                    if idx >= actions.len() {
                        return Err(sevenz_err("压缩包条目数量与头部声明不一致".into()));
                    }
                    idx += 1;
                    match action {
                        None => Ok(true),
                        Some((rel, true)) => {
                            fs::create_dir_all(ctx.root.join(&rel))
                                .map_err(|e| sevenz_err(format!("创建目录失败：{e}")))?;
                            Ok(true)
                        }
                        Some((rel, false)) => {
                            ctx.write_stream(&rel, data).map_err(sevenz_err)?;
                            Ok(true)
                        }
                    }
                })
                .map_err(|e| map_sevenz_err(e, pwd.is_some(), "7Z 解压失败"))?;
        }
        _ => {
            let reader = open_reader(path, fmt)?;
            let mut tar = tar::Archive::new(reader);
            let mut shown = 0usize;
            for entry in tar.entries().map_err(|e| format!("TAR 解析失败：{e}"))? {
                ensure_not_cancelled(cancel)?;
                let mut entry = entry.map_err(|e| format!("TAR 解析失败：{e}"))?;
                let et = entry.header().entry_type();
                if !(et.is_file() || et.is_dir()) {
                    ctx.summary.skipped += 1;
                    continue;
                }
                if shown >= MAX_ENTRIES {
                    return Err(format!("条目数量超过安全上限（{MAX_ENTRIES}）"));
                }
                let name = crate::encoding::decode_filename(&entry.path_bytes());
                if !in_selection(&name, only) {
                    continue;
                }
                let is_dir = et.is_dir();
                let rel = ctx.plan_rel(&name)?;
                shown += 1;
                if is_dir {
                    fs::create_dir_all(ctx.root.join(&rel)).map_err(|e| format!("创建目录失败：{e}"))?;
                } else {
                    let declared = entry.header().size().unwrap_or(0);
                    if declared > MAX_ENTRY_BYTES {
                        return Err(format!("单个条目超过安全上限：{name}"));
                    }
                    if ctx.summary.bytes + declared > MAX_TOTAL_BYTES {
                        return Err("解压总大小超过安全上限".into());
                    }
                    ctx.write_stream(&rel, &mut entry)?;
                }
            }
        }
    }
    Ok(ctx.summary)
}

fn collect_files(src: &Path, prefix: &str, out: &mut Vec<(String, PathBuf, bool)>, out_zip: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| format!("读取失败 {}：{e}", src.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    let name = if prefix.is_empty() {
        src.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        prefix.to_string()
    };
    if name.is_empty() {
        return Err("无效的文件名".into());
    }
    if meta.is_dir() {
        out.push((name.clone(), src.to_path_buf(), true));
        let mut children: Vec<_> = fs::read_dir(src)
            .map_err(|e| format!("读取目录失败 {}：{e}", src.display()))?
            .filter_map(|e| e.ok())
            .collect();
        children.sort_by_key(|e| e.file_name());
        for child in children {
            let child_name = format!("{name}/{}", child.file_name().to_string_lossy());
            collect_files(&child.path(), &child_name, out, out_zip)?;
        }
    } else if meta.is_file() {
        if fs::canonicalize(src).ok().as_deref() == fs::canonicalize(out_zip).ok().as_deref() {
            return Ok(());
        }
        out.push((name, src.to_path_buf(), false));
    }
    Ok(())
}

pub fn create_zip(
    zip_path: &Path,
    sources: &[PathBuf],
    password: Option<&str>,
) -> Result<CreateSummary, String> {
    let pwd = password.filter(|p| !p.is_empty());
    let file = File::create(zip_path).map_err(|e| format!("创建压缩包失败：{e}"))?;
    let mut zip = zip::ZipWriter::new(file);
    let base_opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(6))
        .large_file(true);
    let dir_opts = zip::write::SimpleFileOptions::default();
    let mut items: Vec<(String, PathBuf, bool)> = Vec::new();
    for src in sources {
        collect_files(src, "", &mut items, zip_path)?;
    }
    let mut seen = HashSet::new();
    let mut total_bytes = 0u64;
    for (name, path, is_dir) in &items {
        let key = name.to_lowercase();
        if !seen.insert(key) {
            return Err(format!("存在重复的条目名：{name}"));
        }
        if *is_dir {
            zip.add_directory(format!("{name}/"), dir_opts)
                .map_err(|e| format!("写入目录失败：{e}"))?;
        } else {
            let file_opts = match pwd {
                Some(p) => base_opts.with_aes_encryption(zip::AesMode::Aes256, p),
                None => base_opts,
            };
            zip.start_file(name.clone(), file_opts)
                .map_err(|e| format!("写入条目失败：{e}"))?;
            let mut f = File::open(path).map_err(|e| format!("读取文件失败：{e}"))?;
            total_bytes += io::copy(&mut f, &mut zip).map_err(|e| format!("写入数据失败：{e}"))?;
        }
    }
    zip.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
    Ok(CreateSummary {
        files: items.iter().filter(|(_, _, is_dir)| !*is_dir).count(),
        bytes: total_bytes,
    })
}

pub fn create_rar(
    rar_path: &Path,
    sources: &[PathBuf],
    password: Option<&str>,
) -> Result<CreateSummary, String> {
    let pwd = password.filter(|p| !p.is_empty());
    let mut opts = rar_rs::WriterOptions::new();
    if let Some(p) = pwd {
        opts = opts.password(p);
    }
    let mut writer = rar_rs::ArchiveWriter::create_with(rar_path, opts)
        .map_err(|e| format!("创建压缩包失败：{e}"))?;
    let entry_opts = rar_rs::EntryWriteOptions::new()
        .compression_level(rar_rs::CompressionLevel::NORMAL);
    for src in sources {
        writer
            .add_path(src, entry_opts)
            .map_err(|e| format!("写入压缩包失败：{e}"))?;
    }
    writer.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
    let mut items: Vec<(String, PathBuf, bool)> = Vec::new();
    for src in sources {
        collect_files(src, "", &mut items, rar_path)?;
    }
    let files = items.iter().filter(|(_, _, is_dir)| !*is_dir).count();
    let bytes = items
        .iter()
        .filter(|(_, _, is_dir)| !*is_dir)
        .filter_map(|(_, path, _)| fs::metadata(path).ok().map(|m| m.len()))
        .sum();
    Ok(CreateSummary { files, bytes })
}

/// 按输出扩展名创建压缩包：`.rar` 使用 RAR5（可带密码），其余使用 ZIP（可带密码）。
pub fn create_archive(
    out_path: &Path,
    sources: &[PathBuf],
    password: Option<&str>,
) -> Result<CreateSummary, String> {
    let is_rar = out_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("rar"));
    if is_rar {
        create_rar(out_path, sources, password)
    } else {
        create_zip(out_path, sources, password)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("omall_test_{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn create_list_preview_extract_roundtrip() {
        let dir = tmp_dir("roundtrip");
        let src = dir.join("hello.txt");
        fs::write(&src, "hello Omall").unwrap();
        let zip_path = dir.join("pack.zip");
        let sum = create_zip(&zip_path, &[src], None).unwrap();
        assert_eq!(sum.files, 1);

        let doc = list(&zip_path, None).unwrap();
        assert_eq!(doc.format, Format::Zip);
        assert_eq!(doc.entries.len(), 1);
        assert_eq!(doc.entries[0].name, "hello.txt");
        let data = read_entry_capped(&zip_path, 0, 1024, None).unwrap();
        assert_eq!(data, b"hello Omall");

        let out = dir.join("out");
        let ext = extract(&zip_path, &out).unwrap();
        assert_eq!(ext.files, 1);
        assert_eq!(fs::read_to_string(out.join("hello.txt")).unwrap(), "hello Omall");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_single_entry_only_writes_selected() {
        let dir = tmp_dir("single_entry");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        fs::write(&a, "aaa").unwrap();
        fs::write(&b, "bbb").unwrap();
        let zip_path = dir.join("pack.zip");
        create_zip(&zip_path, &[a, b], None).unwrap();

        let out = dir.join("out");
        let sum = extract_entry(&zip_path, &out, "a.txt").unwrap();
        assert_eq!(sum.files, 1);
        assert_eq!(fs::read_to_string(out.join("a.txt")).unwrap(), "aaa");
        assert!(!out.join("b.txt").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    fn test_crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }

    fn minimal_rar4_stored(name_raw: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = b"Rar! ".to_vec();
        let mut main_body = vec![0x73, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0];
        let main_crc = (test_crc32(&main_body) & 0xffff) as u16;
        out.extend_from_slice(&main_crc.to_le_bytes());
        out.append(&mut main_body);
        let header_size = (7 + 25 + name_raw.len()) as u16;
        let mut hdr = Vec::with_capacity(header_size as usize);
        hdr.extend_from_slice(&[0, 0]);
        hdr.push(0x74);
        hdr.extend_from_slice(&0x8000u16.to_le_bytes()); // LONG_BLOCK：文件头必须携带数据块
        hdr.extend_from_slice(&header_size.to_le_bytes());
        hdr.extend_from_slice(&(data.len() as u32).to_le_bytes());
        hdr.extend_from_slice(&(data.len() as u32).to_le_bytes());
        hdr.push(0);
        let data_crc = test_crc32(data);
        hdr.extend_from_slice(&data_crc.to_le_bytes());
        hdr.extend_from_slice(&0u32.to_le_bytes());
        hdr.push(29);
        hdr.push(0x30);
        hdr.extend_from_slice(&(name_raw.len() as u16).to_le_bytes());
        hdr.extend_from_slice(&0u32.to_le_bytes());
        hdr.extend_from_slice(name_raw);
        let hc = (test_crc32(&hdr[2..]) & 0xffff) as u16;
        hdr[0..2].copy_from_slice(&hc.to_le_bytes());
        out.extend_from_slice(&hdr);
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn zip_gbk_names_and_rar_list_preview_extract() {
        let dir = tmp_dir("enc_rar");
        // ZIP: 无 UTF-8 标志的 GBK 文件名
        let (gbk_name, _, _) = encoding_rs::GBK.encode("中文测试.txt");
        let placeholder = b"xxxxxxxx.txt";
        assert_eq!(gbk_name.len(), placeholder.len());
        let zip_path = dir.join("gbk.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("xxxxxxxx.txt", opts).unwrap();
            w.write_all(b"zip gbk content").unwrap();
            w.finish().unwrap();
        }
        let raw = fs::read(&zip_path).unwrap();
        let patched: Vec<u8> = {
            let mut out = Vec::with_capacity(raw.len());
            let mut i = 0;
            while i < raw.len() {
                if raw[i..].starts_with(placeholder) {
                    out.extend_from_slice(&gbk_name);
                    i += placeholder.len();
                } else {
                    out.push(raw[i]);
                    i += 1;
                }
            }
            out
        };
        fs::write(&zip_path, patched).unwrap();
        let doc = list(&zip_path, None).unwrap();
        assert_eq!(doc.entries[0].name, "中文测试.txt");
        assert_eq!(read_entry_capped(&zip_path, 0, 1024, None).unwrap(), b"zip gbk content");
        let out = dir.join("out_zip");
        extract(&zip_path, &out).unwrap();
        assert_eq!(fs::read(out.join("中文测试.txt")).unwrap(), b"zip gbk content");

        // RAR4 stored + GBK 文件名
        let (rar_name, _, _) = encoding_rs::GBK.encode("中文文件.txt");
        let rar_path = dir.join("sample.rar");
        fs::write(&rar_path, minimal_rar4_stored(&rar_name, b"rar stored data")).unwrap();
        let doc = list(&rar_path, None).unwrap();
        assert_eq!(doc.format, Format::Rar);
        assert_eq!(doc.format.label(), "RAR");
        assert_eq!(doc.entries.len(), 1);
        assert_eq!(doc.entries[0].name, "中文文件.txt");
        assert_eq!(read_entry_capped(&rar_path, 0, 1024, None).unwrap(), b"rar stored data");
        let out = dir.join("out_rar");
        let sum = extract(&rar_path, &out).unwrap();
        assert_eq!(sum.files, 1);
        assert_eq!(fs::read(out.join("中文文件.txt")).unwrap(), b"rar stored data");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_password_roundtrip_aes256() {
        let dir = tmp_dir("zip_pwd");
        let src = dir.join("secret.txt");
        fs::write(&src, "zip secret payload").unwrap();
        let zip_path = dir.join("locked.zip");
        let sum = create_zip(&zip_path, &[src], Some("pw")).unwrap();
        assert_eq!(sum.files, 1);

        let doc = list(&zip_path, None).unwrap();
        assert!(doc.encrypted);
        assert_eq!(read_entry_capped(&zip_path, 0, 1024, None).unwrap_err(), PW_NEEDED);
        assert_eq!(read_entry_capped(&zip_path, 0, 1024, Some("bad")).unwrap_err(), PW_WRONG);
        assert_eq!(
            read_entry_capped(&zip_path, 0, 1024, Some("pw")).unwrap(),
            b"zip secret payload"
        );

        let out = dir.join("out");
        let cancel = Arc::new(AtomicBool::new(false));
        assert_eq!(
            extract_impl(&zip_path, &out, None, &cancel, None).unwrap_err(),
            PW_NEEDED
        );
        assert_eq!(
            extract_impl(&zip_path, &out, None, &cancel, Some("bad")).unwrap_err(),
            PW_WRONG
        );
        let sum = extract_impl(&zip_path, &out, None, &cancel, Some("pw")).unwrap();
        assert_eq!(sum.files, 1);
        assert_eq!(fs::read(out.join("secret.txt")).unwrap(), b"zip secret payload");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rar_password_roundtrip_and_header_encryption() {
        use rar_rs::{ArchiveReader, ArchiveWriter, OpenOptions, WriterOptions};
        let dir = tmp_dir("rar_pwd");
        let src = dir.join("secret.txt");
        fs::write(&src, "rar secret payload").unwrap();

        let rar_path = dir.join("locked.rar");
        let sum = create_rar(&rar_path, &[src.clone()], Some("pw")).unwrap();
        assert_eq!(sum.files, 1);
        let doc = list(&rar_path, None).unwrap();
        assert!(doc.encrypted);
        assert_eq!(read_entry_capped(&rar_path, 0, 1024, None).unwrap_err(), PW_NEEDED);
        assert_eq!(read_entry_capped(&rar_path, 0, 1024, Some("bad")).unwrap_err(), PW_WRONG);
        assert_eq!(
            read_entry_capped(&rar_path, 0, 1024, Some("pw")).unwrap(),
            b"rar secret payload"
        );
        let out = dir.join("out");
        let cancel = Arc::new(AtomicBool::new(false));
        assert_eq!(
            extract_impl(&rar_path, &out, None, &cancel, None).unwrap_err(),
            PW_NEEDED
        );
        assert_eq!(
            extract_impl(&rar_path, &out, None, &cancel, Some("bad")).unwrap_err(),
            PW_WRONG
        );
        let sum = extract_impl(&rar_path, &out, None, &cancel, Some("pw")).unwrap();
        assert_eq!(sum.files, 1);
        assert_eq!(fs::read(out.join("secret.txt")).unwrap(), b"rar secret payload");

        // 头部加密 RAR：无密码连列表都打不开
        let hp_path = dir.join("locked_hp.rar");
        {
            let opts = WriterOptions::new().password("pw").encrypt_headers(true);
            let mut w = ArchiveWriter::create_with(&hp_path, opts).unwrap();
            w.add_path(&src, rar_rs::EntryWriteOptions::new()).unwrap();
            w.finish().unwrap();
        }
        assert_eq!(list(&hp_path, None).unwrap_err(), PW_NEEDED);
        assert_eq!(list(&hp_path, Some("bad")).unwrap_err(), PW_WRONG);
        let doc = list(&hp_path, Some("pw")).unwrap();
        assert_eq!(doc.entries.len(), 1);
        let reader = ArchiveReader::open_with(&hp_path, OpenOptions::new().password("pw")).unwrap();
        assert_eq!(reader.entries().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sevenz_password_extract_and_preview() {
        let dir = tmp_dir("7z_pwd");
        let src = dir.join("secret.txt");
        fs::write(&src, "7z secret payload").unwrap();
        let zpath = dir.join("locked.7z");
        sevenz_rust2::compress_to_path_encrypted(
            &src,
            &zpath,
            sevenz_rust2::Password::from("pw"),
        )
        .unwrap();
        assert_eq!(list(&zpath, None).unwrap_err(), PW_NEEDED);
        assert_eq!(list(&zpath, Some("bad")).unwrap_err(), PW_WRONG);
        let doc = list(&zpath, Some("pw")).unwrap();
        assert!(doc.encrypted);
        assert_eq!(doc.entries.len(), 1);
        assert_eq!(read_entry_capped(&zpath, 0, 1024, None).unwrap_err(), PW_NEEDED);
        assert_eq!(read_entry_capped(&zpath, 0, 1024, Some("bad")).unwrap_err(), PW_WRONG);
        assert_eq!(
            read_entry_capped(&zpath, 0, 1024, Some("pw")).unwrap(),
            b"7z secret payload"
        );
        let out = dir.join("out");
        let cancel = Arc::new(AtomicBool::new(false));
        assert_eq!(
            extract_impl(&zpath, &out, None, &cancel, None).unwrap_err(),
            PW_NEEDED
        );
        assert_eq!(
            extract_impl(&zpath, &out, None, &cancel, Some("bad")).unwrap_err(),
            PW_WRONG
        );
        let sum = extract_impl(&zpath, &out, None, &cancel, Some("pw")).unwrap();
        assert_eq!(sum.files, 1);
        assert_eq!(fs::read(out.join("secret.txt")).unwrap(), b"7z secret payload");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_traversal_and_device_names() {
        assert!(safe_rel_path("../evil.txt").is_err());
        assert!(safe_rel_path("a/../../evil.txt").is_err());
        assert!(safe_rel_path("/abs/evil.txt").is_err());
        assert!(safe_rel_path("C:\\Windows\\evil.txt").is_err());
        assert!(safe_rel_path("ok/CON.txt").is_err());
        assert!(safe_rel_path("dir\\file.txt").is_ok());
        assert!(safe_rel_path("ok/正常文件.txt").is_ok());
    }

    #[test]
    fn refuses_duplicate_and_existing_targets() {
        let dir = tmp_dir("safety");
        let zip_path = dir.join("evil.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("a.txt", opts).unwrap();
            w.write_all(b"one").unwrap();
            w.start_file("A.txt", opts).unwrap();
            w.write_all(b"two").unwrap();
            w.finish().unwrap();
        }
        let out = dir.join("out");
        assert!(extract(&zip_path, &out).is_err());

        let ok_zip = dir.join("ok.zip");
        {
            let f = File::create(&ok_zip).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("dup.txt", opts).unwrap();
            w.write_all(b"one").unwrap();
            w.finish().unwrap();
        }
        let out2 = dir.join("out2");
        fs::create_dir_all(&out2).unwrap();
        fs::write(out2.join("dup.txt"), b"existing").unwrap();
        assert!(extract(&ok_zip, &out2).is_err());
        assert_eq!(fs::read_to_string(out2.join("dup.txt")).unwrap(), "existing");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tar_and_single_formats_roundtrip() {
        let dir = tmp_dir("tar");
        let src = dir.join("data.txt");
        fs::write(&src, "tar payload").unwrap();
        let tar_path = dir.join("a.tar");
        {
            let f = File::create(&tar_path).unwrap();
            let mut b = tar::Builder::new(f);
            b.append_path_with_name(&src, "sub/data.txt").unwrap();
            b.finish().unwrap();
        }
        let doc = list(&tar_path, None).unwrap();
        assert_eq!(doc.format, Format::Tar);
        assert_eq!(doc.entries[0].name, "sub/data.txt");
        let out = dir.join("out");
        assert_eq!(extract(&tar_path, &out).unwrap().files, 1);
        assert_eq!(fs::read_to_string(out.join("sub/data.txt")).unwrap(), "tar payload");

        // tar.gz via flate2 writer
        let tgz_path = dir.join("a.tar.gz");
        {
            let f = File::create(&tgz_path).unwrap();
            let enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
            let mut b = tar::Builder::new(enc);
            b.append_path_with_name(&src, "data.txt").unwrap();
            b.finish().unwrap();
        }
        let doc = list(&tgz_path, None).unwrap();
        assert_eq!(doc.format, Format::TarGz);
        let out2 = dir.join("out2");
        assert!(extract(&tgz_path, &out2).is_ok());
        assert_eq!(fs::read_to_string(out2.join("data.txt")).unwrap(), "tar payload");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_archive_children_by_directory_without_full_paths() {
        let doc = ArchiveDoc {
            format: Format::Zip,
            entries: vec![
                EntryInfo { index: 0, name: "root/a/b/deep.txt".into(), size: 10, compressed: Some(5), is_dir: false },
                EntryInfo { index: 1, name: "root/top.txt".into(), size: 20, compressed: Some(10), is_dir: false },
                EntryInfo { index: 2, name: "root/empty/".into(), size: 0, compressed: None, is_dir: true },
                EntryInfo { index: 3, name: "loose.txt".into(), size: 3, compressed: Some(2), is_dir: false },
            ],
            total_size: 33,
            encrypted: false,
        };
        let root = list_children(&doc, "");
        let names: Vec<&str> = root.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["root", "loose.txt"]);
        assert!(root[0].is_dir);
        assert_eq!(root[0].path, "root");
        assert_eq!(root[1].index, Some(3));

        let in_root = list_children(&doc, "root/");
        let names: Vec<&str> = in_root.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["a", "empty", "top.txt"]);
        assert!(in_root.iter().all(|i| !i.name.contains('/')));
        assert!(in_root[0].is_dir && in_root[1].is_dir);
        assert_eq!(in_root[2].index, Some(1));

        let in_a = list_children(&doc, "root/a");
        assert_eq!(in_a.len(), 1);
        assert_eq!(in_a[0].name, "b");
        assert!(in_a[0].is_dir);

        let in_b = list_children(&doc, "root/a/b/");
        assert_eq!(in_b.len(), 1);
        assert_eq!(in_b[0].name, "deep.txt");
        assert_eq!(in_b[0].index, Some(0));
        assert!(list_children(&doc, "missing").is_empty());
    }

    #[test]
    fn failed_commit_leaves_no_partial_files_or_staging() {
        let dir = tmp_dir("rollback");
        let zip_path = dir.join("two.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("first.txt", opts).unwrap();
            w.write_all(b"first").unwrap();
            w.start_file("second.txt", opts).unwrap();
            w.write_all(b"second").unwrap();
            w.finish().unwrap();
        }
        let out = dir.join("out");
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("second.txt"), b"existing").unwrap();
        assert!(extract(&zip_path, &out).is_err());
        assert!(!out.join("first.txt").exists());
        let mut names: Vec<String> = fs::read_dir(&out)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(names, vec!["second.txt".to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }
}
