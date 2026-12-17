//! Office 文档预览引擎：用 Rust 复刻 MarkItDown 的核心转换能力，
//! 把 DOCX / XLSX / PPTX 统一转换为 Markdown（文本结构 + 内嵌图片），不调用 Office / COM。
//! 旧版二进制 .doc / .xls / .ppt 仅提示使用系统 Office 编辑。

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use crate::docx::{self, Block, DocImage};
use crate::views::decode_image_png;

const MAX_XML_BYTES: usize = 24 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 24 * 1024 * 1024;
const MAX_IMAGE_SIDE: u32 = 1400;
const MAX_XLSX_SHEETS: usize = 20;
const MAX_XLSX_ROWS: usize = 200;
const MAX_XLSX_COLS: usize = 32;
const MAX_SLIDES: usize = 80;
const MAX_PPT_LINES: usize = 80;

#[derive(Clone, Debug)]
pub struct OfficeImage {
    pub png: Vec<u8>,
    pub alt: String,
}

#[derive(Clone, Debug, Default)]
pub struct ConvertedOffice {
    pub markdown: String,
    pub images: HashMap<String, OfficeImage>,
}

#[derive(Clone, Debug)]
pub enum OfficeDoc {
    Converted(ConvertedOffice),
    Legacy(String),
}

struct ImageCollector {
    images: HashMap<String, OfficeImage>,
    next: usize,
}

impl ImageCollector {
    fn new() -> Self {
        Self {
            images: HashMap::new(),
            next: 0,
        }
    }

    fn add_raw(&mut self, bytes: &[u8], alt: &str, _source: &str) -> Option<String> {
        let (png, _, _) = decode_image_png(bytes, MAX_IMAGE_SIDE)?;
        self.next += 1;
        let id = format!("img{}", self.next);
        self.images.insert(
            id.clone(),
            OfficeImage {
                png,
                alt: alt.trim().to_string(),
            },
        );
        Some(id)
    }
}

fn md_alt(alt: &str, fallback: &str) -> String {
    let cleaned: String = alt
        .chars()
        .map(|c| match c {
            '\r' | '\n' | '[' | ']' => ' ',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned.to_string()
    }
}

fn image_markdown(id: &str, alt: &str, fallback: &str) -> String {
    format!(
        "\n![{}](omall-office://{})\n\n",
        md_alt(alt, fallback),
        id
    )
}

pub fn format_label(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "doc" | "docx" => "Word 文档",
        "xls" | "xlsx" => "Excel 表格",
        "ppt" | "pptx" => "PowerPoint 演示",
        _ => "Office 文档",
    }
}

pub fn load(path: &Path) -> Result<OfficeDoc, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "docx" => load_docx(path).map(OfficeDoc::Converted),
        "xlsx" => load_xlsx(path).map(OfficeDoc::Converted),
        "pptx" => load_pptx(path).map(OfficeDoc::Converted),
        "doc" | "xls" | "ppt" => Ok(OfficeDoc::Legacy(format!(
            "旧版二进制 Office 格式（.{ext}）暂不支持内嵌预览，请点击菜单栏「编辑」选择系统 Office 编辑软件打开"
        ))),
        _ => Err(format!("不支持的 Office 格式：.{ext}")),
    }
}

