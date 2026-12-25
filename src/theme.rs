//! 全局主题：内置主流主题预设（白天暖纸 / 暗黑 Argus / One Dark / Dracula / Nord /
//! Tokyo Night / Monokai / GitHub Light / Solarized Light）及全局样式 token 注入。

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{OnceLock, RwLock, RwLockReadGuard};

use gpui_kit::{Hsla, Pixels, Rgba, px};
use serde::{Deserialize, Serialize};

use crate::manifest::ViewStyle;
use crate::prefs::ThemePref;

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
    Rgba {
        r: 1.,
        g: 1.,
        b: 1.,
        a,
    }
    .into()
}

pub fn black(a: f32) -> Hsla {
    Rgba {
        r: 0.,
        g: 0.,
        b: 0.,
        a,
    }
    .into()
}

/// 解析 manifest 中的 #rrggbb 颜色 token，失败时回退。
pub fn parse_hex(s: &str, fallback: Hsla) -> Hsla {
    parse_color(s).unwrap_or(fallback)
}

fn parse_color(raw: &str) -> Result<Hsla, String> {
    let t = raw.trim().trim_start_matches('#');
    let (rgb, alpha) = match t.len() {
        6 => (t, 1.0f32),
        8 => {
            let a = u8::from_str_radix(&t[6..8], 16)
                .map_err(|_| format!("颜色需要 #RRGGBB 或 #RRGGBBAA：{raw}"))?;
            (&t[..6], a as f32 / 255.0)
        }
        _ => return Err(format!("颜色需要 #RRGGBB 或 #RRGGBBAA：{raw}")),
    };
    let v = u32::from_str_radix(rgb, 16).map_err(|_| format!("颜色需要十六进制：{raw}"))?;
    Ok(Rgba {
        r: ((v >> 16) & 0xff) as f32 / 255.,
        g: ((v >> 8) & 0xff) as f32 / 255.,
        b: (v & 0xff) as f32 / 255.,
        a: alpha,
    }
    .into())
}

/// 主题设置页「自定义样式注入」：按 token 覆盖全局主题颜色。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ThemeOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink2: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hover_strong: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub press: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_strong: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolbar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_layer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_stroke: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_ink: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_muted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soft: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub softer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hover_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_panel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_soft: Option<String>,
}

