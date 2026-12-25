//! 轻量 DOCX（WordprocessingML）解析：提取标题、段落、列表、表格与粗体/斜体片段，供文件管理预览面板使用。
//! 仅依赖现有 zip 能力，不调用 Office / COM，也不执行任何第三方代码。

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocImage {
    pub data: Vec<u8>,
    pub alt: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading { level: u8, spans: Vec<Span> },
    Paragraph(Vec<Span>),
    ListItem { depth: u8, spans: Vec<Span> },
    Table(Vec<Vec<Vec<Span>>>),
    Image(DocImage),
}

const MAX_DOC_XML: usize = 32 * 1024 * 1024;
const MAX_DOC_IMAGE: usize = 32 * 1024 * 1024;
const MAX_DOC_MEDIA_TOTAL: usize = 160 * 1024 * 1024;

pub fn load(path: &Path) -> Result<Vec<Block>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("无法打开文档：{e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("DOCX 解析失败：{e}"))?;
    let styles = read_part(&mut zip, "word/styles.xml")
        .map(|xml| parse_styles(&xml))
        .unwrap_or_default();
    let rels = read_part(&mut zip, "word/_rels/document.xml.rels")
        .map(|xml| parse_rels(&xml))
        .unwrap_or_default();
    let xml = read_part(&mut zip, "word/document.xml")
        .ok_or_else(|| "不是有效的 DOCX 文档（缺少 word/document.xml）".to_string())?;
    let mut media: HashMap<String, Vec<u8>> = HashMap::new();
    let mut total = 0usize;
    for part in rels.values() {
        if media.contains_key(part) || total >= MAX_DOC_MEDIA_TOTAL {
            continue;
        }
        if let Some(bytes) = read_binary(&mut zip, part, MAX_DOC_IMAGE) {
            total = total.saturating_add(bytes.len());
            media.insert(part.clone(), bytes);
        }
    }
    Ok(parse_document_full(&xml, &styles, &rels, &media))
}

/// 读取 zip 内二进制条目，超过 limit 直接拒绝（防止压缩炸弹）。
pub(crate) fn read_zip_binary(
    zip: &mut zip::ZipArchive<std::fs::File>,
    name: &str,
    limit: usize,
) -> Option<Vec<u8>> {
    let f = zip.by_name(name).ok()?;
    if f.size() as usize > limit {
        return None;
    }
    let mut bytes = Vec::new();
    f.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > limit {
        return None;
    }
    Some(bytes)
}

fn read_binary(
    zip: &mut zip::ZipArchive<std::fs::File>,
    name: &str,
    limit: usize,
) -> Option<Vec<u8>> {
    read_zip_binary(zip, name, limit)
}

