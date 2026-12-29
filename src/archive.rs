//! 压缩包后端：查看、解压与新建（zip / 7z / tar / tar.gz / tar.xz / tar.zst / tar.bz2 及单文件 gz/xz/zst/bz2）。
//! 安全约束：路径穿越 / 绝对路径 / 重复路径 / 设备名一律拒绝；链接不创建；解压前检查条目数、
//! 单文件与总大小、压缩比上限，并在流式写出时按实际字节再次校验，防止 zip bomb 与越界写入。

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crc32fast::Hasher as Crc32Hasher;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};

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
    items.sort_by_cached_key(|item| (!item.is_dir, item.name.to_lowercase(), item.name.clone()));
    items
}

pub const MAX_ENTRIES: usize = 1_000_000;
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024 * 1024;
pub const MAX_ENTRY_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const RATIO_FLOOR_BYTES: u64 = 16 * 1024 * 1024;
pub const PREVIEW_TEXT_BYTES: u64 = 256 * 1024;
pub const PREVIEW_IMAGE_BYTES: u64 = 4 * 1024 * 1024;
pub const PREVIEW_HEX_BYTES: u64 = 4 * 1024;
const LIMITS_FILE: &str = "archive_limits.json";

/// 归档安全与检索限额：默认值兼顾安全与常见大包，可通过 `%APPDATA%\omall\archive_limits.json` 覆盖。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchiveLimits {
    pub max_entries: usize,
    pub max_entry_bytes: u64,
    pub max_total_bytes: u64,
    /// 为 None 时不做压缩比硬拒绝，仅按实际解压字节与总量限额防空炸弹。
    pub max_ratio: Option<u64>,
    /// 0 表示自动取 CPU 并行度。
    pub threads: usize,
    pub grep_max_file_bytes: u64,
    pub grep_max_matches: usize,
    pub hex_preview_bytes: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_entries: MAX_ENTRIES,
            max_entry_bytes: MAX_ENTRY_BYTES,
            max_total_bytes: MAX_TOTAL_BYTES,
            max_ratio: None,
            threads: 0,
            grep_max_file_bytes: 16 * 1024 * 1024,
            grep_max_matches: 500,
            hex_preview_bytes: PREVIEW_HEX_BYTES,
        }
    }
}

impl ArchiveLimits {
    pub fn load() -> Self {
        let path = crate::prefs::Prefs::dir().join(LIMITS_FILE);
        if let Ok(text) = fs::read_to_string(&path)
            && let Ok(limits) = serde_json::from_str::<ArchiveLimits>(&text)
        {
            return limits;
        }
        let limits = Self::default();
        if let Ok(text) = serde_json::to_string_pretty(&limits) {
            let _ = fs::create_dir_all(crate::prefs::Prefs::dir());
            let _ = fs::write(&path, text);
        }
        limits
    }

    pub fn worker_threads(&self) -> usize {
        if self.threads > 0 {
            return self.threads.min(64);
        }
        std::thread::available_parallelism()
            .map(|n| n.get().min(16))
            .unwrap_or(1)
            .max(1)
    }
}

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
    TarLz4,
    Gz,
    Xz,
    Zst,
    Bz2,
    Lz4,
    Iso,
    Cab,
    Ar,
    Cpio,
    Rpm,
}

const ZIP_ALIAS_EXTS: &[&str] = &[
    "jar", "war", "apk", "whl", "nupkg", "crx", "epub", "cbz", "xpi", "appx", "vsix", "ipa",
    "docx", "xlsx", "pptx",
];

impl Format {
    pub fn detect(file_name: &str) -> Option<Format> {
        let n = file_name.to_ascii_lowercase();
        let ext = n.rsplit('.').next().unwrap_or("");
        let pick = if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
            Format::TarGz
        } else if n.ends_with(".tar.xz") || n.ends_with(".txz") {
            Format::TarXz
        } else if n.ends_with(".tar.zst") || n.ends_with(".tzst") {
            Format::TarZst
        } else if n.ends_with(".tar.bz2") || n.ends_with(".tbz2") || n.ends_with(".tbz") {
            Format::TarBz2
        } else if n.ends_with(".tar.lz4") || n.ends_with(".tlz4") {
            Format::TarLz4
        } else if n.ends_with(".zip") || n.ends_with(".zip.001") {
            Format::Zip
        } else if n.ends_with(".7z") || n.ends_with(".7z.001") {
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
        } else if n.ends_with(".lz4") {
            Format::Lz4
        } else if n.ends_with(".iso") {
            Format::Iso
        } else if n.ends_with(".cab") {
            Format::Cab
        } else if n.ends_with(".deb")
            || n.ends_with(".udeb")
            || n.ends_with(".ipk")
            || n.ends_with(".ar")
            || n.ends_with(".a")
        {
            Format::Ar
        } else if n.ends_with(".cpio") {
            Format::Cpio
        } else if n.ends_with(".rpm") {
            Format::Rpm
        } else if ZIP_ALIAS_EXTS.contains(&ext) {
            Format::Zip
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
            Format::TarLz4 | Format::Lz4 => "LZ4",
            Format::Iso => "ISO",
            Format::Cab => "CAB",
            Format::Ar => "AR",
            Format::Cpio => "CPIO",
            Format::Rpm => "RPM",
        }
    }

    fn is_single(self) -> bool {
        matches!(
            self,
            Format::Gz | Format::Xz | Format::Zst | Format::Bz2 | Format::Lz4
        )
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
    Hex,
    Archive,
    #[allow(dead_code)]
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
    } else if Format::detect(name).is_some() {
        PreviewKind::Archive
    } else {
        PreviewKind::Hex
    }
}

