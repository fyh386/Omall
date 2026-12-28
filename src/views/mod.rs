use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::assets::{self, Icon};
use crate::theme;

pub mod ai;
pub mod archive;
pub mod browser;
pub mod clean;
pub mod clipboard;
pub mod desktop;
pub mod download;
pub mod download_prompt;
pub mod files;
pub mod image;
pub mod markdown;
pub mod media;
pub mod miniapp;
pub mod monitor;
pub mod notes;
pub mod office;
pub mod overlay;
pub mod print;
pub mod recommend;
pub mod record_bar;
pub mod text;

/// 图片预览长边上限：统一在解码边界缩放，避免大图占满内存。
pub const IMAGE_ASSET_MAX_SIDE: u32 = 1600;
const IMAGE_ASSET_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// 把常见图片字节统一解码并转成缩略受限的 PNG，返回 (png, 原宽, 原高, 输出宽, 输出高)。
pub fn decode_image_thumbnail(
    bytes: &[u8],
    max_side: u32,
) -> Option<(Vec<u8>, u32, u32, u32, u32)> {
    let img = ::image::load_from_memory(bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    let img = if w.max(h) > max_side {
        img.thumbnail(max_side, max_side)
    } else {
        img
    };
    let (dw, dh) = (img.width(), img.height());
    Some((crate::samples::encode_png(&img), w, h, dw, dh))
}

/// 把常见图片字节统一解码并转成缩略受限的 PNG。
pub fn decode_image_png(bytes: &[u8], max_side: u32) -> Option<(Vec<u8>, u32, u32)> {
    decode_image_thumbnail(bytes, max_side).map(|(png, _, _, dw, dh)| (png, dw, dh))
}

/// 按 key 缓存的 GPUI 图片句柄，供 Markdown / Office 内嵌图片复用。
#[derive(Default)]
pub struct ImageAssetCache {
    entries: HashMap<String, Option<Arc<Image>>>,
}

impl ImageAssetCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// 清空缓存并释放对应 GPUI 图片资源，避免位图常驻内存。
    pub fn release_all(&mut self, cx: &mut App) {
        for (_, handle) in self.entries.drain() {
            if let Some(img) = handle {
                img.release_asset(cx);
            }
        }
    }

    pub fn get_or_load(
        &mut self,
        key: &str,
        max_side: u32,
        load: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<Arc<Image>> {
        if let Some(hit) = self.entries.get(key) {
            return hit.clone();
        }
        let handle = load()
            .and_then(|bytes| decode_image_png(&bytes, max_side))
            .map(|(png, _, _)| Arc::new(Image::from_bytes(ImageFormat::Png, png)));
        self.entries.insert(key.to_string(), handle.clone());
        handle
    }

    pub fn get_or_load_path(&mut self, path: &Path, max_side: u32) -> Option<Arc<Image>> {
        let key = format!("path:{}", path.to_string_lossy());
        self.get_or_load(&key, max_side, || {
            let len = std::fs::metadata(path).ok()?.len();
            if len == 0 || len > IMAGE_ASSET_MAX_BYTES {
                return None;
            }
            std::fs::read(path).ok()
        })
    }
}

/// 统一的可预览图片扩展名（与 image 插件的 file_bindings 对齐）。
pub const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp"];
pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "m4v", "mkv", "mov", "avi", "wmv", "flv", "webm", "ts", "m2ts",
];
pub const AUDIO_EXTS: &[&str] = &["mp3", "flac", "wav", "aac", "m4a", "ogg", "opus", "wma"];
pub const TEXT_PREVIEW_EXTS: &[&str] = &[
    "txt", "log", "md", "markdown", "mdown", "mkd", "json", "xml", "yaml", "yml", "toml", "ini",
    "csv", "js", "ts", "tsx", "jsx", "rs", "py", "c", "cpp", "h", "hpp", "java", "go", "html",
    "css", "sql", "sh", "bat", "ps1",
];
pub const CODE_PREVIEW_EXTS: &[&str] = &[
    "js", "ts", "tsx", "jsx", "rs", "py", "c", "cpp", "h", "hpp", "java", "go", "html", "css",
    "sql", "json", "xml", "yaml", "yml", "toml", "ini", "sh", "bat", "ps1",
];

pub fn is_image_ext(ext: &str) -> bool {
    IMAGE_EXTS.contains(&ext)
}

pub fn is_video_ext(ext: &str) -> bool {
    VIDEO_EXTS.contains(&ext)
}

pub fn is_audio_ext(ext: &str) -> bool {
    AUDIO_EXTS.contains(&ext)
}

pub fn is_text_preview_ext(ext: &str) -> bool {
    TEXT_PREVIEW_EXTS.contains(&ext)
}

pub fn is_code_preview_ext(ext: &str) -> bool {
    CODE_PREVIEW_EXTS.contains(&ext)
}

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

/// 文件大小格式化统一出口（含 GB 档），供各视图复用。
pub fn format_size(bytes: usize) -> String {
    crate::large_text::format_size(bytes as u64)
}