/// 规范化 Office 包内相对路径（支持空 base，越出根目录的 `..` 逐级弹出）。
pub(crate) fn normalize_zip_part(base: &str, target: &str) -> Option<String> {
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

fn normalize_part(base: &str, target: &str) -> Option<String> {
    normalize_zip_part(base, target)
}

fn parse_rels(xml: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for tok in Tokenizer::new(xml) {
        if let Tok::Start { name, attrs, .. } = tok
            && name == "Relationship"
            && let Some(id) = attr(&attrs, "Id")
            && let Some(target) = attr(&attrs, "Target")
            && let Some(part) = normalize_part("word", &target)
        {
            map.insert(id, part);
        }
    }
    map
}

/// 读取 zip 内文本条目并按统一编码探针解码，超过 limit 直接拒绝。
pub(crate) fn read_zip_text(
    zip: &mut zip::ZipArchive<std::fs::File>,
    name: &str,
    limit: usize,
) -> Option<String> {
    let bytes = read_zip_binary(zip, name, limit)?;
    let text = crate::encoding::decode_text(&bytes);
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

fn read_part(zip: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Option<String> {
    read_zip_text(zip, name, MAX_DOC_XML)
}

#[derive(Clone, Debug, Default)]
struct StyleInfo {
    name: String,
    based_on: Option<String>,
}

fn parse_styles(xml: &str) -> HashMap<String, StyleInfo> {
    let mut map = HashMap::new();
    let mut current: Option<(String, StyleInfo)> = None;
    for tok in Tokenizer::new(xml) {
        match tok {
            Tok::Start { name, attrs, empty } => match name.as_str() {
                "style" => {
                    let is_para = attr(&attrs, "type").is_none_or(|t| t == "paragraph");
                    if is_para {
                        current = attr(&attrs, "styleId").map(|id| (id, StyleInfo::default()));
                    } else {
                        current = None;
                    }
                    if empty && let Some((id, info)) = current.take() {
                        map.insert(id, info);
                    }
                }
                "name" => {
                    if let Some((_, info)) = current.as_mut()
                        && let Some(v) = attr(&attrs, "val")
                    {
                        info.name = v;
                    }
                }
                "basedOn" => {
                    if let Some((_, info)) = current.as_mut() {
                        info.based_on = attr(&attrs, "val");
                    }
                }
                _ => {}
            },
            Tok::End(name) if name == "style" => {
                if let Some((id, info)) = current.take() {
                    map.insert(id, info);
                }
            }
            _ => {}
        }
    }
    map
}

fn heading_level(style_id: &str, styles: &HashMap<String, StyleInfo>) -> Option<u8> {
    let mut cur = style_id.to_string();
    for _ in 0..6 {
        if let Some(level) = heading_from_name(&cur) {
            return Some(level);
        }
        let Some(info) = styles.get(&cur) else {
            break;
        };
        if let Some(level) = heading_from_name(&info.name) {
            return Some(level);
        }
        let Some(next) = info.based_on.clone() else {
            break;
        };
        cur = next;
    }
    None
}

fn heading_from_name(raw: &str) -> Option<u8> {
    let name = raw.trim().to_ascii_lowercase();
    if name == "title" || name == "标题" {
        return Some(1);
    }
    let rest = name
        .strip_prefix("heading")
        .or_else(|| name.strip_prefix("标题"))
        .or_else(|| name.strip_prefix("h"))?;
    let digits: String = rest
        .trim_start_matches([' ', '-', '_'])
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u8>().ok().filter(|l| (1..=9).contains(l))
}

#[derive(Default)]
struct ParaBuild {
    style: String,
    list: bool,
    ilvl: u8,
    spans: Vec<Span>,
}

struct Builder {
    blocks: Vec<Block>,
    styles: HashMap<String, StyleInfo>,
    in_table: bool,
    nested_table: usize,
    table_rows: Vec<Vec<Vec<Span>>>,
    row: Vec<Vec<Span>>,
    cell_spans: Vec<Span>,
    in_cell: bool,
    para: Option<ParaBuild>,
    in_ppr: bool,
    in_rpr: bool,
    run_bold: bool,
    run_italic: bool,
    in_text: bool,
    text_buf: String,
    skip_depth: usize,
    rels: HashMap<String, String>,
    media: HashMap<String, Vec<u8>>,
    drawing_depth: usize,
    drawing_rid: Option<String>,
    drawing_alt: String,
    drawing_w: Option<u32>,
    drawing_h: Option<u32>,
}

impl Builder {
    #[cfg(test)]
    fn new(styles: HashMap<String, StyleInfo>) -> Self {
        Self::with_media(styles, HashMap::new(), HashMap::new())
    }

    fn with_media(
        styles: HashMap<String, StyleInfo>,
        rels: HashMap<String, String>,
        media: HashMap<String, Vec<u8>>,
    ) -> Self {
        Self {
            blocks: Vec::new(),
            styles,
            in_table: false,
            nested_table: 0,
            table_rows: Vec::new(),
            row: Vec::new(),
            cell_spans: Vec::new(),
            in_cell: false,
            para: None,
            in_ppr: false,
            in_rpr: false,
            run_bold: false,
            run_italic: false,
            in_text: false,
            text_buf: String::new(),
            skip_depth: 0,
            rels,
            media,
            drawing_depth: 0,
            drawing_rid: None,
            drawing_alt: String::new(),
            drawing_w: None,
            drawing_h: None,
        }
    }

    fn finish_drawing(&mut self) {
        if self.drawing_depth > 0 {
            return;
        }
        let rid = self.drawing_rid.take();
        let alt = std::mem::take(&mut self.drawing_alt);
        let width = self.drawing_w.take();
        let height = self.drawing_h.take();
        let Some(rid) = rid else {
            return;
        };
        let Some(part) = self.rels.get(&rid).cloned() else {
            return;
        };
        let Some(data) = self.media.get(&part).cloned() else {
            return;
        };
        let image = DocImage {
            data,
            alt: alt.trim().to_string(),
            width,
            height,
        };
        if self.in_table && self.in_cell {
            let label = if image.alt.is_empty() {
                "[图片]".to_string()
            } else {
                format!("[图片：{}]", image.alt)
            };
            self.cell_spans.push(Span {
                text: label,
                bold: false,
                italic: false,
            });
            return;
        }
        let continuation = self
            .para
            .as_ref()
            .map(|p| (p.style.clone(), p.list, p.ilvl));
        if self.para.as_ref().is_some_and(|p| !p.spans.is_empty()) {
            self.finish_paragraph();
        }
        self.blocks.push(Block::Image(image));
        if let Some((style, list, ilvl)) = continuation {
            self.para = Some(ParaBuild {
                style,
                list,
                ilvl,
                spans: Vec::new(),
            });
        }
    }

    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let Some(p) = self.para.as_mut() else {
            return;
        };
        if let Some(last) = p.spans.last_mut()
            && last.bold == self.run_bold
            && last.italic == self.run_italic
        {
            last.text.push_str(text);
        } else {
            p.spans.push(Span {
                text: text.to_string(),
                bold: self.run_bold,
                italic: self.run_italic,
            });
        }
    }

    fn finish_paragraph(&mut self) {
        let Some(p) = self.para.take() else {
            return;
        };
        self.in_ppr = false;
        if self.in_table && self.in_cell {
            if !self.cell_spans.is_empty() {
                self.cell_spans.push(Span {
                    text: "\n".into(),
                    bold: false,
                    italic: false,
                });
            }
            let mut spans = p.spans;
            if spans.is_empty() {
                spans.push(Span {
                    text: String::new(),
                    bold: false,
                    italic: false,
                });
            }
            self.cell_spans.extend(spans);
            return;
        }
        let has_spans = !p.spans.is_empty();
        let block = if let Some(level) = heading_level(&p.style, &self.styles) {
            Block::Heading {
                level,
                spans: p.spans,
            }
        } else if p.list {
            Block::ListItem {
                depth: p.ilvl,
                spans: p.spans,
            }
        } else {
            Block::Paragraph(p.spans)
        };
        if has_spans || matches!(block, Block::Paragraph(_)) {
            self.blocks.push(block);
        }
    }

    fn start(&mut self, name: &str, attrs: &[(String, String)], empty: bool) {
        if self.skip_depth > 0 {
            if !empty {
                self.skip_depth += 1;
            }
            return;
        }
        match name {
            "Fallback" | "del" | "moveFrom" if !empty => {
                self.skip_depth = 1;
            }
            "tbl" => {
                if empty {
                    return;
                }
                if self.in_table {
                    self.nested_table += 1;
                } else {
                    self.in_table = true;
                    self.table_rows.clear();
                }
            }
            "tr" if self.in_table && self.nested_table == 0 => {
                if !empty {
                    self.row.clear();
                }
            }
            "tc" if self.in_table && self.nested_table == 0 => {
                if !empty {
                    self.in_cell = true;
                    self.cell_spans.clear();
                }
            }
            "p" => {
                if !empty {
                    self.para = Some(ParaBuild::default());
                    self.in_ppr = false;
                    self.in_rpr = false;
                }
            }
            "pPr" => self.in_ppr = !empty,
            "pStyle" => {
                if self.in_ppr
                    && let Some(p) = self.para.as_mut()
                    && let Some(v) = attr(attrs, "val")
                {
                    p.style = v;
                }
            }
            "numPr" => {
                if self.in_ppr
                    && let Some(p) = self.para.as_mut()
                {
                    p.list = true;
                }
            }
            "ilvl" => {
                if self.in_ppr
                    && let Some(p) = self.para.as_mut()
                    && let Some(v) = attr(attrs, "val")
                {
                    p.ilvl = v.parse().unwrap_or(0);
                }
            }
            "r" => {
                self.run_bold = false;
                self.run_italic = false;
                self.in_rpr = false;
            }
            "rPr" => self.in_rpr = !empty,
            "b" => {
                if self.in_rpr {
                    self.run_bold = toggle_on(attr(attrs, "val").as_deref());
                }
            }
            "i" => {
                if self.in_rpr {
                    self.run_italic = toggle_on(attr(attrs, "val").as_deref());
                }
            }
            "t" => {
                if !empty {
                    self.in_text = true;
                    self.text_buf.clear();
                }
            }
            "tab" => {
                if !empty || attr(attrs, "val").is_none() {
                    self.push_text("\t");
                }
            }
            "br" => {
                if attr(attrs, "type").as_deref() == Some("page") {
                    // 页分隔在连续预览中按空行处理
                    self.push_text("\n\n");
                } else {
                    self.push_text("\n");
                }
            }
            "drawing" | "pict" if !empty => {
                if self.drawing_depth == 0 {
                    self.drawing_rid = None;
                    self.drawing_alt.clear();
                    self.drawing_w = None;
                    self.drawing_h = None;
                }
                self.drawing_depth += 1;
            }
            "docPr" if self.drawing_depth > 0 => {
                if let Some(descr) = attr(attrs, "descr")
                    && !descr.trim().is_empty()
                {
                    self.drawing_alt = descr;
                } else if self.drawing_alt.is_empty()
                    && let Some(name) = attr(attrs, "name")
                {
                    self.drawing_alt = name;
                }
            }
            "extent" | "ext" if self.drawing_depth > 0 => {
                let to_px = |v: Option<String>| -> Option<u32> {
                    let emu: u64 = v?.trim().parse().ok()?;
                    Some(((emu + 4762) / 9525).clamp(1, 20000) as u32)
                };
                self.drawing_w = to_px(attr(attrs, "cx"));
                self.drawing_h = to_px(attr(attrs, "cy"));
            }
            "blip" if self.drawing_depth > 0 => {
                if let Some(rid) = attr(attrs, "embed") {
                    self.drawing_rid = Some(rid);
                }
            }
            "imagedata" if self.drawing_depth > 0 => {
                if let Some(rid) = attr(attrs, "id") {
                    self.drawing_rid = Some(rid);
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, name: &str) {
        if self.skip_depth > 0 {
            self.skip_depth -= 1;
            return;
        }
        match name {
            "tbl" => {
                if self.nested_table > 0 {
                    self.nested_table -= 1;
                } else if self.in_table {
                    self.in_table = false;
                    self.in_cell = false;
                    let rows = std::mem::take(&mut self.table_rows);
                    if !rows.is_empty() {
                        self.blocks.push(Block::Table(rows));
                    }
                }
            }
            "tr" if self.in_table && self.nested_table == 0 => {
                let row = std::mem::take(&mut self.row);
                if !row.is_empty() {
                    self.table_rows.push(row);
                }
            }
            "tc" if self.in_table && self.nested_table == 0 => {
                if self.in_cell {
                    self.in_cell = false;
                    let spans = std::mem::take(&mut self.cell_spans);
                    self.row.push(spans);
                }
            }
            "p" => self.finish_paragraph(),
            "pPr" => self.in_ppr = false,
            "rPr" => self.in_rpr = false,
            "t" => {
                if self.in_text {
                    self.in_text = false;
                    let text = std::mem::take(&mut self.text_buf);
                    self.push_text(&text);
                }
            }
            "drawing" | "pict" if self.drawing_depth > 0 => {
                self.drawing_depth -= 1;
                if self.drawing_depth == 0 {
                    self.finish_drawing();
                }
            }
            _ => {}
        }
    }

    fn text(&mut self, text: &str) {
        if self.skip_depth == 0 && self.in_text {
            self.text_buf.push_str(text);
        }
    }

    fn finish(mut self) -> Vec<Block> {
        while self.para.is_some() {
            self.finish_paragraph();
        }
        self.blocks
    }
}

fn toggle_on(val: Option<&str>) -> bool {
    !matches!(val, Some("0" | "false" | "off"))
}

fn attr(attrs: &[(String, String)], local: &str) -> Option<String> {
    attrs
        .iter()
        .find(|(k, _)| k == local)
        .map(|(_, v)| v.clone())
}

#[cfg(test)]
fn parse_document(xml: &str, styles: &HashMap<String, StyleInfo>) -> Vec<Block> {
    parse_document_full(xml, styles, &HashMap::new(), &HashMap::new())
}

fn parse_document_full(
    xml: &str,
    styles: &HashMap<String, StyleInfo>,
    rels: &HashMap<String, String>,
    media: &HashMap<String, Vec<u8>>,
) -> Vec<Block> {
    let mut b = Builder::with_media(styles.clone(), rels.clone(), media.clone());
    for tok in Tokenizer::new(xml) {
        match tok {
            Tok::Start { name, attrs, empty } => b.start(&name, &attrs, empty),
            Tok::End(name) => b.end(&name),
            Tok::Text(t) => b.text(&t),
        }
    }
    b.finish()
}

enum Tok {
    Start {
        name: String,
        attrs: Vec<(String, String)>,
        empty: bool,
    },
    End(String),
    Text(String),
}

struct Tokenizer<'a> {
    xml: &'a str,
    pos: usize,
}

impl<'a> Tokenizer<'a> {
    fn new(xml: &'a str) -> Self {
        Self { xml, pos: 0 }
    }

    fn local(raw: &str) -> String {
        raw.rsplit(':').next().unwrap_or(raw).to_string()
    }
}

impl Iterator for Tokenizer<'_> {
    type Item = Tok;

    fn next(&mut self) -> Option<Tok> {
        if self.pos >= self.xml.len() {
            return None;
        }
        let rest = &self.xml[self.pos..];
        if !rest.starts_with('<') {
            let end = rest.find('<').unwrap_or(rest.len());
            let text = decode_entities(&rest[..end]);
            self.pos += end;
            return Some(Tok::Text(text));
        }
        if rest.starts_with("<!--") {
            self.pos += rest.find("-->").map(|i| i + 3).unwrap_or(rest.len());
            return self.next();
        }
        if rest.starts_with("<?") {
            self.pos += rest.find("?>").map(|i| i + 2).unwrap_or(rest.len());
            return self.next();
        }
        if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>").map(|i| i + 3).unwrap_or(rest.len());
            let inner = rest.get(9..end.saturating_sub(3)).unwrap_or("").to_string();
            self.pos += end;
            return Some(Tok::Text(inner));
        }
        let mut i = 1;
        let bytes = rest.as_bytes();
        let mut quote: Option<u8> = None;
        while i < bytes.len() {
            let b = bytes[i];
            match quote {
                Some(q) => {
                    if b == q {
                        quote = None;
                    }
                }
                None => {
                    if b == b'"' || b == b'\'' {
                        quote = Some(b);
                    } else if b == b'>' {
                        break;
                    }
                }
            }
            i += 1;
        }
        if i >= bytes.len() {
            self.pos = self.xml.len();
            return None;
        }
        let body = &rest[1..i];
        self.pos += i + 1;
        let body = body.trim();
        if body.is_empty() {
            return self.next();
        }
        if let Some(close) = body.strip_prefix('/') {
            return Some(Tok::End(Self::local(close.trim())));
        }
        if body.starts_with('!') {
            return self.next();
        }
        let (body, empty) = match body.strip_suffix('/') {
            Some(inner) => (inner.trim_end(), true),
            None => (body, false),
        };
        let name_end = body.find(|c: char| c.is_whitespace()).unwrap_or(body.len());
        let name = Self::local(&body[..name_end]);
        let attrs = parse_attrs(&body[name_end..]);
        Some(Tok::Start { name, attrs, empty })
    }
}

fn parse_attrs(src: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let name = Tokenizer::local(&src[name_start..i]);
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote == b'"' || quote == b'\'' {
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let val = decode_entities(&src[val_start..i.min(src.len())]);
            if i < bytes.len() {
                i += 1;
            }
            out.push((name, val));
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push((name, decode_entities(&src[val_start..i])));
        }
    }
    out
}

/// 解码 XML/HTML 实体（含命名实体、十进制与十六进制字符引用）；未知实体原样保留。
pub(crate) fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '&' {
            out.push(c);
            continue;
        }
        let mut ent = String::new();
        let mut found = false;
        while let Some(&next) = chars.peek() {
            chars.next();
            if next == ';' {
                found = true;
                break;
            }
            if ent.len() >= 12 || next.is_whitespace() {
                out.push('&');
                out.push_str(&ent);
                if !next.is_whitespace() {
                    out.push(next);
                }
                ent.clear();
                found = false;
                break;
            }
            ent.push(next);
        }
        if !found {
            if !ent.is_empty() {
                out.push('&');
                out.push_str(&ent);
            }
            continue;
        }
        let decoded = match ent.as_str() {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(ch) => out.push(ch),
            None => {
                out.push('&');
                out.push_str(&ent);
                out.push(';');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_docx_probe() {
        let Ok(path) = std::env::var("OMALL_REAL_DOCX") else {
            return;
        };
        let blocks = load(Path::new(&path)).unwrap();
        let headings = blocks
            .iter()
            .filter(|b| matches!(b, Block::Heading { .. }))
            .count();
        let lists = blocks
            .iter()
            .filter(|b| matches!(b, Block::ListItem { .. }))
            .count();
        let tables = blocks
            .iter()
            .filter(|b| matches!(b, Block::Table(_)))
            .count();
        let bolds = blocks
            .iter()
            .filter(|b| match b {
                Block::Paragraph(s)
                | Block::Heading { spans: s, .. }
                | Block::ListItem { spans: s, .. } => s.iter().any(|x| x.bold),
                Block::Table(rows) => rows.iter().flatten().flatten().any(|x| x.bold),
                Block::Image(_) => false,
            })
            .count();
        eprintln!(
            "DOCX blocks={} headings={} lists={} tables={} boldBlocks={} first={:?}",
            blocks.len(),
            headings,
            lists,
            tables,
            bolds,
            blocks.first()
        );
        assert_eq!(blocks.is_empty(), false);
        assert!(tables >= 1);
        assert!(headings >= 1);
    }

    #[test]
    fn parses_headings_lists_bold_and_tables() {
        let xml = r#"<?xml version="1.0"?>
<w:document xmlns:w="x"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>需求概述</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>第一步：</w:t></w:r><w:r><w:t>测试 &amp; 验证</w:t></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/></w:numPr></w:pPr><w:r><w:t>条目一</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>V1.1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>二阶段</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
</w:body></w:document>"#;
        let blocks = parse_document(xml, &HashMap::new());
        assert_eq!(blocks.len(), 4);
        assert!(
            matches!(&blocks[0], Block::Heading { level: 1, spans } if spans[0].text == "需求概述")
        );
        let Block::Paragraph(spans) = &blocks[1] else {
            panic!("expected paragraph");
        };
        assert!(spans[0].bold);
        assert_eq!(spans[0].text, "第一步：");
        assert_eq!(spans[1].text, "测试 & 验证");
        assert!(matches!(&blocks[2], Block::ListItem { depth: 0, .. }));
        let Block::Table(rows) = &blocks[3] else {
            panic!("expected table");
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].len(), 2);
        assert_eq!(rows[0][0][0].text, "V1.1");
    }
}