fn file_name_string(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn has_payload_magic(path: &Path, fmt: Format) -> bool {
    let Ok(mut reader) = open_reader(path, fmt) else {
        return false;
    };
    let mut head = [0u8; 512];
    let mut got = 0usize;
    while got < head.len() {
        match reader.read(&mut head[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(_) => return false,
        }
    }
    got >= 262 && &head[257..262] == b"ustar"
}

fn detect_magic_format(path: &Path) -> Option<Format> {
    let mut file = File::open(path).ok()?;
    let mut head = [0u8; 512];
    let got = file.read(&mut head).ok()?;
    if got >= 4 && &head[..4] == b"PK\x03\x04"
        || got >= 4 && &head[..4] == b"PK\x05\x06"
        || got >= 4 && &head[..4] == b"PK\x07\x08"
    {
        return Some(Format::Zip);
    }
    if got >= 6 && &head[..6] == b"7z\xBC\xAF\x27\x1C" {
        return Some(Format::SevenZ);
    }
    if got >= 7 && &head[..7] == b"Rar!\x1A\x07\x00" {
        return Some(Format::Rar);
    }
    if got >= 8 && &head[..8] == b"Rar!\x1A\x07\x01\x00" {
        return Some(Format::Rar);
    }
    if got >= 2 && head[0] == 0x1f && head[1] == 0x8b {
        if has_payload_magic(path, Format::Gz) {
            return Some(Format::TarGz);
        }
        return Some(Format::Gz);
    }
    if got >= 6 && &head[..6] == b"\xFD7zXZ\x00" {
        if has_payload_magic(path, Format::Xz) {
            return Some(Format::TarXz);
        }
        return Some(Format::Xz);
    }
    if got >= 4 && &head[..4] == b"\x28\xB5\x2F\xFD" {
        if has_payload_magic(path, Format::Zst) {
            return Some(Format::TarZst);
        }
        return Some(Format::Zst);
    }
    if got >= 3 && &head[..3] == b"BZh" {
        if has_payload_magic(path, Format::Bz2) {
            return Some(Format::TarBz2);
        }
        return Some(Format::Bz2);
    }
    if got >= 4 && &head[..4] == b"\x04\x22\x4D\x18" {
        if has_payload_magic(path, Format::Lz4) {
            return Some(Format::TarLz4);
        }
        return Some(Format::Lz4);
    }
    if got >= 262 && &head[257..262] == b"ustar" {
        return Some(Format::Tar);
    }
    if got >= 4 && &head[..4] == b"MSCF" {
        return Some(Format::Cab);
    }
    if got >= 8 && &head[..8] == b"!<arch>\n" {
        return Some(Format::Ar);
    }
    if got >= 6 && (&head[..6] == b"070701" || &head[..6] == b"070702" || &head[..6] == b"070707") {
        return Some(Format::Cpio);
    }
    if got >= 5 && &head[..5] == b"07070" {
        return Some(Format::Cpio);
    }
    if got >= 4 && &head[..4] == b"\xED\xAB\xEE\xDB" {
        return Some(Format::Rpm);
    }
    // ISO9660 主/补充卷描述符固定在 0x8001 处出现 "CD001"
    if file.seek(io::SeekFrom::Start(0x8001)).is_ok() {
        let mut iso = [0u8; 5];
        if file.read_exact(&mut iso).is_ok() && &iso == b"CD001" {
            return Some(Format::Iso);
        }
    }
    // SFX RAR：在文件前 1 MiB 内扫描 RAR 签名
    if got >= 4 {
        let len = fs::metadata(path)
            .map(|m| m.len())
            .unwrap_or(0)
            .min(1024 * 1024) as usize;
        if len > 512 {
            let mut buf = vec![0u8; len];
            if File::open(path)
                .and_then(|mut f| f.read_exact(&mut buf).map(|_| ()))
                .is_ok()
            {
                for sig in [
                    b"Rar!\x1A\x07\x01\x00".as_slice(),
                    b"Rar!\x1A\x07\x00".as_slice(),
                ] {
                    if buf.windows(sig.len()).any(|w| w == sig) {
                        return Some(Format::Rar);
                    }
                }
            }
        }
    }
    None
}

fn detect_for_path(path: &Path) -> Result<Format, String> {
    if let Some(fmt) = detect_magic_format(path) {
        return Ok(fmt);
    }
    Format::detect(&file_name_string(path))
        .ok_or_else(|| "不支持的压缩格式（支持 zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / gz / xz / zst / bz2 / lz4 / iso / cab / deb / rpm / cpio）".to_string())
}

fn single_entry_name(file_name: &str) -> String {
    let lower = file_name.to_ascii_lowercase();
    for suffix in [".gz", ".xz", ".zst", ".bz2", ".lz4"] {
        if lower.ends_with(suffix)
            && let Some(stripped) = file_name.get(..file_name.len().saturating_sub(suffix.len()))
        {
            return stripped.to_string();
        }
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
        Format::TarXz | Format::Xz => {
            Box::new(lzma_rust2::XzReader::new(BufReader::new(file), true))
        }
        Format::TarZst | Format::Zst => Box::new(
            zstd::stream::read::Decoder::new(BufReader::new(file))
                .map_err(|e| format!("zstd 解码失败：{e}"))?,
        ),
        Format::TarBz2 | Format::Bz2 => {
            Box::new(bzip2::bufread::BzDecoder::new(BufReader::new(file)))
        }
        Format::TarLz4 | Format::Lz4 => {
            Box::new(lz4_flex::frame::FrameDecoder::new(BufReader::new(file)))
        }
        Format::Zip
        | Format::SevenZ
        | Format::Rar
        | Format::Iso
        | Format::Cab
        | Format::Ar
        | Format::Cpio
        | Format::Rpm => {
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

fn open_rar_reader(path: &Path, password: Option<&str>) -> Result<rar_rs::ArchiveReader, String> {
    let pwd = password.filter(|p| !p.is_empty());
    let mut opts = rar_rs::OpenOptions::new();
    if let Some(p) = pwd {
        opts = opts.password(p);
    }
    rar_rs::ArchiveReader::open_with(path, opts)
        .map_err(|e| map_rar_err(e, pwd.is_some(), "RAR 解析失败"))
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

fn validate_limits(entries: &[EntryInfo], limits: &ArchiveLimits) -> Result<u64, String> {
    if entries.len() > limits.max_entries {
        return Err(format!("条目数量超过安全上限（{}）", limits.max_entries));
    }
    let mut total = 0u64;
    for e in entries {
        if e.is_dir {
            continue;
        }
        if e.size > limits.max_entry_bytes {
            return Err(format!("单个条目超过安全上限：{}", e.name));
        }
        total = total
            .checked_add(e.size)
            .ok_or_else(|| "解压总大小溢出".to_string())?;
        if total > limits.max_total_bytes {
            return Err("解压总大小超过安全上限".into());
        }
        if let (Some(max_ratio), Some(c)) = (limits.max_ratio, e.compressed)
            && e.size > RATIO_FLOOR_BYTES
            && c > 0
            && e.size / c > max_ratio
        {
            return Err(format!("疑似压缩炸弹（压缩比过高）：{}", e.name));
        }
    }
    Ok(total)
}

// ---------------------------------------------------------------------------
// 扩展只读容器：AR/DEB、CPIO、RPM、CAB、ISO9660
// ---------------------------------------------------------------------------

struct ArMeta {
    name: String,
    size: u64,
    data_offset: u64,
}

fn ar_list(path: &Path) -> Result<Vec<ArMeta>, String> {
    let mut file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
    let mut magic = [0u8; 8];
    file.read_exact(&mut magic)
        .map_err(|e| format!("读取 AR 头失败：{e}"))?;
    if &magic != b"!<arch>\n" {
        return Err("不是有效的 AR/DEB 压缩包".into());
    }
    let mut string_table: Vec<u8> = Vec::new();
    let mut out = Vec::new();
    loop {
        let pos = file
            .stream_position()
            .map_err(|e| format!("读取失败：{e}"))?;
        let mut header = [0u8; 60];
        match file.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("读取 AR 条目失败：{e}")),
        }
        if &header[58..60] != b"`\n" {
            return Err("AR 条目头无效".into());
        }
        let raw_name = String::from_utf8_lossy(&header[0..16]).trim().to_string();
        let size = String::from_utf8_lossy(&header[48..58])
            .trim()
            .parse::<u64>()
            .map_err(|_| "AR 条目大小无效".to_string())?;
        let data_offset = pos + 60;
        if raw_name == "//" {
            let mut data = vec![0u8; size as usize];
            file.read_exact(&mut data)
                .map_err(|e| format!("读取 AR 字符串表失败：{e}"))?;
            string_table = data;
        } else if raw_name == "/" || raw_name == "/SYM64/" {
            file.seek(io::SeekFrom::Start(data_offset + size + (size & 1)))
                .map_err(|e| format!("读取失败：{e}"))?;
            continue;
        } else {
            let mut name = if let Some(off) = raw_name
                .strip_prefix('/')
                .and_then(|v| v.parse::<usize>().ok())
            {
                let end = string_table[off.min(string_table.len())..]
                    .iter()
                    .position(|&b| b == b'\n' || b == 0)
                    .map(|i| off + i)
                    .unwrap_or(string_table.len());
                String::from_utf8_lossy(&string_table[off.min(string_table.len())..end])
                    .trim_end_matches('/')
                    .to_string()
            } else if let Some(n) = raw_name
                .strip_prefix("#1/")
                .and_then(|v| v.parse::<usize>().ok())
            {
                let mut name_bytes = vec![0u8; n];
                file.read_exact(&mut name_bytes)
                    .map_err(|e| format!("读取 AR 长文件名失败：{e}"))?;
                String::from_utf8_lossy(&name_bytes)
                    .trim_end_matches('\0')
                    .to_string()
            } else {
                raw_name.trim_end_matches('/').to_string()
            };
            if name.is_empty() {
                name = raw_name.clone();
            }
            let real_offset = if raw_name.starts_with("#1/") {
                raw_name
                    .strip_prefix("#1/")
                    .and_then(|v| v.parse::<u64>().ok())
                    .map(|n| data_offset + n)
                    .unwrap_or(data_offset)
            } else {
                data_offset
            };
            let real_size = if raw_name.starts_with("#1/") {
                raw_name
                    .strip_prefix("#1/")
                    .and_then(|v| v.parse::<u64>().ok())
                    .map(|n| size.saturating_sub(n))
                    .unwrap_or(size)
            } else {
                size
            };
            out.push(ArMeta {
                name,
                size: real_size,
                data_offset: real_offset,
            });
        }
        file.seek(io::SeekFrom::Start(data_offset + size + (size & 1)))
            .map_err(|e| format!("读取失败：{e}"))?;
    }
    Ok(out)
}

fn ar_read_entry(path: &Path, index: usize, limit: u64) -> Result<Vec<u8>, String> {
    let metas = ar_list(path)?;
    let Some(m) = metas.get(index) else {
        return Err("条目不存在".into());
    };
    let mut file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
    file.seek(io::SeekFrom::Start(m.data_offset))
        .map_err(|e| format!("读取失败：{e}"))?;
    let mut take = file.take(limit.min(m.size));
    let mut out = Vec::new();
    take.read_to_end(&mut out)
        .map_err(|e| format!("读取失败：{e}"))?;
    Ok(out)
}

fn ar_extract_into(
    path: &Path,
    ctx: &mut ExtractCtx<'_>,
    only: Option<&str>,
) -> Result<(), String> {
    let metas = ar_list(path)?;
    let entries: Vec<EntryInfo> = metas
        .iter()
        .enumerate()
        .map(|(i, m)| EntryInfo {
            index: i,
            name: m.name.clone(),
            size: m.size,
            compressed: None,
            is_dir: false,
        })
        .collect();
    validate_limits(&entries, ctx.limits)?;
    for (i, m) in metas.iter().enumerate() {
        if !in_selection(&m.name, only) {
            continue;
        }
        let rel = ctx.plan_rel(&m.name)?;
        let mut file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
        file.seek(io::SeekFrom::Start(m.data_offset))
            .map_err(|e| format!("读取失败：{e}"))?;
        let mut reader = file.take(m.size);
        ctx.write_stream(&rel, &mut reader)?;
        let _ = i;
    }
    Ok(())
}

const CPIO_TRAILER: &str = "TRAILER!!!";

fn read_cpio_hex(bytes: &[u8], start: usize, len: usize) -> Result<u64, String> {
    let text = std::str::from_utf8(&bytes[start..start + len])
        .map_err(|_| "CPIO 头编码无效".to_string())?;
    u64::from_str_radix(text.trim(), 16).map_err(|_| "CPIO 头字段无效".to_string())
}

fn skip_exact<R: Read + ?Sized>(reader: &mut R, mut n: u64) -> Result<(), String> {
    let mut buf = [0u8; 4096];
    while n > 0 {
        let want = n.min(buf.len() as u64) as usize;
        let got = reader
            .read(&mut buf[..want])
            .map_err(|e| format!("读取失败：{e}"))?;
        if got == 0 {
            break;
        }
        n -= got as u64;
    }
    Ok(())
}

/// 顺序遍历 newc/crc CPIO；回调返回 false 时提前停止。
fn for_each_cpio<R: Read + ?Sized>(
    reader: &mut R,
    mut f: impl FnMut(usize, &str, u64, bool, &mut dyn Read) -> Result<bool, String>,
) -> Result<(), String> {
    let mut idx = 0usize;
    loop {
        let mut header = [0u8; 110];
        reader
            .read_exact(&mut header)
            .map_err(|e| format!("CPIO 解析失败：{e}"))?;
        if &header[0..6] != b"070701" && &header[0..6] != b"070702" {
            return Err("不支持的 CPIO 变体（仅支持 newc/crc）".into());
        }
        let mode = read_cpio_hex(&header, 14, 8)?;
        let file_size = read_cpio_hex(&header, 54, 8)?;
        let name_size = read_cpio_hex(&header, 94, 8)? as usize;
        if name_size == 0 || name_size > 64 * 1024 {
            return Err("CPIO 文件名长度无效".into());
        }
        let mut name_bytes = vec![0u8; name_size];
        reader
            .read_exact(&mut name_bytes)
            .map_err(|e| format!("CPIO 读取文件名失败：{e}"))?;
        let name =
            crate::encoding::decode_filename(&name_bytes[..name_bytes.len().saturating_sub(1)]);
        let pad = (4 - ((110 + name_size) % 4)) % 4;
        if pad > 0 {
            skip_exact(reader, pad as u64)?;
        }
        if name == CPIO_TRAILER {
            break;
        }
        let is_dir = (mode & 0o170000) == 0o040000;
        let is_file = (mode & 0o170000) == 0o100000;
        if !(is_dir || is_file) {
            skip_exact(reader, file_size + ((4 - (file_size % 4)) % 4))?;
            continue;
        }
        let keep = {
            let mut take = (&mut *reader).take(file_size);
            let keep = f(idx, &name, file_size, is_dir, &mut take)?;
            let remaining = take.limit();
            skip_exact(reader, remaining)?;
            keep
        };
        let data_pad = (4 - (file_size % 4)) % 4;
        if data_pad > 0 {
            skip_exact(reader, data_pad)?;
        }
        if !keep {
            break;
        }
        idx += 1;
    }
    Ok(())
}

fn rpm_skip_header(file: &mut File) -> Result<(), String> {
    let start = file
        .stream_position()
        .map_err(|e| format!("读取失败：{e}"))?;
    let mut buf = [0u8; 16];
    file.read_exact(&mut buf)
        .map_err(|e| format!("RPM 头读取失败：{e}"))?;
    if &buf[0..4] != b"\x8e\xad\xe8\x01" {
        return Err("RPM 头签名无效".into());
    }
    let nindex = u32::from_be_bytes([buf[8], buf[9], buf[10], buf[11]]) as u64;
    let hsize = u32::from_be_bytes([buf[12], buf[13], buf[14], buf[15]]) as u64;
    if nindex > 1_000_000 || hsize > 1024 * 1024 * 1024 {
        return Err("RPM 头大小异常".into());
    }
    let end = start + 16 + nindex * 16 + hsize;
    let aligned = (end + 7) & !7;
    file.seek(io::SeekFrom::Start(aligned))
        .map_err(|e| format!("RPM 头定位失败：{e}"))?;
    Ok(())
}

fn open_rpm_payload(path: &Path) -> Result<Box<dyn Read>, String> {
    let mut file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
    file.seek(io::SeekFrom::Start(96))
        .map_err(|e| format!("RPM lead 定位失败：{e}"))?;
    rpm_skip_header(&mut file)?;
    rpm_skip_header(&mut file)?;
    let offset = file
        .stream_position()
        .map_err(|e| format!("读取失败：{e}"))?;
    file.seek(io::SeekFrom::Start(offset))
        .map_err(|e| format!("读取失败：{e}"))?;
    let mut magic = [0u8; 6];
    let got = file
        .read(&mut magic)
        .map_err(|e| format!("读取失败：{e}"))?;
    file.seek(io::SeekFrom::Start(offset))
        .map_err(|e| format!("读取失败：{e}"))?;
    let magic = &magic[..got];
    let reader: Box<dyn Read> = if magic.starts_with(&[0x1f, 0x8b]) {
        Box::new(flate2::read::GzDecoder::new(BufReader::new(file)))
    } else if magic.starts_with(b"\xfd7zXZ\x00") {
        Box::new(lzma_rust2::XzReader::new(BufReader::new(file), true))
    } else if magic.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Box::new(
            zstd::stream::read::Decoder::new(BufReader::new(file))
                .map_err(|e| format!("zstd 解码失败：{e}"))?,
        )
    } else if magic.starts_with(b"BZh") {
        Box::new(bzip2::bufread::BzDecoder::new(BufReader::new(file)))
    } else if magic.starts_with(b"070701") || magic.starts_with(b"070702") {
        Box::new(BufReader::new(file))
    } else {
        // 可能是 rpm 内嵌的 LZMA 私有头（0x5d）
        return Err("不支持的 RPM 负载压缩格式".into());
    };
    Ok(reader)
}

fn cpio_list_from_reader(reader: &mut dyn Read) -> Result<Vec<EntryInfo>, String> {
    let mut entries = Vec::new();
    for_each_cpio(reader, |idx, name, size, is_dir, _data| {
        entries.push(EntryInfo {
            index: idx,
            name: name.to_string(),
            size: if is_dir { 0 } else { size },
            compressed: None,
            is_dir,
        });
        Ok(true)
    })?;
    Ok(entries)
}

fn cpio_read_entry(reader: &mut dyn Read, index: usize, limit: u64) -> Result<Vec<u8>, String> {
    let mut out: Option<Vec<u8>> = None;
    for_each_cpio(reader, |idx, _name, _size, is_dir, data| {
        if idx == index {
            if is_dir {
                return Err("条目不是文件".into());
            }
            out = Some(read_capped(data, limit)?);
        }
        Ok(idx < index + 1)
    })?;
    out.ok_or_else(|| "条目不存在".into())
}

fn open_cpio_reader(path: &Path, fmt: Format) -> Result<Box<dyn Read>, String> {
    match fmt {
        Format::Rpm => open_rpm_payload(path),
        _ => {
            let file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
            Ok(Box::new(BufReader::new(file)))
        }
    }
}

fn cpio_extract_path(
    path: &Path,
    fmt: Format,
    ctx: &mut ExtractCtx<'_>,
    only: Option<&str>,
) -> Result<(), String> {
    let mut list_reader = open_cpio_reader(path, fmt)?;
    let entries = cpio_list_from_reader(&mut list_reader)?;
    validate_limits(&entries, ctx.limits)?;
    let mut reader = open_cpio_reader(path, fmt)?;
    for_each_cpio(&mut reader, |_idx, name, _size, is_dir, data| {
        if !in_selection(name, only) {
            return Ok(true);
        }
        let rel = ctx.plan_rel(name)?;
        if is_dir {
            ensure_safe_relative_dirs(&ctx.root, &rel)?;
            fs::create_dir_all(ctx.root.join(&rel)).map_err(|e| format!("创建目录失败：{e}"))?;
        } else {
            ctx.write_stream(&rel, data)?;
        }
        Ok(true)
    })
}

fn cab_files(path: &Path) -> Result<Vec<(String, u32)>, String> {
    let file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
    let cab = cab::Cabinet::new(BufReader::new(file)).map_err(|e| format!("CAB 解析失败：{e}"))?;
    let mut out = Vec::new();
    for folder in cab.folder_entries() {
        for f in folder.file_entries() {
            out.push((f.name().to_string(), f.uncompressed_size()));
        }
    }
    Ok(out)
}

fn cab_read_entry(path: &Path, index: usize, limit: u64) -> Result<Vec<u8>, String> {
    let files = cab_files(path)?;
    let Some((name, _)) = files.get(index) else {
        return Err("条目不存在".into());
    };
    let file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
    let mut cab =
        cab::Cabinet::new(BufReader::new(file)).map_err(|e| format!("CAB 解析失败：{e}"))?;
    let reader = cab
        .read_file(name)
        .map_err(|e| format!("CAB 读取失败：{e}"))?;
    let mut out = Vec::new();
    reader
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|e| format!("读取失败：{e}"))?;
    Ok(out)
}

fn cab_extract_into(
    path: &Path,
    ctx: &mut ExtractCtx<'_>,
    only: Option<&str>,
) -> Result<(), String> {
    let files = cab_files(path)?;
    let entries: Vec<EntryInfo> = files
        .iter()
        .enumerate()
        .map(|(i, (name, size))| EntryInfo {
            index: i,
            name: name.clone(),
            size: *size as u64,
            compressed: None,
            is_dir: false,
        })
        .collect();
    validate_limits(&entries, ctx.limits)?;
    let file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
    let mut cab =
        cab::Cabinet::new(BufReader::new(file)).map_err(|e| format!("CAB 解析失败：{e}"))?;
    for (name, _) in &files {
        if !in_selection(name, only) {
            continue;
        }
        let rel = ctx.plan_rel(name)?;
        let mut reader = cab
            .read_file(name)
            .map_err(|e| format!("CAB 读取失败：{e}"))?;
        ctx.write_stream(&rel, &mut reader)?;
    }
    Ok(())
}

struct IsoFile(File);

impl iso9660_simple::Read for IsoFile {
    fn read(&mut self, position: usize, buffer: &mut [u8]) -> Option<()> {
        self.0.seek(io::SeekFrom::Start(position as u64)).ok()?;
        self.0.read_exact(buffer).ok()
    }
}

fn iso_collect(
    path: &Path,
    limits: &ArchiveLimits,
) -> Result<(u64, Vec<(String, u64, bool, u64)>), String> {
    let file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
    let mut iso = iso9660_simple::ISO9660::from_device(IsoFile(file))
        .ok_or_else(|| "ISO9660 镜像解析失败".to_string())?;
    let block = iso.block_size() as u64;
    let root_lba = iso.root().lba.get() as usize;
    let root_len = iso.root().data_length.get() as usize;
    let mut out: Vec<(String, u64, bool, u64)> = Vec::new();
    fn walk(
        iso: &mut iso9660_simple::ISO9660,
        lba: usize,
        len: usize,
        prefix: &str,
        out: &mut Vec<(String, u64, bool, u64)>,
        limits: &ArchiveLimits,
    ) -> Result<(), String> {
        let entries: Vec<_> = iso.read_directory_sized(lba, len).collect();
        for e in entries {
            let mut name = e.name.clone();
            if name == "." || name == ".." {
                continue;
            }
            if let Some(pos) = name.rfind(';')
                && name[pos + 1..].chars().all(|c| c.is_ascii_digit())
            {
                name.truncate(pos);
            }
            if name.is_empty() {
                continue;
            }
            let full = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if out.len() >= limits.max_entries {
                return Err(format!("条目数量超过安全上限（{}）", limits.max_entries));
            }
            if e.is_folder() {
                out.push((full.clone(), 0, true, e.lsb_position() as u64));
                walk(
                    iso,
                    e.lsb_position() as usize,
                    e.file_size() as usize,
                    &full,
                    out,
                    limits,
                )?;
            } else {
                out.push((full, e.file_size() as u64, false, e.lsb_position() as u64));
            }
        }
        Ok(())
    }
    walk(&mut iso, root_lba, root_len, "", &mut out, limits)?;
    Ok((block, out))
}

fn iso_read_entry(
    path: &Path,
    block: u64,
    lba: u64,
    size: u64,
    limit: u64,
) -> Result<Vec<u8>, String> {
    let mut file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
    let offset = lba
        .checked_mul(block)
        .ok_or_else(|| "ISO 偏移溢出".to_string())?;
    file.seek(io::SeekFrom::Start(offset))
        .map_err(|e| format!("读取失败：{e}"))?;
    let mut out = Vec::new();
    file.take(size.min(limit))
        .read_to_end(&mut out)
        .map_err(|e| format!("读取失败：{e}"))?;
    Ok(out)
}

pub fn list(path: &Path, password: Option<&str>) -> Result<ArchiveDoc, String> {
    let file_name = file_name_string(path);
    let fmt = detect_for_path(path)?;
    let limits = ArchiveLimits::load();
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
            let mut zip = open_zip_archive(path)?;
            if zip.len() > limits.max_entries {
                return Err(format!("条目数量超过安全上限（{}）", limits.max_entries));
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
                    compressed: if is_dir {
                        None
                    } else {
                        Some(f.compressed_size())
                    },
                    is_dir,
                });
            }
            let total_size = validate_limits(&entries, &limits)?;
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
            if metas.len() > limits.max_entries {
                return Err(format!("条目数量超过安全上限（{}）", limits.max_entries));
            }
            let entries = rar_entry_infos(&metas);
            let encrypted = metas.iter().any(|m| m.encrypted);
            let total_size = validate_limits(&entries, &limits)?;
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
            if archive.files.len() > limits.max_entries {
                return Err(format!("条目数量超过安全上限（{}）", limits.max_entries));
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
            let total_size = validate_limits(&entries, &limits)?;
            Ok(ArchiveDoc {
                format: fmt,
                entries,
                total_size,
                encrypted,
            })
        }
        Format::Ar => {
            let metas = ar_list(path)?;
            let entries: Vec<EntryInfo> = metas
                .iter()
                .enumerate()
                .map(|(i, m)| EntryInfo {
                    index: i,
                    name: m.name.clone(),
                    size: m.size,
                    compressed: None,
                    is_dir: false,
                })
                .collect();
            let total_size = validate_limits(&entries, &limits)?;
            Ok(ArchiveDoc {
                format: fmt,
                entries,
                total_size,
                encrypted: false,
            })
        }
        Format::Cpio | Format::Rpm => {
            let mut reader = open_cpio_reader(path, fmt)?;
            let entries = cpio_list_from_reader(&mut reader)?;
            let total_size = validate_limits(&entries, &limits)?;
            Ok(ArchiveDoc {
                format: fmt,
                entries,
                total_size,
                encrypted: false,
            })
        }
        Format::Cab => {
            let files = cab_files(path)?;
            let entries: Vec<EntryInfo> = files
                .iter()
                .enumerate()
                .map(|(i, (name, size))| EntryInfo {
                    index: i,
                    name: name.clone(),
                    size: *size as u64,
                    compressed: None,
                    is_dir: false,
                })
                .collect();
            let total_size = validate_limits(&entries, &limits)?;
            Ok(ArchiveDoc {
                format: fmt,
                entries,
                total_size,
                encrypted: false,
            })
        }
        Format::Iso => {
            let (_block, items) = iso_collect(path, &limits)?;
            let entries: Vec<EntryInfo> = items
                .iter()
                .enumerate()
                .map(|(i, (name, size, is_dir, _))| EntryInfo {
                    index: i,
                    name: name.clone(),
                    size: if *is_dir { 0 } else { *size },
                    compressed: None,
                    is_dir: *is_dir,
                })
                .collect();
            let total_size = validate_limits(&entries, &limits)?;
            Ok(ArchiveDoc {
                format: fmt,
                entries,
                total_size,
                encrypted: false,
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
                if shown >= limits.max_entries {
                    return Err(format!("条目数量超过安全上限（{}）", limits.max_entries));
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
            let total_size = validate_limits(&entries, &limits)?;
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
            let mut zip = open_zip_archive(path)?;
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
        Format::Ar => ar_read_entry(path, index, limit),
        Format::Cpio | Format::Rpm => {
            let mut reader = open_cpio_reader(path, fmt)?;
            cpio_read_entry(&mut reader, index, limit)
        }
        Format::Cab => cab_read_entry(path, index, limit),
        Format::Iso => {
            let limits = ArchiveLimits::load();
            let (block, items) = iso_collect(path, &limits)?;
            let Some((_, size, is_dir, lba)) = items.get(index) else {
                return Err("条目不存在".into());
            };
            if *is_dir {
                return Err("条目不是文件".into());
            }
            iso_read_entry(path, block, *lba, *size, limit)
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
    limits: &'a ArchiveLimits,
}

impl<'a> ExtractCtx<'a> {
    fn new(root: PathBuf, cancel: &'a AtomicBool, limits: &'a ArchiveLimits) -> Self {
        Self {
            root,
            seen: HashSet::new(),
            summary: ExtractSummary::default(),
            cancel,
            limits,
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
        if self.summary.files >= self.limits.max_entries {
            return Err(format!(
                "解压文件数量超过安全上限（{}）",
                self.limits.max_entries
            ));
        }
        if let Some(parent) = rel.parent() {
            ensure_safe_relative_dirs(&self.root, parent)?;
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
            entry_limit: u64,
            total_limit: u64,
            hit: bool,
        }
        impl io::Write for BoundedWriter<'_> {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                let room_entry = self.entry_limit.saturating_sub(self.written);
                let room_total = self
                    .total_limit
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
                entry_limit: self.limits.max_entry_bytes,
                total_limit: self.limits.max_total_bytes,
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

pub fn extract(path: &Path, dest: &Path) -> Result<ExtractSummary, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    extract_impl(path, dest, None, &cancel, None)
}

/// 只解压归档内指定条目（文件本身，或目录及其全部子项）。
pub fn extract_entry(path: &Path, dest: &Path, entry: &str) -> Result<ExtractSummary, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    extract_impl(path, dest, Some(entry), &cancel, None)
}

pub fn extract_entry_with_password(
    path: &Path,
    dest: &Path,
    entry: &str,
    password: Option<&str>,
) -> Result<ExtractSummary, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    extract_impl(path, dest, Some(entry), &cancel, password)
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

fn is_reparse_or_symlink(md: &fs::Metadata) -> bool {
    if md.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

/// 校验 root 下 rel 的每一级已存在目录都不是符号链接 / Junction / Reparse Point。
fn ensure_safe_relative_dirs(root: &Path, rel: &Path) -> Result<(), String> {
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        if comp == std::path::Component::CurDir {
            continue;
        }
        cur.push(comp);
        match fs::symlink_metadata(&cur) {
            Ok(md) => {
                if is_reparse_or_symlink(&md) || !md.is_dir() {
                    return Err(format!("拒绝写入重解析点或非目录路径：{}", rel.display()));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(format!("读取目标目录失败：{e}")),
        }
    }
    Ok(())
}

fn ensure_dest_not_reparse(dest: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dest) {
        Ok(md) if is_reparse_or_symlink(&md) => {
            Err("目标目录是符号链接或重解析点，拒绝写入".to_string())
        }
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// 预览辅助、包内检索、完整性校验、哈希清单与包间对比
// ---------------------------------------------------------------------------

fn with_entry_reader<T>(
    path: &Path,
    fmt: Format,
    index: usize,
    password: Option<&str>,
    cap: u64,
    f: impl FnOnce(&mut dyn Read) -> Result<T, String>,
) -> Result<T, String> {
    if fmt.is_single() {
        if index != 0 {
            return Err("条目不存在".into());
        }
        let mut reader = open_reader(path, fmt)?;
        let mut limited = (&mut *reader).take(cap);
        return f(&mut limited);
    }
    match fmt {
        Format::Zip => {
            let pwd = password.filter(|p| !p.is_empty());
            let mut zip = open_zip_archive(path)?;
            let raw = zip
                .by_index_raw(index)
                .map_err(|e| map_zip_err(e, pwd.is_some(), "读取条目失败"))?;
            if raw.is_symlink() {
                return Err("跳过符号链接条目".into());
            }
            let encrypted = raw.encrypted();
            drop(raw);
            let mut entry = if encrypted {
                let Some(p) = pwd else {
                    return Err(PW_NEEDED.into());
                };
                zip.by_index_decrypt(index, p.as_bytes())
                    .map_err(|e| map_zip_err(e, true, "读取条目失败"))?
            } else {
                zip.by_index(index)
                    .map_err(|e| map_zip_err(e, pwd.is_some(), "读取条目失败"))?
            };
            let mut limited = (&mut entry).take(cap);
            f(&mut limited)
        }
        Format::SevenZ => {
            let pwd = password.filter(|p| !p.is_empty());
            let pw = sevenz_rust2::Password::from(pwd.unwrap_or(""));
            let mut reader = sevenz_rust2::ArchiveReader::open(path, pw)
                .map_err(|e| map_sevenz_err(e, pwd.is_some(), "7Z 打开失败"))?;
            let mut result: Option<Result<T, String>> = None;
            let mut f = Some(f);
            let mut idx = 0usize;
            let scan = reader.for_each_entries_with_decision(|entry, data| {
                if idx == index {
                    let mut limited = (&mut *data).take(cap);
                    if let Some(func) = f.take() {
                        result = Some(func(&mut limited));
                    }
                    Ok(sevenz_rust2::EntryDecision::Stop)
                } else if idx > index {
                    Ok(sevenz_rust2::EntryDecision::Stop)
                } else {
                    idx += 1;
                    // 7Z 固体块需要顺序解码前面的条目；跳过前先按声明大小与 cap 双重封顶，防止炸弹拖垮预览。
                    if entry.size > cap {
                        return Err(sevenz_rust2::Error::Other(
                            format!("7Z 跳过的前置条目过大：{}", entry.name).into(),
                        ));
                    }
                    Ok(sevenz_rust2::EntryDecision::Continue)
                }
            });
            if let Some(res) = result {
                return res;
            }
            scan.map_err(|e| map_sevenz_err(e, pwd.is_some(), "7Z 读取失败"))?;
            Err("条目不存在".into())
        }
        Format::Rar => {
            let data = read_rar_capped(path, index, cap, password)?;
            let mut cursor = io::Cursor::new(data);
            f(&mut cursor)
        }
        _ => {
            let data = read_entry_capped(path, index, cap, password)?;
            let mut cursor = io::Cursor::new(data);
            f(&mut cursor)
        }
    }
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (n, m) = (p.len(), t.len());
    let mut dp = vec![false; m + 1];
    dp[0] = true;
    for i in 1..=n {
        let mut next = vec![false; m + 1];
        if p[i - 1] == '*' {
            next[0] = dp[0];
            for j in 1..=m {
                next[j] = dp[j] || next[j - 1];
            }
        } else {
            for j in 1..=m {
                next[j] = dp[j - 1] && (p[i - 1] == '?' || p[i - 1] == t[j - 1]);
            }
        }
        dp = next;
    }
    dp[m]
}

fn include_matches(pattern: Option<&str>, name: &str) -> bool {
    let Some(pat) = pattern.map(str::trim).filter(|p| !p.is_empty()) else {
        return true;
    };
    if pat.contains('*') || pat.contains('?') {
        glob_match(pat, name)
    } else {
        name.to_lowercase().contains(&pat.to_lowercase())
    }
}

fn looks_binary(name: &str, bytes: &[u8]) -> bool {
    if let Some(ext) = Path::new(name).extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "bmp"
                | "ico"
                | "pdf"
                | "mp3"
                | "mp4"
                | "mkv"
                | "avi"
                | "mov"
                | "zip"
                | "7z"
                | "rar"
                | "tar"
                | "gz"
                | "xz"
                | "zst"
                | "bz2"
                | "lz4"
                | "woff"
                | "woff2"
                | "ttf"
                | "otf"
                | "exe"
                | "dll"
                | "so"
                | "dylib"
                | "class"
                | "jar"
                | "pyc"
                | "bin"
        ) {
            return true;
        }
    }
    let probe = &bytes[..bytes.len().min(8192)];
    probe.contains(&0)
}

#[derive(Clone, Debug, Serialize)]
pub struct SearchHit {
    pub index: usize,
    pub name: String,
    pub line: usize,
    pub text: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct SearchReport {
    pub hits: Vec<SearchHit>,
    pub truncated: bool,
    pub scanned: usize,
}

pub fn grep_archive(
    path: &Path,
    query: &str,
    case_insensitive: bool,
    include: Option<&str>,
    password: Option<&str>,
) -> Result<SearchReport, String> {
    if query.is_empty() {
        return Err("搜索内容不能为空".into());
    }
    let fmt = detect_for_path(path)?;
    let limits = ArchiveLimits::load();
    let doc = list(path, password)?;
    let needle = if case_insensitive {
        query.to_lowercase()
    } else {
        query.to_string()
    };
    let mut report = SearchReport {
        hits: Vec::new(),
        truncated: false,
        scanned: 0,
    };
    for e in &doc.entries {
        if e.is_dir || !include_matches(include, &e.name) {
            continue;
        }
        if e.size > limits.grep_max_file_bytes {
            continue;
        }
        report.scanned += 1;
        let bytes = match with_entry_reader(
            path,
            fmt,
            e.index,
            password,
            limits.grep_max_file_bytes,
            |r| read_capped(r, limits.grep_max_file_bytes),
        ) {
            Ok(b) => b,
            Err(err) if is_password_error(&err) => return Err(err),
            Err(_) => continue,
        };
        if looks_binary(&e.name, &bytes) {
            continue;
        }
        let text = crate::encoding::decode_text(&bytes);
        for (line_idx, line) in text.lines().enumerate() {
            let matched = if case_insensitive {
                line.to_lowercase().contains(&needle)
            } else {
                line.contains(&needle)
            };
            if matched {
                if report.hits.len() >= limits.grep_max_matches {
                    report.truncated = true;
                    return Ok(report);
                }
                let shown: String = line.chars().take(400).collect();
                report.hits.push(SearchHit {
                    index: e.index,
                    name: e.name.clone(),
                    line: line_idx + 1,
                    text: shown,
                });
            }
        }
    }
    Ok(report)
}

#[derive(Clone, Debug, Serialize)]
pub struct HashRow {
    pub index: usize,
    pub name: String,
    pub size: u64,
    pub digest: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct HashReport {
    pub algorithm: String,
    pub rows: Vec<HashRow>,
}

fn digest_reader(algo: &str, reader: &mut dyn Read) -> Result<(String, u64), String> {
    let mut buf = [0u8; 64 * 1024];
    match algo {
        "crc32" => {
            let mut h = Crc32Hasher::new();
            let mut total = 0u64;
            loop {
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| format!("读取失败：{e}"))?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
                total += n as u64;
            }
            Ok((format!("{:08x}", h.finalize()), total))
        }
        "sha1" => {
            let mut h = Sha1::new();
            let mut total = 0u64;
            loop {
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| format!("读取失败：{e}"))?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
                total += n as u64;
            }
            Ok((
                h.finalize().iter().map(|b| format!("{b:02x}")).collect(),
                total,
            ))
        }
        _ => {
            let mut h = Sha256::new();
            let mut total = 0u64;
            loop {
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| format!("读取失败：{e}"))?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
                total += n as u64;
            }
            Ok((
                h.finalize().iter().map(|b| format!("{b:02x}")).collect(),
                total,
            ))
        }
    }
}

pub fn hash_archive(
    path: &Path,
    algorithm: &str,
    password: Option<&str>,
) -> Result<HashReport, String> {
    let algo = match algorithm.to_ascii_lowercase().as_str() {
        "crc32" | "crc" => "crc32",
        "sha1" => "sha1",
        "" | "sha256" | "sha-256" => "sha256",
        other => return Err(format!("不支持的哈希算法：{other}")),
    };
    let fmt = detect_for_path(path)?;
    let limits = ArchiveLimits::load();
    let doc = list(path, password)?;
    let mut rows = Vec::new();
    for e in &doc.entries {
        if e.is_dir {
            continue;
        }
        let (digest, size) =
            with_entry_reader(path, fmt, e.index, password, limits.max_entry_bytes, |r| {
                digest_reader(algo, r)
            })?;
        rows.push(HashRow {
            index: e.index,
            name: e.name.clone(),
            size,
            digest,
        });
    }
    Ok(HashReport {
        algorithm: algo.to_string(),
        rows,
    })
}

#[derive(Clone, Debug, Serialize)]
pub struct TestReport {
    pub ok: bool,
    pub files: usize,
    pub bytes: u64,
    pub errors: Vec<String>,
}

pub fn test_archive(path: &Path, password: Option<&str>) -> Result<TestReport, String> {
    let fmt = detect_for_path(path)?;
    let limits = ArchiveLimits::load();
    let doc = list(path, password)?;
    let mut report = TestReport {
        ok: true,
        files: 0,
        bytes: 0,
        errors: Vec::new(),
    };
    for e in &doc.entries {
        if e.is_dir {
            continue;
        }
        let result = with_entry_reader(path, fmt, e.index, password, limits.max_entry_bytes, |r| {
            let mut buf = [0u8; 64 * 1024];
            let mut total = 0u64;
            loop {
                let n = r.read(&mut buf).map_err(|e| format!("读取失败：{e}"))?;
                if n == 0 {
                    break;
                }
                total += n as u64;
            }
            Ok(total)
        });
        match result {
            Ok(bytes) => {
                report.files += 1;
                report.bytes += bytes;
                if e.size > 0 && bytes != e.size {
                    report.ok = false;
                    report.errors.push(format!(
                        "{}: 大小不一致（期望 {}，实际 {}）",
                        e.name, e.size, bytes
                    ));
                }
            }
            Err(err) => {
                report.ok = false;
                report.errors.push(format!("{}: {err}", e.name));
            }
        }
    }
    Ok(report)
}

#[derive(Clone, Debug, Serialize)]
pub struct DiffEntry {
    pub name: String,
    pub status: String,
    pub old_size: Option<u64>,
    pub new_size: Option<u64>,
    pub patch: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiffReport {
    pub left: String,
    pub right: String,
    pub entries: Vec<DiffEntry>,
}

fn unified_patch(name: &str, old: &str, new: &str) -> String {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let cap = 4000usize;
    let mut out = format!(
        "--- a/{name}\n+++ b/{name}\n@@ -1,{} +1,{} @@\n",
        old_lines.len(),
        new_lines.len()
    );
    for line in old_lines.iter().take(cap) {
        out.push('-');
        out.push_str(line);
        out.push('\n');
    }
    for line in new_lines.iter().take(cap) {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    if old_lines.len() > cap || new_lines.len() > cap {
        out.push_str("... 内容过长，已截断\n");
    }
    out
}

fn entry_digest(
    path: &Path,
    fmt: Format,
    index: usize,
    password: Option<&str>,
    max_entry_bytes: u64,
) -> Result<(u64, String), String> {
    let (digest, size) = with_entry_reader(path, fmt, index, password, max_entry_bytes, |r| {
        digest_reader("sha256", r)
    })?;
    Ok((size, digest))
}

pub fn diff_archives(
    left: &Path,
    right: &Path,
    password: Option<&str>,
) -> Result<DiffReport, String> {
    let lfmt = detect_for_path(left)?;
    let rfmt = detect_for_path(right)?;
    let left_doc = list(left, password)?;
    let right_doc = list(right, password)?;
    let lmap: HashMap<String, &EntryInfo> = left_doc
        .entries
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| (e.name.clone(), e))
        .collect();
    let rmap: HashMap<String, &EntryInfo> = right_doc
        .entries
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| (e.name.clone(), e))
        .collect();
    let mut names: Vec<String> = lmap.keys().chain(rmap.keys()).cloned().collect();
    names.sort();
    names.dedup();
    let mut entries = Vec::new();
    let limits = ArchiveLimits::load();
    for name in names {
        match (lmap.get(&name), rmap.get(&name)) {
            (Some(l), None) => entries.push(DiffEntry {
                name: name.clone(),
                status: "removed".into(),
                old_size: Some(l.size),
                new_size: None,
                patch: None,
            }),
            (None, Some(r)) => entries.push(DiffEntry {
                name: name.clone(),
                status: "added".into(),
                old_size: None,
                new_size: Some(r.size),
                patch: None,
            }),
            (Some(l), Some(r)) => {
                let (lsize, lhash) =
                    entry_digest(left, lfmt, l.index, password, limits.max_entry_bytes)?;
                let (rsize, rhash) =
                    entry_digest(right, rfmt, r.index, password, limits.max_entry_bytes)?;
                if lsize == rsize && lhash == rhash {
                    continue;
                }
                let mut patch = None;
                if l.size <= limits.grep_max_file_bytes && r.size <= limits.grep_max_file_bytes {
                    let lb = with_entry_reader(
                        left,
                        lfmt,
                        l.index,
                        password,
                        limits.grep_max_file_bytes,
                        |rd| read_capped(rd, limits.grep_max_file_bytes),
                    )?;
                    let rb = with_entry_reader(
                        right,
                        rfmt,
                        r.index,
                        password,
                        limits.grep_max_file_bytes,
                        |rd| read_capped(rd, limits.grep_max_file_bytes),
                    )?;
                    if !looks_binary(&name, &lb) && !looks_binary(&name, &rb) {
                        patch = Some(unified_patch(
                            &name,
                            &crate::encoding::decode_text(&lb),
                            &crate::encoding::decode_text(&rb),
                        ));
                    }
                }
                entries.push(DiffEntry {
                    name,
                    status: "modified".into(),
                    old_size: Some(l.size),
                    new_size: Some(r.size),
                    patch,
                });
            }
            (None, None) => {}
        }
    }
    Ok(DiffReport {
        left: left.display().to_string(),
        right: right.display().to_string(),
        entries,
    })
}

// ---------------------------------------------------------------------------
// 分卷读取、归档内增删改、格式转换、ZIP 并行创建
// ---------------------------------------------------------------------------

trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

struct MultiVolumeReader {
    files: Vec<(File, u64)>,
    starts: Vec<u64>,
    total: u64,
    pos: u64,
}

impl MultiVolumeReader {
    fn open(paths: &[PathBuf]) -> Result<Self, String> {
        let mut files = Vec::new();
        let mut starts = Vec::new();
        let mut total = 0u64;
        for p in paths {
            let f = File::open(p).map_err(|e| format!("打开分卷失败 {}：{e}", p.display()))?;
            let len = f
                .metadata()
                .map_err(|e| format!("读取分卷信息失败：{e}"))?
                .len();
            starts.push(total);
            files.push((f, len));
            total += len;
        }
        if files.is_empty() {
            return Err("未找到分卷文件".into());
        }
        Ok(Self {
            files,
            starts,
            total,
            pos: 0,
        })
    }
    fn locate(&self, pos: u64) -> Option<(usize, u64)> {
        if self.files.is_empty() || pos >= self.total {
            return None;
        }
        let idx = match self.starts.binary_search(&pos) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        Some((idx, pos - self.starts[idx]))
    }
}

impl Read for MultiVolumeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.total {
            return Ok(0);
        }
        let Some((idx, offset)) = self.locate(self.pos) else {
            return Ok(0);
        };
        let (file, len) = &mut self.files[idx];
        file.seek(io::SeekFrom::Start(offset))?;
        let want = (*len - offset).min(buf.len() as u64) as usize;
        let n = file.read(&mut buf[..want])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for MultiVolumeReader {
    fn seek(&mut self, from: io::SeekFrom) -> io::Result<u64> {
        let next = match from {
            io::SeekFrom::Start(v) => v as i128,
            io::SeekFrom::End(v) => self.total as i128 + v as i128,
            io::SeekFrom::Current(v) => self.pos as i128 + v as i128,
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before start",
            ));
        }
        self.pos = (next as u64).min(self.total);
        Ok(self.pos)
    }
}

fn zip_volume_paths(path: &Path) -> Vec<PathBuf> {
    let name = file_name_string(path);
    let lower = name.to_ascii_lowercase();
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    if lower.ends_with(".zip.001") {
        let base = &name[..name.len() - 4];
        let mut out = Vec::new();
        for i in 1..=9999u32 {
            let cand = dir.join(format!("{base}.{i:03}"));
            if !cand.exists() {
                break;
            }
            out.push(cand);
        }
        return out;
    }
    if let Some(dot) = lower.rfind(".z")
        && lower[dot + 2..].chars().all(|c| c.is_ascii_digit())
    {
        let base = &name[..dot];
        let mut out = Vec::new();
        for i in 1..=999u32 {
            let cand = dir.join(format!("{base}.z{i:02}"));
            if !cand.exists() {
                break;
            }
            out.push(cand);
        }
        let last = dir.join(format!("{base}.zip"));
        if last.exists() {
            out.push(last);
        }
        if !out.is_empty() {
            return out;
        }
    }
    if lower.ends_with(".zip") {
        let base = &name[..name.len() - 4];
        let first = dir.join(format!("{base}.z01"));
        if first.exists() {
            let mut out = Vec::new();
            for i in 1..=999u32 {
                let cand = dir.join(format!("{base}.z{i:02}"));
                if !cand.exists() {
                    break;
                }
                out.push(cand);
            }
            out.push(path.to_path_buf());
            return out;
        }
    }
    vec![path.to_path_buf()]
}

fn open_zip_source(path: &Path) -> Result<Box<dyn ReadSeek>, String> {
    let volumes = zip_volume_paths(path);
    if volumes.len() <= 1 {
        let f = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
        Ok(Box::new(f))
    } else {
        Ok(Box::new(MultiVolumeReader::open(&volumes)?))
    }
}

fn open_zip_archive(path: &Path) -> Result<zip::ZipArchive<Box<dyn ReadSeek>>, String> {
    let reader = open_zip_source(path)?;
    zip::ZipArchive::new(reader).map_err(|e| format!("ZIP 解析失败：{e}"))
}

fn temp_sibling(path: &Path, tag: &str) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    path.with_file_name(format!(
        ".{name}.omall_{tag}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ))
}

fn zip_add_entries(
    path: &Path,
    sources: &[PathBuf],
    password: Option<&str>,
) -> Result<CreateSummary, String> {
    let pwd = password.filter(|p| !p.is_empty());
    let tmp = temp_sibling(path, "add");
    let mut src_zip = open_zip_archive(path)?;
    let out_file = File::create(&tmp).map_err(|e| format!("创建临时文件失败：{e}"))?;
    let mut writer = zip::ZipWriter::new(out_file);
    for i in 0..src_zip.len() {
        let f = src_zip
            .by_index_raw(i)
            .map_err(|e| format!("读取原条目失败：{e}"))?;
        writer
            .raw_copy_file(f)
            .map_err(|e| format!("复制原条目失败：{e}"))?;
    }
    drop(src_zip);
    let base_opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(6))
        .large_file(true);
    let dir_opts = zip::write::SimpleFileOptions::default();
    let mut items = Vec::new();
    for src in sources {
        collect_files(src, "", &mut items, path)?;
    }
    let mut files = 0usize;
    let mut bytes = 0u64;
    for (name, src, is_dir) in items {
        if is_dir {
            writer
                .add_directory(format!("{name}/"), dir_opts)
                .map_err(|e| format!("写入目录失败：{e}"))?;
        } else {
            let opts = match pwd {
                Some(p) => base_opts.with_aes_encryption(zip::AesMode::Aes256, p),
                None => base_opts,
            };
            writer
                .start_file(name, opts)
                .map_err(|e| format!("写入条目失败：{e}"))?;
            let mut f = File::open(&src).map_err(|e| format!("读取文件失败：{e}"))?;
            let n = io::copy(&mut f, &mut writer).map_err(|e| format!("写入数据失败：{e}"))?;
            files += 1;
            bytes += n;
        }
    }
    writer
        .finish()
        .map_err(|e| format!("完成压缩包失败：{e}"))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("替换压缩包失败：{e}")
    })?;
    Ok(CreateSummary { files, bytes })
}

fn zip_remove_entries(path: &Path, entries: &[String]) -> Result<usize, String> {
    let tmp = temp_sibling(path, "rm");
    let mut src_zip = open_zip_archive(path)?;
    let out_file = File::create(&tmp).map_err(|e| format!("创建临时文件失败：{e}"))?;
    let mut writer = zip::ZipWriter::new(out_file);
    let mut removed = 0usize;
    for i in 0..src_zip.len() {
        let f = src_zip
            .by_index_raw(i)
            .map_err(|e| format!("读取原条目失败：{e}"))?;
        let name = crate::encoding::decode_filename(f.name_raw());
        let key = name.trim_end_matches('/');
        let hit = entries.iter().any(|e| {
            let e = e.replace('\\', "/");
            let e = e.trim_end_matches('/');
            key == e || key.starts_with(&format!("{e}/"))
        });
        if hit {
            removed += 1;
        } else {
            writer
                .raw_copy_file(f)
                .map_err(|e| format!("复制原条目失败：{e}"))?;
        }
    }
    writer
        .finish()
        .map_err(|e| format!("完成压缩包失败：{e}"))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("替换压缩包失败：{e}")
    })?;
    Ok(removed)
}

