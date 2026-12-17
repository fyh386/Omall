//! 文件关联：按功能自定义扩展名（共享规则数据），系统注册由各平台模块实现。
//! - Windows：写入注册表 ProgID / 应用能力并刷新 Shell（见 assoc_win.rs）。
//! - macOS：第一版暂不支持写入系统关联（见 assoc_mac.rs）。

use std::collections::HashSet;

use crate::prefs::AssocRule;

#[derive(Clone, Copy)]
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub struct FeatureAssoc {
    pub key: &'static str,
    pub title: &'static str,
    pub prog_id: &'static str,
    pub label: &'static str,
}

impl FeatureAssoc {
    pub fn open_verb(self) -> &'static str {
        match self.key {
            "image" | "office" => "使用 omall 查看",
            "text" | "markdown" => "使用 omall 编辑",
            "media" => "使用 omall 播放",
            "download" => "使用 omall 下载",
            _ => "使用 omall 打开",
        }
    }
}

pub fn open_verb_label(feature_key: &str) -> &'static str {
    feature(feature_key)
        .map(|f| f.open_verb())
        .unwrap_or("使用 omall 打开")
}

pub const FEATURES: &[FeatureAssoc] = &[
    FeatureAssoc {
        key: "image",
        title: "图像查看",
        prog_id: "omall.Image",
        label: "omall 图片",
    },
    FeatureAssoc {
        key: "text",
        title: "文本编辑器",
        prog_id: "omall.Text",
        label: "omall 文本",
    },
    FeatureAssoc {
        key: "markdown",
        title: "Markdown",
        prog_id: "omall.Markdown",
        label: "omall Markdown",
    },
    FeatureAssoc {
        key: "office",
        title: "Office 查看",
        prog_id: "omall.Office",
        label: "omall Office",
    },
    FeatureAssoc {
        key: "archive",
        title: "压缩包",
        prog_id: "omall.Archive",
        label: "omall 压缩包",
    },
    FeatureAssoc {
        key: "media",
        title: "媒体播放",
        prog_id: "omall.Media",
        label: "omall 媒体",
    },
    FeatureAssoc {
        key: "download",
        title: "文件下载",
        prog_id: "omall.Download",
        label: "omall 下载",
    },
];

/// 资源管理器右键「使用 omall 解压」传入的命令行开关，与启动参数解析共用。
pub const CLI_EXTRACT_FLAG: &str = "--extract";

pub fn feature(key: &str) -> Option<&'static FeatureAssoc> {
    FEATURES.iter().find(|f| f.key == key)
}

/// 校验并规范化扩展名：去掉前导点、转小写、仅允许字母数字与 `- _`。
pub fn normalize_ext(input: &str) -> Result<String, String> {
    let t = input
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if t.is_empty() || t.len() > 32 {
        return Err("扩展名长度需在 1–32 个字符之间".into());
    }
    if !t
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("扩展名只能包含字母、数字、- 和 _".into());
    }
    Ok(t)
}

/// 默认关联规则：取自各插件 manifest 的 file_bindings（自动去重，避免冲突）。
pub fn default_rules() -> Vec<AssocRule> {
    let builtin = crate::manifest::builtin();
    let mut seen: HashSet<String> = HashSet::new();
    let mut rules = Vec::new();
    for tab in crate::app::Tab::FILE_TABS {
        for binding in &tab.manifest(builtin).file_bindings {
            for ext in &binding.extensions {
                let ext = ext.to_ascii_lowercase();
                if seen.insert(ext.clone()) {
                    rules.push(AssocRule {
                        ext,
                        feature: tab.key().to_string(),
                    });
                }
            }
        }
    }
    rules
}

#[cfg(windows)]
#[path = "assoc_win.rs"]
mod platform;

#[cfg(target_os = "macos")]
#[path = "assoc_mac.rs"]
mod platform;

pub use platform::*;
