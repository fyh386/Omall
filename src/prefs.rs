//! 应用偏好（主题 / 自定义文件关联规则 / 原关联备份 / 面板布局）持久化到 %APPDATA%\omall\settings.json。

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};

use crate::manifest::{StyleOverride, ViewStyle};
use crate::theme::ThemeOverride;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ImageWheelMode {
    #[default]
    Zoom,
    PrevNext,
}

impl ImageWheelMode {
    pub fn label(self) -> &'static str {
        match self {
            ImageWheelMode::Zoom => "滚轮：缩放图片",
            ImageWheelMode::PrevNext => "滚轮：上一张 / 下一张",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum CloseAction {
    #[default]
    Ask,
    MinimizeToTray,
    Exit,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePref {
    Light,
    Dark,
    OneDark,
    Dracula,
    Nord,
    TokyoNight,
    Monokai,
    #[default]
    GitHubLight,
    SolarizedLight,
}

impl ThemePref {
    pub const ALL: [ThemePref; 9] = [
        ThemePref::Light,
        ThemePref::Dark,
        ThemePref::OneDark,
        ThemePref::Dracula,
        ThemePref::Nord,
        ThemePref::TokyoNight,
        ThemePref::Monokai,
        ThemePref::GitHubLight,
        ThemePref::SolarizedLight,
    ];

    pub fn is_dark(self) -> bool {
        !matches!(
            self,
            ThemePref::Light | ThemePref::GitHubLight | ThemePref::SolarizedLight
        )
    }

    pub fn key(self) -> &'static str {
        match self {
            ThemePref::Light => "light",
            ThemePref::Dark => "dark",
            ThemePref::OneDark => "one-dark",
            ThemePref::Dracula => "dracula",
            ThemePref::Nord => "nord",
            ThemePref::TokyoNight => "tokyo-night",
            ThemePref::Monokai => "monokai",
            ThemePref::GitHubLight => "github-light",
            ThemePref::SolarizedLight => "solarized-light",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemePref::Light => "白天 · 暖纸",
            ThemePref::Dark => "暗黑 · Argus",
            ThemePref::OneDark => "One Dark",
            ThemePref::Dracula => "Dracula",
            ThemePref::Nord => "Nord",
            ThemePref::TokyoNight => "Tokyo Night",
            ThemePref::Monokai => "Monokai",
            ThemePref::GitHubLight => "GitHub Light",
            ThemePref::SolarizedLight => "Solarized Light",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            ThemePref::Light => "暖纸面浅色样式，文本与 Markdown 保持纸面色彩。",
            ThemePref::Dark => "Argus 风格深色样式，整体低对比护眼。",
            ThemePref::OneDark => "Atom One Dark 经典配色，蓝色强调。",
            ThemePref::Dracula => "高对比深色搭配紫色强调。",
            ThemePref::Nord => "北欧冷色调，柔和蓝灰配色。",
            ThemePref::TokyoNight => "东京夜，深蓝底色与亮蓝强调。",
            ThemePref::Monokai => "经典 Monokai 深色，绿色强调。",
            ThemePref::GitHubLight => "GitHub 浅色界面，清爽白底蓝强调。",
            ThemePref::SolarizedLight => "Solarized 浅色，柔和米黄底色。",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "lowercase")]
pub enum AiFormat {
    #[default]
    OpenAi,
    Anthropic,
    Gemini,
}

impl AiFormat {
    pub fn label(self) -> &'static str {
        match self {
            AiFormat::OpenAi => "OpenAI 兼容",
            AiFormat::Anthropic => "Anthropic",
            AiFormat::Gemini => "Gemini",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            AiFormat::OpenAi => "https://api.openai.com/v1",
            AiFormat::Anthropic => "https://api.anthropic.com",
            AiFormat::Gemini => "https://generativelanguage.googleapis.com/v1beta",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            AiFormat::OpenAi => "gpt-4o-mini",
            AiFormat::Anthropic => "claude-3-5-sonnet-latest",
            AiFormat::Gemini => "gemini-2.0-flash",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            AiFormat::OpenAi => {
                "兼容 OpenAI / DeepSeek / Qwen / Moonshot / OpenRouter / Ollama：地址以 /v1 结尾"
            }
            AiFormat::Anthropic => "Claude 原生 Messages API：地址填 https://api.anthropic.com",
            AiFormat::Gemini => "Google Gemini 原生 API：地址填 .../v1beta",
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct AiPrefs {
    #[serde(default)]
    pub format: AiFormat,
    #[serde(default = "default_ai_base")]
    pub base_url: String,
    #[serde(default = "default_ai_model")]
    pub model: String,
}

fn default_ai_base() -> String {
    AiFormat::default().default_base_url().to_string()
}

fn default_ai_model() -> String {
    AiFormat::default().default_model().to_string()
}

impl Default for AiPrefs {
    fn default() -> Self {
        Self {
            format: AiFormat::default(),
            base_url: default_ai_base(),
            model: default_ai_model(),
        }
    }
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

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "lowercase")]
pub enum PanelMode {
    #[default]
    Docked,
    Floating,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum PanelId {
    History,
    Image,
    Text,
    Markdown,
    Office,
    Archive,
    Media,
    Download,
    Files,
    Ai,
    Clean,
    Taskbar,
}

impl PanelId {
    pub fn key(self) -> &'static str {
        match self {
            PanelId::History => "history",
            PanelId::Image => "image",
            PanelId::Text => "text",
            PanelId::Markdown => "markdown",
            PanelId::Office => "office",
            PanelId::Archive => "archive",
            PanelId::Media => "media",
            PanelId::Download => "download",
            PanelId::Files => "files",
            PanelId::Ai => "ai",
            PanelId::Clean => "clean",
            PanelId::Taskbar => "taskbar",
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
    #[serde(default = "default_office")]
    pub office: PanelLayout,
    #[serde(default = "default_archive")]
    pub archive: PanelLayout,
    #[serde(default = "default_media")]
    pub media: PanelLayout,
    #[serde(default = "default_download")]
    pub download: PanelLayout,
    #[serde(default = "default_files")]
    pub files: PanelLayout,
    #[serde(default = "default_ai")]
    pub ai: PanelLayout,
    #[serde(default = "default_clean")]
    pub clean: PanelLayout,
    #[serde(default = "default_taskbar")]
    pub taskbar: PanelLayout,
}

impl Default for LayoutPrefs {
    fn default() -> Self {
        Self {
            history: default_history(),
            image: default_image(),
            text: default_text(),
            markdown: default_markdown(),
            office: default_office(),
            archive: default_archive(),
            media: default_media(),
            download: default_download(),
            files: default_files(),
            ai: default_ai(),
            clean: default_clean(),
            taskbar: default_taskbar(),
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
fn default_office() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Bottom,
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
fn default_media() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Bottom,
        mode: PanelMode::Docked,
    }
}
fn default_download() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Bottom,
        mode: PanelMode::Docked,
    }
}
fn default_files() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Bottom,
        mode: PanelMode::Docked,
    }
}
fn default_ai() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Bottom,
        mode: PanelMode::Docked,
    }
}
fn default_clean() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Bottom,
        mode: PanelMode::Docked,
    }
}
fn default_taskbar() -> PanelLayout {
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
            PanelId::Office => self.office,
            PanelId::Archive => self.archive,
            PanelId::Media => self.media,
            PanelId::Download => self.download,
            PanelId::Files => self.files,
            PanelId::Ai => self.ai,
            PanelId::Clean => self.clean,
            PanelId::Taskbar => self.taskbar,
        }
    }

    pub fn panel_mut(&mut self, id: PanelId) -> &mut PanelLayout {
        match id {
            PanelId::History => &mut self.history,
            PanelId::Image => &mut self.image,
            PanelId::Text => &mut self.text,
            PanelId::Markdown => &mut self.markdown,
            PanelId::Office => &mut self.office,
            PanelId::Archive => &mut self.archive,
            PanelId::Media => &mut self.media,
            PanelId::Download => &mut self.download,
            PanelId::Files => &mut self.files,
            PanelId::Ai => &mut self.ai,
            PanelId::Clean => &mut self.clean,
            PanelId::Taskbar => &mut self.taskbar,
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

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct TaskbarPrefs {
    #[serde(default = "default_true")]
    pub show_cpu: bool,
    #[serde(default = "default_true")]
    pub show_memory: bool,
    #[serde(default = "default_true")]
    pub show_network: bool,
    #[serde(default = "default_taskbar_interval")]
    pub interval_ms: u64,
    #[serde(default = "default_taskbar_font")]
    pub font_family: String,
    #[serde(default = "default_taskbar_cpu_color")]
    pub cpu_color: String,
    #[serde(default = "default_taskbar_memory_color")]
    pub memory_color: String,
    #[serde(default = "default_taskbar_network_color")]
    pub network_color: String,
}

fn default_taskbar_interval() -> u64 {
    1000
}

fn default_taskbar_font() -> String {
    #[cfg(target_os = "macos")]
    {
        "PingFang SC".into()
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Microsoft YaHei UI".into()
    }
}

fn default_taskbar_cpu_color() -> String {
    "#6EC8FF".into()
}

fn default_taskbar_memory_color() -> String {
    "#BCAAFF".into()
}

fn default_taskbar_network_color() -> String {
    "#7FE0C0".into()
}

impl Default for TaskbarPrefs {
    fn default() -> Self {
        Self {
            show_cpu: true,
            show_memory: true,
            show_network: true,
            interval_ms: default_taskbar_interval(),
            font_family: default_taskbar_font(),
            cpu_color: default_taskbar_cpu_color(),
            memory_color: default_taskbar_memory_color(),
            network_color: default_taskbar_network_color(),
        }
    }
}

const PREFS_SCHEMA: u32 = 5;

#[derive(Clone, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub theme: ThemePref,
    #[serde(default)]
    pub theme_override: ThemeOverride,
    #[serde(default)]
    pub close_action: CloseAction,
    #[serde(default = "default_assoc_rules")]
    pub assoc_rules: Vec<AssocRule>,
    #[serde(default)]
    pub previous_defaults: HashMap<String, Option<String>>,
    #[serde(default)]
    pub layout: LayoutPrefs,
    #[serde(default)]
    pub download_dir: Option<String>,
    #[serde(default)]
    pub files_last_dir: Option<String>,
    #[serde(default)]
    pub files_shelf: Vec<String>,
    #[serde(default)]
    pub image_wheel_mode: ImageWheelMode,
    #[serde(default = "default_text_threshold_kb")]
    pub text_large_threshold_kb: u32,
    #[serde(default)]
    pub markdown_default_edit: bool,
    #[serde(default = "default_true")]
    pub markdown_default_split: bool,
    #[serde(default = "default_true")]
    pub archive_preview_enabled: bool,
    #[serde(default)]
    pub media_software_decode: bool,
    #[serde(default)]
    pub files_show_hidden: bool,
    #[serde(default = "default_office_scale")]
    pub office_font_scale_percent: u16,
    #[serde(default)]
    pub history_pinned: bool,
    #[serde(default)]
    pub image_gallery_pinned: bool,
    #[serde(default)]
    pub ai: AiPrefs,
    #[serde(default = "default_media_volume")]
    pub media_volume: f64,
    #[serde(default)]
    pub download_proxy: Option<String>,
    #[serde(default)]
    pub download_headers: Vec<String>,
    #[serde(default)]
    pub files_tabs: Vec<String>,
    #[serde(default)]
    pub files_active_tab: usize,
    #[serde(default)]
    pub files_view_modes: HashMap<String, String>,
    #[serde(default = "default_history_width")]
    pub history_panel_width: f32,
    #[serde(default = "default_files_preview_width")]
    pub files_preview_width: f32,
    #[serde(default)]
    pub feature_styles: HashMap<String, StyleOverride>,
    #[serde(default)]
    pub taskbar_monitor: TaskbarPrefs,
}

fn default_history_width() -> f32 {
    260.0
}

fn default_files_preview_width() -> f32 {
    420.0
}

fn default_text_threshold_kb() -> u32 {
    1024
}

fn default_true() -> bool {
    true
}

fn default_office_scale() -> u16 {
    100
}

fn default_media_volume() -> f64 {
    100.0
}

impl Global for Prefs {}

#[cfg(windows)]
const LEGACY_APP_DIR: &str = "OneSoft";

impl Prefs {
    #[cfg(windows)]
    pub fn dir() -> PathBuf {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("omall")
    }

    #[cfg(target_os = "macos")]
    pub fn dir() -> PathBuf {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library/Application Support/omall")
    }

    #[cfg(windows)]
    fn migrate_legacy_files() {
        let Some(base) = std::env::var_os("APPDATA").map(PathBuf::from) else {
            return;
        };
        let old = base.join(LEGACY_APP_DIR);
        let new = Self::dir();
        if old == new || !old.is_dir() {
            return;
        }
        let _ = std::fs::create_dir_all(&new);
        for name in ["settings.json", "history.json", "downloads.json"] {
            let src = old.join(name);
            let dst = new.join(name);
            if src.is_file() && !dst.exists() {
                let _ = std::fs::copy(src, dst);
            }
        }
    }

    #[cfg(not(windows))]
    fn migrate_legacy_files() {}

    pub fn file() -> PathBuf {
        Self::dir().join("settings.json")
    }

    pub fn load() -> Self {
        Self::migrate_legacy_files();
        if let Ok(text) = std::fs::read_to_string(Self::file())
            && let Ok(mut prefs) = serde_json::from_str::<Prefs>(&text)
        {
            if prefs.schema_version < PREFS_SCHEMA {
                prefs.migrate();
                prefs.save();
            }
            return prefs;
        }
        Self::default()
    }

    /// 旧版本配置升级：补齐新增插件（媒体播放 / 文件下载）的默认扩展名规则，不覆盖已有占用。
    fn migrate(&mut self) {
        for rule in default_assoc_rules()
            .into_iter()
            .filter(|r| r.feature == "media" || r.feature == "download" || r.feature == "office")
        {
            if !self.assoc_rules.iter().any(|r| r.ext == rule.ext) {
                self.assoc_rules.push(rule);
            }
        }
        if !self.assoc_rules.iter().any(|r| r.ext == "rar") {
            self.assoc_rules.push(AssocRule {
                ext: "rar".into(),
                feature: "archive".into(),
            });
        }
        self.schema_version = PREFS_SCHEMA;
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
        self.theme.is_dark()
    }

    /// 合并某功能的用户样式覆盖（设置 → 功能开关 → 样式注入）。
    pub fn style_for(&self, feature_key: &str, base: &ViewStyle) -> ViewStyle {
        let mut style = base.clone();
        if let Some(over) = self.feature_styles.get(feature_key) {
            over.apply(&mut style);
        }
        style
    }

    pub fn history_width(&self) -> f32 {
        self.history_panel_width.clamp(180.0, 480.0)
    }

    pub fn files_preview_width(&self) -> f32 {
        self.files_preview_width.clamp(280.0, 760.0)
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
            schema_version: PREFS_SCHEMA,
            theme: ThemePref::default(),
            theme_override: ThemeOverride::default(),
            close_action: CloseAction::default(),
            assoc_rules: default_assoc_rules(),
            previous_defaults: HashMap::new(),
            layout: LayoutPrefs::default(),
            download_dir: None,
            files_last_dir: None,
            files_shelf: Vec::new(),
            image_wheel_mode: ImageWheelMode::default(),
            text_large_threshold_kb: default_text_threshold_kb(),
            markdown_default_edit: false,
            markdown_default_split: true,
            archive_preview_enabled: default_true(),
            media_software_decode: false,
            files_show_hidden: false,
            office_font_scale_percent: default_office_scale(),
            history_pinned: false,
            image_gallery_pinned: false,
            ai: AiPrefs::default(),
            media_volume: default_media_volume(),
            download_proxy: None,
            download_headers: Vec::new(),
            files_tabs: Vec::new(),
            files_active_tab: 0,
            files_view_modes: HashMap::new(),
            history_panel_width: default_history_width(),
            files_preview_width: default_files_preview_width(),
            feature_styles: HashMap::new(),
            taskbar_monitor: TaskbarPrefs::default(),
        }
    }
}

