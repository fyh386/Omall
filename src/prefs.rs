//! 应用偏好（主题 / 关联状态 / 原关联备份）持久化到 %APPDATA%\OneSoft\settings.json。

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

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default)]
    pub theme: ThemePref,
    #[serde(default)]
    pub associated: HashMap<String, bool>,
    #[serde(default)]
    pub previous_defaults: HashMap<String, Option<String>>,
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
            .unwrap_or_default()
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