impl ThemeOverride {
    fn entries(&self) -> [(&'static str, &Option<String>); 27] {
        [
            ("window_bg", &self.window_bg),
            ("card", &self.card),
            ("panel_bg", &self.panel_bg),
            ("layer", &self.layer),
            ("ink", &self.ink),
            ("ink2", &self.ink2),
            ("accent", &self.accent),
            ("hover_strong", &self.hover_strong),
            ("press", &self.press),
            ("stroke", &self.stroke),
            ("stroke_strong", &self.stroke_strong),
            ("paper", &self.paper),
            ("toolbar", &self.toolbar),
            ("content_layer", &self.content_layer),
            ("content_stroke", &self.content_stroke),
            ("content_ink", &self.content_ink),
            ("content_muted", &self.content_muted),
            ("content_accent", &self.content_accent),
            ("content_line", &self.content_line),
            ("code_bg", &self.code_bg),
            ("soft", &self.soft),
            ("softer", &self.softer),
            ("active_tab", &self.active_tab),
            ("hover_text", &self.hover_text),
            ("canvas", &self.canvas),
            ("view_panel", &self.view_panel),
            ("view_soft", &self.view_soft),
        ]
    }

    pub fn is_empty(&self) -> bool {
        self.entries()
            .iter()
            .all(|(_, v)| v.as_deref().is_none_or(|s| s.trim().is_empty()))
    }

    pub fn validate(&self) -> Result<(), String> {
        for (key, value) in self.entries() {
            if let Some(v) = value
                && !v.trim().is_empty()
            {
                parse_color(v).map_err(|e| format!("{key}：{e}"))?;
            }
        }
        Ok(())
    }

    fn parsed(&self) -> ParsedOverride {
        let p = |v: &Option<String>| v.as_deref().and_then(|s| parse_color(s).ok());
        ParsedOverride {
            window_bg: p(&self.window_bg),
            card: p(&self.card),
            panel_bg: p(&self.panel_bg),
            layer: p(&self.layer),
            ink: p(&self.ink),
            ink2: p(&self.ink2),
            accent: p(&self.accent),
            hover_strong: p(&self.hover_strong),
            press: p(&self.press),
            stroke: p(&self.stroke),
            stroke_strong: p(&self.stroke_strong),
            paper: p(&self.paper),
            toolbar: p(&self.toolbar),
            content_layer: p(&self.content_layer),
            content_stroke: p(&self.content_stroke),
            content_ink: p(&self.content_ink),
            content_muted: p(&self.content_muted),
            content_accent: p(&self.content_accent),
            content_line: p(&self.content_line),
            code_bg: p(&self.code_bg),
            soft: p(&self.soft),
            softer: p(&self.softer),
            active_tab: p(&self.active_tab),
            hover_text: p(&self.hover_text),
            canvas: p(&self.canvas),
            view_panel: p(&self.view_panel),
            view_soft: p(&self.view_soft),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct ParsedOverride {
    window_bg: Option<Hsla>,
    card: Option<Hsla>,
    panel_bg: Option<Hsla>,
    layer: Option<Hsla>,
    ink: Option<Hsla>,
    ink2: Option<Hsla>,
    accent: Option<Hsla>,
    hover_strong: Option<Hsla>,
    press: Option<Hsla>,
    stroke: Option<Hsla>,
    stroke_strong: Option<Hsla>,
    paper: Option<Hsla>,
    toolbar: Option<Hsla>,
    content_layer: Option<Hsla>,
    content_stroke: Option<Hsla>,
    content_ink: Option<Hsla>,
    content_muted: Option<Hsla>,
    content_accent: Option<Hsla>,
    content_line: Option<Hsla>,
    code_bg: Option<Hsla>,
    soft: Option<Hsla>,
    softer: Option<Hsla>,
    active_tab: Option<Hsla>,
    hover_text: Option<Hsla>,
    canvas: Option<Hsla>,
    view_panel: Option<Hsla>,
    view_soft: Option<Hsla>,
}

#[derive(Clone, Copy)]
struct ShellPalette {
    window_bg: Hsla,
    card: Hsla,
    panel_bg: Hsla,
    layer: Hsla,
    ink: Hsla,
    ink2: Hsla,
    accent: Hsla,
    hover_strong: Hsla,
    press: Hsla,
    stroke: Hsla,
    stroke_strong: Hsla,
}

#[derive(Clone, Copy)]
struct ContentPalette {
    paper: Hsla,
    toolbar: Hsla,
    layer: Hsla,
    stroke: Hsla,
    ink: Hsla,
    muted: Hsla,
    accent: Hsla,
    line: Hsla,
    code_bg: Hsla,
    soft: Hsla,
    softer: Hsla,
    active_tab: Hsla,
    hover_text: Hsla,
    canvas: Hsla,
    view_panel: Hsla,
    view_soft: Hsla,
}

#[derive(Clone, Copy)]
struct ThemeState {
    dark: bool,
    shell: ShellPalette,
    content: Option<ContentPalette>,
    custom: ParsedOverride,
}

impl ThemeState {
    fn for_pref(pref: ThemePref, custom: &ThemeOverride) -> Self {
        let pref = pref.resolved();
        let parsed = custom.parsed();
        let (dark, shell, content) = match pref {
            ThemePref::System => unreachable!(),
            ThemePref::Light => (
                false,
                ShellPalette {
                    window_bg: hex(0xf3eee3),
                    card: hex(0xfaf7f0),
                    panel_bg: hex(0xfaf7f0),
                    layer: hex(0xfffdf8),
                    ink: hex(0x26231d),
                    ink2: hex(0x8c8475),
                    accent: hex(0xb45309),
                    hover_strong: black(0.055),
                    press: black(0.07),
                    stroke: hex(0xe6dfd1),
                    stroke_strong: hex(0xd7ccb8),
                },
                None,
            ),
            ThemePref::Dark => {
                let c = ContentPalette {
                    paper: hex(0x171c23),
                    toolbar: hex(0x0f1319),
                    layer: hex(0x1d242e),
                    stroke: hex(0x232b36),
                    ink: hex(0xe9eef5),
                    muted: hex(0x96a3b4),
                    accent: hex(0x6f9fff),
                    line: hex(0x232b36),
                    code_bg: hex(0x1d242e),
                    soft: white(0.05),
                    softer: white(0.03),
                    active_tab: hex(0x232b36),
                    hover_text: hex(0xf2f6fb),
                    canvas: hex(0x12161c),
                    view_panel: hex(0x171c23),
                    view_soft: white(0.06),
                };
                (
                    true,
                    ShellPalette {
                        window_bg: hex(0x0f1319),
                        card: hex(0x171c23),
                        panel_bg: hex(0x171c23),
                        layer: hex(0x1d242e),
                        ink: hex(0xe9eef5),
                        ink2: hex(0x9aa6b5),
                        accent: hex(0x6f9fff),
                        hover_strong: white(0.065),
                        press: white(0.04),
                        stroke: hex(0x232b36),
                        stroke_strong: hex(0x2f3948),
                    },
                    Some(c),
                )
            }
            ThemePref::OneDark => {
                let c = ContentPalette {
                    paper: hex(0x282c34),
                    toolbar: hex(0x21252b),
                    layer: hex(0x2c313a),
                    stroke: hex(0x3e4451),
                    ink: hex(0xabb2bf),
                    muted: hex(0x7f848e),
                    accent: hex(0x61afef),
                    line: hex(0x3e4451),
                    code_bg: white(0.06),
                    soft: white(0.05),
                    softer: white(0.03),
                    active_tab: hex(0x333842),
                    hover_text: hex(0xd7dae0),
                    canvas: hex(0x21252b),
                    view_panel: hex(0x2c313a),
                    view_soft: white(0.06),
                };
                (
                    true,
                    ShellPalette {
                        window_bg: hex(0x21252b),
                        card: hex(0x282c34),
                        panel_bg: hex(0x2c313a),
                        layer: hex(0x333842),
                        ink: hex(0xabb2bf),
                        ink2: hex(0x7f848e),
                        accent: hex(0x61afef),
                        hover_strong: white(0.07),
                        press: white(0.04),
                        stroke: hex(0x3e4451),
                        stroke_strong: hex(0x4b5263),
                    },
                    Some(c),
                )
            }
            ThemePref::Dracula => {
                let c = ContentPalette {
                    paper: hex(0x282a36),
                    toolbar: hex(0x21222c),
                    layer: hex(0x343746),
                    stroke: hex(0x44475a),
                    ink: hex(0xf8f8f2),
                    muted: hex(0x9ba0bd),
                    accent: hex(0xbd93f9),
                    line: hex(0x44475a),
                    code_bg: white(0.06),
                    soft: white(0.06),
                    softer: white(0.035),
                    active_tab: hex(0x44475a),
                    hover_text: hex(0xffffff),
                    canvas: hex(0x21222c),
                    view_panel: hex(0x343746),
                    view_soft: white(0.06),
                };
                (
                    true,
                    ShellPalette {
                        window_bg: hex(0x21222c),
                        card: hex(0x282a36),
                        panel_bg: hex(0x343746),
                        layer: hex(0x44475a),
                        ink: hex(0xf8f8f2),
                        ink2: hex(0x9ba0bd),
                        accent: hex(0xbd93f9),
                        hover_strong: white(0.08),
                        press: white(0.04),
                        stroke: hex(0x44475a),
                        stroke_strong: hex(0x6272a4),
                    },
                    Some(c),
                )
            }
            ThemePref::Nord => {
                let c = ContentPalette {
                    paper: hex(0x2e3440),
                    toolbar: hex(0x3b4252),
                    layer: hex(0x3b4252),
                    stroke: hex(0x4c566a),
                    ink: hex(0xeceff4),
                    muted: hex(0x81a1c1),
                    accent: hex(0x88c0d0),
                    line: hex(0x4c566a),
                    code_bg: white(0.06),
                    soft: white(0.05),
                    softer: white(0.03),
                    active_tab: hex(0x434c5e),
                    hover_text: hex(0xeceff4),
                    canvas: hex(0x2e3440),
                    view_panel: hex(0x3b4252),
                    view_soft: white(0.06),
                };
                (
                    true,
                    ShellPalette {
                        window_bg: hex(0x2e3440),
                        card: hex(0x3b4252),
                        panel_bg: hex(0x434c5e),
                        layer: hex(0x4c566a),
                        ink: hex(0xeceff4),
                        ink2: hex(0xa9b8d4),
                        accent: hex(0x88c0d0),
                        hover_strong: white(0.07),
                        press: white(0.04),
                        stroke: hex(0x4c566a),
                        stroke_strong: hex(0x5e6b84),
                    },
                    Some(c),
                )
            }
            ThemePref::TokyoNight => {
                let c = ContentPalette {
                    paper: hex(0x1a1b26),
                    toolbar: hex(0x16161e),
                    layer: hex(0x24283b),
                    stroke: hex(0x3b4261),
                    ink: hex(0xc0caf5),
                    muted: hex(0x787c99),
                    accent: hex(0x7aa2f7),
                    line: hex(0x3b4261),
                    code_bg: white(0.06),
                    soft: white(0.05),
                    softer: white(0.03),
                    active_tab: hex(0x292e42),
                    hover_text: hex(0xdce1ff),
                    canvas: hex(0x16161e),
                    view_panel: hex(0x24283b),
                    view_soft: white(0.06),
                };
                (
                    true,
                    ShellPalette {
                        window_bg: hex(0x16161e),
                        card: hex(0x1a1b26),
                        panel_bg: hex(0x24283b),
                        layer: hex(0x292e42),
                        ink: hex(0xc0caf5),
                        ink2: hex(0x8b93b8),
                        accent: hex(0x7aa2f7),
                        hover_strong: white(0.07),
                        press: white(0.04),
                        stroke: hex(0x3b4261),
                        stroke_strong: hex(0x4a527a),
                    },
                    Some(c),
                )
            }
            ThemePref::Monokai => {
                let c = ContentPalette {
                    paper: hex(0x272822),
                    toolbar: hex(0x1e1f1c),
                    layer: hex(0x2e2f2a),
                    stroke: hex(0x464741),
                    ink: hex(0xf8f8f2),
                    muted: hex(0xa6a69a),
                    accent: hex(0xa6e22e),
                    line: hex(0x464741),
                    code_bg: white(0.06),
                    soft: white(0.05),
                    softer: white(0.03),
                    active_tab: hex(0x414339),
                    hover_text: hex(0xffffff),
                    canvas: hex(0x1e1f1c),
                    view_panel: hex(0x2e2f2a),
                    view_soft: white(0.06),
                };
                (
                    true,
                    ShellPalette {
                        window_bg: hex(0x1e1f1c),
                        card: hex(0x272822),
                        panel_bg: hex(0x2e2f2a),
                        layer: hex(0x414339),
                        ink: hex(0xf8f8f2),
                        ink2: hex(0xa6a69a),
                        accent: hex(0xa6e22e),
                        hover_strong: white(0.07),
                        press: white(0.04),
                        stroke: hex(0x464741),
                        stroke_strong: hex(0x5a5b53),
                    },
                    Some(c),
                )
            }
            ThemePref::GitHubLight => {
                let c = ContentPalette {
                    paper: hex(0xffffff),
                    toolbar: hex(0xf7f8fa),
                    layer: hex(0xf7f8fa),
                    stroke: hex(0xe7eaf0),
                    ink: hex(0x1b2028),
                    muted: hex(0x8a93a1),
                    accent: hex(0x2f6be6),
                    line: hex(0xe7eaf0),
                    code_bg: hex(0xf6f8fb),
                    soft: black(0.04),
                    softer: black(0.025),
                    active_tab: hex(0xffffff),
                    hover_text: hex(0x1b2028),
                    canvas: hex(0xf7f8fa),
                    view_panel: hex(0xffffff),
                    view_soft: black(0.04),
                };
                (
                    false,
                    ShellPalette {
                        window_bg: hex(0xf4f6f9),
                        card: hex(0xffffff),
                        panel_bg: hex(0xffffff),
                        layer: hex(0xf7f8fa),
                        ink: hex(0x1b2028),
                        ink2: hex(0x5f6875),
                        accent: hex(0x2f6be6),
                        hover_strong: black(0.045),
                        press: black(0.06),
                        stroke: hex(0xe7eaf0),
                        stroke_strong: hex(0xd8dde6),
                    },
                    Some(c),
                )
            }
            ThemePref::SolarizedLight => {
                let c = ContentPalette {
                    paper: hex(0xfdf6e3),
                    toolbar: hex(0xeee8d5),
                    layer: hex(0xfffaf0),
                    stroke: hex(0xd3cbb7),
                    ink: hex(0x657b83),
                    muted: hex(0x93a1a1),
                    accent: hex(0x268bd2),
                    line: hex(0xd3cbb7),
                    code_bg: black(0.05),
                    soft: black(0.05),
                    softer: black(0.03),
                    active_tab: hex(0xfdf6e3),
                    hover_text: hex(0x586e75),
                    canvas: hex(0xeee8d5),
                    view_panel: hex(0xfdf6e3),
                    view_soft: black(0.05),
                };
                (
                    false,
                    ShellPalette {
                        window_bg: hex(0xeee8d5),
                        card: hex(0xfdf6e3),
                        panel_bg: hex(0xfdf6e3),
                        layer: hex(0xfffaf0),
                        ink: hex(0x586e75),
                        ink2: hex(0x93a1a1),
                        accent: hex(0x268bd2),
                        hover_strong: black(0.055),
                        press: black(0.07),
                        stroke: hex(0xd3cbb7),
                        stroke_strong: hex(0xbfb8a5),
                    },
                    Some(c),
                )
            }
        };
        Self {
            dark,
            shell,
            content,
            custom: parsed,
        }
    }
}

static STATE: OnceLock<RwLock<ThemeState>> = OnceLock::new();

pub const DEFAULT_UI_FONT_SIZE: f32 = 13.5;

/// Quiet Focus 字号层级（f32，供 px(...) 与缩放表达式复用）。
pub const TEXT_MICRO: f32 = 11.0;
pub const TEXT_CAPTION: f32 = 11.5;
pub const TEXT_META: f32 = 12.0;
pub const TEXT_UI: f32 = 12.5;
pub const TEXT_LABEL: f32 = 13.0;
pub const TEXT_BODY: f32 = 13.5;

/// Quiet Focus 圆角分级与 4/8/12/16/24 间距节奏。
pub fn radius_xs() -> Pixels {
    px(6.)
}
pub fn radius_sm() -> Pixels {
    px(8.)
}
pub fn radius_md() -> Pixels {
    px(10.)
}
pub fn radius_lg() -> Pixels {
    px(12.)
}
pub fn radius_xl() -> Pixels {
    px(16.)
}

pub fn space_xs() -> Pixels {
    px(4.)
}
pub fn space_sm() -> Pixels {
    px(8.)
}
pub fn space_md() -> Pixels {
    px(12.)
}
pub fn space_lg() -> Pixels {
    px(16.)
}
pub fn space_xl() -> Pixels {
    px(24.)
}

pub fn text_micro() -> Pixels {
    px(TEXT_MICRO)
}
pub fn text_caption() -> Pixels {
    px(TEXT_CAPTION)
}
pub fn text_meta() -> Pixels {
    px(TEXT_META)
}
pub fn text_ui() -> Pixels {
    px(TEXT_UI)
}
pub fn text_label() -> Pixels {
    px(TEXT_LABEL)
}
pub fn text_body() -> Pixels {
    px(TEXT_BODY)
}

#[derive(Clone)]
struct UiStyleState {
    font_size: f32,
    font_family: String,
    scale: f32,
}

static UI_STYLE: OnceLock<RwLock<UiStyleState>> = OnceLock::new();

fn ui_style() -> RwLockReadGuard<'static, UiStyleState> {
    UI_STYLE
        .get_or_init(|| {
            RwLock::new(UiStyleState {
                font_size: DEFAULT_UI_FONT_SIZE,
                font_family: FONT_UI.to_string(),
                scale: 1.0,
            })
        })
        .read()
        .unwrap_or_else(|e| e.into_inner())
}

/// 应用全局样式：默认字体大小、默认字体（空字符串回退内置 UI 字体）与界面缩放。
pub fn configure_style(font_size: f32, font_family: &str, ui_scale: f32) {
    let size = if font_size.is_finite() {
        font_size.clamp(10.0, 28.0)
    } else {
        DEFAULT_UI_FONT_SIZE
    };
    let family = font_family.trim();
    let family = if family.is_empty() { FONT_UI } else { family };
    let scale = if ui_scale.is_finite() {
        ui_scale.clamp(0.8, 1.25)
    } else {
        1.0
    };
    let next = UiStyleState {
        font_size: size,
        font_family: family.to_string(),
        scale,
    };
    let lock = UI_STYLE.get_or_init(|| RwLock::new(next.clone()));
    if let Ok(mut guard) = lock.write() {
        *guard = next;
    }
}

pub fn ui_font_size() -> f32 {
    let state = ui_style();
    state.font_size * state.scale
}

pub fn ui_font_family() -> String {
    ui_style().font_family.clone()
}

/// 全局图标与控件缩放比例：字体基准与界面缩放共同作用。
pub fn ui_scale() -> f32 {
    let state = ui_style();
    ((state.font_size / DEFAULT_UI_FONT_SIZE) * state.scale).clamp(0.5, 3.0)
}

static DENSITY_SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000);

pub fn configure_density(scale: f32) {
    let scale = if scale.is_finite() {
        scale.clamp(0.8, 1.3)
    } else {
        1.0
    };
    DENSITY_SCALE.store(scale.to_bits(), Ordering::Relaxed);
}

pub fn density_scale() -> f32 {
    f32::from_bits(DENSITY_SCALE.load(Ordering::Relaxed)).clamp(0.8, 1.3)
}

fn state() -> RwLockReadGuard<'static, ThemeState> {
    STATE
        .get_or_init(|| {
            RwLock::new(ThemeState::for_pref(
                ThemePref::GitHubLight,
                &ThemeOverride::default(),
            ))
        })
        .read()
        .unwrap_or_else(|e| e.into_inner())
}

/// 初始化 / 切换主题（含全局样式注入）。
pub fn configure(pref: ThemePref, custom: &ThemeOverride) {
    let next = ThemeState::for_pref(pref, custom);
    let lock = STATE.get_or_init(|| RwLock::new(next));
    if let Ok(mut guard) = lock.write() {
        *guard = next;
    }
}

pub fn is_dark() -> bool {
    state().dark
}

/// 主题设置页卡片预览色：(背景、墨色、次要文字、强调色)。
pub fn preview_colors(pref: ThemePref) -> (Hsla, Hsla, Hsla, Hsla) {
    let s = ThemeState::for_pref(pref, &ThemeOverride::default());
    (s.shell.window_bg, s.shell.ink, s.shell.ink2, s.shell.accent)
}

// ---- 全局壳层 token（随主题切换）----

pub fn window_bg() -> Hsla {
    let s = state();
    s.custom.window_bg.unwrap_or(s.shell.window_bg)
}
pub fn card() -> Hsla {
    let s = state();
    s.custom.card.unwrap_or(s.shell.card)
}
pub fn panel_bg() -> Hsla {
    let s = state();
    s.custom.panel_bg.unwrap_or(s.shell.panel_bg)
}
pub fn layer() -> Hsla {
    let s = state();
    s.custom.layer.unwrap_or(s.shell.layer)
}
pub fn ink() -> Hsla {
    let s = state();
    s.custom.ink.unwrap_or(s.shell.ink)
}
pub fn ink2() -> Hsla {
    let s = state();
    s.custom.ink2.unwrap_or(s.shell.ink2)
}
pub fn accent() -> Hsla {
    let s = state();
    s.custom.accent.unwrap_or(s.shell.accent)
}
pub fn hover_strong() -> Hsla {
    let s = state();
    s.custom.hover_strong.unwrap_or(s.shell.hover_strong)
}
pub fn press() -> Hsla {
    let s = state();
    s.custom.press.unwrap_or(s.shell.press)
}
pub fn stroke() -> Hsla {
    let s = state();
    s.custom.stroke.unwrap_or(s.shell.stroke)
}
pub fn stroke_strong() -> Hsla {
    let s = state();
    s.custom.stroke_strong.unwrap_or(s.shell.stroke_strong)
}
pub fn success() -> Hsla {
    if is_dark() {
        hex(0x2f9b6b)
    } else {
        hex(0x1f8a5b)
    }
}

pub fn success_press() -> Hsla {
    if is_dark() {
        hex(0x26835a)
    } else {
        hex(0x18754d)
    }
}

pub fn warning() -> Hsla {
    if is_dark() {
        hex(0xe0a44a)
    } else {
        hex(0xa66a12)
    }
}

pub fn accent_soft() -> Hsla {
    if is_dark() {
        hex(0x1b2a4a)
    } else {
        hex(0xeaf1ff)
    }
}

pub fn danger() -> Hsla {
    if is_dark() {
        hex(0xd9544d)
    } else {
        hex(0xcf4a43)
    }
}

pub fn danger_press() -> Hsla {
    hex(0xb33a35)
}
pub fn danger_ink() -> Hsla {
    hex(0xffffff)
}

pub fn radius_card() -> Pixels {
    px(12.)
}

/// 文本 / Markdown 等内容区内联配色。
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

pub fn content_colors(style: &ViewStyle) -> ContentColors {
    let st = state();
    let mut colors = if let Some(c) = st.content {
        ContentColors {
            is_dark: st.dark,
            paper: c.paper,
            toolbar: c.toolbar,
            layer: c.layer,
            stroke: c.stroke,
            ink: c.ink,
            muted: c.muted,
            accent: c.accent,
            line: c.line,
            code_bg: c.code_bg,
            soft: c.soft,
            softer: c.softer,
            active_tab: c.active_tab,
            hover_text: c.hover_text,
        }
    } else if st.dark {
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
    };
    if let Some(v) = st.custom.paper {
        colors.paper = v;
    }
    if let Some(v) = st.custom.toolbar {
        colors.toolbar = v;
    }
    if let Some(v) = st.custom.content_layer {
        colors.layer = v;
    }
    if let Some(v) = st.custom.content_stroke {
        colors.stroke = v;
    }
    if let Some(v) = st.custom.content_ink {
        colors.ink = v;
    }
    if let Some(v) = st.custom.content_muted {
        colors.muted = v;
    }
    if let Some(v) = st.custom.content_accent {
        colors.accent = v;
    }
    if let Some(v) = st.custom.content_line {
        colors.line = v;
    }
    if let Some(v) = st.custom.code_bg {
        colors.code_bg = v;
    }
    if let Some(v) = st.custom.soft {
        colors.soft = v;
    }
    if let Some(v) = st.custom.softer {
        colors.softer = v;
    }
    if let Some(v) = st.custom.active_tab {
        colors.active_tab = v;
    }
    if let Some(v) = st.custom.hover_text {
        colors.hover_text = v;
    }
    colors
}

/// gpui-component 控件配色（输入框 / 菜单等），随主题同步。
pub struct ComponentPalette {
    pub dark: bool,
    pub background: Hsla,
    pub foreground: Hsla,
    pub primary: Hsla,
    pub primary_foreground: Hsla,
    pub border: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    pub input: Hsla,
    pub ring: Hsla,
    pub secondary: Hsla,
    pub secondary_foreground: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,
}

pub fn component_palette() -> ComponentPalette {
    let st = state();
    if let Some(c) = st.content {
        let primary = st.custom.content_accent.unwrap_or(c.accent);
        ComponentPalette {
            dark: st.dark,
            background: st.custom.paper.unwrap_or(c.paper),
            foreground: st.custom.content_ink.unwrap_or(c.ink),
            primary,
            primary_foreground: if st.dark {
                hex(0x0f1319)
            } else {
                hex(0xffffff)
            },
            border: st.custom.content_line.unwrap_or(c.line),
            muted: st.custom.toolbar.unwrap_or(c.toolbar),
            muted_foreground: st.custom.content_muted.unwrap_or(c.muted),
            input: st.custom.paper.unwrap_or(c.paper),
            ring: primary,
            secondary: st.custom.toolbar.unwrap_or(c.toolbar),
            secondary_foreground: st.custom.content_ink.unwrap_or(c.ink),
            accent: st.custom.soft.unwrap_or(c.soft),
            accent_foreground: st.custom.content_ink.unwrap_or(c.ink),
        }
    } else if st.dark {
        ComponentPalette {
            dark: true,
            background: st.custom.paper.unwrap_or(hex(0x17191d)),
            foreground: st.custom.content_ink.unwrap_or(hex(0xe7e9ef)),
            primary: st.custom.content_accent.unwrap_or(hex(0x4cc2ff)),
            primary_foreground: hex(0x00213b),
            border: st.custom.content_line.unwrap_or(hex(0x272a33)),
            muted: hex(0x20232a),
            muted_foreground: st.custom.content_muted.unwrap_or(hex(0x8d94a4)),
            input: hex(0x1d2026),
            ring: st.custom.content_accent.unwrap_or(hex(0x4cc2ff)),
            secondary: hex(0x22252c),
            secondary_foreground: st.custom.content_ink.unwrap_or(hex(0xe7e9ef)),
            accent: st.custom.active_tab.unwrap_or(hex(0x262a33)),
            accent_foreground: st.custom.content_ink.unwrap_or(hex(0xe7e9ef)),
        }
    } else {
        let shell = st.shell;
        let custom = st.custom;
        let primary = custom.content_accent.unwrap_or(shell.accent);
        ComponentPalette {
            dark: false,
            background: custom.paper.unwrap_or(shell.card),
            foreground: custom.content_ink.unwrap_or(shell.ink),
            primary,
            primary_foreground: hex(0xffffff),
            border: custom.content_line.unwrap_or(shell.stroke),
            muted: custom.toolbar.unwrap_or(shell.window_bg),
            muted_foreground: custom.content_muted.unwrap_or(shell.ink2),
            input: custom.paper.unwrap_or(shell.layer),
            ring: primary,
            secondary: custom.toolbar.unwrap_or(shell.window_bg),
            secondary_foreground: custom.content_ink.unwrap_or(shell.ink),
            accent: custom.active_tab.unwrap_or(shell.stroke),
            accent_foreground: custom.content_ink.unwrap_or(shell.ink),
        }
    }
}

/// 沉浸式视图（图像 / 媒体等）共用配色。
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
    style: &ViewStyle,
    dark_canvas_fallback: u32,
    dark_panel_fallback: u32,
    dark_line_fallback: u32,
) -> ViewColors {
    let st = state();
    let mut colors = if let Some(c) = st.content {
        ViewColors {
            canvas: c.canvas,
            panel: c.view_panel,
            ink: c.ink,
            muted: c.muted,
            accent: c.accent,
            line: c.line,
            soft: c.view_soft,
        }
    } else if st.dark {
        let shell = st.shell;
        let custom = st.custom;
        ViewColors {
            canvas: parse_hex(&style.canvas, hex(dark_canvas_fallback)),
            panel: parse_hex(&style.panel, hex(dark_panel_fallback)),
            ink: parse_hex(
                &style.ink,
                custom.content_ink.or(custom.ink).unwrap_or(shell.ink),
            ),
            muted: parse_hex(
                &style.muted,
                custom.content_muted.or(custom.ink2).unwrap_or(shell.ink2),
            ),
            accent: parse_hex(
                &style.accent,
                custom
                    .content_accent
                    .or(custom.accent)
                    .unwrap_or(shell.accent),
            ),
            line: parse_hex(&style.line, hex(dark_line_fallback)),
            soft: white(0.06),
        }
    } else {
        let shell = st.shell;
        let custom = st.custom;
        ViewColors {
            canvas: custom.card.unwrap_or(shell.card),
            panel: custom.window_bg.unwrap_or(shell.window_bg),
            ink: custom.ink.unwrap_or(shell.ink),
            muted: custom.ink2.unwrap_or(shell.ink2),
            accent: custom.accent.unwrap_or(shell.accent),
            line: custom.stroke.unwrap_or(shell.stroke),
            soft: black(0.055),
        }
    };
    if let Some(v) = st.custom.canvas {
        colors.canvas = v;
    }
    if let Some(v) = st.custom.view_panel {
        colors.panel = v;
    }
    if let Some(v) = st.custom.content_ink {
        colors.ink = v;
    }
    if let Some(v) = st.custom.content_muted {
        colors.muted = v;
    }
    if let Some(v) = st.custom.content_accent {
        colors.accent = v;
    }
    if let Some(v) = st.custom.content_line {
        colors.line = v;
    }
    if let Some(v) = st.custom.view_soft {
        colors.soft = v;
    }
    colors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_override_accepts_hex_and_alpha_colors() {
        let raw = r##"{ "accent": "#7aa2f7", "window_bg": "#16161ecc", "paper": "" }"##;
        let ov: ThemeOverride = serde_json::from_str(raw).expect("valid override");
        assert!(ov.validate().is_ok());
        assert!(!ov.is_empty());
        let parsed = ov.parsed();
        assert!(parsed.accent.is_some());
        assert!(parsed.window_bg.is_some());
        assert!(parsed.paper.is_none());
    }

    #[test]
    fn theme_override_rejects_unknown_or_invalid_colors() {
        let unknown: Result<ThemeOverride, _> = serde_json::from_str(r##"{ "nope": "#fff" }"##);
        assert!(unknown.is_err());
        let bad: ThemeOverride = serde_json::from_str(r##"{ "accent": "blue" }"##).unwrap();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn theme_pref_keeps_legacy_names_and_new_presets() {
        let legacy: ThemePref = serde_json::from_str("\"light\"").unwrap();
        assert_eq!(legacy, ThemePref::Light);
        let dark: ThemePref = serde_json::from_str("\"dark\"").unwrap();
        assert_eq!(dark, ThemePref::Dark);
        let nord: ThemePref = serde_json::from_str("\"nord\"").unwrap();
        assert_eq!(nord, ThemePref::Nord);
        for pref in ThemePref::ALL {
            let text = serde_json::to_string(&pref).unwrap();
            assert_eq!(serde_json::from_str::<ThemePref>(&text).unwrap(), pref);
        }
        assert_eq!(
            ThemePref::ALL
                .iter()
                .filter(|p| !matches!(p, ThemePref::System) && !p.is_dark())
                .count(),
            3
        );
    }
}
