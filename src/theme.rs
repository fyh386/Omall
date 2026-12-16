//! Argus 风格基准 token（取自 Argus resources/theme.json 暗色语义色）。

use gpui_kit::{Hsla, Pixels, Rgba, px};

pub const FONT_UI: &str = "Segoe UI Variable Text";
pub const FONT_MONO: &str = "Cascadia Code";
pub const FONT_SERIF: &str = "Georgia";

pub fn hex(v: u32) -> Hsla {
    Rgba {
        r: ((v >> 16) & 0xff) as f32 / 255.,
        g: ((v >> 8) & 0xff) as f32 / 255.,
        b: (v & 0xff) as f32 / 255.,
        a: 1.,
    }
    .into()
}

pub fn white(a: f32) -> Hsla {
    Rgba { r: 1., g: 1., b: 1., a }.into()
}

pub fn black(a: f32) -> Hsla {
    Rgba { r: 0., g: 0., b: 0., a }.into()
}

/// 解析 manifest 中的 #rrggbb 颜色 token，失败时回退。
pub fn parse_hex(s: &str, fallback: Hsla) -> Hsla {
    let t = s.trim().trim_start_matches('#');
    if t.len() == 6
        && let Ok(v) = u32::from_str_radix(t, 16)
    {
        return hex(v);
    }
    fallback
}

// Argus dark chrome tokens
pub fn window_bg() -> Hsla { hex(0x202020) }
pub fn layer() -> Hsla { white(0.035) }
pub fn ink() -> Hsla { hex(0xf1f2f6) }
pub fn ink2() -> Hsla { hex(0xa9adbb) }
pub fn ink3() -> Hsla { hex(0x6f7384) }
pub fn accent() -> Hsla { hex(0x4cc2ff) }
pub fn hover() -> Hsla { white(0.045) }
pub fn hover_strong() -> Hsla { white(0.08) }
pub fn press() -> Hsla { white(0.03) }
pub fn stroke() -> Hsla { white(0.07) }
pub fn danger() -> Hsla { hex(0xc42b1c) }
pub fn danger_press() -> Hsla { hex(0xa8251a) }
pub fn danger_ink() -> Hsla { hex(0xffffff) }

pub fn radius_card() -> Pixels { px(12.) }
