//! Windows 文件关联：支持按功能自定义扩展名，写入 ProgID / 扩展名 / OpenWithProgids /
//! 应用能力注册（Windows 默认应用列表），清除旧 UserChoice 并通知 Shell 立即刷新。

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, KEY_WRITE};

use crate::prefs::AssocRule;

#[derive(Clone, Copy)]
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

const CLASSES_BASE: &str = "Software\\Classes";
/// 资源管理器右键「使用 omall 解压」传入的命令行开关，与启动参数解析共用。
pub const CLI_EXTRACT_FLAG: &str = "--extract";
const FILE_EXTS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts";
const CAPABILITIES: &str = "Software\\omall\\Capabilities";
const REGISTERED_APPS: &str = "Software\\RegisteredApplications";
const SYSTEM_FILE_ASSOC: &str = "Software\\Classes\\SystemFileAssociations";
const APP_NAME: &str = "omall";
const WINDOWS_VERSION_KEY: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
const WINDOWS_11_BUILD: u32 = 22000;
const APP_REG_KEY: &str = "Software\\omall";
const FINGERPRINT_VALUE: &str = "AssocFingerprint";
static REFRESH_LOCK: Mutex<()> = Mutex::new(());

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

fn exe_paths() -> Result<(String, String), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_display = exe.display().to_string();
    let command = format!("\"{exe_display}\" \"%1\"");
    Ok((exe_display, command))
}