/// 在画布 bounds 内按 Contain 方式居中绘制图片（含内边距、缩放倍率与拖拽平移偏移）。
#[allow(clippy::too_many_arguments)]
pub fn paint_fitted_image(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    render: Arc<RenderImage>,
    frame_index: usize,
    img_w: f32,
    img_h: f32,
    pad: f32,
    zoom: f32,
    pan_x: f32,
    pan_y: f32,
    radius: f32,
) {
    if img_w <= 0. || img_h <= 0. || render.frame_count() == 0 {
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
    let ox = bounds.left() + px((bw - dw) / 2. + pan_x);
    let oy = bounds.top() + px((bh - dh) / 2. + pan_y);
    let img_bounds = Bounds::new(point(ox, oy), size(px(dw), px(dh)));
    let frame_index = frame_index.min(render.frame_count() - 1);
    let _ = window.paint_image(
        bounds,
        img_bounds,
        Corners::all(px(radius)),
        render,
        frame_index,
        false,
    );
}

/// 侧栏抽屉：在 0 与展开宽度之间做弹簧动画，并随宽度淡入淡出；用于文件历史与图库侧栏。
pub fn animated_side_panel(
    id: &'static str,
    target_width: f32,
    align_right: bool,
    panel_width: f32,
    gap: f32,
    child: AnyElement,
) -> AnyElement {
    let expanded = target_width > 0.0;
    let outer_target = if expanded { panel_width + gap } else { 0.0 };
    let spring = SpringAnimation::new(SpringConfig::new(420.0, 42.0, 1.0))
        .to(px(outer_target))
        .with_epsilon(0.2);
    let wrapper = div()
        .h_full()
        .min_w(px(0.))
        .flex_shrink_0()
        .overflow_hidden()
        .when(align_right, |d| d.flex().justify_end().pl(px(gap)))
        .when(!align_right, |d| d.pr(px(gap)))
        .child(
            div()
                .w(px(panel_width))
                .h_full()
                .min_w(px(panel_width))
                .flex_shrink_0()
                .child(child),
        );
    wrapper
        .with_spring(id, spring, move |this, width| {
            let alpha = ((width.as_f32() - gap) / 80.0).clamp(0.0, 1.0);
            this.w(width).min_w(px(0.)).opacity(alpha)
        })
        .into_any_element()
}

/// 大小写不敏感查找索引：缓存原文对应的小写文本与字节映射，查询变化时只重扫。
#[derive(Default)]
pub(crate) struct FindTextIndex {
    lower: String,
    map: Vec<usize>,
}

impl FindTextIndex {
    pub fn new(haystack: &str) -> Self {
        let mut lower = String::with_capacity(haystack.len());
        let mut map: Vec<usize> = Vec::with_capacity(haystack.len() + 1);
        for (i, ch) in haystack.char_indices() {
            let before = lower.len();
            for lc in ch.to_lowercase() {
                lower.push(lc);
            }
            for _ in before..lower.len() {
                map.push(i);
            }
        }
        map.push(haystack.len());
        Self { lower, map }
    }

    /// 返回原文中的字节区间（与 `find_case_insensitive` 语义一致）。
    pub fn find(&self, needle: &str) -> Vec<(usize, usize)> {
        let needle = needle.trim();
        if needle.is_empty() {
            return Vec::new();
        }
        let needle_lower = needle.to_lowercase();
        let hay_len = self.map.last().copied().unwrap_or(0);
        let mut out = Vec::new();
        let mut from = 0usize;
        while let Some(pos) = self.lower[from..].find(&needle_lower) {
            let start = from + pos;
            let end = start + needle_lower.len();
            let orig_start = self.map.get(start).copied().unwrap_or(hay_len);
            let orig_end = self.map.get(end).copied().unwrap_or(hay_len);
            if orig_end > orig_start {
                out.push((orig_start, orig_end));
            }
            from = end.max(start + 1);
        }
        out
    }
}

pub(crate) fn find_status(current: usize, total: usize) -> String {
    if total == 0 {
        crate::i18n::t("无匹配").to_string()
    } else {
        format!("{} / {}", current.min(total.saturating_sub(1)) + 1, total)
    }
}

/// Office / PDF 预览共用的查找条（文本与 Markdown 编辑区使用输入组件内置查找面板）。
pub(crate) fn render_find_bar(
    id_prefix: &'static str,
    input: &Entity<InputState>,
    status: String,
    cx: &mut Context<crate::app::Omall>,
    on_prev: fn(&mut crate::app::Omall, &mut Window, &mut Context<crate::app::Omall>),
    on_next: fn(&mut crate::app::Omall, &mut Window, &mut Context<crate::app::Omall>),
    on_close: fn(&mut crate::app::Omall, &mut Window, &mut Context<crate::app::Omall>),
) -> AnyElement {
    let btn = |id: String, label: &'static str| {
        div()
            .id(SharedString::from(id))
            .w(px(26.))
            .h(px(26.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::radius_xs())
            .cursor_pointer()
            .text_size(theme::text_label())
            .text_color(theme::ink2())
            .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
            .child(label)
    };
    div()
        .h(px(38.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(theme::space_md())
        .bg(theme::card())
        .border_b_1()
        .border_color(theme::stroke())
        .child(
            div()
                .w(px(220.))
                .h(px(28.))
                .flex()
                .items_center()
                .gap(px(5.))
                .px(theme::space_sm())
                .rounded(theme::radius_sm())
                .bg(theme::layer())
                .border_1()
                .border_color(theme::stroke())
                .child(assets::icon(Icon::Search, 13., theme::ink2()))
                .child(
                    Input::new(input)
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .h(px(26.))
                        .text_size(theme::text_meta()),
                ),
        )
        .child(
            div()
                .text_size(theme::text_caption())
                .text_color(theme::ink2())
                .child(status),
        )
        .child(btn(format!("{id_prefix}-prev"), "‹").on_click(
            cx.listener(move |this, _: &ClickEvent, window, cx| on_prev(this, window, cx)),
        ))
        .child(btn(format!("{id_prefix}-next"), "›").on_click(
            cx.listener(move |this, _: &ClickEvent, window, cx| on_next(this, window, cx)),
        ))
        .child(btn(format!("{id_prefix}-close"), "×").on_click(
            cx.listener(move |this, _: &ClickEvent, window, cx| on_close(this, window, cx)),
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::is_image_ext;

    #[test]
    fn jfif_is_recognized_as_image() {
        assert!(is_image_ext("jfif"));
    }
}