fn zip_rename_entry(path: &Path, from: &str, to: &str) -> Result<usize, String> {
    let tmp = temp_sibling(path, "mv");
    let mut src_zip = open_zip_archive(path)?;
    let out_file = File::create(&tmp).map_err(|e| format!("创建临时文件失败：{e}"))?;
    let mut writer = zip::ZipWriter::new(out_file);
    let from_n = from.replace('\\', "/");
    let from_n = from_n.trim_end_matches('/');
    let to_n = to.replace('\\', "/");
    let to_n = to_n.trim_end_matches('/');
    let mut changed = 0usize;
    for i in 0..src_zip.len() {
        let f = src_zip
            .by_index_raw(i)
            .map_err(|e| format!("读取原条目失败：{e}"))?;
        let raw = crate::encoding::decode_filename(f.name_raw());
        let is_dir = raw.ends_with('/');
        let clean = raw.trim_end_matches('/');
        let new_name = if clean == from_n {
            Some(if is_dir {
                format!("{to_n}/")
            } else {
                to_n.to_string()
            })
        } else {
            clean.strip_prefix(&format!("{from_n}/")).map(|rest| {
                if is_dir {
                    format!("{to_n}/{rest}/")
                } else {
                    format!("{to_n}/{rest}")
                }
            })
        };
        if let Some(new_name) = new_name {
            changed += 1;
            writer
                .raw_copy_file_rename(f, new_name)
                .map_err(|e| format!("重命名条目失败：{e}"))?;
        } else {
            writer
                .raw_copy_file(f)
                .map_err(|e| format!("复制原条目失败：{e}"))?;
        }
    }
    if changed == 0 {
        let _ = fs::remove_file(&tmp);
        return Err(format!("未找到条目：{from}"));
    }
    writer
        .finish()
        .map_err(|e| format!("完成压缩包失败：{e}"))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("替换压缩包失败：{e}")
    })?;
    Ok(changed)
}