fn notify_shell() {
    unsafe {
        windows_sys::Win32::UI::Shell::SHChangeNotify(
            windows_sys::Win32::UI::Shell::SHCNE_ASSOCCHANGED as i32,
            0,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

/// 系统打包应用（如系统照片）的默认关联会被 Windows 恢复，无法由程序静默替换。
fn is_packaged_progid(prog_id: &str) -> bool {
    prog_id.starts_with("AppX")
}

/// 删除 UserChoice 子键。该键对当前用户拒绝写入（SetValue），`KEY_ALL_ACCESS`
/// 打开会失败；只申请 DELETE 权限的 `delete_subkey` 才能清掉。
fn delete_user_choice(hkcu: &RegKey, uc_path: &str) -> std::io::Result<()> {
    match hkcu.delete_subkey(uc_path) {
        Ok(()) => Ok(()),
        Err(err) => hkcu.delete_subkey_all(uc_path).map_err(|_| err),
    }
}

fn windows_build() -> Option<u32> {
    RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(WINDOWS_VERSION_KEY)
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
        .ok()
        .and_then(|v| v.parse().ok())
}

/// 打开 Windows「默认应用」设置页；Windows 11 直接定位到 omall 的应用条目。
/// ShellExecuteW 启动系统设置可能进入嵌套消息泵，若在 GPUI 事件回调内同步调用
/// 会重入任务调度并触发 App 借用 panic，因此统一走后台线程版本。
pub fn open_default_apps_settings() {
    let uri = if windows_build().is_some_and(|b| b >= WINDOWS_11_BUILD) {
        format!("ms-settings:defaultapps?registeredAppUser={APP_NAME}")
    } else {
        "ms-settings:defaultapps".to_string()
    };
    let _ = crate::files::shell_execute_async("open", std::ffi::OsStr::new(&uri));
}

/// 图标方案版本：变更后指纹随之变化，启动时自动重写旧版本写入的 ProgID 图标。
const ICON_SCHEME_VERSION: &str = "icons-v2";

/// 功能对应的内嵌图标资源 ID（omall.rc 中声明），用于在资源管理器里区分不同格式。
fn feature_icon_resource(feature_key: &str) -> Option<i32> {
    match feature_key {
        "text" => Some(102),
        "markdown" => Some(103),
        "office" => Some(104),
        "archive" => Some(105),
        "media" => Some(106),
        "download" => Some(107),
        _ => None,
    }
}

/// 功能 ProgID 的 DefaultIcon 值。图片依赖系统缩略图预览，不写默认图标。
fn feature_icon_spec(feature_key: &str, exe_display: &str) -> Option<String> {
    if feature_key == "image" {
        return None;
    }
    Some(match feature_icon_resource(feature_key) {
        Some(id) => format!("\"{exe_display}\",-{id}"),
        None => format!("\"{exe_display}\",0"),
    })
}

fn write_progid_in(
    base: &str,
    feature: &FeatureAssoc,
    exe_display: &str,
    command: &str,
) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let prog_path = format!("{base}\\{}", feature.prog_id);
    let (prog_key, _) = hkcu
        .create_subkey(&prog_path)
        .map_err(|e| format!("写入 ProgID 失败：{e}"))?;
    prog_key
        .set_value("", &feature.label)
        .map_err(|e| format!("写入 ProgID 名称失败：{e}"))?;
    match feature_icon_spec(feature.key, exe_display) {
        Some(spec) => {
            let (icon_key, _) = hkcu
                .create_subkey(format!("{prog_path}\\DefaultIcon"))
                .map_err(|e| format!("写入图标失败：{e}"))?;
            icon_key
                .set_value("", &spec)
                .map_err(|e| format!("写入图标失败：{e}"))?;
        }
        None => {
            let _ = hkcu.delete_subkey_all(format!("{prog_path}\\DefaultIcon"));
        }
    }
    let (cmd_key, _) = hkcu
        .create_subkey(format!("{prog_path}\\shell\\open\\command"))
        .map_err(|e| format!("写入打开命令失败：{e}"))?;
    cmd_key
        .set_value("", &command)
        .map_err(|e| format!("写入打开命令失败：{e}"))?;
    Ok(())
}

/// 旧品牌 `OneSoft.*` 的 ProgID 可能仍被系统 UserChoice 引用（Windows 不允许程序
/// 静默改写），把其名称 / 图标 / 命令更新为当前 omall.exe，避免升级后仍启动旧版。
fn migrate_legacy_progid_in(
    hkcu: &RegKey,
    feature: &FeatureAssoc,
    exe_display: &str,
    command: &str,
) {
    let Some(suffix) = feature.prog_id.strip_prefix("omall.") else {
        return;
    };
    let Ok(key) = hkcu.open_subkey_with_flags(
        format!("{CLASSES_BASE}\\OneSoft.{suffix}"),
        KEY_READ | KEY_WRITE,
    ) else {
        return;
    };
    let _ = key.set_value("", &feature.label);
    match feature_icon_spec(feature.key, exe_display) {
        Some(spec) => {
            if let Ok(icon) = key.open_subkey_with_flags("DefaultIcon", KEY_WRITE) {
                let _ = icon.set_value("", &spec);
            }
        }
        None => {
            let _ = hkcu.delete_subkey_all(format!("{CLASSES_BASE}\\OneSoft.{suffix}\\DefaultIcon"));
        }
    }
    if let Ok(cmd) = key.open_subkey_with_flags("shell\\open\\command", KEY_WRITE) {
        let _ = cmd.set_value("", &command);
    }
}

fn associate_ext_in(
    base: &str,
    uc_base: Option<&str>,
    feature: &FeatureAssoc,
    ext: &str,
    exe_display: &str,
    command: &str,
    previous: &mut HashMap<String, Option<String>>,
) -> Result<bool, String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let ext_path = format!("{base}\\.{ext}");
    let (ext_key, _) = hkcu
        .create_subkey(&ext_path)
        .map_err(|e| format!("写入扩展名 .{ext} 失败：{e}"))?;
    if !previous.contains_key(ext) {
        let prev = ext_key.get_value::<String, _>("").ok();
        let prev = if prev.as_deref() == Some(feature.prog_id) {
            None
        } else {
            prev
        };
        previous.insert(ext.to_string(), prev);
    }
    ext_key
        .set_value("", &feature.prog_id)
        .map_err(|e| format!("写入扩展名 .{ext} 默认程序失败：{e}"))?;
    let (owp, _) = hkcu
        .create_subkey(format!("{ext_path}\\OpenWithProgids"))
        .map_err(|e| format!("写入 OpenWithProgids 失败：{e}"))?;
    let _ = owp.set_value(feature.prog_id, &"");

    let mut cleared = true;
    if let Some(uc_base) = uc_base {
        let uc_path = format!("{uc_base}\\.{ext}\\UserChoice");
        if let Ok(uc) = hkcu.open_subkey(&uc_path) {
            match uc.get_value::<String, _>("ProgId").ok().as_deref() {
                Some(pid) if pid == feature.prog_id => {}
                Some(pid) if is_packaged_progid(pid) => {
                    cleared = false;
                }
                _ => {
                    drop(uc);
                    let _ = delete_user_choice(&hkcu, &uc_path);
                    cleared = hkcu.open_subkey(&uc_path).is_err();
                }
            }
        }
    }
    let _ = write_progid_in(base, feature, exe_display, command);
    Ok(cleared)
}

fn restore_ext_in(
    base: &str,
    uc_base: Option<&str>,
    feature: &FeatureAssoc,
    ext: &str,
    previous: &mut HashMap<String, Option<String>>,
) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let ext_path = format!("{base}\\.{ext}");
    if let Ok(ext_key) = hkcu.open_subkey_with_flags(&ext_path, KEY_READ | KEY_WRITE) {
        let current = ext_key.get_value::<String, _>("").ok();
        if current.as_deref() == Some(feature.prog_id) {
            if let Some(prev) = previous.remove(ext) {
                match prev {
                    Some(v) => {
                        let _ = ext_key.set_value("", &v);
                    }
                    None => {
                        let _ = ext_key.delete_value("");
                    }
                }
            } else {
                let _ = ext_key.delete_value("");
            }
        }
        if let Ok(owp) = ext_key.open_subkey_with_flags("OpenWithProgids", KEY_SET_VALUE) {
            let _ = owp.delete_value(feature.prog_id);
        }
    }
    if let Some(uc_base) = uc_base {
        let uc_path = format!("{uc_base}\\.{ext}\\UserChoice");
        let is_ours = hkcu
            .open_subkey(&uc_path)
            .ok()
            .and_then(|uc| uc.get_value::<String, _>("ProgId").ok())
            .as_deref()
            == Some(feature.prog_id);
        if is_ours {
            let _ = delete_user_choice(&hkcu, &uc_path);
        }
    }
    Ok(())
}