fn read_part(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    let f = zip.by_name(name).ok()?;
    if f.size() as usize > MAX_XML_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    f.take(MAX_XML_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > MAX_XML_BYTES {
        return None;
    }
    let text = crate::encoding::decode_text(&bytes);
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

fn read_binary(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<Vec<u8>> {
    let f = zip.by_name(name).ok()?;
    if f.size() as usize > MAX_IMAGE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    f.take(MAX_IMAGE_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    Some(bytes)
}

fn parent_dir(part: &str) -> &str {
    part.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
}

fn rels_path_for(part: &str) -> Option<String> {
    let (dir, file) = part.rsplit_once('/')?;
    Some(format!("{dir}/_rels/{file}.rels"))
}

fn normalize_part(base: &str, target: &str) -> Option<String> {
    let target = target.trim();
    if target.is_empty() || target.contains("://") {
        return None;
    }
    let joined = if let Some(rest) = target.strip_prefix('/') {
        rest.to_string()
    } else if base.is_empty() {
        target.to_string()
    } else {
        format!("{base}/{target}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn parse_relationships(xml: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut pos = 0;
    while let Some((start, after, _)) = find_open_tag(xml, pos, "Relationship") {
        let tag = &xml[start..after];
        if let (Some(id), Some(target)) = (tag_attr(tag, "Id"), tag_attr(tag, "Target")) {
            map.insert(id, target);
        }
        pos = after;
    }
    map
}

fn xml_unescape(src: &str) -> String {
    if !src.contains('&') {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let ch = src[i..].chars().next().unwrap();
        if ch != '&' {
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let Some(semi) = src[i..].find(';') else {
            out.push('&');
            i += 1;
            continue;
        };
        let ent = &src[i + 1..i + semi];
        let decoded = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(c) = decoded {
            out.push(c);
            i += semi + 1;
        } else {
            out.push('&');
            i += 1;
        }
    }
    out
}

/// 查找 `<name ...>` / `<name .../>` 起始标签，返回 (标签起点, '>' 之后位置, 是否自闭合)。
fn find_open_tag(xml: &str, from: usize, name: &str) -> Option<(usize, usize, bool)> {
    let pat = format!("<{name}");
    let mut idx = from;
    while let Some(rel) = xml[idx..].find(&pat) {
        let start = idx + rel;
        let after_name = start + pat.len();
        let next = xml[after_name..].chars().next();
        if let Some(c) = next
            && !(c == '>' || c == '/' || c.is_whitespace())
        {
            idx = after_name;
            continue;
        }
        let bytes = xml.as_bytes();
        let mut i = after_name;
        let mut quote = None;
        while i < bytes.len() {
            let b = bytes[i];
            match quote {
                Some(q) if b == q => quote = None,
                None if b == b'"' || b == b'\'' => quote = Some(b),
                None if b == b'>' => break,
                _ => {}
            }
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let self_closing = xml[after_name..i].trim_end().ends_with('/');
        return Some((start, i + 1, self_closing));
    }
    None
}

fn tag_attr(tag: &str, name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut i = 1;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/' {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let ks = i;
        while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
            i += 1;
        }
        let key = &tag[ks..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            break;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        i += 1;
        let vs = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        let val = &tag[vs..i.min(tag.len())];
        if i < bytes.len() {
            i += 1;
        }
        let local = key.rsplit(':').next().unwrap_or(key);
        if key.eq_ignore_ascii_case(name) || local.eq_ignore_ascii_case(name) {
            return Some(xml_unescape(val));
        }
    }
    None
}

fn collect_text_tags(xml: &str, tag: &str) -> String {
    let mut out = String::new();
    let mut pos = 0;
    let close = format!("</{tag}>");
    while let Some((_, after, self_closing)) = find_open_tag(xml, pos, tag) {
        if self_closing {
            pos = after;
            continue;
        }
        if let Some(end) = xml[after..].find(&close) {
            out.push_str(&xml_unescape(&xml[after..after + end]));
            pos = after + end + close.len();
        } else {
            break;
        }
    }
    out
}

fn escape_md(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '\\' | '*' | '_' | '`' | '[' | ']' | '#' | '<' | '>' | '|' => {
                out.push('\\');
                out.push(ch);
            }
            '\r' => {}
            '\n' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

// ---------------- DOCX ----------------

fn docx_md(blocks: &[Block], images: &mut ImageCollector) -> String {
    let mut md = String::new();
    for block in blocks {
        match block {
            Block::Heading { level, spans } => {
                let hashes = "#".repeat((*level).clamp(1, 6) as usize);
                md.push_str(&hashes);
                md.push(' ');
                md.push_str(&docx_spans_md(spans));
                md.push_str("\n\n");
            }
            Block::Paragraph(spans) => {
                let text = docx_spans_md(spans);
                if !text.trim().is_empty() {
                    md.push_str(&text);
                    md.push_str("\n\n");
                }
            }
            Block::ListItem { depth, spans } => {
                for _ in 0..*depth {
                    md.push_str("  ");
                }
                md.push_str("- ");
                md.push_str(&docx_spans_md(spans));
                md.push('\n');
            }
            Block::Table(rows) => {
                if rows.is_empty() {
                    continue;
                }
                let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                if cols == 0 {
                    continue;
                }
                let cells = |row: &Vec<Vec<crate::docx::Span>>| -> Vec<String> {
                    (0..cols)
                        .map(|i| row.get(i).map(|s| docx_spans_md(s)).unwrap_or_default())
                        .collect()
                };
                md.push_str(&table_row(&cells(&rows[0])));
                let sep: Vec<String> = (0..cols).map(|_| "---".to_string()).collect();
                md.push_str(&table_row(&sep));
                for row in rows.iter().skip(1) {
                    md.push_str(&table_row(&cells(row)));
                }
                md.push('\n');
            }
            Block::Image(img) => {
                let DocImage { data, alt, .. } = img;
                match images.add_raw(data, alt, "word/media") {
                    Some(id) => md.push_str(&image_markdown(&id, alt, "Word 图片")),
                    None => {
                        let label = md_alt(alt, "图片");
                        md.push_str(&format!("\n> [图片无法解码：{label}]\n\n"));
                    }
                }
            }
        }
    }
    if md.trim().is_empty() {
        "（空文档）".to_string()
    } else {
        md
    }
}

fn docx_spans_md(spans: &[crate::docx::Span]) -> String {
    let mut out = String::new();
    for span in spans {
        let text = escape_md(&span.text);
        if text.is_empty() {
            continue;
        }
        if span.bold && span.italic {
            out.push_str("***");
            out.push_str(&text);
            out.push_str("***");
        } else if span.bold {
            out.push_str("**");
            out.push_str(&text);
            out.push_str("**");
        } else if span.italic {
            out.push('*');
            out.push_str(&text);
            out.push('*');
        } else {
            out.push_str(&text);
        }
    }
    out
}

fn table_row(cells: &[String]) -> String {
    let mut line = String::from("|");
    for cell in cells {
        line.push(' ');
        line.push_str(cell);
        line.push_str(" |");
    }
    line.push('\n');
    line
}

fn load_docx(path: &Path) -> Result<ConvertedOffice, String> {
    let blocks = docx::load(path)?;
    let mut images = ImageCollector::new();
    let markdown = docx_md(&blocks, &mut images);
    Ok(ConvertedOffice {
        markdown,
        images: images.images,
    })
}

// ---------------- XLSX ----------------

fn col_index(cell_ref: &str) -> usize {
    let mut n = 0usize;
    for c in cell_ref.chars().take_while(|c| c.is_ascii_alphabetic()) {
        n = n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    n.saturating_sub(1)
}

fn parse_shared_strings(zip: &mut zip::ZipArchive<std::fs::File>) -> Vec<String> {
    let mut shared = Vec::new();
    let Some(xml) = read_part(zip, "xl/sharedStrings.xml") else {
        return shared;
    };
    let mut pos = 0;
    while let Some((_, after, self_closing)) = find_open_tag(&xml, pos, "si") {
        if self_closing {
            shared.push(String::new());
            pos = after;
            continue;
        }
        let Some(end) = xml[after..].find("</si>") else {
            break;
        };
        let inner = &xml[after..after + end];
        shared.push(collect_text_tags(inner, "t"));
        pos = after + end + 5;
    }
    shared
}

fn parse_xlsx_sheet(
    xml: &str,
    shared: &[String],
) -> (Vec<Vec<String>>, bool, bool) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut truncated_rows = false;
    let mut truncated_cols = false;
    let mut rpos = 0;
    while let Some((_, rafter, rself)) = find_open_tag(xml, rpos, "row") {
        if rself {
            rpos = rafter;
            continue;
        }
        let Some(rend_rel) = xml[rafter..].find("</row>") else {
            break;
        };
        let rend = rafter + rend_rel;
        if rows.len() >= MAX_XLSX_ROWS {
            truncated_rows = true;
            break;
        }
        let row_inner = &xml[rafter..rend];
        let mut cells: Vec<(usize, String)> = Vec::new();
        let mut cpos = 0;
        while let Some((cs, cafter, cself)) = find_open_tag(row_inner, cpos, "c") {
            let tag = &row_inner[cs..cafter];
            let (content, next_pos) = if cself {
                (String::new(), cafter)
            } else if let Some(cend) = row_inner[cafter..].find("</c>") {
                (
                    row_inner[cafter..cafter + cend].to_string(),
                    cafter + cend + 4,
                )
            } else {
                break;
            };
            let col = tag_attr(tag, "r")
                .map(|r| col_index(&r))
                .unwrap_or(cells.len());
            if col >= MAX_XLSX_COLS {
                truncated_cols = true;
                cpos = next_pos;
                continue;
            }
            let kind = tag_attr(tag, "t").unwrap_or_default();
            let value = match kind.as_str() {
                "s" => {
                    let idx = collect_text_tags(&content, "v")
                        .trim()
                        .parse::<usize>()
                        .ok();
                    idx.and_then(|i| shared.get(i).cloned()).unwrap_or_default()
                }
                "inlineStr" => collect_text_tags(&content, "t"),
                _ => collect_text_tags(&content, "v"),
            };
            cells.push((col, value));
            cpos = next_pos;
        }
        let count = cells.iter().map(|(c, _)| c + 1).max().unwrap_or(0).min(MAX_XLSX_COLS);
        let mut row = vec![String::new(); count];
        for (c, v) in cells {
            if c < row.len() {
                row[c] = v;
            }
        }
        rows.push(row);
        rpos = rend + 6;
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut rows {
        row.resize(cols, String::new());
    }
    (rows, truncated_rows, truncated_cols)
}

fn xlsx_sheet_md(
    name: &str,
    rows: &[Vec<String>],
    truncated_rows: bool,
    truncated_cols: bool,
) -> String {
    let mut md = format!("## {name}\n\n");
    if truncated_rows || truncated_cols {
        md.push_str(&format!(
            "> 仅预览前 {MAX_XLSX_ROWS} 行 / {MAX_XLSX_COLS} 列\n\n"
        ));
    }
    if rows.is_empty() {
        md.push_str("（空工作表）\n\n");
        return md;
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut header: Vec<String> = vec!["#".to_string()];
    for i in 0..cols {
        header.push(((b'A' + (i % 26) as u8) as char).to_string());
    }
    md.push_str(&table_row(&header));
    let sep: Vec<String> = (0..=cols).map(|_| "---".to_string()).collect();
    md.push_str(&table_row(&sep));
    for (ri, row) in rows.iter().enumerate() {
        let mut cells: Vec<String> = vec![format!("{}", ri + 1)];
        for ci in 0..cols {
            cells.push(row.get(ci).map(|v| escape_md(v)).unwrap_or_default());
        }
        md.push_str(&table_row(&cells));
    }
    md.push('\n');
    md
}

fn collect_xlsx_sheet_images(
    zip: &mut zip::ZipArchive<std::fs::File>,
    sheet_path: &str,
    sheet_xml: &str,
    images: &mut ImageCollector,
) -> Vec<String> {
    let mut ids = Vec::new();
    let mut pos = 0;
    let mut seen_drawings: Vec<String> = Vec::new();
    while let Some((start, after, _)) = find_open_tag(sheet_xml, pos, "drawing") {
        pos = after;
        let Some(rid) = tag_attr(&sheet_xml[start..after], "id") else {
            continue;
        };
        let Some(sheet_rels_path) = rels_path_for(sheet_path) else {
            continue;
        };
        let Some(sheet_rels_xml) = read_part(zip, &sheet_rels_path) else {
            continue;
        };
        let sheet_rels = parse_relationships(&sheet_rels_xml);
        let Some(target) = sheet_rels.get(&rid) else {
            continue;
        };
        let Some(drawing_path) = normalize_part(parent_dir(sheet_path), target) else {
            continue;
        };
        if seen_drawings.contains(&drawing_path) {
            continue;
        }
        seen_drawings.push(drawing_path.clone());
        let Some(drawing_xml) = read_part(zip, &drawing_path) else {
            continue;
        };
        let drawing_rels = rels_path_for(&drawing_path)
            .and_then(|p| read_part(zip, &p))
            .map(|xml| parse_relationships(&xml))
            .unwrap_or_default();
        let mut bpos = 0;
        while let Some((bs, ba, _)) = find_open_tag(&drawing_xml, bpos, "a:blip") {
            let tag = &drawing_xml[bs..ba];
            bpos = ba;
            let Some(embed) = tag_attr(tag, "embed") else {
                continue;
            };
            let Some(target) = drawing_rels.get(&embed) else {
                continue;
            };
            let Some(media_path) = normalize_part(parent_dir(&drawing_path), target) else {
                continue;
            };
            let Some(bytes) = read_binary(zip, &media_path) else {
                continue;
            };
            if let Some(id) = images.add_raw(&bytes, "工作表图片", &media_path) {
                ids.push(id);
            }
        }
    }
    ids
}

fn load_xlsx(path: &Path) -> Result<ConvertedOffice, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("打开表格失败：{e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("XLSX 解析失败：{e}"))?;
    let shared = parse_shared_strings(&mut zip);
    let workbook = read_part(&mut zip, "xl/workbook.xml").unwrap_or_default();
    let book_rels = read_part(&mut zip, "xl/_rels/workbook.xml.rels")
        .map(|xml| parse_relationships(&xml))
        .unwrap_or_default();

    let mut sheet_defs: Vec<(String, Option<String>)> = Vec::new();
    let mut pos = 0;
    let mut index = 0usize;
    while let Some((start, after, _)) = find_open_tag(&workbook, pos, "sheet") {
        let tag = &workbook[start..after];
        let name = tag_attr(tag, "name").unwrap_or_else(|| format!("Sheet{}", index + 1));
        let rid = tag_attr(tag, "id");
        sheet_defs.push((name, rid));
        index += 1;
        pos = after;
    }
    if sheet_defs.is_empty() {
        sheet_defs.push(("Sheet1".into(), None));
    }
    let sheet_count = sheet_defs.len();

    let mut md = String::new();
    let mut images = ImageCollector::new();
    if sheet_count > MAX_XLSX_SHEETS {
        md.push_str(&format!(
            "> 共 {sheet_count} 个工作表，仅预览前 {MAX_XLSX_SHEETS} 个\n\n"
        ));
    }
    for (si, (name, rid)) in sheet_defs.iter().take(MAX_XLSX_SHEETS).enumerate() {
        let mut sheet_path = rid
            .as_ref()
            .and_then(|id| book_rels.get(id))
            .and_then(|target| normalize_part("xl", target));
        if sheet_path.is_none() {
            sheet_path = Some(format!("xl/worksheets/sheet{}.xml", si + 1));
        }
        let Some(sheet_path) = sheet_path else {
            continue;
        };
        let Some(sheet_xml) = read_part(&mut zip, &sheet_path) else {
            continue;
        };
        let (rows, tr, tc) = parse_xlsx_sheet(&sheet_xml, &shared);
        md.push_str(&xlsx_sheet_md(name, &rows, tr, tc));
        let pic_ids = collect_xlsx_sheet_images(&mut zip, &sheet_path, &sheet_xml, &mut images);
        for id in pic_ids {
            let alt = images
                .images
                .get(&id)
                .map(|i| i.alt.clone())
                .unwrap_or_default();
            md.push_str(&image_markdown(&id, &alt, "工作表图片"));
        }
    }
    if sheet_count > MAX_XLSX_SHEETS {
        md.push_str(&format!("> 其余 {} 个工作表未预览\n", sheet_count - MAX_XLSX_SHEETS));
    }
    Ok(ConvertedOffice {
        markdown: md.trim_end().to_string(),
        images: images.images,
    })
}

// ---------------- PPTX ----------------

fn slide_number(name: &str) -> Option<u32> {
    name.strip_prefix("ppt/slides/slide")?
        .strip_suffix(".xml")?
        .parse()
        .ok()
}

fn strip_ranges(xml: &str, ranges: &[(usize, usize)]) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut last = 0usize;
    for &(start, end) in ranges {
        if start >= last && end <= xml.len() {
            out.push_str(&xml[last..start]);
            last = end;
        }
    }
    out.push_str(&xml[last..]);
    out
}

fn parse_pptx_table(frag: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut pos = 0;
    let row_close = "</a:tr>";
    while let Some((_, after, self_closing)) = find_open_tag(frag, pos, "a:tr") {
        if self_closing {
            pos = after;
            continue;
        }
        let Some(end_rel) = frag[after..].find(row_close) else {
            break;
        };
        let end = after + end_rel;
        let inner = &frag[after..end];
        let mut row = Vec::new();
        let mut cpos = 0;
        let cell_close = "</a:tc>";
        while let Some((_, cafter, cself)) = find_open_tag(inner, cpos, "a:tc") {
            if cself {
                cpos = cafter;
                continue;
            }
            let Some(cend_rel) = inner[cafter..].find(cell_close) else {
                break;
            };
            let cend = cafter + cend_rel;
            let cell = &inner[cafter..cend];
            let text = collect_text_tags(cell, "a:t");
            row.push(text.replace(['\r', '\n'], " ").trim().to_string());
            cpos = cend + cell_close.len();
        }
        if !row.is_empty() {
            rows.push(row);
        }
        pos = end + row_close.len();
    }
    rows
}

fn load_pptx(path: &Path) -> Result<ConvertedOffice, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("打开演示文稿失败：{e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("PPTX 解析失败：{e}"))?;
    let all_names: Vec<String> = zip
        .file_names()
        .filter_map(|n| n.ok().map(|s| s.into_owned()))
        .collect();
    let mut slide_names: Vec<(u32, String)> = all_names
        .into_iter()
        .filter_map(|n| slide_number(&n).map(|num| (num, n)))
        .collect();
    slide_names.sort_by_key(|(n, _)| *n);
    let mut truncated = false;
    if slide_names.len() > MAX_SLIDES {
        slide_names.truncate(MAX_SLIDES);
        truncated = true;
    }

    let mut md = String::new();
    let mut images = ImageCollector::new();
    for (idx, (_, name)) in slide_names.iter().enumerate() {
        let Some(xml) = read_part(&mut zip, name) else {
            continue;
        };
        md.push_str(&format!("## 幻灯片 {}\n\n", idx + 1));
        let slide_rels = rels_path_for(name)
            .and_then(|p| read_part(&mut zip, &p))
            .map(|xml| parse_relationships(&xml))
            .unwrap_or_default();

        let mut tables: Vec<Vec<Vec<String>>> = Vec::new();
        let mut table_ranges: Vec<(usize, usize)> = Vec::new();
        let mut tpos = 0;
        let tbl_close = "</a:tbl>";
        while let Some((ts, ta, tself)) = find_open_tag(&xml, tpos, "a:tbl") {
            if tself {
                tpos = ta;
                continue;
            }
            let Some(tend_rel) = xml[ta..].find(tbl_close) else {
                break;
            };
            let tend = ta + tend_rel + tbl_close.len();
            let frag = &xml[ts..tend];
            let rows = parse_pptx_table(frag);
            if !rows.is_empty() {
                tables.push(rows);
            }
            table_ranges.push((ts, tend));
            tpos = tend;
        }

        let img_ranges = table_ranges;
        let mut pic_ranges: Vec<(usize, usize)> = Vec::new();
        let mut image_count = 0usize;
        let mut ppos = 0;
        let pic_close = "</p:pic>";
        while let Some((ps, pa, pself)) = find_open_tag(&xml, ppos, "p:pic") {
            if pself {
                ppos = pa;
                continue;
            }
            let Some(pend_rel) = xml[pa..].find(pic_close) else {
                break;
            };
            let pend = pa + pend_rel + pic_close.len();
            pic_ranges.push((ps, pend));
            image_count += 1;
            let frag = &xml[ps..pend];
            let alt = find_open_tag(frag, 0, "p:cNvPr")
                .map(|(s, a, _)| {
                    let tag = &frag[s..a];
                    tag_attr(tag, "descr")
                        .filter(|v| !v.trim().is_empty())
                        .or_else(|| tag_attr(tag, "name"))
                        .unwrap_or_default()
                })
                .unwrap_or_default();
            if let Some((bs, ba, _)) = find_open_tag(frag, 0, "a:blip")
                && let Some(embed) = tag_attr(&frag[bs..ba], "embed")
                && let Some(target) = slide_rels.get(&embed)
                && let Some(media_path) = normalize_part("ppt/slides", target)
                && let Some(bytes) = read_binary(&mut zip, &media_path)
                && let Some(id) = images.add_raw(&bytes, &alt, &media_path)
            {
                md.push_str(&image_markdown(&id, &alt, "幻灯片图片"));
            }
            ppos = pend;
        }

        let mut blank_ranges = img_ranges;
        blank_ranges.extend(pic_ranges);
        blank_ranges.sort_by_key(|r| r.0);
        let text_xml = strip_ranges(&xml, &blank_ranges);

        let mut lines: Vec<String> = Vec::new();
        let mut line_truncated = false;
        let mut lpos = 0;
        let p_close = "</a:p>";
        let t_close = "</a:t>";
        while let Some((_, lafter, lself)) = find_open_tag(&text_xml, lpos, "a:p") {
            if lself {
                lpos = lafter;
                continue;
            }
            let Some(lend_rel) = text_xml[lafter..].find(p_close) else {
                break;
            };
            let lend = lafter + lend_rel;
            let inner = &text_xml[lafter..lend];
            let mut line = String::new();
            let mut tpos2 = 0;
            while let Some((_, tafter, tself)) = find_open_tag(inner, tpos2, "a:t") {
                if tself {
                    tpos2 = tafter;
                    continue;
                }
                if let Some(tend_rel) = inner[tafter..].find(t_close) {
                    let tend = tafter + tend_rel;
                    line.push_str(&xml_unescape(&inner[tafter..tend]));
                    tpos2 = tend + t_close.len();
                } else {
                    break;
                }
            }
            if !line.trim().is_empty() {
                lines.push(line);
                if lines.len() >= MAX_PPT_LINES {
                    line_truncated = true;
                    break;
                }
            }
            lpos = lend + p_close.len();
        }
        if lines.is_empty() && tables.is_empty() && image_count == 0 {
            md.push_str("（本页无文本）\n\n");
        }
        for (li, line) in lines.iter().enumerate() {
            if li == 0 {
                md.push_str("### ");
                md.push_str(&escape_md(line));
                md.push_str("\n\n");
            } else {
                md.push_str(&escape_md(line));
                md.push_str("\n\n");
            }
        }
        for rows in &tables {
            let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
            if cols == 0 {
                continue;
            }
            let cell_md = |row: &Vec<String>| -> Vec<String> {
                (0..cols)
                    .map(|i| row.get(i).map(|v| escape_md(v)).unwrap_or_default())
                    .collect()
            };
            md.push_str(&table_row(&cell_md(&rows[0])));
            let sep: Vec<String> = (0..cols).map(|_| "---".to_string()).collect();
            md.push_str(&table_row(&sep));
            for row in rows.iter().skip(1) {
                md.push_str(&table_row(&cell_md(row)));
            }
            md.push('\n');
        }
        if line_truncated {
            md.push_str(&format!("> 仅预览前 {MAX_PPT_LINES} 行文字\n\n"));
        }
    }
    if truncated {
        md.push_str(&format!("> 仅预览前 {MAX_SLIDES} 页\n"));
    }
    if md.trim().is_empty() {
        md.push_str("（演示文稿没有可预览的内容）");
    }
    Ok(ConvertedOffice {
        markdown: md.trim_end().to_string(),
        images: images.images,
    })
}

/// 调用系统“打开方式”对话框，让用户选择本机 Office 编辑软件打开文件。
pub fn open_as_with_editor(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        crate::files::open_with_dialog(path)
    }
    #[cfg(target_os = "macos")]
    {
        // macOS 无“打开方式”系统对话框，交给默认应用打开
        crate::files::open_with_system(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(name: &str, files: &[(&str, Vec<u8>)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("omall_office_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let f = std::fs::File::create(&path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        for (n, content) in files {
            w.start_file(*n, opts).unwrap();
            w.write_all(content).unwrap();
        }
        w.finish().unwrap();
        path
    }

    fn make_text_zip(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let converted: Vec<(&str, Vec<u8>)> = files
            .iter()
            .map(|(n, c)| (*n, c.as_bytes().to_vec()))
            .collect();
        make_zip(name, &converted)
    }

    fn tiny_png() -> Vec<u8> {
        crate::samples::encode_png(&image::DynamicImage::new_rgba8(4, 4))
    }

    #[test]
    fn parses_minimal_xlsx_grid() {
        let path = make_text_zip(
            "sample.xlsx",
            &[
                ("xl/workbook.xml", r#"<workbook><sheets><sheet name="数据" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
                ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#),
                ("xl/sharedStrings.xml", r#"<sst><si><t>名称</t></si><si><t>数量</t></si></sst>"#),
                ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>苹果</t></is></c><c r="B2"><v>42</v></c></row></sheetData></worksheet>"#),
            ],
        );
        let OfficeDoc::Converted(doc) = load(&path).unwrap() else {
            panic!("expected converted xlsx");
        };
        assert!(doc.markdown.contains("## 数据"));
        assert!(doc.markdown.contains("苹果"));
        assert!(doc.markdown.contains("42"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn parses_minimal_pptx_slides() {
        let path = make_text_zip(
            "sample.pptx",
            &[(
                "ppt/slides/slide2.xml",
                r#"<p:sld><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>第二页 &amp; 内容</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            ), (
                "ppt/slides/slide1.xml",
                r#"<p:sld><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>标题一</a:t></a:r></a:p><a:p><a:r><a:t>要点</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            )],
        );
        let OfficeDoc::Converted(doc) = load(&path).unwrap() else {
            panic!("expected converted pptx");
        };
        assert!(doc.markdown.contains("标题一"));
        assert!(doc.markdown.contains("要点"));
        assert!(doc.markdown.contains("第二页 & 内容"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn docx_embedded_image_becomes_markdown_image() {
        let document = r#"<w:document><w:body><w:p><w:r><w:t>前文</w:t></w:r><w:r><w:drawing><wp:inline><wp:docPr id="1" name="图1" descr="示例图"/><wp:extent cx="1905000" cy="952500"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rIdImg1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r><w:r><w:t>后文</w:t></w:r></w:p></w:body></w:document>"#;
        let rels = r#"<Relationships><Relationship Id="rIdImg1" Target="media/image1.png"/></Relationships>"#;
        let path = make_zip(
            "sample_img.docx",
            &[
                ("word/document.xml", document.as_bytes().to_vec()),
                ("word/_rels/document.xml.rels", rels.as_bytes().to_vec()),
                ("word/media/image1.png", tiny_png()),
            ],
        );
        let OfficeDoc::Converted(doc) = load(&path).unwrap() else {
            panic!("expected converted docx");
        };
        assert!(doc.markdown.contains("前文"));
        assert!(doc.markdown.contains("后文"));
        assert!(doc.markdown.contains("![示例图](omall-office://img1)"), "{}", doc.markdown);
        assert_eq!(doc.images.len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn xlsx_drawing_image_becomes_markdown_image() {
        let path = make_zip(
            "sample_xlsx_img.xlsx",
            &[
                ("xl/workbook.xml", r#"<workbook><sheets><sheet name="图表" sheetId="1" r:id="rId1"/></sheets></workbook>"#.as_bytes().to_vec()),
                ("xl/_rels/workbook.xml.rels", br#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#.to_vec()),
                ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>数据</t></is></c></row></sheetData><drawing r:id="rIdD"/></worksheet>"#.as_bytes().to_vec()),
                ("xl/worksheets/_rels/sheet1.xml.rels", br#"<Relationships><Relationship Id="rIdD" Target="../drawings/drawing1.xml"/></Relationships>"#.to_vec()),
                ("xl/drawings/drawing1.xml", br#"<xdr:wsDr><xdr:twoCellAnchor><xdr:pic><xdr:blipFill><a:blip r:embed="rIdImg"/></xdr:blipFill></xdr:pic></xdr:twoCellAnchor></xdr:wsDr>"#.to_vec()),
                ("xl/drawings/_rels/drawing1.xml.rels", br#"<Relationships><Relationship Id="rIdImg" Target="../media/image1.png"/></Relationships>"#.to_vec()),
                ("xl/media/image1.png", tiny_png()),
            ],
        );
        let OfficeDoc::Converted(doc) = load(&path).unwrap() else {
            panic!("expected converted xlsx");
        };
        assert!(doc.markdown.contains("![工作表图片](omall-office://img1)"), "{}", doc.markdown);
        assert_eq!(doc.images.len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn pptx_picture_becomes_markdown_image() {
        let slide = r#"<p:sld><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>图文</a:t></a:r></a:p></p:txBody></p:sp><p:pic><p:nvPicPr><p:cNvPr id="2" name="图片 1" descr="配图"/></p:nvPicPr><p:blipFill><a:blip r:embed="rIdP"/></p:blipFill></p:pic></p:spTree></p:cSld></p:sld>"#;
        let rels = r#"<Relationships><Relationship Id="rIdP" Target="../media/image1.png"/></Relationships>"#;
        let path = make_zip(
            "sample_pptx_img.pptx",
            &[
                ("ppt/slides/slide1.xml", slide.as_bytes().to_vec()),
                ("ppt/slides/_rels/slide1.xml.rels", rels.as_bytes().to_vec()),
                ("ppt/media/image1.png", tiny_png()),
            ],
        );
        let OfficeDoc::Converted(doc) = load(&path).unwrap() else {
            panic!("expected converted pptx");
        };
        assert!(doc.markdown.contains("图文"));
        assert!(doc.markdown.contains("![配图](omall-office://img1)"), "{}", doc.markdown);
        assert_eq!(doc.images.len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
