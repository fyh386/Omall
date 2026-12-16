//! 应用偏好（主题 / 关联状态 / 原关联备份 / 面板布局）持久化到 %APPDATA%\OneSoft\settings.json。

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "lowercase")]
pub enum DockSide {
    Top,
    Bottom,
    #[default]
    Left,
    Right,
}

impl DockSide {
    pub fn label(self) -> &'static str {
        match self {
            DockSide::Top => "上",
            DockSide::Bottom => "下",
            DockSide::Left => "左",
            DockSide::Right => "右",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "lowercase")]
pub enum PanelMode {
    #[default]
    Docked,
    Floating,
}

impl PanelMode {
    pub fn label(self) -> &'static str {
        match self {
            PanelMode::Docked => "停靠",
            PanelMode::Floating => "悬浮",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PanelId {
    History,
    Image,
    Text,
    Markdown,
}

impl PanelId {
    pub const ALL: [PanelId; 4] = [
        PanelId::History,
        PanelId::Image,
        PanelId::Text,
        PanelId::Markdown,
    ];

    pub fn key(self) -> &'static str {
        match self {
            PanelId::History => "history",
            PanelId::Image => "image",
            PanelId::Text => "text",
            PanelId::Markdown => "markdown",
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug)]
pub struct PanelLayout {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub side: DockSide,
    #[serde(default)]
    pub mode: PanelMode,
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug)]
pub struct LayoutPrefs {
    #[serde(default = "default_history")]
    pub history: PanelLayout,
    #[serde(default = "default_image")]
    pub image: PanelLayout,
    #[serde(default = "default_text")]
    pub text: PanelLayout,
    #[serde(default = "default_markdown")]
    pub markdown: PanelLayout,
}

impl Default for LayoutPrefs {
    fn default() -> Self {
        Self {
            history: default_history(),
            image: default_image(),
            text: default_text(),
            markdown: default_markdown(),
        }
    }
}

fn default_history() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Left,
        mode: PanelMode::Docked,
    }
}
fn default_image() -> PanelLayout {
    PanelLayout {
        enabled: false,
        side: DockSide::Top,
        mode: PanelMode::Docked,
    }
}
fn default_text() -> PanelLayout {
    PanelLayout {
        enabled: false,
        side: DockSide::Bottom,
        mode: PanelMode::Docked,
    }
}
fn default_markdown() -> PanelLayout {
    PanelLayout {
        enabled: false,
        side: DockSide::Right,
        mode: PanelMode::Docked,
    }
}

impl LayoutPrefs {
    pub fn panel(&self, id: PanelId) -> PanelLayout {
        match id {
            PanelId::History => self.history,
            PanelId::Image => self.image,
            PanelId::Text => self.text,
            PanelId::Markdown => self.markdown,
        }
    }

    pub fn panel_mut(&mut self, id: PanelId) -> &mut PanelLayout {
        match id {
            PanelId::History => &mut self.history,
            PanelId::Image => &mut self.image,
            PanelId::Text => &mut self.text,
            PanelId::Markdown => &mut self.markdown,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub theme: ThemePref,
    #[serde(default)]
    pub associated: HashMap<String, bool>,
    #[serde(default)]
    pub previous_defaults: HashMap<String, Option<String>>,
    #[serde(default)]
    pub layout: LayoutPrefs,
}

impl Global for Prefs {}

impl Prefs {
    pub fn dir() -> PathBuf {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("OneSoft")
    }

    pub fn file() -> PathBuf {
        Self::dir().join("settings.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::file())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| Self {
                theme: ThemePref::default(),
                associated: HashMap::new(),
                previous_defaults: HashMap::new(),
                layout: LayoutPrefs::default(),
            })
    }

    pub fn save(&self) {
        let file = Self::file();
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(file, text);
        }
    }

    pub fn is_dark(&self) -> bool {
        self.theme == ThemePref::Dark
    }
}

pub fn init(cx: &mut App) {
    let prefs = Prefs::load();
    crate::theme::set_dark(prefs.is_dark());
    cx.set_global(prefs);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_without_layout_use_defaults() {
        let prefs: Prefs = serde_json::from_str(
            r#"{"theme":"light","associated":{},"previous_defaults":{}}"#,
        )
        .unwrap();
        assert!(prefs.layout.history.enabled);
        assert_eq!(prefs.layout.history.side, DockSide::Left);
        assert_eq!(prefs.layout.history.mode, PanelMode::Docked);
        assert!(!prefs.layout.image.enabled);
        assert_eq!(prefs.layout.image.side, DockSide::Top);
        assert_eq!(prefs.layout.markdown.side, DockSide::Right);
    }

    #[test]
    fn layout_roundtrip() {
        let mut layout = LayoutPrefs::default();
        layout.image.enabled = true;
        layout.image.side = DockSide::Bottom;
        layout.image.mode = PanelMode::Floating;
        let json = serde_json::to_string(&layout).unwrap();
        let back: LayoutPrefs = serde_json::from_str(&json).unwrap();
        assert!(back.image.enabled);
        assert_eq!(back.image.side, DockSide::Bottom);
        assert_eq!(back.image.mode, PanelMode::Floating);
    }
}
