//! Office 文档预览解析：DOCX 复用 docx 模块，XLSX / PPTX 使用 zip + 轻量 XML 读取（不调用 Office / COM）。
//! 旧版二进制 .doc / .xls / .ppt 仅提示使用系统 Office 编辑。

use std::io::Read;
use std::path::Path;

use crate::docx::{self, Block};

const MAX_XML_BYTES: usize = 24 * 1024 * 1024;
const MAX_XLSX_ROWS: usize = 100;
const MAX_XLSX_COLS: usize = 24;
const MAX_SLIDES: usize = 80;
const MAX_PPT_LINES: usize = 80;

#[derive(Clone, Debug, Default)]
pub struct XlsxPreview {
    pub sheet_name: String,
    pub sheet_count: usize,
    pub rows: Vec<Vec<String>>,
    pub truncated_rows: bool,
    pub truncated_cols: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PptxPreview {
    pub slides: Vec<Vec<String>>,
    pub truncated: bool,
}

#[derive(Clone, Debug)]
pub enum OfficeDoc {
    Docx(Vec<Block>),
    Xlsx(XlsxPreview),
    Pptx(PptxPreview),
    Legacy(String),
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
        "docx" => docx::load(path).map(OfficeDoc::Docx),
        "xlsx" => load_xlsx(path).map(OfficeDoc::Xlsx),
        "pptx" => load_pptx(path).map(OfficeDoc::Pptx),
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

fn load_xlsx(path: &Path) -> Result<XlsxPreview, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("打开表格失败：{e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("XLSX 解析失败：{e}"))?;

    let mut shared: Vec<String> = Vec::new();
    if let Some(xml) = read_part(&mut zip, "xl/sharedStrings.xml") {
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
    }

    let workbook = read_part(&mut zip, "xl/workbook.xml").unwrap_or_default();
    let rels = read_part(&mut zip, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let mut sheet_name = String::new();
    let mut sheet_count = 0usize;
    let mut rel_id: Option<String> = None;
    let mut pos = 0;
    while let Some((start, after, _)) = find_open_tag(&workbook, pos, "sheet") {
        let tag = &workbook[start..after];
        if sheet_count == 0 {
            sheet_name = tag_attr(tag, "name").unwrap_or_default();
            rel_id = tag_attr(tag, "id");
        }
        sheet_count += 1;
        pos = after;
    }

    let mut sheet_path: Option<String> = None;
    if let Some(rid) = &rel_id {
        let mut rpos = 0;
        while let Some((start, after, _)) = find_open_tag(&rels, rpos, "Relationship") {
            let tag = &rels[start..after];
            if tag_attr(tag, "Id").as_deref() == Some(rid.as_str()) {
                if let Some(target) = tag_attr(tag, "Target") {
                    let target = target.trim_start_matches('/');
                    if target.starts_with("xl/") {
                        sheet_path = Some(target.to_string());
                    } else {
                        let mut parts: Vec<&str> = Vec::new();
                        let joined = format!("xl/{target}");
                        for seg in joined.split('/') {
                            match seg {
                                "" | "." => {}
                                ".." => {
                                    parts.pop();
                                }
                                s => parts.push(s),
                            }
                        }
                        sheet_path = Some(parts.join("/"));
                    }
                }
                break;
            }
            rpos = after;
        }
    }
    if sheet_path.is_none() {
        let names: Vec<String> = zip
            .file_names()
            .filter_map(|n| n.ok().map(|s| s.into_owned()))
            .collect();
        sheet_path = names
            .into_iter()
            .find(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"));
    }
    let Some(sheet_path) = sheet_path else {
        return Ok(XlsxPreview {
            sheet_name,
            sheet_count,
            rows: Vec::new(),
            truncated_rows: false,
            truncated_cols: false,
        });
    };
    let Some(sheet_xml) = read_part(&mut zip, &sheet_path) else {
        return Err("无法读取工作表内容".into());
    };

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut max_cols = 0usize;
    let mut truncated_rows = false;
    let mut truncated_cols = false;
    let mut rpos = 0;
    while let Some((_, rafter, rself)) = find_open_tag(&sheet_xml, rpos, "row") {
        if rself {
            rpos = rafter;
            continue;
        }
        let Some(rend_rel) = sheet_xml[rafter..].find("</row>") else {
            break;
        };
        let rend = rafter + rend_rel;
        if rows.len() >= MAX_XLSX_ROWS {
            truncated_rows = true;
            break;
        }
        let row_inner = &sheet_xml[rafter..rend];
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
            max_cols = max_cols.max(col + 1);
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
    if max_cols > MAX_XLSX_COLS {
        max_cols = MAX_XLSX_COLS;
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut rows {
        row.resize(cols, String::new());
    }
    let _ = max_cols;
    Ok(XlsxPreview {
        sheet_name,
        sheet_count,
        rows,
        truncated_rows,
        truncated_cols,
    })
}

fn col_index(cell_ref: &str) -> usize {
    let mut n = 0usize;
    for c in cell_ref.chars().take_while(|c| c.is_ascii_alphabetic()) {
        n = n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    n.saturating_sub(1)
}

fn slide_number(name: &str) -> Option<u32> {
    name.strip_prefix("ppt/slides/slide")?
        .strip_suffix(".xml")?
        .parse()
        .ok()
}

fn load_pptx(path: &Path) -> Result<PptxPreview, String> {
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
    let mut slides: Vec<Vec<String>> = Vec::new();
    for (_, name) in slide_names {
        let Some(xml) = read_part(&mut zip, &name) else {
            continue;
        };
        let mut lines: Vec<String> = Vec::new();
        let mut ppos = 0;
        while let Some((_, pafter, pself)) = find_open_tag(&xml, ppos, "a:p") {
            if pself {
                ppos = pafter;
                continue;
            }
            let Some(pend_rel) = xml[pafter..].find("</a:p>") else {
                break;
            };
            let pend = pafter + pend_rel;
            let inner = &xml[pafter..pend];
            let mut line = String::new();
            let mut tpos = 0;
            while let Some((_, tafter, tself)) = find_open_tag(inner, tpos, "a:t") {
                if tself {
                    tpos = tafter;
                    continue;
                }
                if let Some(tend_rel) = inner[tafter..].find("</a:t>") {
                    let tend = tafter + tend_rel;
                    line.push_str(&xml_unescape(&inner[tafter..tend]));
                    tpos = tend + 6;
                } else {
                    break;
                }
            }
            if !line.trim().is_empty() {
                lines.push(line);
                if lines.len() >= MAX_PPT_LINES {
                    truncated = true;
                    break;
                }
            }
            ppos = pend + 6;
        }
        slides.push(lines);
    }
    Ok(PptxPreview { slides, truncated })
}

/// 调用系统“打开方式”对话框，让用户选择本机 Office 编辑软件打开文件。
pub fn open_as_with_editor(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = "openas\0".encode_utf16().collect();
    let file: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if res as isize <= 32 {
        Err(format!(
            "无法打开系统「打开方式」对话框（错误码 {}）",
            res as isize
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("onesoft_office_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let f = std::fs::File::create(&path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        for (n, content) in files {
            w.start_file(*n, opts).unwrap();
            w.write_all(content.as_bytes()).unwrap();
        }
        w.finish().unwrap();
        path
    }

    #[test]
    fn parses_minimal_xlsx_grid() {
        let path = make_zip(
            "sample.xlsx",
            &[
                ("xl/workbook.xml", r#"<workbook><sheets><sheet name="数据" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
                ("xl/_rels/workbook.xml.rels", r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#),
                ("xl/sharedStrings.xml", r#"<sst><si><t>名称</t></si><si><t>数量</t></si></sst>"#),
                ("xl/worksheets/sheet1.xml", r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>苹果</t></is></c><c r="B2"><v>42</v></c></row></sheetData></worksheet>"#),
            ],
        );
        let OfficeDoc::Xlsx(x) = load(&path).unwrap() else {
            panic!("expected xlsx");
        };
        assert_eq!(x.sheet_name, "数据");
        assert_eq!(x.sheet_count, 1);
        assert_eq!(x.rows.len(), 2);
        assert_eq!(x.rows[0], vec!["名称", "数量"]);
        assert_eq!(x.rows[1], vec!["苹果", "42"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn parses_minimal_pptx_slides() {
        let path = make_zip(
            "sample.pptx",
            &[(
                "ppt/slides/slide2.xml",
                r#"<p:sld><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>第二页 &amp; 内容</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            ), (
                "ppt/slides/slide1.xml",
                r#"<p:sld><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>标题一</a:t></a:r></a:p><a:p><a:r><a:t>要点</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            )],
        );
        let OfficeDoc::Pptx(p) = load(&path).unwrap() else {
            panic!("expected pptx");
        };
        assert_eq!(p.slides.len(), 2);
        assert_eq!(p.slides[0], vec!["标题一", "要点"]);
        assert_eq!(p.slides[1], vec!["第二页 & 内容"]);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