/// 往归档追加文件/文件夹：ZIP 走原始压缩流复制，其余格式暂存重建。
pub fn add_to_archive(
    path: &Path,
    sources: &[PathBuf],
    password: Option<&str>,
) -> Result<CreateSummary, String> {
    let fmt = detect_for_path(path)?;
    if fmt == Format::Zip {
        return zip_add_entries(path, sources, password);
    }
    if password.is_some_and(|p| !p.is_empty()) {
        return Err("仅 ZIP 支持在已有压缩包上直接修改".into());
    }
    let temp_src = std::env::temp_dir().join(format!(
        "omall_archive_add_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&temp_src).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let res = (|| -> Result<CreateSummary, String> {
        extract_impl(
            path,
            &temp_src,
            None,
            &Arc::new(AtomicBool::new(false)),
            None,
        )?;
        let mut copied = Vec::new();
        for src in sources {
            let name = src
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .ok_or_else(|| "无效文件名".to_string())?;
            let dst = temp_src.join(&name);
            if src.is_dir() {
                copy_dir_recursive(src, &dst)?;
            } else {
                fs::copy(src, &dst).map_err(|e| format!("复制文件失败：{e}"))?;
            }
            copied.push((name, src, src.is_dir()));
        }
        let tmp_out = temp_sibling(path, "add");
        let staged =
            tmp_out.with_extension(path.extension().and_then(|e| e.to_str()).unwrap_or("zip"));
        let roots: Vec<PathBuf> = fs::read_dir(&temp_src)
            .map_err(|e| format!("读取临时目录失败：{e}"))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        let sum = create_archive(&staged, &roots, None)?;
        fs::rename(&staged, path).map_err(|e| format!("替换压缩包失败：{e}"))?;
        Ok(sum)
    })();
    let _ = fs::remove_dir_all(&temp_src);
    res
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("创建目录失败：{e}"))?;
    for entry in fs::read_dir(src).map_err(|e| format!("读取目录失败：{e}"))? {
        let entry = entry.map_err(|e| format!("读取目录失败：{e}"))?;
        let ft = entry
            .file_type()
            .map_err(|e| format!("读取类型失败：{e}"))?;
        if ft.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target).map_err(|e| format!("复制失败：{e}"))?;
        }
    }
    Ok(())
}

