//! Windows 文件关联（HKCU\Software\Classes）：把 OneSoft 注册为指定扩展名的默认打开程序。

use std::collections::HashMap;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, KEY_WRITE};

pub struct AssocGroup {
    pub key: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub exts: &'static [&'static str],
    pub prog_id: &'static str,
    pub label: &'static str,
}

pub const GROUPS: &[AssocGroup] = &[
    AssocGroup {
        key: "image",
        title: "图片",
        desc: "双击图片直接进入图像查看（缩放 / 旋转 / 缩略图）",
        exts: &["png", "jpg", "jpeg", "gif", "webp", "bmp"],
        prog_id: "OneSoft.Image",
        label: "OneSoft 图片",
    },
    AssocGroup {
        key: "text",
        title: "文本",
        desc: "纯文本与配置 / 数据文件进入文本编辑器",
        exts: &[
            "txt", "log", "json", "xml", "yaml", "yml", "toml", "ini", "csv",
        ],
        prog_id: "OneSoft.Text",
        label: "OneSoft 文本",
    },
    AssocGroup {
        key: "markdown",
        title: "Markdown",
        desc: "Markdown 文档进入大纲 + 衬线阅读视图",
        exts: &["md", "markdown", "mdown", "mkd"],
        prog_id: "OneSoft.Markdown",
        label: "OneSoft Markdown",
    },
];

const CLASSES_BASE: &str = "Software\\Classes";
const FILE_EXTS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts";

pub fn is_associated_base(base: &str, group: &AssocGroup) -> bool {
    let Some(ext) = group.exts.first() else {
        return false;
    };
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey_with_flags(format!("{base}\\.{ext}"), KEY_READ) else {
        return false;
    };
    key.get_value::<String, _>("")
        .map(|v| v == group.prog_id)
        .unwrap_or(false)
}

pub fn is_associated(group: &AssocGroup) -> bool {
    is_associated_base(CLASSES_BASE, group)
}

fn associate_in(
    base: &str,
    clear_user_choice_base: Option<&str>,
    group: &AssocGroup,
    previous: &mut HashMap<String, Option<String>>,
) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_display = exe.display().to_string();
    let command = format!("\"{exe_display}\" \"%1\"");

    let prog_path = format!("{base}\\{}", group.prog_id);
    let (prog_key, _) = hkcu
        .create_subkey(&prog_path)
        .map_err(|e| format!("写入 ProgID 失败：{e}"))?;
    prog_key
        .set_value("", &group.label)
        .map_err(|e| format!("写入 ProgID 名称失败：{e}"))?;
    let (icon_key, _) = hkcu
        .create_subkey(format!("{prog_path}\\DefaultIcon"))
        .map_err(|e| format!("写入图标失败：{e}"))?;
    icon_key
        .set_value("", &format!("\"{exe_display}\",0"))
        .map_err(|e| format!("写入图标失败：{e}"))?;
    let (cmd_key, _) = hkcu
        .create_subkey(format!("{prog_path}\\shell\\open\\command"))
        .map_err(|e| format!("写入打开命令失败：{e}"))?;
    cmd_key
        .set_value("", &command)
        .map_err(|e| format!("写入打开命令失败：{e}"))?;

    for ext in group.exts {
        let ext_path = format!("{base}\\.{ext}");
        let (ext_key, _) = hkcu
            .create_subkey(&ext_path)
            .map_err(|e| format!("写入扩展名 .{ext} 失败：{e}"))?;
        if !previous.contains_key(*ext) {
            let prev = ext_key.get_value::<String, _>("").ok();
            previous.insert((*ext).to_string(), prev);
        }
        ext_key
            .set_value("", &group.prog_id)
            .map_err(|e| format!("写入扩展名 .{ext} 默认程序失败：{e}"))?;
        let (owp, _) = hkcu
            .create_subkey(format!("{ext_path}\\OpenWithProgids"))
            .map_err(|e| format!("写入 OpenWithProgids 失败：{e}"))?;
        let _ = owp.set_value(group.prog_id, &"");
        if let Some(uc_base) = clear_user_choice_base {
            // 尽力清除旧的“选择打开方式”记录，让新的默认关联立即生效；无权限时忽略。
            let _ = hkcu.delete_subkey_all(format!("{uc_base}\\.{ext}\\UserChoice"));
        }
    }
    Ok(())
}

fn unassociate_in(
    base: &str,
    group: &AssocGroup,
    previous: &mut HashMap<String, Option<String>>,
) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for ext in group.exts {
        let ext_path = format!("{base}\\.{ext}");
        if let Ok(ext_key) = hkcu.open_subkey_with_flags(&ext_path, KEY_READ | KEY_WRITE) {
            if let Some(prev) = previous.remove(*ext) {
                match prev {
                    Some(v) => {
                        let _ = ext_key.set_value("", &v);
                    }
                    None => {
                        let _ = ext_key.delete_value("");
                    }
                }
            }
            if let Ok(owp) = ext_key.open_subkey_with_flags("OpenWithProgids", KEY_SET_VALUE) {
                let _ = owp.delete_value(group.prog_id);
            }
        }
    }
    let _ = hkcu.delete_subkey_all(format!("{base}\\{}", group.prog_id));
    Ok(())
}

pub fn associate(
    group: &AssocGroup,
    previous: &mut HashMap<String, Option<String>>,
) -> Result<(), String> {
    associate_in(CLASSES_BASE, Some(FILE_EXTS), group, previous)
}

pub fn unassociate(
    group: &AssocGroup,
    previous: &mut HashMap<String, Option<String>>,
) -> Result<(), String> {
    unassociate_in(CLASSES_BASE, group, previous)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn associate_and_restore_on_isolated_key() {
        let root = "Software\\OneSoftAssocTest";
        let base = "Software\\OneSoftAssocTest\\Classes";
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(root);

        let group = AssocGroup {
            key: "test",
            title: "Test",
            desc: "",
            exts: &["ospntest"],
            prog_id: "OneSoft.Test",
            label: "OneSoft Test",
        };
        let (k, _) = hkcu.create_subkey(format!("{base}\\.ospntest")).unwrap();
        k.set_value("", &"Other.App").unwrap();

        let mut previous = HashMap::new();
        associate_in(base, None, &group, &mut previous).unwrap();
        assert!(is_associated_base(base, &group));
        assert_eq!(
            previous.get("ospntest").cloned().flatten().as_deref(),
            Some("Other.App")
        );
        let prog = hkcu
            .open_subkey_with_flags(format!("{base}\\OneSoft.Test\\shell\\open\\command"), KEY_READ)
            .unwrap();
        let cmd: String = prog.get_value("").unwrap();
        assert!(cmd.contains("\"%1\""));

        unassociate_in(base, &group, &mut previous).unwrap();
        let k = hkcu.open_subkey(format!("{base}\\.ospntest")).unwrap();
        assert_eq!(k.get_value::<String, _>("").unwrap(), "Other.App");
        assert!(previous.is_empty());

        let _ = hkcu.delete_subkey_all(root);
    }
}
