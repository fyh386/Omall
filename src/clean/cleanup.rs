//! 清理执行：按处置策略删除目标（永久删除，或经回收站），删除前做防御性复核。
//! 被占用 / 无权限 / 复核不通过的目标记为失败并保留首个错误，不重试。

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::analyze::{CleanItem, CleanTarget};
use super::rules::Disposal;
use super::{is_reparse, looks_like_drive_root};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanMode {
    /// 按每条清理建议的推荐处置（缓存永久删除、个人文件移入回收站）。
    Auto,
    /// 全部移入回收站（清空回收站前不释放空间）。
    Recycle,
    /// 全部永久删除。
    Permanent,
}

impl CleanMode {
    pub fn key(self) -> &'static str {
        match self {
            CleanMode::Auto => "auto",
            CleanMode::Recycle => "recycle",
            CleanMode::Permanent => "permanent",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "auto" | "" => Some(CleanMode::Auto),
            "recycle" => Some(CleanMode::Recycle),
            "permanent" => Some(CleanMode::Permanent),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetAction {
    Delete,
    Recycle,
}

#[derive(Debug, Clone)]
pub struct PlannedTarget {
    pub target: CleanTarget,
    pub action: TargetAction,
    pub item_id: String,
}

#[derive(Debug, Clone, Default)]
pub struct CleanPlan {
    pub targets: Vec<PlannedTarget>,
    pub delete_count: usize,
    pub recycle_count: usize,
    pub bytes: u64,
    pub files: u64,
    pub item_ids: Vec<String>,
}

impl CleanPlan {
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }
}

pub fn action_for(item: &CleanItem, mode: CleanMode) -> TargetAction {
    match mode {
        CleanMode::Auto => match item.disposal {
            Disposal::Recycle => TargetAction::Recycle,
            Disposal::Delete => TargetAction::Delete,
        },
        CleanMode::Recycle => TargetAction::Recycle,
        CleanMode::Permanent => TargetAction::Delete,
    }
}

/// 汇总选中清理项的待删目标。
pub fn build_plan(items: &[&CleanItem], mode: CleanMode) -> CleanPlan {
    let mut plan = CleanPlan::default();
    for item in items {
        let action = action_for(item, mode);
        if !plan.item_ids.iter().any(|id| id == &item.id) {
            plan.item_ids.push(item.id.clone());
        }
        for target in &item.targets {
            plan.bytes += target.size;
            plan.files += target.files;
            match action {
                TargetAction::Delete => plan.delete_count += 1,
                TargetAction::Recycle => plan.recycle_count += 1,
            }
            plan.targets.push(PlannedTarget {
                target: target.clone(),
                action,
                item_id: item.id.clone(),
            });
        }
    }
    plan
}

#[derive(Debug, Clone, Default)]
pub struct CleanOutcome {
    /// 成功处理的顶层目标数（文件或目录项）。
    pub removed_items: u64,
    pub removed_files: u64,
    /// 永久删除实际释放的字节数（移入回收站暂不释放）。
    pub freed_bytes: u64,
    pub recycled_items: u64,
    pub recycled_bytes: u64,
    pub failed: u64,
    pub first_error: Option<String>,
}

impl CleanOutcome {
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.freed_bytes > 0 || self.recycled_items == 0 {
            parts.push(crate::i18n::tf(
                "释放 {size}",
                &[("size", &crate::large_text::format_size(self.freed_bytes))],
            ));
        }
        if self.recycled_items > 0 {
            parts.push(crate::i18n::tf(
                "移入回收站 {n} 项（{size}，清空回收站后释放）",
                &[
                    ("n", &self.recycled_items.to_string()),
                    ("size", &crate::large_text::format_size(self.recycled_bytes)),
                ],
            ));
        }
        if self.failed > 0 {
            let err = self
                .first_error
                .as_deref()
                .map(|e| format!("（{e}）"))
                .unwrap_or_default();
            parts.push(crate::i18n::tf(
                "{n} 项失败{err}",
                &[("n", &self.failed.to_string()), ("err", &err)],
            ));
        }
        crate::i18n::tf(
            "已清理 {items} 项（{files} 个文件）：{detail}",
            &[
                ("items", &self.removed_items.to_string()),
                ("files", &self.removed_files.to_string()),
                ("detail", &parts.join("，")),
            ],
        )
    }
}

const PROTECTED_TOP: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "system volume information",
    "$recycle.bin",
];

/// 删除前的防御性复核：拒绝磁盘根、层级过浅的目录、受保护顶层目录、符号链接/重解析点。
fn guard_target(target: &CleanTarget) -> Result<(), String> {
    let path = target.target_path();
    if path.as_os_str().is_empty() {
        return Err(crate::i18n::t("路径为空").to_string());
    }
    if looks_like_drive_root(path) {
        return Err(crate::i18n::tf(
            "拒绝删除磁盘根目录：{p}",
            &[("p", &path.to_string_lossy())],
        ));
    }
    let comps: Vec<_> = path.components().collect();
    // 盘符 + 根 + 至少 3 级（C:\Users\me\AppData\... 这类）；层级过浅的一律拒绝。
    if comps.len() < 5 {
        return Err(crate::i18n::tf(
            "路径层级过浅，拒绝删除：{p}",
            &[("p", &path.to_string_lossy())],
        ));
    }
    if let Some(first) = comps.get(2).map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        && PROTECTED_TOP.iter().any(|p| *p == first)
    {
        return Err(crate::i18n::tf(
            "受保护目录，拒绝删除：{p}",
            &[("p", &path.to_string_lossy())],
        ));
    }
    if let Ok(meta) = fs::symlink_metadata(path)
        && (meta.file_type().is_symlink() || is_reparse(&meta))
    {
        return Err(crate::i18n::tf(
            "目标是符号链接或重解析点，已跳过：{p}",
            &[("p", &path.to_string_lossy())],
        ));
    }
    Ok(())
}