/// 从归档移除指定条目（目录会连同其下内容移除）。
pub fn remove_from_archive(path: &Path, entries: &[String]) -> Result<usize, String> {
    if entries.is_empty() {
        return Err("未指定要移除的条目".into());
    }
    let fmt = detect_for_path(path)?;
    if fmt == Format::Zip {
        return zip_remove_entries(path, entries);
    }
    let temp = std::env::temp_dir().join(format!(
        "omall_archive_rm_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&temp).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let res = (|| -> Result<usize, String> {
        extract_impl(path, &temp, None, &Arc::new(AtomicBool::new(false)), None)?;
        let mut removed = 0usize;
        for e in entries {
            let rel = safe_rel_path(e)?;
            let target = temp.join(&rel);
            if target.is_dir() {
                fs::remove_dir_all(&target).map_err(|err| format!("删除失败：{err}"))?;
                removed += 1;
            } else if target.exists() {
                fs::remove_file(&target).map_err(|err| format!("删除失败：{err}"))?;
                removed += 1;
            }
        }
        let tmp_out = temp_sibling(path, "rm");
        let staged =
            tmp_out.with_extension(path.extension().and_then(|e| e.to_str()).unwrap_or("zip"));
        let roots: Vec<PathBuf> = fs::read_dir(&temp)
            .map_err(|e| format!("读取临时目录失败：{e}"))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        if !roots.is_empty() {
            create_archive(&staged, &roots, None)?;
            fs::rename(&staged, path).map_err(|e| format!("替换压缩包失败：{e}"))?;
        }
        Ok(removed)
    })();
    let _ = fs::remove_dir_all(&temp);
    res
}

/// 重命名/移动归档内条目；目录重命名会同步更新其子路径。
pub fn rename_in_archive(path: &Path, from: &str, to: &str) -> Result<usize, String> {
    let fmt = detect_for_path(path)?;
    if fmt == Format::Zip {
        return zip_rename_entry(path, from, to);
    }
    let temp = std::env::temp_dir().join(format!(
        "omall_archive_mv_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&temp).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let res = (|| -> Result<usize, String> {
        extract_impl(path, &temp, None, &Arc::new(AtomicBool::new(false)), None)?;
        let from_rel = safe_rel_path(from)?;
        let to_rel = safe_rel_path(to)?;
        let src = temp.join(&from_rel);
        let dst = temp.join(&to_rel);
        if !src.exists() {
            return Err(format!("未找到条目：{from}"));
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
        }
        fs::rename(&src, &dst).map_err(|e| format!("重命名失败：{e}"))?;
        let tmp_out = temp_sibling(path, "mv");
        let staged =
            tmp_out.with_extension(path.extension().and_then(|e| e.to_str()).unwrap_or("zip"));
        let roots: Vec<PathBuf> = fs::read_dir(&temp)
            .map_err(|e| format!("读取临时目录失败：{e}"))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        create_archive(&staged, &roots, None)?;
        fs::rename(&staged, path).map_err(|e| format!("替换压缩包失败：{e}"))?;
        Ok(1)
    })();
    let _ = fs::remove_dir_all(&temp);
    res
}

