//! 应用偏好（主题 / 自定义文件关联规则 / 原关联备份 / 面板布局）持久化到 %APPDATA%\OneSoft\settings.json。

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
    Archive,
}

impl PanelId {
    pub fn key(self) -> &'static str {
        match self {
            PanelId::History => "history",
            PanelId::Image => "image",
            PanelId::Text => "text",
            PanelId::Markdown => "markdown",
            PanelId::Archive => "archive",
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
    #[serde(default = "default_archive")]
    pub archive: PanelLayout,
}

impl Default for LayoutPrefs {
    fn default() -> Self {
        Self {
            history: default_history(),
            image: default_image(),
            text: default_text(),
            markdown: default_markdown(),
            archive: default_archive(),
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
        enabled: true,
        side: DockSide::Top,
        mode: PanelMode::Docked,
    }
}
fn default_text() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Bottom,
        mode: PanelMode::Docked,
    }
}
fn default_markdown() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Right,
        mode: PanelMode::Docked,
    }
}
fn default_archive() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Bottom,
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
            PanelId::Archive => self.archive,
        }
    }

    pub fn panel_mut(&mut self, id: PanelId) -> &mut PanelLayout {
        match id {
            PanelId::History => &mut self.history,
            PanelId::Image => &mut self.image,
            PanelId::Text => &mut self.text,
            PanelId::Markdown => &mut self.markdown,
            PanelId::Archive => &mut self.archive,
        }
    }
}

/// 自定义文件关联规则：一个扩展名只能属于一个功能。
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct AssocRule {
    pub ext: String,
    pub feature: String,
}

fn default_assoc_rules() -> Vec<AssocRule> {
    crate::assoc::default_rules()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub theme: ThemePref,
    #[serde(default = "default_assoc_rules")]
    pub assoc_rules: Vec<AssocRule>,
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
        if let Ok(text) = std::fs::read_to_string(Self::file())
            && let Ok(prefs) = serde_json::from_str::<Prefs>(&text)
        {
            return prefs;
        }
        Self::default()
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

    pub fn rules_for(&self, feature: &str) -> Vec<String> {
        self.assoc_rules
            .iter()
            .filter(|r| r.feature == feature)
            .map(|r| r.ext.clone())
            .collect()
    }

    /// 添加扩展名到指定功能；已属于其他功能时返回冲突错误。
    pub fn add_assoc_rule(&mut self, ext_raw: &str, feature: &str) -> Result<String, String> {
        let ext = crate::assoc::normalize_ext(ext_raw)?;
        if let Some(rule) = self.assoc_rules.iter().find(|r| r.ext == ext) {
            if rule.feature == feature {
                return Err(format!("扩展名 .{ext} 已在该功能中"));
            }
            let other = crate::assoc::feature(&rule.feature)
                .map(|f| f.title)
                .unwrap_or(rule.feature.as_str());
            return Err(format!("扩展名冲突：.{ext} 已分配给「{other}」"));
        }
        self.assoc_rules.push(AssocRule {
            ext: ext.clone(),
            feature: feature.to_string(),
        });
        Ok(ext)
    }

    pub fn remove_assoc_rule(&mut self, feature: &str, ext: &str) -> bool {
        let before = self.assoc_rules.len();
        self.assoc_rules
            .retain(|r| !(r.feature == feature && r.ext == ext));
        self.assoc_rules.len() != before
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: ThemePref::default(),
            assoc_rules: default_assoc_rules(),
            previous_defaults: HashMap::new(),
            layout: LayoutPrefs::default(),
        }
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
        let prefs: Prefs =
            serde_json::from_str(r#"{"theme":"light","associated":{},"previous_defaults":{}}"#)
                .unwrap();
        assert!(prefs.layout.history.enabled);
        assert_eq!(prefs.layout.history.side, DockSide::Left);
        assert_eq!(prefs.layout.history.mode, PanelMode::Docked);
        assert!(prefs.layout.image.enabled);
        assert!(prefs.layout.text.enabled);
        assert!(prefs.layout.markdown.enabled);
        assert!(prefs.layout.archive.enabled);
        assert!(!prefs.assoc_rules.is_empty());
    }

    #[test]
    fn layout_roundtrip() {
        let mut layout = LayoutPrefs::default();
        layout.history.side = DockSide::Bottom;
        layout.history.mode = PanelMode::Floating;
        layout.image.enabled = false;
        let json = serde_json::to_string(&layout).unwrap();
        let back: LayoutPrefs = serde_json::from_str(&json).unwrap();
        assert_eq!(back.history.side, DockSide::Bottom);
        assert_eq!(back.history.mode, PanelMode::Floating);
        assert!(!back.image.enabled);
        assert!(back.text.enabled);
    }

    #[test]
    fn assoc_rules_reject_conflicts_and_duplicates() {
        let mut prefs = Prefs::default();
        assert_eq!(prefs.rules_for("image").len(), 6);
        assert!(prefs.rules_for("markdown").contains(&"md".to_string()));
        assert!(prefs.add_assoc_rule("PNG", "image").is_err());
        let err = prefs.add_assoc_rule(".md", "text").unwrap_err();
        assert!(err.contains("冲突"));
        assert_eq!(prefs.add_assoc_rule(".svg", "image").unwrap(), "svg");
        assert!(prefs.add_assoc_rule("svg", "text").is_err());
        assert!(prefs.add_assoc_rule("a/b", "image").is_err());
        assert!(prefs.add_assoc_rule("", "image").is_err());
        assert!(prefs.remove_assoc_rule("image", "svg"));
        assert!(prefs.add_assoc_rule("svg", "text").is_ok());
    }
}
