//! 应用偏好（主题 / 自定义文件关联规则 / 原关联备份 / 面板布局）持久化到 %APPDATA%\omall\settings.json。

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};

use crate::i18n::LanguagePref;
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
            ImageWheelMode::Zoom => crate::i18n::t("滚轮：缩放图片"),
            ImageWheelMode::PrevNext => crate::i18n::t("滚轮：上一张 / 下一张"),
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
    System,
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
    pub const ALL: [ThemePref; 10] = [
        ThemePref::System,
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

    pub fn resolved(self) -> ThemePref {
        if matches!(self, ThemePref::System) {
            system_theme_pref()
        } else {
            self
        }
    }

    pub fn is_dark(self) -> bool {
        !matches!(
            self.resolved(),
            ThemePref::Light | ThemePref::GitHubLight | ThemePref::SolarizedLight
        )
    }

    pub fn key(self) -> &'static str {
        match self {
            ThemePref::System => "system",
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
            ThemePref::System => crate::i18n::t("跟随系统"),
            ThemePref::Light => crate::i18n::t("白天 · 暖纸"),
            ThemePref::Dark => crate::i18n::t("暗黑 · Argus"),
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
            ThemePref::System => crate::i18n::t("根据系统应用深浅模式自动选择浅色或暗色主题。"),
            ThemePref::Light => crate::i18n::t("暖纸面浅色样式，文本与 Markdown 保持纸面色彩。"),
            ThemePref::Dark => crate::i18n::t("Argus 风格深色样式，整体低对比护眼。"),
            ThemePref::OneDark => crate::i18n::t("Atom One Dark 经典配色，蓝色强调。"),
            ThemePref::Dracula => crate::i18n::t("高对比深色搭配紫色强调。"),
            ThemePref::Nord => crate::i18n::t("北欧冷色调，柔和蓝灰配色。"),
            ThemePref::TokyoNight => crate::i18n::t("东京夜，深蓝底色与亮蓝强调。"),
            ThemePref::Monokai => crate::i18n::t("经典 Monokai 深色，绿色强调。"),
            ThemePref::GitHubLight => crate::i18n::t("GitHub 浅色界面，清爽白底蓝强调。"),
            ThemePref::SolarizedLight => crate::i18n::t("Solarized 浅色，柔和米黄底色。"),
        }
    }
}

