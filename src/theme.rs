//! Argus 风格基准 token：支持「暗黑（全局暗色）/ 白天（纸面浅色 + 暖纸内容）」两套主题。

use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{Hsla, Pixels, Rgba, px};

pub const FONT_UI: &str = "Segoe UI Variable Text";
pub const FONT_MONO: &str = "Cascadia Code";
pub const FONT_SERIF: &str = "Georgia";

static DARK: AtomicBool = AtomicBool::new(true);

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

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

// ---- 全局壳层 token（随主题切换）----

// 白天主题统一采用内联淡黄纸面配色（与 text / markdown / archive / download / files 的 manifest 色板一致）：
// 背景 #f3eee3（暖米色）→ 纸张 #faf7f0（淡黄）→ 浮层 #fffdf8（暖白）→ 墨色 #26231d / #8c8475 / 强调 #b45309 / 线 #e6dfd1。
pub fn window_bg() -> Hsla {
    if is_dark() { hex(0x202020) } else { hex(0xf3eee3) }
}
pub fn card() -> Hsla {
    if is_dark() { hex(0x27282c) } else { hex(0xfaf7f0) }
}
pub fn panel_bg() -> Hsla {
    if is_dark() { hex(0x2b2c31) } else { hex(0xfaf7f0) }
}
pub fn layer() -> Hsla {
    if is_dark() { white(0.035) } else { hex(0xfffdf8) }
}
pub fn ink() -> Hsla {
    if is_dark() { hex(0xf1f2f6) } else { hex(0x26231d) }
}
pub fn ink2() -> Hsla {
    if is_dark() { hex(0xa9adbb) } else { hex(0x8c8475) }
}
pub fn accent() -> Hsla {
    if is_dark() { hex(0x4cc2ff) } else { hex(0xb45309) }
}
pub fn hover_strong() -> Hsla {
    if is_dark() { white(0.08) } else { black(0.055) }
}
pub fn press() -> Hsla {
    if is_dark() { white(0.03) } else { black(0.07) }
}
pub fn stroke() -> Hsla {
    if is_dark() { white(0.07) } else { hex(0xe6dfd1) }
}
pub fn stroke_strong() -> Hsla {
    if is_dark() { white(0.12) } else { hex(0xd7ccb8) }
}
pub fn danger() -> Hsla { hex(0xc42b1c) }
pub fn danger_press() -> Hsla { hex(0xa8251a) }
pub fn danger_ink() -> Hsla { hex(0xffffff) }

pub fn radius_card() -> Pixels { px(12.) }

/// 文本 / Markdown 等内容区内联配色：暗黑主题统一暗色；白天主题使用 manifest 声明的纸面配色。
pub struct ContentColors {
    pub is_dark: bool,
    pub paper: Hsla,
    pub toolbar: Hsla,
    pub layer: Hsla,
    pub stroke: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub line: Hsla,
    pub code_bg: Hsla,
    pub soft: Hsla,
    pub softer: Hsla,
    pub active_tab: Hsla,
    pub hover_text: Hsla,
}

pub fn content_colors(style: &crate::manifest::ViewStyle) -> ContentColors {
    if is_dark() {
        ContentColors {
            is_dark: true,
            paper: hex(0x17191d),
            toolbar: hex(0x121418),
            layer: white(0.035),
            stroke: white(0.07),
            ink: hex(0xe7e9ef),
            muted: hex(0x8d94a4),
            accent: hex(0x4cc2ff),
            line: hex(0x272a33),
            code_bg: white(0.06),
            soft: white(0.06),
            softer: white(0.035),
            active_tab: hex(0x262a33),
            hover_text: hex(0xf1f2f6),
        }
    } else {
        ContentColors {
            is_dark: false,
            paper: parse_hex(&style.paper, hex(0xfaf7f0)),
            toolbar: parse_hex(&style.toolbar, hex(0xf3eee3)),
            layer: hex(0xfffdf8),
            stroke: hex(0xe6dfd1),
            ink: parse_hex(&style.ink, hex(0x26231d)),
            muted: parse_hex(&style.muted, hex(0x8c8475)),
            accent: parse_hex(&style.accent, hex(0xb45309)),
            line: parse_hex(&style.line, hex(0xe6dfd1)),
            code_bg: black(0.055),
            soft: black(0.05),
            softer: black(0.035),
            active_tab: hex(0xfffdf8),
            hover_text: hex(0x4a4438),
        }
    }
}

/// 沉浸式视图（图像 / 媒体等）共用配色：暗黑取 manifest 深色 token，白天统一使用全局暖纸面 token。
pub struct ViewColors {
    pub canvas: Hsla,
    pub panel: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub line: Hsla,
    pub soft: Hsla,
}

pub fn view_colors(
    style: &crate::manifest::ViewStyle,
    dark_canvas_fallback: u32,
    dark_panel_fallback: u32,
    dark_line_fallback: u32,
) -> ViewColors {
    if is_dark() {
        ViewColors {
            canvas: parse_hex(&style.canvas, hex(dark_canvas_fallback)),
            panel: parse_hex(&style.panel, hex(dark_panel_fallback)),
            ink: parse_hex(&style.ink, ink()),
            muted: parse_hex(&style.muted, ink2()),
            accent: parse_hex(&style.accent, accent()),
            line: parse_hex(&style.line, hex(dark_line_fallback)),
            soft: white(0.06),
        }
    } else {
        ViewColors {
            canvas: card(),
            panel: window_bg(),
            ink: ink(),
            muted: ink2(),
            accent: accent(),
            line: stroke(),
            soft: black(0.055),
        }
    }
}
