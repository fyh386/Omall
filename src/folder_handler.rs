//! 参考 Arke 的 Windows 文件夹接管：仅在 HKCU\Software\Classes 注册当前用户的文件夹动词，
//! 开启前保存原值备份，关闭时精确还原；不写 HKLM、不注册需要管理员的 COM 类。

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use winreg::RegKey;
use winreg::enums::{
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ,
    REG_QWORD, REG_SZ, RegType,
};
use winreg::types::FromRegValue;

const CLASSES: &str = r"Software\Classes";
const BACKUP_FILE: &str = "folder-handler-backup.json";
const NEW_WINDOW_VERB: &str = "opennewwindow";
const OPEN_ARGS: &str = r#" "%1""#;
const NEW_WINDOW_ARGS: &str = r#" --new-window "%1""#;
const FOLDER_VERBS: [(&str, &str); 3] = [
    ("open", OPEN_ARGS),
    ("explore", OPEN_ARGS),
    (NEW_WINDOW_VERB, NEW_WINDOW_ARGS),
];
/// Quick access / Home / This PC：保持系统默认的 opennewwindow，避免 Win+E 被 Folder 动词带走。
const HOME_CLSIDS: [&str; 3] = [
    "{679f85cb-0220-4080-b29b-5540cc05aab6}",
    "{f874310e-b6b7-47dc-bc84-b9e6b38f5903}",
    "{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
];
const STOCK_CLSID: &str = "{11dbb47c-a525-400b-9e80-a54615a090c0}";
const WIN_E_CLSID: &str = "{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
/// `omall.exe --restore-explorer` 命令行恢复入口。
pub const CLI_RESTORE_FLAG: &str = "--restore-explorer";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderHandlerStatus {
    pub enabled: bool,
    pub win_e: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct RegData {
    kind: u32,
    hex: String,
}

impl RegData {
    fn from_winreg(v: &winreg::RegValue<'_>) -> Self {
        Self {
            kind: vtype_to_u32(v.vtype.clone()),
            hex: v.bytes.iter().map(|b| format!("{b:02x}")).collect(),
        }
    }

    fn to_winreg(&self) -> Option<winreg::RegValue<'static>> {
        let bytes = decode_hex(&self.hex)?;
        Some(winreg::RegValue {
            bytes: bytes.into(),
            vtype: u32_to_vtype(self.kind),
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct BackupEntry {
    key: String,
    value: String,
    ours: RegData,
    prior: Option<RegData>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Backup {
    version: u32,
    entries: Vec<BackupEntry>,
    created_keys: Vec<String>,
}

#[derive(Clone, Debug)]
enum ValueData {
    Sz(String),
    Dword(u32),
}

impl ValueData {
    fn to_reg_data(&self) -> RegData {
        match self {
            Self::Sz(text) => RegData {
                kind: vtype_to_u32(REG_SZ),
                hex: text
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .flat_map(u16::to_le_bytes)
                    .map(|b| format!("{b:02x}"))
                    .collect(),
            },
            Self::Dword(n) => RegData {
                kind: vtype_to_u32(REG_DWORD),
                hex: n.to_le_bytes().iter().map(|b| format!("{b:02x}")).collect(),
            },
        }
    }
}

#[derive(Clone, Debug)]
struct Spec {
    key: String,
    value: &'static str,
    data: ValueData,
}

fn vtype_to_u32(t: RegType) -> u32 {
    if t == REG_SZ {
        1
    } else if t == REG_EXPAND_SZ {
        2
    } else if t == REG_DWORD {
        4
    } else if t == REG_MULTI_SZ {
        7
    } else if t == REG_QWORD {
        11
    } else {
        3
    }
}

fn u32_to_vtype(kind: u32) -> RegType {
    match kind {
        1 => REG_SZ,
        2 => REG_EXPAND_SZ,
        4 => REG_DWORD,
        7 => REG_MULTI_SZ,
        11 => REG_QWORD,
        _ => REG_BINARY,
    }
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

fn classes_key(rest: &str) -> String {
    format!(r"{CLASSES}\{rest}")
}

fn backup_path() -> PathBuf {
    crate::prefs::Prefs::dir().join(BACKUP_FILE)
}

fn current_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("读取当前程序路径失败：{e}"))?;
    let text = exe.to_string_lossy();
    if text.contains('"') {
        return Err("程序路径包含非法引号，无法注册文件夹接管".into());
    }
    Ok(exe)
}

fn verb_key(verb: &str) -> String {
    classes_key(&format!(r"Folder\shell\{verb}\command"))
}

fn shell_default_key() -> String {
    classes_key(r"Folder\shell")
}

fn home_key(clsid: &str) -> String {
    classes_key(&format!(r"CLSID\{clsid}\shell\{NEW_WINDOW_VERB}"))
}

fn win_e_key() -> String {
    classes_key(&format!(
        r"CLSID\{WIN_E_CLSID}\shell\{NEW_WINDOW_VERB}\command"
    ))
}

fn standard_specs(exe: &Path) -> Vec<Spec> {
    let mut out = Vec::new();
    for clsid in HOME_CLSIDS {
        let verb = home_key(clsid);
        out.push(Spec {
            key: verb.clone(),
            value: "LaunchExplorerFlags",
            data: ValueData::Dword(1),
        });
        out.push(Spec {
            key: verb.clone(),
            value: "OnlyInBrowserWindow",
            data: ValueData::Sz(String::new()),
        });
        out.push(Spec {
            key: verb.clone(),
            value: "MultiSelectModel",
            data: ValueData::Sz("Document".into()),
        });
        out.push(Spec {
            key: format!(r"{verb}\command"),
            value: "DelegateExecute",
            data: ValueData::Sz(STOCK_CLSID.into()),
        });
    }
    let exe_text = exe.display().to_string();
    for (verb, args) in FOLDER_VERBS {
        out.push(Spec {
            key: verb_key(verb),
            value: "",
            data: ValueData::Sz(format!("\"{exe_text}\"{args}")),
        });
        out.push(Spec {
            key: verb_key(verb),
            value: "DelegateExecute",
            data: ValueData::Sz(String::new()),
        });
    }
    // 第三方（如 360 文件浏览器）可能把 Folder\shell 的默认动词改成自己的 verb，
    // 仅覆盖 open 不会影响双击；这里把默认动词固定为 open，并在关闭时备份还原。
    out.push(Spec {
        key: shell_default_key(),
        value: "",
        data: ValueData::Sz("open".into()),
    });
    out
}

fn win_e_specs(exe: &Path) -> Vec<Spec> {
    let exe_text = exe.display().to_string();
    vec![
        Spec {
            key: win_e_key(),
            value: "",
            data: ValueData::Sz(format!("\"{exe_text}\" --home")),
        },
        Spec {
            key: win_e_key(),
            value: "DelegateExecute",
            data: ValueData::Sz(String::new()),
        },
    ]
}

fn read_raw(hkcu: &RegKey, key: &str, value: &str) -> Option<RegData> {
    let k = hkcu.open_subkey_with_flags(key, KEY_READ).ok()?;
    let raw = k.get_raw_value(value).ok()?;
    Some(RegData::from_winreg(&raw))
}

fn write_spec(hkcu: &RegKey, spec: &Spec, backup: &mut Backup) -> Result<(), String> {
    let key_existed = hkcu.open_subkey(spec.key.as_str()).is_ok();
    let (key, _) = hkcu
        .create_subkey(spec.key.as_str())
        .map_err(|e| format!("写入注册表 {} 失败：{e}", spec.key))?;
    let data = spec.data.to_reg_data();
    if !key_existed && !backup.created_keys.iter().any(|k| k == &spec.key) {
        backup.created_keys.push(spec.key.clone());
    }
    let same = backup
        .entries
        .iter()
        .any(|e| e.key == spec.key && e.value == spec.value);
    if !same {
        backup.entries.push(BackupEntry {
            key: spec.key.clone(),
            value: spec.value.to_string(),
            ours: data.clone(),
            prior: read_raw(hkcu, &spec.key, spec.value),
        });
    } else if let Some(entry) = backup
        .entries
        .iter_mut()
        .find(|e| e.key == spec.key && e.value == spec.value)
    {
        // 保留最初的 prior，仅更新用于“是否仍是我们写入”的校验值。
        entry.ours = data.clone();
    }
    let raw = data
        .to_winreg()
        .ok_or_else(|| "编码注册表值失败".to_string())?;
    if let Err(err) = key.set_raw_value(spec.value, &raw) {
        return Err(format!(
            "写入文件夹接管值失败（{} \\ {}）：{err}",
            spec.key, spec.value
        ));
    }
    Ok(())
}

fn delete_value(hkcu: &RegKey, key: &str, value: &str) {
    if let Ok(k) = hkcu.open_subkey_with_flags(key, KEY_SET_VALUE) {
        let _ = k.delete_value(value);
    }
}

fn restore_entry(hkcu: &RegKey, entry: &BackupEntry) {
    let current = read_raw(hkcu, &entry.key, &entry.value);
    // 只还原仍是我们写入的值；被其他程序改过的值保持不动。
    if current.as_ref() != Some(&entry.ours) {
        return;
    }
    match &entry.prior {
        Some(prior) => {
            if let Ok((key, _)) = hkcu.create_subkey(entry.key.as_str())
                && let Some(raw) = prior.to_winreg()
            {
                let _ = key.set_raw_value(entry.value.as_str(), &raw);
            }
        }
        None => delete_value(hkcu, &entry.key, &entry.value),
    }
}

fn cleanup_empty_keys(hkcu: &RegKey, keys: &[String]) {
    let mut sorted: Vec<&String> = keys.iter().collect();
    sorted.sort_by(|a, b| b.matches('\\').count().cmp(&a.matches('\\').count()));
    for key in sorted {
        if let Ok(k) = hkcu.open_subkey(key.as_str()) {
            let empty_vals = k.enum_values().next().is_none();
            let empty_keys = k.enum_keys().next().is_none();
            if empty_vals && empty_keys {
                drop(k);
                let _ = hkcu.delete_subkey(key.as_str());
            }
        }
    }
}

fn load_backup(path: &Path) -> Option<Backup> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str::<Backup>(&text).ok()
}

fn save_backup(path: &Path, backup: &Backup) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("创建备份目录失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(backup).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|e| format!("写入备份失败：{e}"))?;
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
        return Err("保存接管备份失败".into());
    }
    Ok(())
}

/// 启用或更新当前用户文件夹接管；`win_e` 为 true 时同时接管 Win+E。
pub fn apply(win_e: bool) -> Result<(), String> {
    let exe = current_exe()?;
    apply_for(&exe, win_e)
}

pub fn apply_for(exe: &Path, win_e: bool) -> Result<(), String> {
    let path = backup_path();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let mut backup = load_backup(&path).unwrap_or_default();
    backup.version = 1;

    let mut specs = standard_specs(exe);
    if win_e {
        specs.extend(win_e_specs(exe));
    }
    for spec in &specs {
        if let Err(err) = write_spec(&hkcu, spec, &mut backup) {
            // 写入中途失败也先落盘已记录的旧值，保证 restore() 能回滚已写入的项。
            let _ = save_backup(&path, &backup);
            return Err(err);
        }
        let _ = save_backup(&path, &backup);
    }

    if !win_e {
        // 关闭 Win+E 接管时只还原 Win+E 的值，保留文件夹接管。
        let old = load_backup(&path);
        if let Some(old) = old.as_ref() {
            for entry in old.entries.iter().filter(|e| e.key == win_e_key()) {
                restore_entry(&hkcu, entry);
            }
        }
        // 去掉备份中 Win+E 条目，后续再次开启时重新记录当前值。
        backup.entries.retain(|e| e.key != win_e_key());
    }
    save_backup(&path, &backup)?;
    crate::assoc::notify_shell();
    Ok(())
}

/// 关闭接管并精确恢复开启前的注册表值。
pub fn restore() -> Result<(), String> {
    let path = backup_path();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Some(backup) = load_backup(&path) {
        for entry in backup.entries.iter().rev() {
            restore_entry(&hkcu, entry);
        }
        cleanup_empty_keys(&hkcu, &backup.created_keys);
        let _ = fs::remove_file(&path);
        crate::assoc::notify_shell();
        return Ok(());
    }
    // 没有备份时仅清理仍指向当前 omall 的注册值，避免误删其他程序配置。
    if let Ok(exe) = current_exe() {
        let marker = exe.display().to_string();
        let mut specs = standard_specs(&exe);
        specs.extend(win_e_specs(&exe));
        for spec in specs {
            let ours = spec.data.to_reg_data();
            let Some(cur) = read_raw(&hkcu, &spec.key, spec.value) else {
                continue;
            };
            let cur_text = raw_text(&cur);
            if cur == ours || cur_text.is_some_and(|t| t.contains(&marker)) {
                delete_value(&hkcu, &spec.key, spec.value);
            }
        }
        crate::assoc::notify_shell();
    }
    Ok(())
}

fn raw_text(data: &RegData) -> Option<String> {
    let raw = data.to_winreg()?;
    String::from_reg_value(&raw).ok()
}

fn command_exe(text: &str) -> Option<PathBuf> {
    let rest = text.strip_prefix('"')?;
    let (exe, _) = rest.split_once('"')?;
    Some(PathBuf::from(exe))
}

fn key_text(hkcu: &RegKey, key: &str, value: &str) -> Option<String> {
    let data = read_raw(hkcu, key, value)?;
    raw_text(&data)
}

fn open_command_is_ours(hkcu: &RegKey, exe: &Path) -> bool {
    key_text(hkcu, &verb_key("open"), "")
        .as_deref()
        .and_then(command_exe)
        .is_some_and(|got| {
            got.to_string_lossy()
                .eq_ignore_ascii_case(&exe.to_string_lossy())
        })
}

fn shell_default_is_ours(hkcu: &RegKey) -> bool {
    key_text(hkcu, &shell_default_key(), "")
        .is_none_or(|value| value.trim().eq_ignore_ascii_case("open"))
}

fn backup_has_win_e(backup: &Backup) -> bool {
    backup
        .entries
        .iter()
        .any(|entry| entry.key.eq_ignore_ascii_case(&win_e_key()))
}

/// 读取当前接管状态（是否由当前 omall.exe 接管、是否含 Win+E）。
pub fn status() -> FolderHandlerStatus {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let exe = current_exe().ok();
    let enabled = exe
        .as_deref()
        .is_some_and(|want| open_command_is_ours(&hkcu, want) && shell_default_is_ours(&hkcu));
    let win_e = match (&exe, key_text(&hkcu, &win_e_key(), "")) {
        (Some(want), Some(cmd)) => command_exe(&cmd).is_some_and(|got| {
            got.to_string_lossy()
                .eq_ignore_ascii_case(&want.to_string_lossy())
        }),
        _ => false,
    };
    FolderHandlerStatus { enabled, win_e }
}

/// 启动时如果接管曾启用但 exe 路径变了（移动/更新），后台修复为新路径。
pub fn repair_if_enabled_async() {
    let status = status();
    let Some(exe) = current_exe().ok() else {
        return;
    };
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if !open_command_is_ours(&hkcu, &exe) {
        return;
    }
    let had_backup = load_backup(&backup_path());
    let win_e = status.win_e || had_backup.as_ref().is_some_and(backup_has_win_e);
    let _ = std::thread::Builder::new()
        .name("omall-folder-handler-repair".into())
        .spawn(move || {
            let _ = apply(win_e);
        });
}

pub fn restore_from_cli() -> Result<(), String> {
    restore()
}

/// 控制面板、回收站等虚拟 shell 路径：omall 不显示，转交资源管理器。
pub fn is_virtual_shell_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.starts_with("::") || text.contains("::{") || text.starts_with("shell:")
}

pub fn open_with_explorer(path: &Path) -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("转交资源管理器失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> Vec<String> {
        [
            verb_key("open"),
            verb_key("explore"),
            verb_key("opennewwindow"),
            win_e_key(),
        ]
        .into_iter()
        .chain(HOME_CLSIDS.iter().map(|id| home_key(id)))
        .collect()
    }

    #[test]
    fn virtual_shell_paths_are_detected() {
        assert!(is_virtual_shell_path(Path::new(
            "::{26EE0668-A00A-44D7-9371-BEB064C98683}"
        )));
        assert!(is_virtual_shell_path(Path::new("shell:AppsFolder")));
        assert!(!is_virtual_shell_path(Path::new(r"C:\Users\demo")));
        assert!(!is_virtual_shell_path(Path::new(r"D:\docs")));
    }

    #[test]
    fn specs_write_current_exe_and_stock_home_guard() {
        let exe = Path::new(r"C:\Tools\omall.exe");
        let folder = standard_specs(exe);
        let open_cmd = folder
            .iter()
            .find(|s| s.key == verb_key("open") && s.value.is_empty())
            .unwrap();
        assert!(matches!(&open_cmd.data, ValueData::Sz(t) if t == r#""C:\Tools\omall.exe" "%1""#));
        let guard = folder
            .iter()
            .find(|s| {
                s.key == format!(r"{}\command", home_key(HOME_CLSIDS[0]))
                    && s.value == "DelegateExecute"
            })
            .unwrap();
        assert!(matches!(&guard.data, ValueData::Sz(t) if t == STOCK_CLSID));
        let win_e = win_e_specs(exe);
        assert!(
            matches!(&win_e[0].data, ValueData::Sz(t) if t == r#""C:\Tools\omall.exe" --home"#)
        );
        let default_verb = folder
            .iter()
            .find(|s| s.key == shell_default_key() && s.value.is_empty())
            .unwrap();
        assert!(matches!(&default_verb.data, ValueData::Sz(t) if t == "open"));
    }

    #[test]
    fn reg_data_roundtrips_cz_and_dword() {
        let sz = ValueData::Sz("hello".into()).to_reg_data();
        assert_eq!(raw_text(&sz).as_deref(), Some("hello"));
        let dw = ValueData::Dword(1).to_reg_data();
        let raw = dw.to_winreg().unwrap();
        assert_eq!(raw.vtype, REG_DWORD);
        assert_eq!(raw.bytes.as_ref(), 1u32.to_le_bytes().as_slice());
    }

    #[test]
    fn backup_roundtrip_preserves_prior_values() {
        let dir = std::env::temp_dir().join(format!("omall_folder_backup_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join(BACKUP_FILE);
        let backup = Backup {
            version: 1,
            entries: vec![BackupEntry {
                key: verb_key("open"),
                value: String::new(),
                ours: ValueData::Sz("ours".into()).to_reg_data(),
                prior: Some(ValueData::Sz("stock".into()).to_reg_data()),
            }],
            created_keys: vec![verb_key("open")],
        };
        save_backup(&path, &backup).unwrap();
        let loaded = load_backup(&path).unwrap();
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(
            raw_text(loaded.entries[0].prior.as_ref().unwrap()).as_deref(),
            Some("stock")
        );
        assert_eq!(
            loaded.created_keys,
            roots().into_iter().take(1).collect::<Vec<_>>()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn registry_apply_and_restore_work_on_isolated_key() {
        let root = format!(r"Software\omall-folder-test-{}", std::process::id());
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(root.as_str());
        let existing = format!(r"{root}\open\command");
        let (key, _) = hkcu.create_subkey(existing.as_str()).unwrap();
        key.set_value("", &r#""explorer.exe" "%1""#).unwrap();
        drop(key);

        let mut backup = Backup::default();
        backup.version = 1;
        let spec = Spec {
            key: existing.clone(),
            value: "",
            data: ValueData::Sz(r#""C:\Tools\omall.exe" "%1""#.into()),
        };
        write_spec(&hkcu, &spec, &mut backup).unwrap();
        assert_eq!(
            key_text(&hkcu, &existing, "").as_deref(),
            Some(r#""C:\Tools\omall.exe" "%1""#)
        );
        assert_eq!(backup.entries.len(), 1);
        assert!(backup.created_keys.is_empty());

        let created = format!(r"{root}\explore\command");
        let spec_new = Spec {
            key: created.clone(),
            value: "",
            data: ValueData::Sz(r#""C:\Tools\omall.exe" "%1""#.into()),
        };
        write_spec(&hkcu, &spec_new, &mut backup).unwrap();
        assert!(backup.created_keys.contains(&created));

        restore_entry(&hkcu, &backup.entries[0]);
        assert_eq!(
            key_text(&hkcu, &existing, "").as_deref(),
            Some(r#""explorer.exe" "%1""#)
        );
        restore_entry(&hkcu, &backup.entries[1]);
        cleanup_empty_keys(&hkcu, &backup.created_keys);
        assert!(hkcu.open_subkey(created.as_str()).is_err());
        let _ = hkcu.delete_subkey_all(&root);
    }
}