/// 把扩展名设为 omall 指定功能的默认打开方式；返回是否成功清除了旧的 UserChoice。
pub fn associate_ext(
    feature: &FeatureAssoc,
    ext: &str,
    previous: &mut HashMap<String, Option<String>>,
) -> Result<bool, String> {
    let (exe_display, command) = exe_paths()?;
    let cleared = associate_ext_in(
        CLASSES_BASE,
        Some(FILE_EXTS),
        feature,
        ext,
        &exe_display,
        &command,
        previous,
    )?;
    notify_shell();
    Ok(cleared)
}

/// 批量把功能下的扩展名设为默认；返回 (成功数, UserChoice 未清除数)。
pub fn associate_exts(
    feature: &FeatureAssoc,
    exts: &[String],
    previous: &mut HashMap<String, Option<String>>,
) -> Result<(usize, usize), String> {
    let (exe_display, command) = exe_paths()?;
    let _ = write_progid_in(CLASSES_BASE, feature, &exe_display, &command);
    let mut warnings = 0usize;
    for ext in exts {
        let cleared = associate_ext_in(
            CLASSES_BASE,
            Some(FILE_EXTS),
            feature,
            ext,
            &exe_display,
            &command,
            previous,
        )?;
        if !cleared {
            warnings += 1;
        }
    }
    notify_shell();
    Ok((exts.len(), warnings))
}

/// 取消单个扩展名的 omall 关联，恢复其原默认程序。
pub fn restore_ext(
    feature: &FeatureAssoc,
    ext: &str,
    previous: &mut HashMap<String, Option<String>>,
) -> Result<(), String> {
    restore_ext_in(CLASSES_BASE, Some(FILE_EXTS), feature, ext, previous)?;
    notify_shell();
    Ok(())
}

pub fn is_ext_associated(feature: &FeatureAssoc, ext: &str) -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey_with_flags(format!("{CLASSES_BASE}\\.{ext}"), KEY_READ) else {
        return false;
    };
    let registered = key
        .get_value::<String, _>("")
        .map(|v| v == feature.prog_id)
        .unwrap_or(false);
    if !registered {
        return false;
    }
    if let Ok(uc) = hkcu.open_subkey_with_flags(format!("{FILE_EXTS}\\.{ext}\\UserChoice"), KEY_READ)
        && let Ok(pid) = uc.get_value::<String, _>("ProgId")
        && pid != feature.prog_id
    {
        return false;
    }
    true
}

/// 刷新 Windows「默认应用」能力注册（RegisteredApplications + Capabilities + Applications）。
fn write_shell_verb(
    hkcu: &RegKey,
    base: &str,
    ext: &str,
    verb: &str,
    label: &str,
    command: &str,
    exe_display: &str,
) -> std::io::Result<()> {
    let path = format!("{base}\\.{ext}\\shell\\{verb}");
    let (key, _) = hkcu.create_subkey(&path)?;
    key.set_value("", &label)?;
    key.set_value("MUIVerb", &label)?;
    key.set_value("Icon", &format!("\"{exe_display}\",0"))?;
    let (cmd, _) = hkcu.create_subkey(format!("{path}\\command"))?;
    cmd.set_value("", &command)?;
    Ok(())
}