pub fn init(cx: &mut App) {
    let prefs = Prefs::load();
    crate::theme::configure(prefs.theme, &prefs.theme_override);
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
        assert!(prefs.layout.office.enabled);
        assert!(prefs.layout.archive.enabled);
        assert!(prefs.layout.media.enabled);
        assert!(prefs.layout.download.enabled);
        assert!(prefs.layout.files.enabled);
        assert!(prefs.layout.ai.enabled);
        assert!(prefs.download_dir.is_none());
        assert!(prefs.files_last_dir.is_none());
        assert!(!prefs.assoc_rules.is_empty());
        assert!(!prefs.history_pinned);
        assert!(!prefs.image_gallery_pinned);
    }

    #[test]
    fn ai_format_uses_short_names() {
        assert_eq!(serde_json::to_string(&AiFormat::OpenAi).unwrap(), "\"openai\"");
        assert_eq!(serde_json::to_string(&AiFormat::Anthropic).unwrap(), "\"anthropic\"");
        let prefs: Prefs = serde_json::from_str(
            r#"{"ai":{"format":"gemini","base_url":"x","model":"m"}}"#,
        )
        .unwrap();
        assert_eq!(prefs.ai.format, AiFormat::Gemini);
        assert_eq!(prefs.ai.model, "m");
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
        assert_eq!(prefs.rules_for("image").len(), 7);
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

    #[test]
    fn migration_adds_media_rules_without_overwriting_existing() {
        let mut old: Prefs =
            serde_json::from_str(r#"{"theme":"dark","assoc_rules":[]}"#).unwrap();
        assert_eq!(old.schema_version, 0);
        old.assoc_rules.push(AssocRule {
            ext: "mp4".into(),
            feature: "text".into(),
        });
        old.migrate();
        assert_eq!(old.schema_version, PREFS_SCHEMA);
        assert_eq!(
            old.assoc_rules.iter().find(|r| r.ext == "mp4").unwrap().feature,
            "text"
        );
        assert!(old.rules_for("media").contains(&"mkv".to_string()));
        assert!(!old.rules_for("media").contains(&"mp4".to_string()));
        assert!(old.rules_for("download").contains(&"torrent".to_string()));
        assert!(old.rules_for("office").contains(&"docx".to_string()));
        assert!(old.rules_for("office").contains(&"xlsx".to_string()));
        assert!(old.rules_for("office").contains(&"pptx".to_string()));
        assert!(old.rules_for("archive").contains(&"rar".to_string()));
    }
}
