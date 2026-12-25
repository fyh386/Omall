//! 全局样式字体：注册字体文件到 GPUI 文本系统、从 TTF/OTF/TTC 读取字体族名，
//! 并在启动 / 修改样式设置时同步全局字体配置。

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use crate::prefs::Prefs;
use crate::theme;

fn loaded_paths() -> &'static Mutex<HashSet<String>> {
    static LOADED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    LOADED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// 解析 TTF / OTF / TTC 的 `name` 表，返回首选字体族名。
pub fn font_family_from_file(path: &Path) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    let base = if data.get(0..4)? == b"ttcf" {
        read_u32(&data, 12)? as usize
    } else {
        0
    };
    let num_tables = read_u16(&data, base + 4)? as usize;
    let mut name_off = None;
    let mut name_len = None;
    for i in 0..num_tables {
        let rec = base + 12 + i * 16;
        let tag = data.get(rec..rec + 4)?;
        if tag == b"name" {
            name_off = Some(read_u32(&data, rec + 8)? as usize);
            name_len = Some(read_u32(&data, rec + 12)? as usize);
            break;
        }
    }
    let off = name_off?;
    let len = name_len?;
    let table = data.get(off..off.checked_add(len)?)?;
    let count = read_u16(table, 2)? as usize;
    let string_off = read_u16(table, 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
        let rec = 6 + i * 12;
        let platform = read_u16(table, rec)?;
        let language = read_u16(table, rec + 4)?;
        let name_id = read_u16(table, rec + 6)?;
        if name_id != 1 && name_id != 16 {
            continue;
        }
        let nlen = read_u16(table, rec + 8)? as usize;
        let noff = read_u16(table, rec + 10)? as usize;
        let start = string_off.checked_add(noff)?;
        let bytes = table.get(start..start.checked_add(nlen)?)?;
        let text = match platform {
            0 | 3 => {
                let units: Vec<u16> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            }
            1 => bytes.iter().map(|&b| b as char).collect(),
            _ => continue,
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let score = (if name_id == 16 { 4 } else { 0 })
            + (if platform == 3 { 2 } else { 0 })
            + (if language == 0x0409 {
                2
            } else if language == 0 {
                1
            } else {
                0
            });
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, text.to_string()));
        }
    }
    best.map(|(_, s)| s)
}

/// 读取并注册字体文件，返回可用于 `font_family` 的族名。
pub fn load_font_file(cx: &gpui_kit::App, path: &Path) -> Result<String, String> {
    let data = std::fs::read(path).map_err(|e| format!("读取字体文件失败：{e}"))?;
    if data.is_empty() {
        return Err("字体文件为空".into());
    }
    let parsed = font_family_from_file(path);
    let before = cx.text_system().all_font_names();
    cx.text_system()
        .add_fonts(vec![Cow::Owned(data)])
        .map_err(|e| format!("加载字体失败：{e}"))?;
    if let Ok(mut set) = loaded_paths().lock() {
        set.insert(path.to_string_lossy().to_ascii_lowercase());
    }
    if let Some(family) = parsed {
        let after = cx.text_system().all_font_names();
        if after.iter().any(|n| n.eq_ignore_ascii_case(&family)) {
            return Ok(family);
        }
    }
    let after = cx.text_system().all_font_names();
    if let Some(name) = after
        .into_iter()
        .find(|n| !before.iter().any(|old| old.eq_ignore_ascii_case(n)))
    {
        return Ok(name);
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "无法识别字体名称".to_string())
}

fn ensure_loaded(cx: &gpui_kit::App, path: &Path) {
    let key = path.to_string_lossy().to_ascii_lowercase();
    if loaded_paths()
        .lock()
        .map(|set| set.contains(&key))
        .unwrap_or(false)
    {
        return;
    }
    if let Ok(data) = std::fs::read(path)
        && !data.is_empty()
    {
        let _ = cx.text_system().add_fonts(vec![Cow::Owned(data)]);
        if let Ok(mut set) = loaded_paths().lock() {
            set.insert(key);
        }
    }
}

/// 应用全局样式：字体大小与字体族，并注册配置的字体文件。
pub fn apply(cx: &gpui_kit::App, prefs: &Prefs) {
    theme::configure_style(
        prefs.style_font_size(),
        &prefs.ui_font_family(),
        prefs.ui_scale_factor(),
    );
    theme::configure_density(prefs.density.scale());
    if let Some(path) = prefs.style.font_file.as_deref() {
        ensure_loaded(cx, Path::new(path));
    }
    if let Some(path) = prefs.style.text.font_file.as_deref() {
        ensure_loaded(cx, Path::new(path));
    }
}