fn system_theme_pref() -> ThemePref {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let light = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_value::<u32, _>("AppsUseLightTheme"))
        .map(|value| value != 0)
        .unwrap_or(true);
    if light {
        ThemePref::GitHubLight
    } else {
        ThemePref::Dark
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum UiDensity {
    Compact,
    #[default]
    Standard,
    Comfortable,
}

impl UiDensity {
    pub const ALL: [UiDensity; 3] = [
        UiDensity::Compact,
        UiDensity::Standard,
        UiDensity::Comfortable,
    ];

    pub fn key(self) -> &'static str {
        match self {
            UiDensity::Compact => "compact",
            UiDensity::Standard => "standard",
            UiDensity::Comfortable => "comfortable",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            UiDensity::Compact => crate::i18n::t("紧凑"),
            UiDensity::Standard => crate::i18n::t("标准"),
            UiDensity::Comfortable => crate::i18n::t("宽松"),
        }
    }

    pub fn scale(self) -> f32 {
        match self {
            UiDensity::Compact => 0.88,
            UiDensity::Standard => 1.0,
            UiDensity::Comfortable => 1.16,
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
            AiFormat::OpenAi => crate::i18n::t("OpenAI 兼容"),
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
            AiFormat::OpenAi => crate::i18n::t(
                "兼容 OpenAI / DeepSeek / Qwen / Moonshot / OpenRouter / Ollama：地址以 /v1 结尾",
            ),
            AiFormat::Anthropic => {
                crate::i18n::t("Claude 原生 Messages API：地址填 https://api.anthropic.com")
            }
            AiFormat::Gemini => crate::i18n::t("Google Gemini 原生 API：地址填 .../v1beta"),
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
    Notes,
    Monitor,
    Clipboard,
    Desktop,
    Recommend,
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
            PanelId::Notes => "notes",
            PanelId::Monitor => "monitor",
            PanelId::Clipboard => "clipboard",
            PanelId::Desktop => "desktop",
            PanelId::Recommend => "recommend",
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
    #[serde(default = "default_notes")]
    pub notes: PanelLayout,
    #[serde(default = "default_monitor")]
    pub monitor: PanelLayout,
    /// 兼容旧配置：任务栏监控现在是系统监控功能内的子开关。
    #[serde(default = "default_taskbar")]
    pub taskbar: PanelLayout,
    #[serde(default = "default_clipboard_panel")]
    pub clipboard: PanelLayout,
    #[serde(default = "default_desktop_panel")]
    pub desktop: PanelLayout,
    #[serde(default = "default_recommend_panel")]
    pub recommend: PanelLayout,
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
            notes: default_notes(),
            monitor: default_monitor(),
            taskbar: default_taskbar(),
            clipboard: default_clipboard_panel(),
            desktop: default_desktop_panel(),
            recommend: default_recommend_panel(),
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
fn default_notes() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Left,
        mode: PanelMode::Docked,
    }
}

fn default_monitor() -> PanelLayout {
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

fn default_clipboard_panel() -> PanelLayout {
    PanelLayout {
        enabled: true,
        side: DockSide::Bottom,
        mode: PanelMode::Docked,
    }
}

/// 桌面管理默认关闭：开启后会接管 Windows 桌面图标并显示桌面上方栅栏窗口。
fn default_desktop_panel() -> PanelLayout {
    PanelLayout {
        enabled: false,
        side: DockSide::Bottom,
        mode: PanelMode::Docked,
    }
}

fn default_recommend_panel() -> PanelLayout {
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
            PanelId::Notes => self.notes,
            PanelId::Monitor => self.monitor,
            PanelId::Clipboard => self.clipboard,
            PanelId::Desktop => self.desktop,
            PanelId::Recommend => self.recommend,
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
            PanelId::Notes => &mut self.notes,
            PanelId::Monitor => &mut self.monitor,
            PanelId::Clipboard => &mut self.clipboard,
            PanelId::Desktop => &mut self.desktop,
            PanelId::Recommend => &mut self.recommend,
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
    "Microsoft YaHei UI".into()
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

/// 全局快捷键（截图 / 录屏）与截图、录制参数；保存目录留空时使用图片目录下的 omall 子目录。
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ShortcutPrefs {
    #[serde(default = "default_true")]
    pub screenshot_enabled: bool,
    #[serde(default = "default_true")]
    pub recording_enabled: bool,
    #[serde(default = "default_screenshot_hotkey")]
    pub screenshot_hotkey: String,
    #[serde(default = "default_recording_hotkey")]
    pub recording_hotkey: String,
    #[serde(default)]
    pub save_dir: Option<String>,
    #[serde(default = "default_record_fps")]
    pub record_fps: u32,
    #[serde(default = "default_record_bitrate_kbps")]
    pub record_bitrate_kbps: u32,
}

fn default_screenshot_hotkey() -> String {
    "ctrl+alt+a".into()
}

fn default_recording_hotkey() -> String {
    "ctrl+alt+r".into()
}

fn default_record_fps() -> u32 {
    30
}

fn default_record_bitrate_kbps() -> u32 {
    8000
}

impl Default for ShortcutPrefs {
    fn default() -> Self {
        Self {
            screenshot_enabled: true,
            recording_enabled: true,
            screenshot_hotkey: default_screenshot_hotkey(),
            recording_hotkey: default_recording_hotkey(),
            save_dir: None,
            record_fps: default_record_fps(),
            record_bitrate_kbps: default_record_bitrate_kbps(),
        }
    }
}

impl ShortcutPrefs {
    /// 生效的保存目录：优先用户填写，其次 `图片\omall`，再退回配置目录下的 captures。
    pub fn save_dir_path(&self) -> PathBuf {
        if let Some(raw) = self
            .save_dir
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return PathBuf::from(raw);
        }
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .map(|dir| dir.join("Pictures").join("omall"))
            .unwrap_or_else(|| Prefs::dir().join("captures"))
    }

    pub fn record_fps(&self) -> u32 {
        if self.record_fps == 0 {
            default_record_fps()
        } else {
            self.record_fps.clamp(5, 60)
        }
    }

    pub fn record_bitrate_kbps(&self) -> u32 {
        if self.record_bitrate_kbps == 0 {
            default_record_bitrate_kbps()
        } else {
            self.record_bitrate_kbps.clamp(500, 100_000)
        }
    }
}

pub const STYLE_FONT_SIZE_MIN: f32 = 10.0;
pub const STYLE_FONT_SIZE_MAX: f32 = 28.0;

fn default_style_font_size() -> f32 {
    crate::theme::DEFAULT_UI_FONT_SIZE
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct StylePrefs {
    #[serde(default = "default_style_font_size")]
    pub font_size: f32,
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_file: Option<String>,
    #[serde(default)]
    pub text: TextEditStylePrefs,
}

impl Default for StylePrefs {
    fn default() -> Self {
        Self {
            font_size: default_style_font_size(),
            font_family: String::new(),
            font_file: None,
            text: TextEditStylePrefs::default(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Default)]
pub struct TextEditStylePrefs {
    #[serde(default)]
    pub font_size: Option<f32>,
    #[serde(default)]
    pub font_family: Option<String>,
    #[serde(default)]
    pub font_file: Option<String>,
    #[serde(default)]
    pub line_height: Option<f32>,
    #[serde(default)]
    pub letter_spacing: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct EffectiveTextStyle {
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
    pub letter_spacing: f32,
}

const PREFS_SCHEMA: u32 = 5;

#[derive(Clone, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub theme: ThemePref,
    #[serde(default)]
    pub language: LanguagePref,
    #[serde(default)]
    pub theme_override: ThemeOverride,
    #[serde(default = "default_ui_scale_percent")]
    pub ui_scale_percent: u16,
    #[serde(default)]
    pub density: UiDensity,
    #[serde(default)]
    pub style: StylePrefs,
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
    pub files_favorites: Vec<String>,
    #[serde(default)]
    pub image_wheel_mode: ImageWheelMode,
    #[serde(default = "default_text_threshold_kb")]
    pub text_large_threshold_kb: u32,
    #[serde(default = "default_json_threshold_kb")]
    pub json_large_threshold_kb: u32,
    #[serde(default)]
    pub markdown_default_edit: bool,
    #[serde(default = "default_true")]
    pub markdown_default_split: bool,
    #[serde(default = "default_true")]
    pub notes_show_outline: bool,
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
    #[serde(default = "default_history_scope")]
    pub history_scope: Vec<String>,
    #[serde(default)]
    pub image_gallery_pinned: bool,
    #[serde(default)]
    pub ai: AiPrefs,
    #[serde(default = "default_media_volume")]
    pub media_volume: f64,
    #[serde(default)]
    pub media_libmpv_path: Option<String>,
    #[serde(default)]
    pub download_proxy: Option<String>,
    #[serde(default)]
    pub download_headers: Vec<String>,
    #[serde(default)]
    pub download_watch_clipboard: bool,
    #[serde(default)]
    pub download_trackers: Vec<String>,
    #[serde(default)]
    pub download_bt_port: Option<u16>,
    #[serde(default)]
    pub download_bt_peer_limit: Option<usize>,
    #[serde(default = "default_download_connections")]
    pub download_connections: u16,
    #[serde(default)]
    pub download_max_concurrent: u16,
    #[serde(default)]
    pub self_monitor_enabled: bool,
    #[serde(default = "default_true")]
    pub copy_journal: bool,
    #[serde(default)]
    pub copy_verify_after: bool,
    #[serde(default = "default_clipboard_limit")]
    pub clipboard_history_limit: usize,
    #[serde(default = "default_true")]
    pub clipboard_capture_images: bool,
    #[serde(default = "default_true")]
    pub clipboard_capture_files: bool,
    #[serde(default = "default_true")]
    pub clipboard_filter_secrets: bool,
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
    #[serde(default)]
    pub files_background_image: Option<String>,
    #[serde(default = "default_files_bg_opacity")]
    pub files_background_opacity: f32,
    #[serde(default = "default_true")]
    pub auto_check_update: bool,
    #[serde(default)]
    pub auto_update: bool,
    #[serde(default = "default_update_interval_hours")]
    pub update_interval_hours: u32,
    #[serde(default)]
    pub ignored_update_version: Option<String>,
    #[serde(default)]
    pub last_update_check_unix: i64,
    #[serde(default)]
    pub context_menu_hidden: Vec<String>,
    #[serde(default)]
    pub shortcuts: ShortcutPrefs,
}

fn default_history_width() -> f32 {
    260.0
}

fn default_ui_scale_percent() -> u16 {
    100
}

fn default_files_bg_opacity() -> f32 {
    0.25
}

fn default_update_interval_hours() -> u32 {
    24
}

/// 文件历史栏可挂载的查看器功能；工具页（记事本 / AI 对话 / 系统清理）不参与。
pub const HISTORY_SCOPE_KEYS: [&str; 7] = [
    "image", "text", "markdown", "office", "archive", "media", "download",
];

fn default_history_scope() -> Vec<String> {
    HISTORY_SCOPE_KEYS
        .iter()
        .map(|key| (*key).to_string())
        .collect()
}

fn default_clipboard_limit() -> usize {
    200
}

fn default_files_preview_width() -> f32 {
    292.0
}

fn default_text_threshold_kb() -> u32 {
    1024
}

fn default_json_threshold_kb() -> u32 {
    512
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

fn default_download_connections() -> u16 {
    crate::download::DEFAULT_CONNECTIONS as u16
}

impl Global for Prefs {}

const LEGACY_APP_DIR: &str = "OneSoft";

impl Prefs {
    pub fn dir() -> PathBuf {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("omall")
    }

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
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };
        // 先写同目录临时文件再替换，避免写入中途崩溃留下不完整的 settings.json。
        let tmp = file.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &file).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    pub fn is_dark(&self) -> bool {
        self.theme.is_dark()
    }

    pub fn media_mpv_path(&self) -> Option<PathBuf> {
        self.media_libmpv_path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    pub fn ui_scale_percent(&self) -> u16 {
        self.ui_scale_percent.clamp(80, 125)
    }

    pub fn ui_scale_factor(&self) -> f32 {
        self.ui_scale_percent() as f32 / 100.0
    }

    pub fn files_background_opacity(&self) -> f32 {
        self.files_background_opacity.clamp(0.05, 0.9)
    }

    pub fn context_menu_enabled(&self, id: &str) -> bool {
        !self.context_menu_hidden.iter().any(|item| item == id)
    }

    pub fn toggle_context_menu_item(&mut self, id: &str) {
        if let Some(pos) = self.context_menu_hidden.iter().position(|item| item == id) {
            self.context_menu_hidden.remove(pos);
        } else {
            self.context_menu_hidden.push(id.to_string());
        }
    }

    pub fn style_font_size(&self) -> f32 {
        if self.style.font_size.is_finite() {
            self.style
                .font_size
                .clamp(STYLE_FONT_SIZE_MIN, STYLE_FONT_SIZE_MAX)
        } else {
            crate::theme::DEFAULT_UI_FONT_SIZE
        }
    }

    /// 全局默认字体：留空回退内置 UI 字体。
    pub fn ui_font_family(&self) -> String {
        let f = self.style.font_family.trim();
        if f.is_empty() {
            crate::theme::FONT_UI.to_string()
        } else {
            f.to_string()
        }
    }

    /// 文本编辑器独立样式：空项回落全局默认 / 内置值。
    pub fn effective_text_style(&self, manifest_font: Option<&str>) -> EffectiveTextStyle {
        let global_size = self.style_font_size();
        let global_family = self.style.font_family.trim();
        let override_family = self
            .style
            .text
            .font_family
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let family = override_family
            .map(str::to_string)
            .or_else(|| (!global_family.is_empty()).then(|| global_family.to_string()))
            .or_else(|| manifest_font.map(str::to_string))
            .unwrap_or_else(|| crate::theme::FONT_MONO.to_string());
        let font_size = self
            .style
            .text
            .font_size
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.clamp(8.0, 40.0))
            .unwrap_or(global_size);
        let line_height = self
            .style
            .text
            .line_height
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| v.clamp(1.0, 3.0))
            .unwrap_or(1.65);
        let letter_spacing = self
            .style
            .text
            .letter_spacing
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(-2.0, 10.0))
            .unwrap_or(0.0);
        EffectiveTextStyle {
            font_family: family,
            font_size,
            line_height,
            letter_spacing,
        }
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

    pub fn history_applies_to(&self, feature: &str) -> bool {
        self.history_scope.iter().any(|key| key == feature)
    }

    pub fn toggle_history_scope(&mut self, feature: &str) {
        if let Some(pos) = self.history_scope.iter().position(|key| key == feature) {
            self.history_scope.remove(pos);
        } else {
            self.history_scope.push(feature.to_string());
        }
    }

    pub fn files_preview_width(&self) -> f32 {
        self.files_preview_width.clamp(292.0, 760.0)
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
            language: LanguagePref::default(),
            theme_override: ThemeOverride::default(),
            ui_scale_percent: default_ui_scale_percent(),
            density: UiDensity::default(),
            style: StylePrefs::default(),
            close_action: CloseAction::default(),
            assoc_rules: default_assoc_rules(),
            previous_defaults: HashMap::new(),
            layout: LayoutPrefs::default(),
            download_dir: None,
            files_last_dir: None,
            files_favorites: Vec::new(),
            image_wheel_mode: ImageWheelMode::default(),
            text_large_threshold_kb: default_text_threshold_kb(),
            json_large_threshold_kb: default_json_threshold_kb(),
            markdown_default_edit: false,
            markdown_default_split: true,
            notes_show_outline: true,
            archive_preview_enabled: default_true(),
            media_software_decode: false,
            files_show_hidden: false,
            office_font_scale_percent: default_office_scale(),
            history_pinned: false,
            history_scope: default_history_scope(),
            image_gallery_pinned: false,
            ai: AiPrefs::default(),
            media_volume: default_media_volume(),
            media_libmpv_path: None,
            download_proxy: None,
            download_headers: Vec::new(),
            download_watch_clipboard: false,
            download_trackers: Vec::new(),
            download_bt_port: None,
            download_bt_peer_limit: None,
            download_connections: default_download_connections(),
            download_max_concurrent: 0,
            self_monitor_enabled: false,
            copy_journal: true,
            copy_verify_after: false,
            clipboard_history_limit: default_clipboard_limit(),
            clipboard_capture_images: true,
            clipboard_capture_files: true,
            clipboard_filter_secrets: true,
            files_tabs: Vec::new(),
            files_active_tab: 0,
            files_view_modes: HashMap::new(),
            history_panel_width: default_history_width(),
            files_preview_width: default_files_preview_width(),
            feature_styles: HashMap::new(),
            taskbar_monitor: TaskbarPrefs::default(),
            files_background_image: None,
            files_background_opacity: default_files_bg_opacity(),
            auto_check_update: true,
            auto_update: false,
            update_interval_hours: default_update_interval_hours(),
            ignored_update_version: None,
            last_update_check_unix: 0,
            context_menu_hidden: Vec::new(),
            shortcuts: ShortcutPrefs::default(),
        }
    }
}

pub fn init(cx: &mut App) {
    let prefs = Prefs::load();
    crate::media::set_configured_path(prefs.media_mpv_path());
    crate::clipboard::apply_prefs(&prefs);
    crate::i18n::set_language(prefs.language);
    crate::theme::configure(prefs.theme, &prefs.theme_override);
    crate::style_fonts::apply(cx, &prefs);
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
        assert_eq!(prefs.language, LanguagePref::ZhCn);
        assert_eq!(prefs.ui_scale_percent(), 100);
        assert_eq!(prefs.density, UiDensity::Standard);
        assert!(prefs.context_menu_enabled("files-ctx-copy-path"));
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
        assert!(prefs.history_applies_to("image"));
        assert!(!prefs.history_applies_to("ai"));
        assert!(!prefs.image_gallery_pinned);
    }

    #[test]
    fn ai_format_uses_short_names() {
        assert_eq!(
            serde_json::to_string(&AiFormat::OpenAi).unwrap(),
            "\"openai\""
        );
        assert_eq!(
            serde_json::to_string(&AiFormat::Anthropic).unwrap(),
            "\"anthropic\""
        );
        let prefs: Prefs =
            serde_json::from_str(r#"{"ai":{"format":"gemini","base_url":"x","model":"m"}}"#)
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
    fn language_pref_round_trips() {
        assert_eq!(
            serde_json::to_string(&LanguagePref::ZhCn).unwrap(),
            "\"zh-cn\""
        );
        assert_eq!(
            serde_json::to_string(&LanguagePref::ZhTw).unwrap(),
            "\"zh-tw\""
        );
        assert_eq!(serde_json::to_string(&LanguagePref::En).unwrap(), "\"en\"");
        assert_eq!(
            serde_json::to_string(&LanguagePref::System).unwrap(),
            "\"system\""
        );
        let back: LanguagePref = serde_json::from_str("\"en\"").unwrap();
        assert_eq!(back, LanguagePref::En);
    }

    #[test]
    fn history_scope_toggles_and_round_trips() {
        let mut prefs = Prefs::default();
        assert!(prefs.history_applies_to("markdown"));
        prefs.toggle_history_scope("markdown");
        prefs.toggle_history_scope("media");
        assert!(!prefs.history_applies_to("markdown"));
        assert!(!prefs.history_applies_to("media"));
        let json = serde_json::to_string(&prefs).unwrap();
        let back: Prefs = serde_json::from_str(&json).unwrap();
        assert!(!back.history_applies_to("markdown"));
        assert!(!back.history_applies_to("media"));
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
        let mut old: Prefs = serde_json::from_str(r#"{"theme":"dark","assoc_rules":[]}"#).unwrap();
        assert_eq!(old.schema_version, 0);
        old.assoc_rules.push(AssocRule {
            ext: "mp4".into(),
            feature: "text".into(),
        });
        old.migrate();
        assert_eq!(old.schema_version, PREFS_SCHEMA);
        assert_eq!(
            old.assoc_rules
                .iter()
                .find(|r| r.ext == "mp4")
                .unwrap()
                .feature,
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
