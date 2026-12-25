//! 文件搜索（对照 Arke core index_query/filter 语法）：
//! 范围：当前文件夹 / 子文件夹 / 整台电脑；过滤：类型、扩展名、大小、修改时间、文件/文件夹、
//! 通配符、folder\name 路径限定、content: 文件内容；当前文件夹模糊匹配，子文件夹/整机按原文匹配并收集相似项。
//! 本地存在 Everything SDK DLL 时优先使用 Everything 索引，查询不可用时回退下方文件系统遍历。

use std::collections::VecDeque;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_RESULTS: usize = 2000;
const MAX_CONTENT_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SearchScope {
    Current,
    Subfolders,
    Computer,
}

impl SearchScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Current => crate::i18n::t("当前文件夹"),
            Self::Subfolders => crate::i18n::t("子文件夹"),
            Self::Computer => crate::i18n::t("此电脑"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub path: PathBuf,
    pub name: String,
    pub parent: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub similar: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedQuery {
    pub text: String,
    pub words: Vec<String>,
    pub folder_words: Vec<String>,
    pub exact: bool,
    pub ext: Vec<String>,
    pub kind_folder: bool,
    pub kind_file: bool,
    pub types: Vec<String>,
    pub size: Option<(u64, u64)>,
    pub modified: Option<(i64, i64)>,
    pub content: Option<String>,
    pub globs: Vec<String>,
    pub has_filters: bool,
}

impl ParsedQuery {
    pub fn content_needle(&self) -> Option<&str> {
        self.content.as_deref().filter(|c| !c.trim().is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && !self.has_filters && self.content_needle().is_none()
    }
}

fn tokenize(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in input.chars() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else {
                    cur.push(ch);
                }
            }
            None => {
                if ch == '"' || ch == '\'' && cur.is_empty() {
                    // 开头的单引号表示只做原文匹配（'report）
                    if ch == '\'' {
                        cur.push('\'');
                    } else {
                        quote = Some(ch);
                    }
                } else if ch == '"' {
                    quote = Some(ch);
                } else if ch.is_whitespace() {
                    if !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                } else {
                    cur.push(ch);
                }
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn parse_size_num(s: &str) -> Option<u64> {
    let s = s.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    let (num, mult) = if let Some(v) = s.strip_suffix("gb") {
        (v, 1024u64 * 1024 * 1024)
    } else if let Some(v) = s.strip_suffix("mb") {
        (v, 1024u64 * 1024)
    } else if let Some(v) = s.strip_suffix("kb") {
        (v, 1024u64)
    } else if let Some(v) = s.strip_suffix('b') {
        (v, 1u64)
    } else if let Some(v) = s.strip_suffix('g') {
        (v, 1024u64 * 1024 * 1024)
    } else if let Some(v) = s.strip_suffix('m') {
        (v, 1024u64 * 1024)
    } else if let Some(v) = s.strip_suffix('k') {
        (v, 1024u64)
    } else {
        (s.as_str(), 1u64)
    };
    let n: f64 = num.parse().ok()?;
    if n < 0.0 {
        return None;
    }
    Some((n * mult as f64) as u64)
}

fn parse_size(s: &str) -> Option<(u64, u64)> {
    let s = s.trim().to_ascii_lowercase();
    let keyword = |name: &str| -> Option<(u64, u64)> {
        Some(match name {
            "empty" | "空" => (0, 0),
            "tiny" | "极小" => (1, 16 * 1024),
            "small" | "小" => (1, 100 * 1024),
            "medium" | "中" => (100 * 1024 + 1, 1024 * 1024),
            "large" | "大" => (1024 * 1024 + 1, 16 * 1024 * 1024),
            "huge" | "巨大" => (16 * 1024 * 1024 + 1, 128 * 1024 * 1024),
            "gigantic" | "超大" => (128 * 1024 * 1024 + 1, u64::MAX),
            _ => return None,
        })
    };
    if let Some(r) = keyword(&s) {
        return Some(r);
    }
    if let Some((a, b)) = s.split_once("..") {
        let lo = parse_size_num(a)?;
        let hi = parse_size_num(b)?;
        return Some((lo, hi));
    }
    if let Some(v) = s.strip_prefix(">=") {
        return Some((parse_size_num(v)?, u64::MAX));
    }
    if let Some(v) = s.strip_prefix('>') {
        return Some((parse_size_num(v)? + 1, u64::MAX));
    }
    if let Some(v) = s.strip_prefix("<=") {
        return Some((0, parse_size_num(v)?));
    }
    if let Some(v) = s.strip_prefix('<') {
        let hi = parse_size_num(v)?;
        return Some((0, hi.saturating_sub(1)));
    }
    let v = parse_size_num(&s)?;
    Some((v, v))
}

fn local_offset_secs() -> i64 {
    time::OffsetDateTime::now_local()
        .map(|n| n.offset().whole_seconds() as i64)
        .unwrap_or(0)
}

fn local_day_bounds(y: i32, m: u32, d: u32) -> Option<(i64, i64)> {
    let date =
        time::Date::from_calendar_date(y, time::Month::try_from(m as u8).ok()?, d as u8).ok()?;
    let offset = local_offset_secs();
    let start = time::PrimitiveDateTime::new(date, time::Time::MIDNIGHT)
        .assume_offset(time::UtcOffset::from_whole_seconds(offset as i32).ok()?)
        .unix_timestamp();
    Some((start, start + 86_400))
}

fn local_month_bounds(y: i32, m: u32) -> Option<(i64, i64)> {
    let first = local_day_bounds(y, m, 1)?;
    let next = if m == 12 {
        local_day_bounds(y + 1, 1, 1)?
    } else {
        local_day_bounds(y, m + 1, 1)?
    };
    Some((first.0, next.0))
}

fn local_year_bounds(y: i32) -> Option<(i64, i64)> {
    Some((
        local_day_bounds(y, 1, 1)?.0,
        local_day_bounds(y + 1, 1, 1)?.0,
    ))
}

fn parse_date(s: &str) -> Option<(i64, i64)> {
    let s = s.trim().to_ascii_lowercase();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let offset = local_offset_secs();
    let local_now = time::OffsetDateTime::from_unix_timestamp(now + offset).ok()?;
    let today = local_day_bounds(
        local_now.year(),
        u8::from(local_now.month()) as u32,
        local_now.day() as u32,
    )?;
    let rel = |days: i64| -> Option<(i64, i64)> {
        let day = 86_400i64;
        Some((today.0 + days * day, today.0 + (days + 1) * day))
    };
    match s.as_str() {
        "today" | "今天" => return Some(today),
        "yesterday" | "昨天" => return rel(-1),
        "thisweek" | "本周" | "本週" => {
            let weekday = local_now.weekday().number_days_from_monday() as i64;
            return rel(-weekday);
        }
        "thismonth" | "本月" => {
            return local_month_bounds(local_now.year(), u8::from(local_now.month()) as u32);
        }
        "thisyear" | "今年" => return local_year_bounds(local_now.year()),
        _ => {}
    }
    // 最近 N 小时/天/周
    if let Some(n) = s.strip_suffix('h').and_then(|v| v.parse::<i64>().ok()) {
        return Some((now - n * 3600, i64::MAX));
    }
    if let Some(n) = s.strip_suffix('d').and_then(|v| v.parse::<i64>().ok()) {
        return Some((today.0 - (n - 1) * 86_400, i64::MAX));
    }
    if let Some(n) = s.strip_suffix('w').and_then(|v| v.parse::<i64>().ok()) {
        return Some((today.0 - (n * 7 - 1) * 86_400, i64::MAX));
    }
    let parse_bound = |v: &str| -> Option<(i64, i64)> {
        let parts: Vec<&str> = v.split('-').collect();
        match parts.as_slice() {
            [y] => local_year_bounds(y.parse().ok()?),
            [y, m] => local_month_bounds(y.parse().ok()?, m.parse().ok()?),
            [y, m, d] => local_day_bounds(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?),
            _ => None,
        }
    };
    if let Some((a, b)) = s.split_once("..") {
        let lo = parse_bound(a)?;
        let hi = parse_bound(b)?;
        return Some((lo.0, hi.1));
    }
    if let Some(v) = s.strip_prefix(">=") {
        return Some((parse_bound(v)?.0, i64::MAX));
    }
    if let Some(v) = s.strip_prefix('>') {
        return Some((parse_bound(v)?.1, i64::MAX));
    }
    if let Some(v) = s.strip_prefix("<=") {
        return Some((0, parse_bound(v)?.1));
    }
    if let Some(v) = s.strip_prefix('<') {
        return Some((0, parse_bound(v)?.0));
    }
    parse_bound(&s)
}

fn type_accepts(type_name: &str, ext: &str, is_dir: bool) -> bool {
    let t = type_name.to_ascii_lowercase();
    if t == "folder" || t == "folders" || t == "dir" {
        return is_dir;
    }
    if is_dir {
        return false;
    }
    match t.as_str() {
        "document" | "documents" | "doc" | "docs" => matches!(
            ext,
            "pdf"
                | "doc"
                | "docx"
                | "xls"
                | "xlsx"
                | "ppt"
                | "pptx"
                | "txt"
                | "md"
                | "rtf"
                | "csv"
                | "log"
        ),
        "image" | "images" | "picture" | "pictures" | "pic" | "photo" => {
            crate::views::is_image_ext(ext)
        }
        "audio" | "music" | "sound" => matches!(
            ext,
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus"
        ),
        "video" | "videos" | "movie" => crate::views::is_video_ext(ext),
        "archive" | "archives" | "zip" | "compressed" => matches!(
            ext,
            "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" | "tgz" | "iso"
        ),
        "code" | "source" => matches!(
            ext,
            "rs" | "py"
                | "js"
                | "ts"
                | "tsx"
                | "jsx"
                | "c"
                | "h"
                | "cpp"
                | "hpp"
                | "cs"
                | "java"
                | "go"
                | "rb"
                | "php"
                | "html"
                | "css"
                | "json"
                | "xml"
                | "yaml"
                | "yml"
                | "toml"
                | "sh"
                | "bat"
                | "cmd"
                | "ps1"
        ),
        "app" | "apps" | "exe" | "program" | "executable" => {
            matches!(ext, "exe" | "msi" | "bat" | "cmd" | "com")
        }
        _ => false,
    }
}

pub fn parse_query(input: &str) -> ParsedQuery {
    let mut q = ParsedQuery::default();
    let mut text_parts: Vec<String> = Vec::new();
    for token in tokenize(input) {
        let lower = token.to_ascii_lowercase();
        if token.starts_with('\'') && text_parts.is_empty() && !q.exact {
            q.exact = true;
            let rest = &token[1..];
            if !rest.is_empty() {
                text_parts.push(rest.to_string());
            }
            continue;
        }
        if let Some((key, value)) = lower.split_once(':') {
            let matched = match key {
                "ext" => {
                    for e in value.split(';').filter(|s| !s.is_empty()) {
                        q.ext.push(e.trim_start_matches('.').to_string());
                    }
                    q.has_filters = true;
                    true
                }
                "type" => {
                    for t in value.split(';').filter(|s| !s.is_empty()) {
                        q.types.push(t.to_string());
                    }
                    q.has_filters = true;
                    true
                }
                "size" => {
                    if let Some(range) = parse_size(value) {
                        q.size = Some(range);
                        q.kind_file = true;
                        q.has_filters = true;
                        true
                    } else {
                        false
                    }
                }
                "dm" => {
                    if let Some(range) = parse_date(value) {
                        q.modified = Some(range);
                        q.has_filters = true;
                        true
                    } else {
                        false
                    }
                }
                "file" => {
                    q.kind_file = true;
                    q.has_filters = true;
                    !value.is_empty()
                }
                "folder" => {
                    // `folder: photos` 限定所在文件夹；单独 `folder:` 表示只找文件夹
                    if value.is_empty() {
                        q.kind_folder = true;
                        q.has_filters = true;
                        true
                    } else {
                        q.folder_words.push(value.to_string());
                        true
                    }
                }
                "content" => {
                    q.content = Some(value.trim().trim_matches('"').to_string());
                    true
                }
                _ => false,
            };
            if matched {
                continue;
            }
        }
        if token.contains('*') || token.contains('?') {
            if let Some(ext) = token.strip_prefix("*.")
                && !ext.contains('*')
                && !ext.contains('?')
                && !ext.is_empty()
            {
                q.ext.push(ext.to_ascii_lowercase());
                q.has_filters = true;
                continue;
            }
            q.globs.push(token.to_ascii_lowercase());
            q.has_filters = true;
            continue;
        }
        text_parts.push(token);
    }
    q.text = text_parts.join(" ");
    if let Some((folder_part, name_part)) = q.text.rsplit_once('\\')
        && !name_part.trim().is_empty()
    {
        for seg in folder_part.split('\\') {
            let seg = seg.trim();
            if !seg.is_empty() {
                q.folder_words.push(seg.to_ascii_lowercase());
            }
        }
        q.text = name_part.trim().to_string();
    }
    q.words = q
        .text
        .split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    q
}

fn fuzzy_subsequence(needle: &str, haystack: &str) -> bool {
    let mut chars = haystack.chars();
    for n in needle.chars() {
        if !chars.any(|h| h == n) {
            return false;
        }
    }
    true
}

fn exact_words_match(name_lower: &str, words: &[String]) -> bool {
    words.iter().all(|w| name_lower.contains(w))
}

pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn file_contains(path: &Path, ext: &str, needle: &str) -> bool {
    let needle_l = needle.to_lowercase();
    let extracted = match ext {
        "docx" | "xlsx" | "pptx" => office_text(path),
        "pdf" => None,
        _ => None,
    };
    if let Some(text) = extracted {
        return text.to_lowercase().contains(&needle_l);
    }
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if meta.len() > MAX_CONTENT_BYTES {
        return false;
    }
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    // 二进制文件跳过
    if bytes.iter().take(1024).any(|b| *b == 0) {
        return false;
    }
    crate::encoding::decode_text(&bytes)
        .to_lowercase()
        .contains(&needle_l)
}

fn office_text(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(file).ok()?;
    let mut parts: Vec<String> = Vec::new();
    for i in 0..zip.len() {
        let Ok(mut f) = zip.by_index(i) else {
            continue;
        };
        let name = match f.name() {
            Ok(n) => n.to_string().to_ascii_lowercase(),
            Err(_) => continue,
        };
        let wanted = name == "word/document.xml"
            || name == "xl/sharedstrings.xml"
            || (name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml"))
            || (name.starts_with("ppt/slides/slide") && name.ends_with(".xml"));
        if !wanted || f.size() > MAX_CONTENT_BYTES {
            continue;
        }
        let mut bytes = Vec::new();
        if f.read_to_end(&mut bytes).is_err() {
            continue;
        }
        let xml = crate::encoding::decode_text(&bytes);
        let mut out = String::with_capacity(xml.len() / 2);
        let mut in_tag = false;
        for ch in xml.chars() {
            match ch {
                '<' => in_tag = true,
                '>' => {
                    in_tag = false;
                    out.push(' ');
                }
                c if !in_tag => out.push(c),
                _ => {}
            }
        }
        parts.push(out);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

fn entry_filters_pass(
    parsed: &ParsedQuery,
    name_lower: &str,
    ext: &str,
    is_dir: bool,
    size: u64,
    modified_secs: Option<i64>,
    full_path: &Path,
) -> bool {
    if parsed.kind_folder && !is_dir {
        return false;
    }
    if parsed.kind_file && is_dir {
        return false;
    }
    if !parsed.ext.is_empty() && (is_dir || !parsed.ext.iter().any(|e| e == ext)) {
        return false;
    }
    if let Some((lo, hi)) = parsed.size
        && (is_dir || size < lo || size > hi)
    {
        return false;
    }
    if let Some((lo, hi)) = parsed.modified {
        let Some(m) = modified_secs else {
            return false;
        };
        if m < lo || m >= hi {
            return false;
        }
    }
    if !parsed.types.is_empty() && !parsed.types.iter().any(|t| type_accepts(t, ext, is_dir)) {
        return false;
    }
    for g in &parsed.globs {
        if !wildcard_match(g, name_lower) {
            return false;
        }
    }
    if let Some(needle) = parsed.content_needle() {
        if is_dir {
            return false;
        }
        if !file_contains(full_path, ext, needle) {
            return false;
        }
    }
    true
}

fn name_match(
    parsed: &ParsedQuery,
    name_lower: &str,
    path_lower: &str,
    scope: SearchScope,
) -> Option<bool> {
    for fw in &parsed.folder_words {
        if !path_lower.contains(fw.as_str()) {
            return None;
        }
    }
    if parsed.words.is_empty() {
        return Some(false);
    }
    if parsed.exact {
        if exact_words_match(name_lower, &parsed.words) {
            Some(false)
        } else {
            None
        }
    } else if scope == SearchScope::Current {
        if parsed
            .words
            .iter()
            .all(|w| fuzzy_subsequence(w, name_lower))
        {
            Some(false)
        } else {
            None
        }
    } else if exact_words_match(name_lower, &parsed.words) {
        Some(false)
    } else if parsed
        .words
        .iter()
        .all(|w| fuzzy_subsequence(w, name_lower))
    {
        Some(true) // 相似结果
    } else {
        None
    }
}

fn drive_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(windows)]
    {
        unsafe {
            use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
            let mask = GetLogicalDrives();
            for i in 0..26u32 {
                if mask & (1 << i) == 0 {
                    continue;
                }
                let root = format!("{}:\\", (b'A' + i as u8) as char);
                let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
                let t = GetDriveTypeW(wide.as_ptr());
                // 3=固定盘 2=可移动盘
                if t == 3 || t == 2 {
                    roots.push(PathBuf::from(root));
                }
            }
        }
    }
    roots
}

pub fn search(
    scope: SearchScope,
    dir: Option<&Path>,
    input: &str,
    show_hidden: bool,
    cancel: &AtomicBool,
) -> Vec<SearchHit> {
    let parsed = parse_query(input);
    if parsed.is_empty() && parsed.text.trim().is_empty() {
        return Vec::new();
    }
    if let Some(hits) = search_with_everything(&parsed, scope, dir, show_hidden, cancel) {
        return hits;
    }
    let roots: Vec<PathBuf> = match scope {
        SearchScope::Current | SearchScope::Subfolders => match dir {
            Some(d) if d.is_dir() => vec![d.to_path_buf()],
            _ => return Vec::new(),
        },
        SearchScope::Computer => drive_roots(),
    };
    if scope == SearchScope::Current {
        let mut primary: Vec<SearchHit> = Vec::new();
        let mut similar: Vec<SearchHit> = Vec::new();
        let Ok(mut entries) = crate::files::scan_dir_raw(&roots[0]) else {
            return Vec::new();
        };
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        for ent in entries {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if should_skip_raw(&ent, show_hidden) {
                continue;
            }
            if let Some(hit) = consider_raw(&parsed, scope, &roots[0], &ent) {
                if hit.similar {
                    similar.push(hit);
                } else {
                    primary.push(hit);
                }
                if primary.len() + similar.len() >= MAX_RESULTS {
                    break;
                }
            }
        }
        return finish_search(&parsed, scope, primary, similar);
    }
    let walk = Walk::new(roots, cancel);
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8);
    std::thread::scope(|s| {
        for _ in 1..workers {
            let walk = &walk;
            let parsed = &parsed;
            s.spawn(move || {
                lower_thread_priority();
                walk.run(parsed, scope, show_hidden);
            });
        }
        lower_thread_priority();
        walk.run(&parsed, scope, show_hidden);
    });
    let (primary, similar) = walk.into_results();
    finish_search(&parsed, scope, primary, similar)
}

fn lower_thread_priority() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

struct CancelPtr(*const AtomicBool);
// 取消标志由调用方在 search() 返回前一直持有，工作线程只做原子读取。
unsafe impl Send for CancelPtr {}
unsafe impl Sync for CancelPtr {}

impl CancelPtr {
    fn cancelled(&self) -> bool {
        unsafe { (*self.0).load(Ordering::Relaxed) }
    }
}

struct WalkInner {
    queue: VecDeque<(PathBuf, usize)>,
    active: usize,
    closed: bool,
}

struct Walk {
    inner: Mutex<WalkInner>,
    cond: Condvar,
    cancel: CancelPtr,
    push_lock: Mutex<()>,
    primary: Mutex<Vec<SearchHit>>,
    similar: Mutex<Vec<SearchHit>>,
    count: AtomicUsize,
    stop: AtomicBool,
}

impl Walk {
    fn new(roots: Vec<PathBuf>, cancel: &AtomicBool) -> Self {
        let queue: VecDeque<(PathBuf, usize)> = roots.into_iter().map(|r| (r, 0)).collect();
        Self {
            inner: Mutex::new(WalkInner {
                queue,
                active: 0,
                closed: false,
            }),
            cond: Condvar::new(),
            cancel: CancelPtr(cancel as *const AtomicBool),
            push_lock: Mutex::new(()),
            primary: Mutex::new(Vec::new()),
            similar: Mutex::new(Vec::new()),
            count: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.cancelled() || self.stop.load(Ordering::Relaxed)
    }

    fn push(&self, hit: SearchHit) {
        let _serial = self.push_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.count.load(Ordering::Relaxed) >= MAX_RESULTS {
            self.stop.store(true, Ordering::Relaxed);
            return;
        }
        let slot = if hit.similar {
            &self.similar
        } else {
            &self.primary
        };
        slot.lock().unwrap_or_else(|e| e.into_inner()).push(hit);
        if self.count.fetch_add(1, Ordering::Relaxed) + 1 >= MAX_RESULTS {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    fn run(&self, parsed: &ParsedQuery, scope: SearchScope, show_hidden: bool) {
        loop {
            if self.cancelled() {
                return;
            }
            let job = {
                let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if self.cancelled() {
                        return;
                    }
                    if let Some(job) = inner.queue.pop_front() {
                        inner.active += 1;
                        break Some(job);
                    }
                    if inner.active == 0 {
                        inner.closed = true;
                        self.cond.notify_all();
                        return;
                    }
                    inner = self.cond.wait(inner).unwrap_or_else(|e| e.into_inner());
                }
            };
            let Some((dir_path, depth)) = job else {
                return;
            };
            if let Ok(entries) = crate::files::scan_dir_raw(&dir_path) {
                for ent in entries {
                    if self.cancelled() {
                        break;
                    }
                    if should_skip_raw(&ent, show_hidden) {
                        continue;
                    }
                    if let Some(hit) = consider_raw(parsed, scope, &dir_path, &ent) {
                        self.push(hit);
                    }
                    if ent.is_dir && depth < 32 {
                        let child = ent.path.clone();
                        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                        if !inner.closed && !self.cancelled() {
                            inner.queue.push_back((child, depth + 1));
                            self.cond.notify_one();
                        }
                    }
                }
            }
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.active -= 1;
            if inner.queue.is_empty() && inner.active == 0 {
                inner.closed = true;
                self.cond.notify_all();
            } else {
                self.cond.notify_all();
            }
        }
    }

    fn into_results(self) -> (Vec<SearchHit>, Vec<SearchHit>) {
        let primary = self.primary.into_inner().unwrap_or_else(|e| e.into_inner());
        let similar = self.similar.into_inner().unwrap_or_else(|e| e.into_inner());
        (primary, similar)
    }
}

fn should_skip_raw(ent: &crate::files::RawDirEntry, show_hidden: bool) -> bool {
    if ent.is_reparse {
        return true;
    }
    if !show_hidden && ent.hidden {
        return true;
    }
    if ent.is_dir {
        let lower = ent.name.to_ascii_lowercase();
        if lower == "$recycle.bin" || lower == "system volume information" {
            return true;
        }
    }
    false
}

fn consider_raw(
    parsed: &ParsedQuery,
    scope: SearchScope,
    parent: &Path,
    ent: &crate::files::RawDirEntry,
) -> Option<SearchHit> {
    let is_dir = ent.is_dir;
    let name_lower = ent.name.to_lowercase();
    let ext = ent
        .path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let modified_secs = ent
        .modified
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    let path_lower = ent.path.to_string_lossy().to_lowercase();
    let size = if is_dir { 0 } else { ent.size };
    if !entry_filters_pass(
        parsed,
        &name_lower,
        &ext,
        is_dir,
        size,
        modified_secs,
        &ent.path,
    ) {
        return None;
    }
    let sim = name_match(parsed, &name_lower, &path_lower, scope)?;
    Some(SearchHit {
        path: ent.path.clone(),
        name: ent.name.clone(),
        parent: parent.to_path_buf(),
        is_dir,
        size,
        modified: ent.modified,
        similar: sim,
    })
}

fn finish_search(
    parsed: &ParsedQuery,
    scope: SearchScope,
    mut primary: Vec<SearchHit>,
    mut similar: Vec<SearchHit>,
) -> Vec<SearchHit> {
    // 子文件夹/整机：只有原文没有命中时才展示相似结果（Arke: Similar results 仅在没有原文匹配时直接出现）
    if scope != SearchScope::Current && !primary.is_empty() {
        similar.clear();
    }
    let newest_first = parsed.words.is_empty() && parsed.has_filters;
    if newest_first {
        primary.sort_by(|a, b| b.modified.cmp(&a.modified));
        similar.sort_by(|a, b| b.modified.cmp(&a.modified));
    } else if scope != SearchScope::Current {
        primary.sort_by_key(|a| a.name.to_lowercase());
    }
    primary.extend(similar);
    primary
}

fn quote_everything(value: &str) -> String {
    format!("\"{}\"", value.replace('"', ""))
}

/// 将筛选语法拆成 Everything 能稳定执行的候选查询；复杂筛选仍由本地规则二次校验。
fn everything_query(
    parsed: &ParsedQuery,
    scope: SearchScope,
    dir: Option<&Path>,
) -> Option<String> {
    if parsed.words.is_empty() || parsed.content_needle().is_some() {
        return None;
    }
    let mut parts: Vec<String> = parsed
        .words
        .iter()
        .map(|word| quote_everything(word))
        .collect();
    for ext in &parsed.ext {
        parts.push(format!("ext:{ext}"));
    }
    if parsed.kind_folder && !parsed.kind_file {
        parts.push("folder:".to_string());
    }
    if parsed.kind_file && !parsed.kind_folder {
        parts.push("file:".to_string());
    }
    for folder in &parsed.folder_words {
        parts.push(format!("path:{}", quote_everything(folder)));
    }
    if scope != SearchScope::Computer {
        let root = dir?;
        let value = root.to_string_lossy();
        if value.is_empty() {
            return None;
        }
        parts.push(format!(
            "path:{}",
            quote_everything(value.trim_end_matches('\\'))
        ));
    }
    Some(parts.join(" "))
}

fn path_key(path: &Path) -> String {
    crate::files::path_key(path)
        .trim_end_matches('\\')
        .to_string()
}

fn search_with_everything(
    parsed: &ParsedQuery,
    scope: SearchScope,
    dir: Option<&Path>,
    show_hidden: bool,
    cancel: &AtomicBool,
) -> Option<Vec<SearchHit>> {
    let query = everything_query(parsed, scope, dir)?;
    let raw = crate::everything::search(&query, MAX_RESULTS, cancel)?;
    let mut primary: Vec<SearchHit> = Vec::new();
    let mut similar: Vec<SearchHit> = Vec::new();
    for item in raw {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if !show_hidden && item.attributes & 0x2 != 0 {
            continue;
        }
        if item.attributes & 0x400 != 0 {
            continue;
        }
        let path = item.path;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.is_empty() || (!show_hidden && name.starts_with('.')) {
            continue;
        }
        let parent = path.parent().unwrap_or_else(|| Path::new("")).to_path_buf();
        if scope != SearchScope::Computer {
            let root = dir?;
            let root_key = path_key(root);
            let parent_key = path_key(&parent);
            let within = parent_key == root_key || parent_key.starts_with(&format!("{root_key}\\"));
            if !within || (scope == SearchScope::Current && parent_key != root_key) {
                continue;
            }
        }
        let is_dir = item.is_dir;
        if is_dir {
            let lower = name.to_ascii_lowercase();
            if lower == "$recycle.bin" || lower == "system volume information" {
                continue;
            }
        }
        let name_lower = name.to_lowercase();
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .map(|value| value.to_ascii_lowercase())
            .unwrap_or_default();
        let modified_secs = item
            .modified
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64);
        let path_lower = path.to_string_lossy().to_lowercase();
        let size = if is_dir { 0 } else { item.size };
        if !entry_filters_pass(
            parsed,
            &name_lower,
            &ext,
            is_dir,
            size,
            modified_secs,
            &path,
        ) {
            continue;
        }
        let Some(sim) = name_match(parsed, &name_lower, &path_lower, scope) else {
            continue;
        };
        let hit = SearchHit {
            path,
            name,
            parent,
            is_dir,
            size,
            modified: item.modified,
            similar: sim,
        };
        if sim {
            similar.push(hit);
        } else {
            primary.push(hit);
        }
        if primary.len() + similar.len() >= MAX_RESULTS {
            break;
        }
    }
    Some(finish_search(parsed, scope, primary, similar))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_filters_and_path_qualifier() {
        let q = parse_query(
            "'rprt type:image;video ext:png;jpg size:>1kb dm:today folder: content:\"due date\"",
        );
        assert!(q.exact);
        assert_eq!(q.words, vec!["rprt"]);
        assert_eq!(q.types, vec!["image", "video"]);
        assert_eq!(q.ext, vec!["png", "jpg"]);
        assert_eq!(q.size, Some((1025, u64::MAX)));
        assert!(q.modified.is_some());
        assert!(q.kind_folder);
        assert_eq!(q.content.as_deref(), Some("due date"));
        let q = parse_query("docs\\report");
        assert_eq!(q.text, "report");
        assert_eq!(q.folder_words, vec!["docs"]);
        assert_eq!(
            parse_size("1mb..10mb"),
            Some((1024 * 1024, 10 * 1024 * 1024))
        );
        assert_eq!(
            parse_size("large"),
            Some((1024 * 1024 + 1, 16 * 1024 * 1024))
        );
        assert!(parse_date("2026-11").is_some());
        assert!(parse_date("7d").is_some());
    }

    #[test]
    fn fuzzy_and_wildcard_matching() {
        assert!(fuzzy_subsequence("rprt", "report.txt"));
        assert!(!fuzzy_subsequence("tpr", "report"));
        assert!(wildcard_match("a*b", "a.txtb"));
        assert!(wildcard_match("??.txt", "ab.txt"));
        assert!(!wildcard_match("*.png", "a.jpg"));
    }
}