/// 执行清理计划（不可取消已完成的部分；取消只在目标之间生效）。
pub fn run_plan(plan: &CleanPlan, cancel: &AtomicBool) -> CleanOutcome {
    let mut out = CleanOutcome::default();

    // 1) 移入回收站：按批调用 SHFileOperation；任何一项预检失败该批整体记失败。
    let mut recycle_paths: Vec<std::path::PathBuf> = Vec::new();
    let mut recycle_targets: Vec<&PlannedTarget> = Vec::new();
    for planned in plan.targets.iter().filter(|t| t.action == TargetAction::Recycle) {
        if cancel.load(Ordering::Relaxed) {
            return out;
        }
        match guard_target(&planned.target) {
            Ok(()) => {
                recycle_paths.push(planned.target.path.clone());
                recycle_targets.push(planned);
            }
            Err(e) => {
                out.failed += 1;
                if out.first_error.is_none() {
                    out.first_error = Some(e);
                }
            }
        }
    }
    if !recycle_paths.is_empty() {
        match crate::files::move_many_to_recycle_bin(&recycle_paths) {
            Ok(()) => {
                for planned in recycle_targets {
                    out.removed_items += 1;
                    out.removed_files += planned.target.files.max(1);
                    out.recycled_items += 1;
                    out.recycled_bytes += planned.target.size;
                }
            }
            Err(e) => {
                out.failed += recycle_targets.len() as u64;
                if out.first_error.is_none() {
                    out.first_error = Some(e);
                }
            }
        }
    }

    // 2) 永久删除：逐项处理，失败不中断。
    for planned in plan.targets.iter().filter(|t| t.action == TargetAction::Delete) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if let Err(e) = guard_target(&planned.target) {
            out.failed += 1;
            if out.first_error.is_none() {
                out.first_error = Some(e);
            }
            continue;
        }
        let path = &planned.target.path;
        let result = if planned.target.is_dir {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        match result {
            Ok(()) => {
                out.removed_items += 1;
                out.removed_files += planned.target.files.max(1);
                out.freed_bytes += planned.target.size;
            }
            Err(e) => {
                out.failed += 1;
                if out.first_error.is_none() {
                    out.first_error = Some(format!("{}：{e}", path.display()));
                }
            }
        }
    }
    out
}

impl CleanTarget {
    fn target_path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::rules::{Confidence, RuleSource};
    use std::path::PathBuf;

    fn dummy_item(id: &str, targets: Vec<CleanTarget>, disposal: Disposal) -> CleanItem {
        CleanItem {
            id: id.into(),
            name: id.into(),
            category: String::new(),
            description: String::new(),
            confidence: Confidence::Safe,
            size: targets.iter().map(|t| t.size).sum(),
            files: targets.iter().map(|t| t.files).sum(),
            targets,
            apps: vec![],
            default_selected: true,
            disposal,
            rule_id: id.into(),
            source: RuleSource::Builtin,
            updated_at: String::new(),
            why: String::new(),
            impact: String::new(),
            min_age_label: String::new(),
        }
    }

    #[test]
    fn permanent_delete_removes_targets_and_reports_failures() {
        let root = std::env::temp_dir().join(format!("omall_clean_run_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let sub = root.join("a").join("b").join("cache");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("x.bin"), vec![0u8; 2048]).unwrap();
        let missing = root.join("a").join("b").join("gone");
        fs::write(root.join("keep.txt"), b"keep").unwrap();

        let item = dummy_item(
            "cache",
            vec![
                CleanTarget { path: sub.clone(), size: 2048, files: 1, is_dir: true },
                CleanTarget { path: missing.clone(), size: 10, files: 1, is_dir: false },
            ],
            Disposal::Delete,
        );
        let plan = build_plan(&[&item], CleanMode::Auto);
        assert_eq!(plan.delete_count, 2);
        assert_eq!(plan.recycle_count, 0);
        let out = run_plan(&plan, &AtomicBool::new(false));
        assert!(!sub.exists());
        assert!(root.join("keep.txt").exists());
        assert_eq!(out.freed_bytes, 2048);
        assert_eq!(out.failed, 1);
        assert!(out.first_error.is_some());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn guard_rejects_drive_root_and_shallow_paths() {
        let root = CleanTarget {
            path: PathBuf::from("C:\\"),
            size: 1,
            files: 1,
            is_dir: true,
        };
        assert!(guard_target(&root).is_err());
        let shallow = CleanTarget {
            path: PathBuf::from("C:\\Users"),
            size: 1,
            files: 1,
            is_dir: true,
        };
        assert!(guard_target(&shallow).is_err());
        let protected = CleanTarget {
            path: PathBuf::from("C:\\Windows\\System32\\drivers\\etc"),
            size: 1,
            files: 1,
            is_dir: false,
        };
        assert!(guard_target(&protected).is_err());
    }

    #[test]
    fn mode_recycle_overrides_disposal() {
        let item = dummy_item("x", vec![], Disposal::Delete);
        assert_eq!(action_for(&item, CleanMode::Auto), TargetAction::Delete);
        assert_eq!(action_for(&item, CleanMode::Recycle), TargetAction::Recycle);
        assert_eq!(action_for(&item, CleanMode::Permanent), TargetAction::Delete);
        let recycled = dummy_item("y", vec![], Disposal::Recycle);
        assert_eq!(action_for(&recycled, CleanMode::Auto), TargetAction::Recycle);
    }
}