fn write_context_menu_in(
    base: &str,
    hkcu: &RegKey,
    ext: &str,
    feature_key: &str,
    exe_display: &str,
) -> std::io::Result<()> {
    let open_cmd = format!("\"{exe_display}\" \"%1\"");
    write_shell_verb(
        hkcu,
        base,
        ext,
        "omallOpen",
        open_verb_label(feature_key),
        &open_cmd,
        exe_display,
    )?;
    if feature_key == "archive" {
        let extract_cmd = format!("\"{exe_display}\" {CLI_EXTRACT_FLAG} \"%1\"");
        write_shell_verb(
            hkcu,
            base,
            ext,
            "omallExtract",
            "使用 omall 解压",
            &extract_cmd,
            exe_display,
        )?;
    } else {
        let _ = hkcu.delete_subkey_all(format!(
            "{base}\\.{ext}\\shell\\omallExtract"
        ));
    }
    Ok(())
}

fn rules_fingerprint(exe_display: &str, rules: &[AssocRule]) -> String {
    let mut data = format!("{ICON_SCHEME_VERSION}\n{exe_display}");
    for rule in rules {
        data.push('\n');
        data.push_str(&rule.feature);
        data.push(':');
        data.push_str(&rule.ext);
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in data.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// 启动时后台刷新关联能力注册；指纹未变化直接跳过，不阻塞首帧。
pub fn refresh_capabilities_async(rules: Vec<AssocRule>) {
    let _ = std::thread::Builder::new()
        .name("omall-assoc-refresh".into())
        .spawn(move || {
            let _ = refresh_capabilities(&rules);
        });
}

pub fn refresh_capabilities(rules: &[AssocRule]) -> Result<(), String> {
    let _refresh_guard = REFRESH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (exe_display, command) = exe_paths()?;
    let fingerprint = rules_fingerprint(&exe_display, rules);
    let stored = hkcu
        .open_subkey(APP_REG_KEY)
        .ok()
        .and_then(|k| k.get_value::<String, _>(FINGERPRINT_VALUE).ok());
    if stored.as_deref() == Some(fingerprint.as_str()) {
        return Ok(());
    }

    let _ = hkcu.delete_subkey_all(CAPABILITIES);
    let (caps, _) = hkcu
        .create_subkey(CAPABILITIES)
        .map_err(|e| format!("写入能力注册失败：{e}"))?;
    caps.set_value("", &"omall").map_err(|e| e.to_string())?;
    caps.set_value("ApplicationName", &"omall")
        .map_err(|e| e.to_string())?;
    caps.set_value("ApplicationDescription", &"omall 轻桌面")
        .map_err(|e| e.to_string())?;
    let (fa, _) = hkcu
        .create_subkey(format!("{CAPABILITIES}\\FileAssociations"))
        .map_err(|e| e.to_string())?;
    for rule in rules {
        if let Some(f) = feature(&rule.feature) {
            let _ = fa.set_value(format!(".{}", rule.ext).as_str(), &f.prog_id);
        }
    }
    let (ra, _) = hkcu
        .create_subkey(REGISTERED_APPS)
        .map_err(|e| format!("写入 RegisteredApplications 失败：{e}"))?;
    let _ = ra.set_value("omall", &CAPABILITIES);

    let app_root = format!("{CLASSES_BASE}\\Applications\\omall.exe");
    if let Ok((app_key, _)) = hkcu.create_subkey(&app_root) {
        let _ = app_key.set_value("FriendlyAppName", &APP_NAME);
        let _ = app_key.set_value("ApplicationCompany", &APP_NAME);
    }
    let (app_cmd, _) = hkcu
        .create_subkey(format!("{app_root}\\shell\\open\\command"))
        .map_err(|e| e.to_string())?;
    let _ = app_cmd.set_value("", &command);
    let _ = hkcu.delete_subkey_all(format!("{app_root}\\SupportedTypes"));
    let (st, _) = hkcu
        .create_subkey(format!("{app_root}\\SupportedTypes"))
        .map_err(|e| e.to_string())?;
    for rule in rules {
        let _ = st.set_value(format!(".{}", rule.ext).as_str(), &"");
    }

    for f in FEATURES {
        if rules.iter().any(|r| r.feature == f.key) {
            let _ = write_progid_in(CLASSES_BASE, f, &exe_display, &command);
            migrate_legacy_progid_in(&hkcu, f, &exe_display, &command);
        }
    }

    // 为所有声明过的扩展名清理旧 omall 右键动词，再按当前规则写入资源管理器右键菜单
    let mut cleanup_exts: HashSet<String> = default_rules().into_iter().map(|r| r.ext).collect();
    for rule in rules {
        cleanup_exts.insert(rule.ext.clone());
    }
    for ext in cleanup_exts {
        let base = format!("{SYSTEM_FILE_ASSOC}\\.{ext}\\shell");
        let _ = hkcu.delete_subkey_all(format!("{base}\\omallOpen"));
        let _ = hkcu.delete_subkey_all(format!("{base}\\omallExtract"));
    }
    for rule in rules {
        if let Some(f) = feature(&rule.feature) {
            let _ = write_context_menu_in(
                SYSTEM_FILE_ASSOC,
                &hkcu,
                &rule.ext,
                f.key,
                &exe_display,
            );
        }
    }
    if let Ok((app_key, _)) = hkcu.create_subkey(APP_REG_KEY) {
        let _ = app_key.set_value(FINGERPRINT_VALUE, &fingerprint);
    }
    notify_shell();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progid_default_icons_distinguish_formats_and_skip_images() {
        let root = "Software\\omallAssocTestIcons";
        let base = "Software\\omallAssocTestIcons\\Classes";
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(root);
        let exe = "C:\\x\\omall.exe";
        let cmd = "\"C:\\x\\omall.exe\" \"%1\"";

        let archive = feature("archive").unwrap();
        write_progid_in(base, archive, exe, cmd).unwrap();
        let icon: String = hkcu
            .open_subkey(format!("{base}\\omall.Archive\\DefaultIcon"))
            .unwrap()
            .get_value("")
            .unwrap();
        assert_eq!(icon, "\"C:\\x\\omall.exe\",-105");

        let image = feature("image").unwrap();
        let (old, _) = hkcu
            .create_subkey(format!("{base}\\omall.Image\\DefaultIcon"))
            .unwrap();
        old.set_value("", &"\"C:\\x\\omall.exe\",0".to_string()).unwrap();
        write_progid_in(base, image, exe, cmd).unwrap();
        assert!(
            hkcu.open_subkey(format!("{base}\\omall.Image\\DefaultIcon"))
                .is_err()
        );

        let _ = hkcu.delete_subkey_all(root);
    }

    #[test]
    fn associate_and_restore_on_isolated_key() {
        let root = "Software\\omallAssocTest";
        let base = "Software\\omallAssocTest\\Classes";
        let uc = "Software\\omallAssocTest\\FileExts";
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(root);

        let feature = FeatureAssoc {
            key: "test",
            title: "Test",
            prog_id: "omall.Test",
            label: "omall Test",
        };
        let (k, _) = hkcu.create_subkey(format!("{base}\\.ospntest")).unwrap();
        k.set_value("", &"Other.App").unwrap();
        // 旧默认选择记录（UserChoice）应被清除
        let (u, _) = hkcu
            .create_subkey(format!("{uc}\\.ospntest\\UserChoice"))
            .unwrap();
        u.set_value("ProgId", &"Old.App").unwrap();

        let mut previous = HashMap::new();
        let cleared = associate_ext_in(
            base,
            Some(uc),
            &feature,
            "ospntest",
            "C:\\x\\omall.exe",
            "\"C:\\x\\omall.exe\" \"%1\"",
            &mut previous,
        )
        .unwrap();
        assert!(cleared);
        let k = hkcu.open_subkey(format!("{base}\\.ospntest")).unwrap();
        assert_eq!(k.get_value::<String, _>("").unwrap(), "omall.Test");
        assert!(hkcu.open_subkey(format!("{uc}\\.ospntest\\UserChoice")).is_err());
        assert_eq!(previous.get("ospntest").cloned().flatten().as_deref(), Some("Other.App"));
        let cmd_key = hkcu
            .open_subkey(format!("{base}\\omall.Test\\shell\\open\\command"))
            .unwrap();
        let cmd: String = cmd_key.get_value("").unwrap();
        assert!(cmd.contains("\"%1\""));

        restore_ext_in(base, Some(uc), &feature, "ospntest", &mut previous).unwrap();
        let k = hkcu.open_subkey(format!("{base}\\.ospntest")).unwrap();
        assert_eq!(k.get_value::<String, _>("").unwrap(), "Other.App");
        assert!(previous.is_empty());

        let _ = hkcu.delete_subkey_all(root);
    }

    #[test]
    fn packaged_user_choice_is_kept_and_reported() {
        let root = "Software\\omallAssocTestAppX";
        let base = "Software\\omallAssocTestAppX\\Classes";
        let uc = "Software\\omallAssocTestAppX\\FileExts";
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(root);

        let feature = FeatureAssoc {
            key: "test",
            title: "Test",
            prog_id: "omall.Test",
            label: "omall Test",
        };
        let (u, _) = hkcu
            .create_subkey(format!("{uc}\\.ospx\\UserChoice"))
            .unwrap();
        u.set_value("ProgId", &"AppX123456").unwrap();

        let mut previous = HashMap::new();
        let cleared = associate_ext_in(
            base,
            Some(uc),
            &feature,
            "ospx",
            "C:\\x\\omall.exe",
            "\"C:\\x\\omall.exe\" \"%1\"",
            &mut previous,
        )
        .unwrap();
        assert!(!cleared);
        let uc_key = hkcu.open_subkey(format!("{uc}\\.ospx\\UserChoice")).unwrap();
        assert_eq!(
            uc_key.get_value::<String, _>("ProgId").unwrap(),
            "AppX123456"
        );

        restore_ext_in(base, Some(uc), &feature, "ospx", &mut previous).unwrap();
        assert!(hkcu.open_subkey(format!("{uc}\\.ospx\\UserChoice")).is_ok());

        let _ = hkcu.delete_subkey_all(root);
    }

    #[test]
    fn writes_shell_context_verbs_for_archive_and_other_types() {
        let root = "Software\\omallAssocTestSFA";
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(root);

        write_context_menu_in(root, &hkcu, "zip", "archive", "C:\\x\\omall.exe").unwrap();
        let extract_cmd: String = hkcu
            .open_subkey(format!(
                "{root}\\.zip\\shell\\omallExtract\\command"
            ))
            .unwrap()
            .get_value("")
            .unwrap();
        assert_eq!(extract_cmd, "\"C:\\x\\omall.exe\" --extract \"%1\"");
        let extract_label: String = hkcu
            .open_subkey(format!("{root}\\.zip\\shell\\omallExtract"))
            .unwrap()
            .get_value("MUIVerb")
            .unwrap();
        assert_eq!(extract_label, "使用 omall 解压");
        let open_label: String = hkcu
            .open_subkey(format!("{root}\\.zip\\shell\\omallOpen"))
            .unwrap()
            .get_value("MUIVerb")
            .unwrap();
        assert_eq!(open_label, "使用 omall 打开");

        write_context_menu_in(root, &hkcu, "png", "image", "C:\\x\\omall.exe").unwrap();
        let png_label: String = hkcu
            .open_subkey(format!("{root}\\.png\\shell\\omallOpen"))
            .unwrap()
            .get_value("MUIVerb")
            .unwrap();
        assert_eq!(png_label, "使用 omall 查看");
        assert!(
            hkcu.open_subkey(format!("{root}\\.png\\shell\\omallExtract"))
                .is_err()
        );
        let _ = hkcu.delete_subkey_all(root);
    }

    #[test]
    fn capability_fingerprint_changes_with_exe_or_rules() {
        let rules = default_rules();
        let a = rules_fingerprint("C:\\a\\omall.exe", &rules);
        let b = rules_fingerprint("C:\\b\\omall.exe", &rules);
        let mut changed = rules.clone();
        changed.push(AssocRule {
            ext: "ospfp".into(),
            feature: "text".into(),
        });
        let c = rules_fingerprint("C:\\a\\omall.exe", &changed);
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_eq!(a, rules_fingerprint("C:\\a\\omall.exe", &rules));
    }

    #[test]
    fn normalize_rejects_bad_ext() {
        assert_eq!(normalize_ext(" .JPG ").unwrap(), "jpg");
        assert_eq!(normalize_ext("tar-gz_1").unwrap(), "tar-gz_1");
        assert!(normalize_ext("").is_err());
        assert!(normalize_ext("a/b").is_err());
        assert!(normalize_ext("a.b").is_err());
    }
}