/// 将压缩包转换为另一种格式（通过临时目录安全中转）。
pub fn convert_archive(
    src: &Path,
    out: &Path,
    password: Option<&str>,
) -> Result<CreateSummary, String> {
    let fmt = detect_for_path(out)?;
    if password.is_some_and(|p| !p.is_empty()) && !matches!(fmt, Format::Zip | Format::Rar) {
        return Err("输出格式仅 ZIP 与 RAR 支持设置密码".into());
    }
    let temp = std::env::temp_dir().join(format!(
        "omall_archive_conv_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&temp).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let res = (|| -> Result<CreateSummary, String> {
        extract_impl(src, &temp, None, &Arc::new(AtomicBool::new(false)), None)?;
        let roots: Vec<PathBuf> = fs::read_dir(&temp)
            .map_err(|e| format!("读取临时目录失败：{e}"))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        create_archive(out, &roots, password)
    })();
    let _ = fs::remove_dir_all(&temp);
    res
}

/// ZIP 多文件并行创建：各线程先写独立临时 ZIP 压缩条目，再按顺序复制原始压缩流合并。
pub fn create_zip_parallel(
    zip_path: &Path,
    sources: &[PathBuf],
    password: Option<&str>,
) -> Result<CreateSummary, String> {
    if password.is_some_and(|p| !p.is_empty()) {
        return create_zip(zip_path, sources, password);
    }
    let limits = ArchiveLimits::load();
    let workers = limits.worker_threads();
    let mut items: Vec<(String, PathBuf, bool)> = Vec::new();
    for src in sources {
        collect_files(src, "", &mut items, zip_path)?;
    }
    let mut seen = HashSet::new();
    for (name, _, _) in &items {
        if !seen.insert(name.to_lowercase()) {
            return Err(format!("存在重复的条目名：{name}"));
        }
    }
    let files: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, (_, _, is_dir))| !*is_dir)
        .map(|(i, _)| i)
        .collect();
    if workers <= 1 || files.len() < 2 {
        return create_zip(zip_path, sources, password);
    }
    let parts = workers.min(files.len());
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); parts];
    let mut sizes: Vec<u64> = vec![0; parts];
    for idx in items.iter().enumerate() {
        if idx.1.2 {
            buckets[0].push(idx.0);
        }
    }
    for idx in files {
        let size = fs::metadata(&items[idx].1).map(|m| m.len()).unwrap_or(0);
        let (b, _) = sizes
            .iter()
            .enumerate()
            .min_by_key(|(_, s)| **s)
            .unwrap_or((0, &0));
        buckets[b].push(idx);
        sizes[b] += size;
    }
    let part_paths: Vec<PathBuf> = (0..parts)
        .map(|i| temp_sibling(zip_path, &format!("part{i}")))
        .collect();
    let first_error: Mutex<Option<String>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for (part_path, bucket) in part_paths.iter().zip(buckets.iter()) {
            let items_ref = &items;
            let first_error = &first_error;
            scope.spawn(move || {
                let result = (|| -> Result<(), String> {
                    let f =
                        File::create(part_path).map_err(|e| format!("创建临时分片失败：{e}"))?;
                    let mut zw = zip::ZipWriter::new(f);
                    let base_opts = zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated)
                        .compression_level(Some(6))
                        .large_file(true);
                    let dir_opts = zip::write::SimpleFileOptions::default();
                    for &idx in bucket {
                        let (name, path, is_dir) = &items_ref[idx];
                        if *is_dir {
                            zw.add_directory(format!("{name}/"), dir_opts)
                                .map_err(|e| format!("写入目录失败：{e}"))?;
                        } else {
                            zw.start_file(name.clone(), base_opts)
                                .map_err(|e| format!("写入条目失败：{e}"))?;
                            let mut src =
                                File::open(path).map_err(|e| format!("读取文件失败：{e}"))?;
                            io::copy(&mut src, &mut zw)
                                .map_err(|e| format!("写入数据失败：{e}"))?;
                        }
                    }
                    zw.finish().map_err(|e| format!("完成分片失败：{e}"))?;
                    Ok(())
                })();
                if let Err(e) = result {
                    let mut slot = first_error.lock().unwrap();
                    if slot.is_none() {
                        *slot = Some(e);
                    }
                }
            });
        }
    });
    if let Some(err) = first_error.into_inner().unwrap() {
        for p in &part_paths {
            let _ = fs::remove_file(p);
        }
        return Err(err);
    }
    let out_file = File::create(zip_path).map_err(|e| format!("创建压缩包失败：{e}"))?;
    let mut writer = zip::ZipWriter::new(out_file);
    let mut total_bytes = 0u64;
    let mut total_files = 0usize;
    let merge = (|| -> Result<(), String> {
        for part in &part_paths {
            let pf = File::open(part).map_err(|e| format!("打开分片失败：{e}"))?;
            let mut part_zip =
                zip::ZipArchive::new(pf).map_err(|e| format!("读取分片失败：{e}"))?;
            for i in 0..part_zip.len() {
                let f = part_zip
                    .by_index_raw(i)
                    .map_err(|e| format!("读取分片条目失败：{e}"))?;
                if !f.is_dir() {
                    total_files += 1;
                    total_bytes += f.size();
                }
                writer
                    .raw_copy_file(f)
                    .map_err(|e| format!("合并压缩包失败：{e}"))?;
            }
        }
        writer
            .finish()
            .map_err(|e| format!("完成压缩包失败：{e}"))?;
        Ok(())
    })();
    for p in &part_paths {
        let _ = fs::remove_file(p);
    }
    merge?;
    Ok(CreateSummary {
        files: total_files,
        bytes: total_bytes,
    })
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
        if let Some(parent) = rel.parent() {
            ensure_safe_relative_dirs(dest, parent)?;
        }
        let target = dest.join(rel);
        if let Ok(md) = fs::symlink_metadata(&target)
            && (is_reparse_or_symlink(&md) || !md.is_dir())
        {
            return Err(format!(
                "目标已存在同名文件或链接，拒绝覆盖：{}",
                rel.display()
            ));
        }
    }
    for (rel, _) in &files {
        if let Some(parent) = rel.parent() {
            ensure_safe_relative_dirs(dest, parent)?;
        }
        if fs::symlink_metadata(dest.join(rel)).is_ok() {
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

fn extract_zip_parallel(
    path: &Path,
    pwd: Option<&str>,
    plan: &[(usize, PathBuf, bool, bool)],
    root: &Path,
    limits: &ArchiveLimits,
    cancel: &Arc<AtomicBool>,
) -> Result<(usize, u64), String> {
    struct Bounded<'a> {
        file: &'a mut File,
        written: u64,
        entry_limit: u64,
        total_limit: u64,
        total_shared: &'a AtomicU64,
        hit: bool,
    }
    impl io::Write for Bounded<'_> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let room_entry = self.entry_limit.saturating_sub(self.written);
            let want = room_entry.min(buf.len() as u64);
            if want == 0 {
                self.hit = true;
                return Err(io::Error::new(io::ErrorKind::WriteZero, "limit"));
            }
            // 原子预占总限额额度，避免多线程同时写入时合计超过 max_total_bytes。
            let reserved = loop {
                let cur = self.total_shared.load(Ordering::Acquire);
                let avail = self.total_limit.saturating_sub(cur);
                if avail == 0 {
                    self.hit = true;
                    return Err(io::Error::new(io::ErrorKind::WriteZero, "limit"));
                }
                let take = want.min(avail);
                if self
                    .total_shared
                    .compare_exchange_weak(cur, cur + take, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    break take;
                }
            };
            let take = reserved as usize;
            if let Err(e) = self.file.write_all(&buf[..take]) {
                self.total_shared.fetch_sub(reserved, Ordering::AcqRel);
                return Err(e);
            }
            self.written += reserved;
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

    let workers = limits.worker_threads().min(plan.len().max(1));
    let next = AtomicUsize::new(0);
    let files = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let shared_total = AtomicU64::new(0);
    let aborted = AtomicBool::new(false);
    let first_error: Mutex<Option<String>> = Mutex::new(None);
    let pwd = pwd.map(str::to_string);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            let next = &next;
            let files = &files;
            let bytes = &bytes;
            let shared_total = &shared_total;
            let aborted = &aborted;
            let first_error = &first_error;
            let pwd = pwd.as_deref();
            scope.spawn(move || {
                let archive = File::open(path).ok().map(zip::ZipArchive::new);
                let mut archive = match archive {
                    Some(Ok(a)) => a,
                    Some(Err(e)) => {
                        aborted.store(true, Ordering::Relaxed);
                        *first_error.lock().unwrap() = Some(format!("ZIP 解析失败：{e}"));
                        return;
                    }
                    None => {
                        aborted.store(true, Ordering::Relaxed);
                        *first_error.lock().unwrap() = Some("打开失败".into());
                        return;
                    }
                };
                loop {
                    if aborted.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let pos = next.fetch_add(1, Ordering::Relaxed);
                    let Some((index, rel, is_dir, encrypted)) = plan.get(pos).cloned() else {
                        return;
                    };
                    let result: Result<u64, String> = (|| {
                        if is_dir {
                            ensure_safe_relative_dirs(root, &rel)?;
                            fs::create_dir_all(root.join(&rel))
                                .map_err(|e| format!("创建目录失败：{e}"))?;
                            return Ok(0);
                        }
                        let mut reader = if encrypted {
                            let Some(p) = pwd else {
                                return Err(PW_NEEDED.into());
                            };
                            archive
                                .by_index_decrypt(index, p.as_bytes())
                                .map_err(|e| map_zip_err(e, true, "读取条目失败"))?
                        } else {
                            archive
                                .by_index(index)
                                .map_err(|e| map_zip_err(e, pwd.is_some(), "读取条目失败"))?
                        };
                        if let Some(parent) = rel.parent() {
                            ensure_safe_relative_dirs(root, parent)?;
                        }
                        let full = root.join(&rel);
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
                        let written = {
                            let mut out = Bounded {
                                file: &mut file,
                                written: 0,
                                entry_limit: limits.max_entry_bytes,
                                total_limit: limits.max_total_bytes,
                                total_shared: shared_total,
                                hit: false,
                            };
                            let mut buf = [0u8; 64 * 1024];
                            loop {
                                if aborted.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed)
                                {
                                    return Err("已取消".into());
                                }
                                let n = reader
                                    .read(&mut buf)
                                    .map_err(|e| format!("解压数据读取失败：{e}"))?;
                                if n == 0 {
                                    break;
                                }
                                if let Err(e) = out.write_all(&buf[..n]) {
                                    if out.hit {
                                        return Err("超过解压大小安全上限（疑似压缩炸弹）".into());
                                    }
                                    return Err(format!("写入失败：{e}"));
                                }
                            }
                            out.written
                        };
                        bytes.fetch_add(written, Ordering::Relaxed);
                        files.fetch_add(1, Ordering::Relaxed);
                        Ok(written)
                    })();
                    if let Err(e) = result {
                        if e != "已取消" || !cancel.load(Ordering::Relaxed) {
                            aborted.store(true, Ordering::Relaxed);
                            let mut slot = first_error.lock().unwrap();
                            if slot.is_none() {
                                *slot = Some(e);
                            }
                        }
                        return;
                    }
                }
            });
        }
    });

    ensure_not_cancelled(cancel)?;
    if let Some(err) = first_error.into_inner().unwrap() {
        return Err(err);
    }
    Ok((files.load(Ordering::Relaxed), bytes.load(Ordering::Relaxed)))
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
    ensure_dest_not_reparse(dest)?;
    let limits = ArchiveLimits::load();
    let staging = create_staging_dir(dest)?;
    let result = extract_into(path, fmt, &staging, only, cancel, password, &limits);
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
    limits: &ArchiveLimits,
) -> Result<ExtractSummary, String> {
    ensure_not_cancelled(cancel)?;
    let mut ctx = ExtractCtx::new(root.to_path_buf(), cancel, limits);

    match fmt {
        Format::Gz | Format::Xz | Format::Zst | Format::Bz2 | Format::Lz4 => {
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
            let mut zip = open_zip_archive(path)?;
            if zip.len() > limits.max_entries {
                return Err(format!("条目数量超过安全上限（{}）", limits.max_entries));
            }
            let mut metas = Vec::with_capacity(zip.len());
            for i in 0..zip.len() {
                let f = zip
                    .by_index_raw(i)
                    .map_err(|e| format!("读取条目失败：{e}"))?;
                let name = crate::encoding::decode_filename(f.name_raw());
                metas.push(EntryInfo {
                    index: i,
                    name,
                    size: if f.is_dir() { 0 } else { f.size() },
                    compressed: if f.is_dir() {
                        None
                    } else {
                        Some(f.compressed_size())
                    },
                    is_dir: f.is_dir(),
                });
            }
            validate_limits(&metas, limits)?;
            let mut plan: Vec<(usize, PathBuf, bool, bool)> = Vec::new();
            for meta in &metas {
                if !in_selection(&meta.name, only) {
                    continue;
                }
                let f = zip
                    .by_index_raw(meta.index)
                    .map_err(|e| format!("读取条目失败：{e}"))?;
                if f.is_symlink() {
                    ctx.summary.skipped += 1;
                    continue;
                }
                let encrypted = f.encrypted();
                let rel = ctx.plan_rel(&meta.name)?;
                plan.push((meta.index, rel, meta.is_dir, encrypted));
            }
            let file_jobs = plan.iter().filter(|(_, _, is_dir, _)| !*is_dir).count();
            if file_jobs >= 2 && limits.worker_threads() > 1 {
                drop(zip);
                let (files, bytes) =
                    extract_zip_parallel(path, pwd, &plan, &ctx.root, limits, cancel)?;
                ctx.summary.files += files;
                ctx.summary.bytes += bytes;
            } else {
                for (index, rel, is_dir, encrypted) in plan {
                    ensure_not_cancelled(cancel)?;
                    if is_dir {
                        ensure_safe_relative_dirs(&ctx.root, &rel)?;
                        fs::create_dir_all(ctx.root.join(&rel))
                            .map_err(|e| format!("创建目录失败：{e}"))?;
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
        }
        Format::Rar => {
            let pwd = password.filter(|p| !p.is_empty());
            let mut reader = open_rar_reader(path, pwd)?;
            let metas = rar_entries(&reader);
            let entries = rar_entry_infos(&metas);
            validate_limits(&entries, limits)?;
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
                fs::create_dir_all(ctx.root.join(rel)).map_err(|e| format!("创建目录失败：{e}"))?;
            }
            if !ids.is_empty() {
                match ctx.root.to_str() {
                    Some(root_str) => {
                        let opts = rar_rs::ExtractOptions {
                            safe_paths: true,
                            skip_links: true,
                            max_unpacked_bytes: Some(limits.max_entry_bytes),
                            max_total_unpacked_bytes: Some(limits.max_total_bytes),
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
            if archive.files.len() > limits.max_entries {
                return Err(format!("条目数量超过安全上限（{}）", limits.max_entries));
            }
            let metas: Vec<EntryInfo> = archive
                .files
                .iter()
                .enumerate()
                .map(|(i, f)| EntryInfo {
                    index: i,
                    name: f.name.clone(),
                    size: if f.is_directory { 0 } else { f.size },
                    compressed: if f.is_directory {
                        None
                    } else {
                        Some(f.compressed_size)
                    },
                    is_dir: f.is_directory,
                })
                .collect();
            validate_limits(&metas, limits)?;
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
        Format::Ar => {
            ar_extract_into(path, &mut ctx, only)?;
        }
        Format::Cpio | Format::Rpm => {
            cpio_extract_path(path, fmt, &mut ctx, only)?;
        }
        Format::Cab => {
            cab_extract_into(path, &mut ctx, only)?;
        }
        Format::Iso => {
            let (block, items) = iso_collect(path, limits)?;
            let entries: Vec<EntryInfo> = items
                .iter()
                .enumerate()
                .map(|(i, (name, size, is_dir, _))| EntryInfo {
                    index: i,
                    name: name.clone(),
                    size: if *is_dir { 0 } else { *size },
                    compressed: None,
                    is_dir: *is_dir,
                })
                .collect();
            validate_limits(&entries, limits)?;
            let mut file = File::open(path).map_err(|e| format!("打开失败：{e}"))?;
            for (name, size, is_dir, lba) in &items {
                if !in_selection(name, only) {
                    continue;
                }
                let rel = ctx.plan_rel(name)?;
                if *is_dir {
                    ensure_safe_relative_dirs(&ctx.root, &rel)?;
                    fs::create_dir_all(ctx.root.join(&rel))
                        .map_err(|e| format!("创建目录失败：{e}"))?;
                } else {
                    let offset = lba
                        .checked_mul(block)
                        .ok_or_else(|| "ISO 偏移溢出".to_string())?;
                    file.seek(io::SeekFrom::Start(offset))
                        .map_err(|e| format!("读取失败：{e}"))?;
                    let mut reader = (&mut file).take(*size);
                    ctx.write_stream(&rel, &mut reader)?;
                }
            }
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
                if shown >= limits.max_entries {
                    return Err(format!("条目数量超过安全上限（{}）", limits.max_entries));
                }
                let name = crate::encoding::decode_filename(&entry.path_bytes());
                if !in_selection(&name, only) {
                    continue;
                }
                let is_dir = et.is_dir();
                let rel = ctx.plan_rel(&name)?;
                shown += 1;
                if is_dir {
                    fs::create_dir_all(ctx.root.join(&rel))
                        .map_err(|e| format!("创建目录失败：{e}"))?;
                } else {
                    let declared = entry.header().size().unwrap_or(0);
                    if declared > limits.max_entry_bytes {
                        return Err(format!("单个条目超过安全上限：{name}"));
                    }
                    if ctx.summary.bytes + declared > limits.max_total_bytes {
                        return Err("解压总大小超过安全上限".into());
                    }
                    ctx.write_stream(&rel, &mut entry)?;
                }
            }
        }
    }
    Ok(ctx.summary)
}

fn collect_files(
    src: &Path,
    prefix: &str,
    out: &mut Vec<(String, PathBuf, bool)>,
    out_zip: &Path,
) -> Result<(), String> {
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
    let entry_opts =
        rar_rs::EntryWriteOptions::new().compression_level(rar_rs::CompressionLevel::NORMAL);
    for src in sources {
        writer
            .add_path(src, entry_opts)
            .map_err(|e| format!("写入压缩包失败：{e}"))?;
    }
    writer
        .finish()
        .map_err(|e| format!("完成压缩包失败：{e}"))?;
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
fn write_tar_entries<W: Write>(
    writer: W,
    sources: &[PathBuf],
    out_path: &Path,
) -> Result<(CreateSummary, W), String> {
    let mut builder = tar::Builder::new(writer);
    let mut files = 0usize;
    let mut bytes = 0u64;
    for src in sources {
        let mut items: Vec<(String, PathBuf, bool)> = Vec::new();
        collect_files(src, "", &mut items, out_path)?;
        for (name, path, is_dir) in items {
            if is_dir {
                builder
                    .append_dir(name, &path)
                    .map_err(|e| format!("写入目录失败：{e}"))?;
            } else {
                let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                builder
                    .append_path_with_name(&path, &name)
                    .map_err(|e| format!("写入文件失败：{e}"))?;
                files += 1;
                bytes += size;
            }
        }
    }
    let writer = builder
        .into_inner()
        .map_err(|e| format!("完成压缩包失败：{e}"))?;
    Ok((CreateSummary { files, bytes }, writer))
}

pub fn create_7z(
    out_path: &Path,
    sources: &[PathBuf],
    password: Option<&str>,
) -> Result<CreateSummary, String> {
    if password.is_some_and(|p| !p.is_empty()) {
        return Err("暂不支持创建带密码的 7Z，请使用 ZIP 或 RAR".into());
    }
    let mut writer = sevenz_rust2::ArchiveWriter::create(out_path)
        .map_err(|e| format!("创建压缩包失败：{e}"))?;
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut seen = HashSet::new();
    for src in sources {
        let mut items: Vec<(String, PathBuf, bool)> = Vec::new();
        collect_files(src, "", &mut items, out_path)?;
        for (name, path, is_dir) in items {
            if !seen.insert(name.to_lowercase()) {
                return Err(format!("存在重复的条目名：{name}"));
            }
            let entry = sevenz_rust2::ArchiveEntry::from_path(&path, name);
            if is_dir {
                writer
                    .push_archive_entry::<File>(entry, None)
                    .map_err(|e| format!("写入目录失败：{e}"))?;
            } else {
                let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let reader = File::open(&path).map_err(|e| format!("读取文件失败：{e}"))?;
                writer
                    .push_archive_entry(entry, Some(reader))
                    .map_err(|e| format!("写入条目失败：{e}"))?;
                files += 1;
                bytes += size;
            }
        }
    }
    writer
        .finish()
        .map_err(|e| format!("完成压缩包失败：{e}"))?;
    Ok(CreateSummary { files, bytes })
}

fn create_tar_archive(
    out_path: &Path,
    fmt: Format,
    sources: &[PathBuf],
) -> Result<CreateSummary, String> {
    let file = File::create(out_path).map_err(|e| format!("创建压缩包失败：{e}"))?;
    let threads = ArchiveLimits::load().worker_threads();
    match fmt {
        Format::Tar => {
            let (sum, _file) = write_tar_entries(file, sources, out_path)?;
            Ok(sum)
        }
        Format::TarGz => {
            let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let (sum, enc) = write_tar_entries(enc, sources, out_path)?;
            enc.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
            Ok(sum)
        }
        Format::TarXz => {
            let enc = lzma_rust2::XzWriter::new(file, lzma_rust2::XzOptions::default())
                .map_err(|e| format!("创建 XZ 写入器失败：{e}"))?;
            let (sum, enc) = write_tar_entries(enc, sources, out_path)?;
            enc.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
            Ok(sum)
        }
        Format::TarZst => {
            let mut enc = zstd::stream::write::Encoder::new(file, 3)
                .map_err(|e| format!("创建 ZSTD 写入器失败：{e}"))?;
            let _ = enc.multithread(threads as u32);
            let (sum, enc) = write_tar_entries(enc, sources, out_path)?;
            enc.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
            Ok(sum)
        }
        Format::TarBz2 => {
            let enc = bzip2::write::BzEncoder::new(file, bzip2::Compression::default());
            let (sum, enc) = write_tar_entries(enc, sources, out_path)?;
            enc.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
            Ok(sum)
        }
        Format::TarLz4 => {
            let enc = lz4_flex::frame::FrameEncoder::new(file);
            let (sum, enc) = write_tar_entries(enc, sources, out_path)?;
            enc.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
            Ok(sum)
        }
        _ => Err("不支持的 TAR 输出格式".into()),
    }
}

fn create_single_stream(
    out_path: &Path,
    fmt: Format,
    sources: &[PathBuf],
) -> Result<CreateSummary, String> {
    if sources.len() != 1 {
        return Err("单文件压缩格式只支持选择一个源文件".into());
    }
    let src = &sources[0];
    let meta = fs::symlink_metadata(src).map_err(|e| format!("读取失败：{e}"))?;
    if !meta.is_file() {
        return Err("单文件压缩格式只支持普通文件".into());
    }
    let file = File::create(out_path).map_err(|e| format!("创建压缩包失败：{e}"))?;
    let mut input = File::open(src).map_err(|e| format!("读取文件失败：{e}"))?;
    let threads = ArchiveLimits::load().worker_threads();
    match fmt {
        Format::Gz => {
            let mut enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            io::copy(&mut input, &mut enc).map_err(|e| format!("写入失败：{e}"))?;
            enc.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
        }
        Format::Xz => {
            let mut enc = lzma_rust2::XzWriter::new(file, lzma_rust2::XzOptions::default())
                .map_err(|e| format!("创建 XZ 写入器失败：{e}"))?;
            io::copy(&mut input, &mut enc).map_err(|e| format!("写入失败：{e}"))?;
            enc.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
        }
        Format::Zst => {
            let mut enc = zstd::stream::write::Encoder::new(file, 3)
                .map_err(|e| format!("创建 ZSTD 写入器失败：{e}"))?;
            let _ = enc.multithread(threads as u32);
            io::copy(&mut input, &mut enc).map_err(|e| format!("写入失败：{e}"))?;
            enc.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
        }
        Format::Bz2 => {
            let mut enc = bzip2::write::BzEncoder::new(file, bzip2::Compression::default());
            io::copy(&mut input, &mut enc).map_err(|e| format!("写入失败：{e}"))?;
            enc.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
        }
        Format::Lz4 => {
            let mut enc = lz4_flex::frame::FrameEncoder::new(file);
            io::copy(&mut input, &mut enc).map_err(|e| format!("写入失败：{e}"))?;
            enc.finish().map_err(|e| format!("完成压缩包失败：{e}"))?;
        }
        _ => return Err("不支持的单文件压缩格式".into()),
    }
    Ok(CreateSummary {
        files: 1,
        bytes: meta.len(),
    })
}

/// 按输出扩展名创建压缩包：支持 ZIP / RAR / 7Z / TAR 系列 / 单流 GZ/XZ/ZST/BZ2/LZ4。
pub fn create_archive(
    out_path: &Path,
    sources: &[PathBuf],
    password: Option<&str>,
) -> Result<CreateSummary, String> {
    let name = file_name_string(out_path);
    let fmt = Format::detect(&name).ok_or_else(|| {
        format!("不支持的压缩格式：{name}（支持 zip / rar / 7z / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / tar.lz4 / gz / xz / zst / bz2 / lz4）")
    })?;
    if password.is_some_and(|p| !p.is_empty()) && !matches!(fmt, Format::Zip | Format::Rar) {
        return Err("仅 ZIP 与 RAR 支持设置压缩密码".into());
    }
    match fmt {
        Format::Zip => create_zip_parallel(out_path, sources, password),
        Format::Rar => create_rar(out_path, sources, password),
        Format::SevenZ => create_7z(out_path, sources, password),
        Format::Tar
        | Format::TarGz
        | Format::TarXz
        | Format::TarZst
        | Format::TarBz2
        | Format::TarLz4 => create_tar_archive(out_path, fmt, sources),
        Format::Gz | Format::Xz | Format::Zst | Format::Bz2 | Format::Lz4 => {
            create_single_stream(out_path, fmt, sources)
        }
        _ => Err("该格式仅支持读取与解压，不支持创建".into()),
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
        assert_eq!(
            fs::read_to_string(out.join("hello.txt")).unwrap(),
            "hello Omall"
        );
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
        let mut out = b"Rar!\x1a\x07\x00".to_vec();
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
        assert_eq!(
            read_entry_capped(&zip_path, 0, 1024, None).unwrap(),
            b"zip gbk content"
        );
        let out = dir.join("out_zip");
        extract(&zip_path, &out).unwrap();
        assert_eq!(
            fs::read(out.join("中文测试.txt")).unwrap(),
            b"zip gbk content"
        );

        // RAR4 stored + GBK 文件名
        let (rar_name, _, _) = encoding_rs::GBK.encode("中文文件.txt");
        let rar_path = dir.join("sample.rar");
        fs::write(
            &rar_path,
            minimal_rar4_stored(&rar_name, b"rar stored data"),
        )
        .unwrap();
        let doc = list(&rar_path, None).unwrap();
        assert_eq!(doc.format, Format::Rar);
        assert_eq!(doc.format.label(), "RAR");
        assert_eq!(doc.entries.len(), 1);
        assert_eq!(doc.entries[0].name, "中文文件.txt");
        assert_eq!(
            read_entry_capped(&rar_path, 0, 1024, None).unwrap(),
            b"rar stored data"
        );
        let out = dir.join("out_rar");
        let sum = extract(&rar_path, &out).unwrap();
        assert_eq!(sum.files, 1);
        assert_eq!(
            fs::read(out.join("中文文件.txt")).unwrap(),
            b"rar stored data"
        );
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
        assert_eq!(
            read_entry_capped(&zip_path, 0, 1024, None).unwrap_err(),
            PW_NEEDED
        );
        assert_eq!(
            read_entry_capped(&zip_path, 0, 1024, Some("bad")).unwrap_err(),
            PW_WRONG
        );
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
        assert_eq!(
            fs::read(out.join("secret.txt")).unwrap(),
            b"zip secret payload"
        );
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
        assert_eq!(
            read_entry_capped(&rar_path, 0, 1024, None).unwrap_err(),
            PW_NEEDED
        );
        assert_eq!(
            read_entry_capped(&rar_path, 0, 1024, Some("bad")).unwrap_err(),
            PW_WRONG
        );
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
        assert_eq!(
            fs::read(out.join("secret.txt")).unwrap(),
            b"rar secret payload"
        );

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
        sevenz_rust2::compress_to_path_encrypted(&src, &zpath, sevenz_rust2::Password::from("pw"))
            .unwrap();
        assert_eq!(list(&zpath, None).unwrap_err(), PW_NEEDED);
        assert_eq!(list(&zpath, Some("bad")).unwrap_err(), PW_WRONG);
        let doc = list(&zpath, Some("pw")).unwrap();
        assert!(doc.encrypted);
        assert_eq!(doc.entries.len(), 1);
        assert_eq!(
            read_entry_capped(&zpath, 0, 1024, None).unwrap_err(),
            PW_NEEDED
        );
        assert_eq!(
            read_entry_capped(&zpath, 0, 1024, Some("bad")).unwrap_err(),
            PW_WRONG
        );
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
        assert_eq!(
            fs::read(out.join("secret.txt")).unwrap(),
            b"7z secret payload"
        );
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
        assert_eq!(
            fs::read_to_string(out2.join("dup.txt")).unwrap(),
            "existing"
        );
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
        assert_eq!(
            fs::read_to_string(out.join("sub/data.txt")).unwrap(),
            "tar payload"
        );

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
        assert_eq!(
            fs::read_to_string(out2.join("data.txt")).unwrap(),
            "tar payload"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_archive_children_by_directory_without_full_paths() {
        let doc = ArchiveDoc {
            format: Format::Zip,
            entries: vec![
                EntryInfo {
                    index: 0,
                    name: "root/a/b/deep.txt".into(),
                    size: 10,
                    compressed: Some(5),
                    is_dir: false,
                },
                EntryInfo {
                    index: 1,
                    name: "root/top.txt".into(),
                    size: 20,
                    compressed: Some(10),
                    is_dir: false,
                },
                EntryInfo {
                    index: 2,
                    name: "root/empty/".into(),
                    size: 0,
                    compressed: None,
                    is_dir: true,
                },
                EntryInfo {
                    index: 3,
                    name: "loose.txt".into(),
                    size: 3,
                    compressed: Some(2),
                    is_dir: false,
                },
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

    #[test]
    fn magic_detection_and_zip_aliases() {
        let dir = tmp_dir("magic");
        let src = dir.join("hello.txt");
        fs::write(&src, "magic").unwrap();
        let zip_path = dir.join("renamed.data");
        create_zip(&zip_path, &[src.clone()], None).unwrap();
        let doc = list(&zip_path, None).unwrap();
        assert_eq!(doc.format, Format::Zip);
        assert_eq!(doc.entries.len(), 1);

        let alias = dir.join("demo.jar");
        create_zip(&alias, &[src], None).unwrap();
        assert_eq!(Format::detect("demo.jar"), Some(Format::Zip));
        assert_eq!(list(&alias, None).unwrap().format, Format::Zip);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn limits_allow_large_entry_counts_and_high_ratio_configurable() {
        let limits = ArchiveLimits::default();
        assert!(limits.max_entries >= 100_000);
        let entries: Vec<EntryInfo> = (0..20_000)
            .map(|i| EntryInfo {
                index: i,
                name: format!("f{i}.txt"),
                size: 1,
                compressed: Some(1),
                is_dir: false,
            })
            .collect();
        assert!(validate_limits(&entries, &limits).is_ok());

        let bomb = vec![EntryInfo {
            index: 0,
            name: "zeros.bin".into(),
            size: 256 * 1024 * 1024,
            compressed: Some(30_000),
            is_dir: false,
        }];
        assert!(validate_limits(&bomb, &limits).is_ok());
        let strict = ArchiveLimits {
            max_ratio: Some(200),
            ..ArchiveLimits::default()
        };
        assert!(validate_limits(&bomb, &strict).is_err());
    }

    #[test]
    fn parallel_zip_create_extract_and_retrieval_ops() {
        let dir = tmp_dir("parallel_ops");
        let src_dir = dir.join("src");
        fs::create_dir_all(&src_dir).unwrap();
        for i in 0..6 {
            fs::write(
                src_dir.join(format!("f{i}.txt")),
                format!("alpha line {i}\nbeta\n"),
            )
            .unwrap();
        }
        let zip_path = dir.join("pack.zip");
        let sum = create_zip_parallel(&zip_path, &[src_dir.clone()], None).unwrap();
        assert_eq!(sum.files, 6);
        let doc = list(&zip_path, None).unwrap();
        assert_eq!(doc.entries.iter().filter(|e| !e.is_dir).count(), 6);
        let out = dir.join("out");
        let ext = extract(&zip_path, &out).unwrap();
        assert_eq!(ext.files, 6);

        let report = grep_archive(&zip_path, "ALPHA", true, Some("*.txt"), None).unwrap();
        assert_eq!(report.hits.len(), 6);
        assert_eq!(report.hits[0].line, 1);
        let hashed = hash_archive(&zip_path, "sha256", None).unwrap();
        assert_eq!(hashed.rows.len(), 6);
        assert_eq!(hashed.rows[0].digest.len(), 64);
        let tested = test_archive(&zip_path, None).unwrap();
        assert!(tested.ok);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_and_read_new_formats() {
        let dir = tmp_dir("new_formats");
        let src_dir = dir.join("src");
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(src_dir.join("a.txt"), "hello a\n").unwrap();
        fs::write(src_dir.join("b.txt"), "hello b\n").unwrap();
        for name in [
            "pack.7z",
            "pack.tar",
            "pack.tar.gz",
            "pack.tar.xz",
            "pack.tar.zst",
            "pack.tar.bz2",
            "pack.tar.lz4",
        ] {
            let out = dir.join(name);
            let sum = create_archive(&out, &[src_dir.clone()], None)
                .unwrap_or_else(|e| panic!("{name} create: {e}"));
            assert_eq!(sum.files, 2, "{name}");
            let doc = list(&out, None).unwrap_or_else(|e| panic!("{name} list: {e}"));
            assert_eq!(
                doc.entries.iter().filter(|e| !e.is_dir).count(),
                2,
                "{name}"
            );
            let dest = dir.join(format!("out_{}", name.replace('.', "_")));
            let ext = extract(&out, &dest).unwrap_or_else(|e| panic!("{name} extract: {e}"));
            assert_eq!(ext.files, 2, "{name}");
            assert!(dest.join("src").join("a.txt").exists(), "{name}");
        }
        let single_src = dir.join("single.txt");
        fs::write(&single_src, "single payload").unwrap();
        for ext in ["gz", "xz", "zst", "bz2", "lz4"] {
            let out = dir.join(format!("single.{ext}"));
            create_archive(&out, &[single_src.clone()], None)
                .unwrap_or_else(|e| panic!("{ext} create: {e}"));
            let data = read_entry_capped(&out, 0, 1024, None).unwrap();
            assert_eq!(data, b"single payload", "{ext} read");
            let dest = dir.join(format!("out_single_{ext}"));
            extract(&out, &dest).unwrap();
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_edit_convert_and_split_volume() {
        let dir = tmp_dir("zip_edit");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        fs::write(&a, "aaa").unwrap();
        fs::write(&b, "bbb").unwrap();
        let zip_path = dir.join("edit.zip");
        create_zip(&zip_path, &[a], None).unwrap();
        add_to_archive(&zip_path, &[b], None).unwrap();
        assert_eq!(list(&zip_path, None).unwrap().entries.len(), 2);
        rename_in_archive(&zip_path, "b.txt", "bb.txt").unwrap();
        let names: Vec<String> = list(&zip_path, None)
            .unwrap()
            .entries
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert!(names.contains(&"bb.txt".to_string()));
        remove_from_archive(&zip_path, &["a.txt".to_string()]).unwrap();
        assert_eq!(list(&zip_path, None).unwrap().entries.len(), 1);

        let out_tgz = dir.join("converted.tar.gz");
        convert_archive(&zip_path, &out_tgz, None).unwrap();
        assert_eq!(list(&out_tgz, None).unwrap().format, Format::TarGz);

        // 差分
        let v1 = dir.join("v1.zip");
        let v2 = dir.join("v2.zip");
        let f1 = dir.join("f.txt");
        fs::write(&f1, "one\ntwo\n").unwrap();
        create_zip(&v1, &[f1.clone()], None).unwrap();
        fs::write(&f1, "one\nchanged\n").unwrap();
        create_zip(&v2, &[f1], None).unwrap();
        let diff = diff_archives(&v1, &v2, None).unwrap();
        assert_eq!(diff.entries.len(), 1);
        assert_eq!(diff.entries[0].status, "modified");
        assert!(
            diff.entries[0]
                .patch
                .as_deref()
                .unwrap_or("")
                .contains("+changed")
        );

        // 分卷 ZIP：按字节切分为 .zip.001 / .zip.002
        let bytes = fs::read(&zip_path).unwrap();
        let mid = bytes.len() / 2;
        fs::remove_file(&zip_path).unwrap();
        fs::write(dir.join("split.zip.001"), &bytes[..mid]).unwrap();
        fs::write(dir.join("split.zip.002"), &bytes[mid..]).unwrap();
        let doc = list(&dir.join("split.zip.001"), None).unwrap();
        assert_eq!(doc.entries.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    fn cpio_newc_entry(name: &str, data: &[u8], mode: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let header = format!(
            "070701{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}",
            1,
            mode,
            0,
            0,
            1,
            0,
            data.len(),
            0,
            0,
            0,
            0,
            name.len() + 1,
            0
        );
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out
    }

    #[test]
    fn ar_and_cpio_read_only_formats() {
        let dir = tmp_dir("ar_cpio");
        // AR
        let data = b"hello ar";
        let mut ar = Vec::from(&b"!<arch>\n"[..]);
        let header = format!(
            "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
            "hello.txt/",
            "0",
            "0",
            "0",
            "100644",
            data.len()
        );
        ar.extend_from_slice(header.as_bytes());
        ar.extend_from_slice(data);
        if ar.len() % 2 != 0 {
            ar.push(b'\n');
        }
        let ar_path = dir.join("demo.deb");
        fs::write(&ar_path, &ar).unwrap();
        let doc = list(&ar_path, None).unwrap();
        assert_eq!(doc.entries.len(), 1);
        assert_eq!(read_entry_capped(&ar_path, 0, 100, None).unwrap(), data);
        let out = dir.join("out_ar");
        extract(&ar_path, &out).unwrap();
        assert_eq!(fs::read(out.join("hello.txt")).unwrap(), data);

        // CPIO newc
        let mut cpio = cpio_newc_entry("hello.txt", b"hello cpio", 0o100644);
        cpio.extend_from_slice(&cpio_newc_entry("TRAILER!!!", b"", 0));
        let cpio_path = dir.join("demo.cpio");
        fs::write(&cpio_path, &cpio).unwrap();
        let doc = list(&cpio_path, None).unwrap();
        assert_eq!(doc.entries.len(), 1);
        assert_eq!(doc.entries[0].name, "hello.txt");
        assert_eq!(
            read_entry_capped(&cpio_path, 0, 100, None).unwrap(),
            b"hello cpio"
        );
        let out = dir.join("out_cpio");
        extract(&cpio_path, &out).unwrap();
        assert_eq!(fs::read(out.join("hello.txt")).unwrap(), b"hello cpio");
        let _ = fs::remove_dir_all(&dir);
    }
}
