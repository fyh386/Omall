use std::sync::Arc;

use gpui_kit::*;

pub mod archive;
pub mod download;
pub mod files;
pub mod image;
pub mod markdown;
pub mod media;
pub mod office;
pub mod text;

#[derive(Clone, Copy, Default, Debug)]
pub struct TextMeta {
    pub line: usize,
    pub col: usize,
    pub lines: usize,
    pub chars: usize,
    pub words: usize,
}

/// 由文本与光标位置（0 基 UTF-16 行列）计算状态栏统计。
pub fn compute_meta(text: &str, cursor: Option<(u32, u32)>) -> TextMeta {
    let lines = text.split('\n').count().max(1);
    let chars = text.chars().count();
    let words = count_words(text);
    let (line, col) = cursor
        .map(|(l, c)| (l as usize + 1, c as usize + 1))
        .unwrap_or((1, 1));
    TextMeta {
        line,
        col,
        lines,
        chars,
        words,
    }
}

fn count_words(text: &str) -> usize {
    let mut words = 0usize;
    let mut in_word = false;
    for ch in text.chars() {
        let is_cjk = ('\u{4e00}'..='\u{9fff}').contains(&ch);
        if is_cjk {
            words += 1;
            in_word = false;
        } else if ch.is_whitespace() || ch.is_ascii_punctuation() {
            in_word = false;
        } else if !in_word {
            in_word = true;
            words += 1;
        }
    }
    words
}

pub fn format_size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f32 / 1048576.0)
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f32 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}


/// 在画布 bounds 内按 Contain 方式居中绘制图片（含内边距与缩放倍率）。
pub fn paint_fitted_image(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    render: Arc<RenderImage>,
    img_w: f32,
    img_h: f32,
    pad: f32,
    zoom: f32,
    radius: f32,
) {
    if img_w <= 0. || img_h <= 0. {
        return;
    }
    let bw = bounds.size.width.as_f32();
    let bh = bounds.size.height.as_f32();
    if bw <= 1. || bh <= 1. {
        return;
    }
    let fit = ((bw - pad * 2.) / img_w)
        .min((bh - pad * 2.) / img_h)
        .max(0.01);
    let scale = fit * zoom;
    let dw = img_w * scale;
    let dh = img_h * scale;
    let ox = bounds.left() + px((bw - dw) / 2.);
    let oy = bounds.top() + px((bh - dh) / 2.);
    let img_bounds = Bounds::new(point(ox, oy), size(px(dw), px(dh)));
    let _ = window.paint_image(bounds, img_bounds, Corners::all(px(radius)), render, 0, false);
}
