//! macOS 文件关联平台层：第一版仅保留规则数据（见 assoc.rs），系统注册与默认应用切换
//! 需要 Info.plist / LaunchServices，后续版本实现。

use std::collections::HashMap;

use super::*;

pub fn open_default_apps_settings() {
    let _ = std::process::Command::new("open")
        .arg("-b")
        .arg("com.apple.systempreferences")
        .spawn();
}

pub fn associate_ext(
    _feature: &FeatureAssoc,
    _ext: &str,
    _previous: &mut HashMap<String, Option<String>>,
) -> Result<bool, String> {
    Err("macOS 第一版暂不支持写入系统文件关联".into())
}

pub fn associate_exts(
    _feature: &FeatureAssoc,
    _exts: &[String],
    _previous: &mut HashMap<String, Option<String>>,
) -> Result<(usize, usize), String> {
    Err("macOS 第一版暂不支持写入系统文件关联".into())
}

pub fn restore_ext(
    _feature: &FeatureAssoc,
    _ext: &str,
    _previous: &mut HashMap<String, Option<String>>,
) -> Result<(), String> {
    Err("macOS 第一版暂不支持写入系统文件关联".into())
}

pub fn is_ext_associated(_feature: &FeatureAssoc, _ext: &str) -> bool {
    false
}

pub fn refresh_capabilities(_rules: &[AssocRule]) -> Result<(), String> {
    Ok(())
}

pub fn refresh_capabilities_async(_rules: Vec<AssocRule>) {}
