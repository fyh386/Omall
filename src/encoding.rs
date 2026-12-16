//! 全局编码探针：对来自压缩包文件名、文本文件等非固定编码的原始字节做自适应解码。
//! 顺序：BOM → UTF-16 无 BOM 启发式 → 严格 UTF-8 → chardetng + 候选编码打分 → 容错回退。

use encoding_rs::{
    BIG5, Encoding, EUC_KR, GB18030, SHIFT_JIS, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1252,
};

fn decode_strict(bytes: &[u8], enc: &'static Encoding) -> Option<String> {
    if enc == UTF_8 {
        return std::str::from_utf8(bytes).ok().map(str::to_owned);
    }
    enc.decode_without_bom_handling_and_without_replacement(bytes)
        .map(|cow| cow.into_owned())
}

fn char_score(ch: char) -> i32 {
    match ch {
        '\u{FFFD}' => -100,
        '\t' | '\n' | '\r' => 0,
        c if c.is_control() => -30,
        c if ('\u{E000}'..='\u{F8FF}').contains(&c) => -20,
        c if ('\u{4E00}'..='\u{9FFF}').contains(&c)
            || ('\u{3400}'..='\u{4DBF}').contains(&c) =>
        {
            4
        }
        c if ('\u{3040}'..='\u{30FF}').contains(&c) => 2,
        c if ('\u{AC00}'..='\u{D7AF}').contains(&c) => 3,
        c if ('\u{00A0}'..='\u{024F}').contains(&c) => 1,
        _ => 0,
    }
}

fn score_text(text: &str) -> i32 {
    text.chars().map(char_score).sum()
}

/// 无 BOM 的 UTF-16 启发式：ASCII 文本在 UTF-16 下每隔一个字节出现 0。
fn looks_utf16(bytes: &[u8]) -> Option<&'static Encoding> {
    if bytes.len() < 4 || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let mut zero_even = 0usize;
    let mut zero_odd = 0usize;
    for (i, b) in bytes.iter().enumerate() {
        if *b == 0 {
            if i % 2 == 0 {
                zero_even += 1;
            } else {
                zero_odd += 1;
            }
        }
    }
    let pairs = bytes.len() / 2;
    if zero_odd >= pairs / 2 && zero_even == 0 {
        Some(UTF_16LE)
    } else if zero_even >= pairs / 2 && zero_odd == 0 {
        Some(UTF_16BE)
    } else {
        None
    }
}

fn decode_with(bytes: &[u8], enc: &'static Encoding) -> String {
    let (cow, _) = enc.decode_without_bom_handling(bytes);
    cow.into_owned()
}

/// 自适应探测并解码原始字节为字符串（用于文件名与文本内容）。
pub fn decode_text(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return decode_with(rest, UTF_8);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_with(rest, UTF_16LE);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_with(rest, UTF_16BE);
    }
    if let Some(enc) = looks_utf16(bytes) {
        return decode_with(bytes, enc);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }

    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
    detector.feed(bytes, true);
    let guessed = detector.guess(None, chardetng::Utf8Detection::Allow);

    let candidates: [&'static Encoding; 6] = [guessed, GB18030, BIG5, SHIFT_JIS, EUC_KR, WINDOWS_1252];
    let mut best: Option<(i32, String)> = None;
    for enc in candidates {
        let Some(text) = decode_strict(bytes, enc) else {
            continue;
        };
        let mut score = score_text(&text);
        if enc == guessed {
            score += 2;
        }
        // 中文 Windows 常见无 UTF-8 标志的 GBK 文件名：避免被误判成西文单字节编码。
        if enc == GB18030 && text.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)) {
            score += 2;
        }
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, text));
        }
    }
    if let Some((_, text)) = best {
        return text;
    }
    decode_with(bytes, WINDOWS_1252)
}

/// 文件名解码：与文本共用同一套探针；统一路径分隔符为 `/`。
pub fn decode_filename(bytes: &[u8]) -> String {
    decode_text(bytes).replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8_and_bom() {
        assert_eq!(decode_filename("中文.txt".as_bytes()), "中文.txt");
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice("说明.md".as_bytes());
        assert_eq!(decode_filename(&with_bom), "说明.md");
    }

    #[test]
    fn decodes_utf16_bom_and_heuristic() {
        let mut le = vec![0xFF, 0xFE];
        for unit in "文档.txt".encode_utf16() {
            le.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_filename(&le), "文档.txt");
        let mut heur = Vec::new();
        for unit in "abc.txt".encode_utf16() {
            heur.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_filename(&heur), "abc.txt");
    }

    #[test]
    fn probes_gbk_and_big5_filenames() {
        let (gbk, _, _) = encoding_rs::GBK.encode("中文测试.txt");
        assert_eq!(decode_filename(&gbk), "中文测试.txt");
        let (big5, _, _) = encoding_rs::BIG5.encode("中文測試.txt");
        assert_eq!(decode_filename(&big5), "中文測試.txt");
    }

    #[test]
    fn decodes_gbk_text_file() {
        let (gbk, _, _) = encoding_rs::GBK.encode("你好，OneSoft！\r\n第二行");
        assert_eq!(decode_text(&gbk), "你好，OneSoft！\r\n第二行");
    }
}
