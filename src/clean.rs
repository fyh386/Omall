//! 系统清理后端（无需管理员权限）：按 `plugins/clean/rules.json`（macOS 使用
//! `rules-macos.json`）扫描用户级临时文件与缓存，仅接受白名单目录名或临时目录内容作为清理目标，
//! 删除前由界面二次确认。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct RulesFile {
    #[serde(default)]
    skip_names: Vec<String>,
    categories: Vec<CleanCategoryRule>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CleanCategoryRule {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_risk")]
    pub risk: u8,
    pub mode: String,
    #[serde(default = "default_depth")]
    pub max_depth: usize,
    #[serde(default)]
    pub whitelist: Vec<String>,
    pub roots: Vec<String>,
}

fn default_risk() -> u8 {
    2
}

fn default_depth() -> usize {
    3
}

static RULES: OnceLock<RulesFile> = OnceLock::new();

fn rules() -> &'static RulesFile {
    RULES.get_or_init(|| {
        #[cfg(target_os = "macos")]
        let raw = include_str!("../plugins/clean/rules-macos.json");
        #[cfg(not(target_os = "macos"))]
        let raw = include_str!("../plugins/clean/rules.json");
        serde_json::from_str(raw).expect("valid plugins/clean/rules.json")
    })
}

pub fn categories() -> &'static [CleanCategoryRule] {
    &rules().categories
}

#[derive(Debug, Clone)]
pub struct CleanTarget {
    pub path: PathBuf,
    pub size: u64,
    pub files: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone)]
pub struct CategoryResult {
    pub key: String,
    pub name: String,
    pub description: String,
    pub risk: u8,
    pub targets: Vec<CleanTarget>,
    pub total_size: u64,
    pub file_count: u64,
}

#[derive(Debug, Clone, Default)]
pub struct CleanOutcome {
    pub removed_items: u64,
    pub removed_files: u64,
    pub freed_bytes: u64,
    pub failed: u64,
    pub first_error: Option<String>,
}

fn expand_path(raw: &str) -> Option<PathBuf> {
    let mut out = String::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == '%' {
            let end = chars[i + 1..].iter().position(|&ch| ch == '%')? + i + 1;
            let name: String = chars[i + 1..end].iter().collect();
            let value = std::env::var(&name)
                .or_else(|_| std::env::var(name.to_ascii_uppercase()))
                .ok()?;
            out.push_str(&value);
            i = end + 1;
        } else if c == '$' && chars.get(i + 1).is_some_and(|ch| ch.is_ascii_alphabetic() || *ch == '_') {
            let mut end = i + 1;
            while end < chars.len() && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
                end += 1;
            }
            let name: String = chars[i + 1..end].iter().collect();
            let value = std::env::var(&name).ok()?;
            out.push_str(&value);
            i = end;
        } else if c == '~' && out.is_empty() && matches!(chars.get(i + 1), None | Some('/')) {
            let home = std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .ok()?;
            out.push_str(&home);
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    let path = PathBuf::from(out.trim());
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(path)
    }
}

fn is_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        false
    }
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Relaxed)
}

fn dir_stats(root: &Path, cancel: &AtomicBool) -> (u64, u64) {
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if cancelled(cancel) {
            break;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if cancelled(cancel) {
                break;
            }
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_symlink() || is_reparse(&meta) {
                continue;
            }
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    (bytes, files)
}

fn lower_set(names: &[String]) -> HashSet<String> {
    names.iter().map(|s| s.to_ascii_lowercase()).collect()
}

fn scan_contents(
    root: &Path,
    targets: &mut Vec<CleanTarget>,
    seen: &mut HashSet<String>,
    cancel: &AtomicBool,
) {
    let Ok(rd) = fs::read_dir(root) else {
        return;
    };
    for entry in rd.flatten() {
        if cancelled(cancel) {
            return;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() || is_reparse(&meta) {
            continue;
        }
        if !seen.insert(path_key(&path)) {
            continue;
        }
        if ft.is_dir() {
            let (size, files) = dir_stats(&path, cancel);
            targets.push(CleanTarget {
                path,
                size,
                files,
                is_dir: true,
            });
        } else if ft.is_file() {
            targets.push(CleanTarget {
                path,
                size: meta.len(),
                files: 1,
                is_dir: false,
            });
        }
    }
}

fn scan_whitelist(
    root: &Path,
    rule: &CleanCategoryRule,
    skip: &HashSet<String>,
    white: &HashSet<String>,
    targets: &mut Vec<CleanTarget>,
    seen: &mut HashSet<String>,
    cancel: &AtomicBool,
) {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if cancelled(cancel) {
            return;
        }
        if depth >= rule.max_depth {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if cancelled(cancel) {
                return;
            }
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let ft = meta.file_type();
            if ft.is_symlink() || is_reparse(&meta) || !ft.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if white.contains(&name) {
                if seen.insert(path_key(&path)) {
                    let (size, files) = dir_stats(&path, cancel);
                    targets.push(CleanTarget {
                        path,
                        size,
                        files,
                        is_dir: true,
                    });
                }
                continue;
            }
            if skip.contains(&name) {
                continue;
            }
            stack.push((path, depth + 1));
        }
    }
}

pub fn scan_category(rule: &CleanCategoryRule, cancel: &AtomicBool) -> CategoryResult {
    let skip = lower_set(&rules().skip_names);
    let white = lower_set(&rule.whitelist);
    let mut targets: Vec<CleanTarget> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in &rule.roots {
        if cancelled(cancel) {
            break;
        }
        let Some(root) = expand_path(raw) else {
            continue;
        };
        if !root.is_dir() {
            continue;
        }
        match rule.mode.as_str() {
            "contents" => scan_contents(&root, &mut targets, &mut seen, cancel),
            "whitelist" => scan_whitelist(&root, rule, &skip, &white, &mut targets, &mut seen, cancel),
            _ => {}
        }
    }
    targets.sort_by(|a, b| b.size.cmp(&a.size));
    let total_size = targets.iter().map(|t| t.size).sum();
    let file_count = targets.iter().map(|t| t.files).sum();
    CategoryResult {
        key: rule.key.clone(),
        name: rule.name.clone(),
        description: rule.description.clone(),
        risk: rule.risk,
        targets,
        total_size,
        file_count,
    }
}

pub fn clean_targets(targets: Vec<CleanTarget>, cancel: &AtomicBool) -> CleanOutcome {
    let mut outcome = CleanOutcome::default();
    for target in targets {
        if cancelled(cancel) {
            break;
        }
        let result = if target.is_dir {
            fs::remove_dir_all(&target.path)
        } else {
            fs::remove_file(&target.path)
        };
        match result {
            Ok(()) => {
                outcome.removed_items += 1;
                outcome.removed_files += target.files.max(1);
                outcome.freed_bytes += target.size;
            }
            Err(e) => {
                outcome.failed += 1;
                if outcome.first_error.is_none() {
                    outcome.first_error = Some(format!("{}：{e}", target.path.display()));
                }
            }
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_config_parses_with_safe_modes() {
        let cats = categories();
        assert!(!cats.is_empty());
        for cat in cats {
            assert!(cat.mode == "contents" || cat.mode == "whitelist", "{}", cat.key);
            assert!(!cat.roots.is_empty(), "{}", cat.key);
            if cat.mode == "whitelist" {
                assert!(!cat.whitelist.is_empty(), "{}", cat.key);
                for raw in &cat.roots {
                    let lower = raw.to_ascii_lowercase();
                    assert!(!lower.contains("windows\temp"), "{raw}");
                    assert!(!lower.contains("system32"), "{raw}");
                    assert!(!lower.contains("program files"), "{raw}");
                    assert!(!lower.contains("%windir%"), "{raw}");
                }
            }
        }
    }

    #[test]
    fn whitelist_scan_collects_only_cache_dirs() {
        let root = std::env::temp_dir().join(format!("omall_clean_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = root.join("Default").join("Cache");
        let keep = root.join("Default").join("WebStorage");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::write(cache.join("a.bin"), b"123456").unwrap();
        std::fs::write(keep.join("data.db"), b"keep").unwrap();

        let rule = CleanCategoryRule {
            key: "test".into(),
            name: "test".into(),
            description: String::new(),
            risk: 2,
            mode: "whitelist".into(),
            max_depth: 3,
            whitelist: vec!["Cache".into()],
            roots: vec![root.to_string_lossy().into_owned()],
        };
        let result = scan_category(&rule, &AtomicBool::new(false));
        assert_eq!(result.targets.len(), 1);
        assert_eq!(result.targets[0].path, cache);
        assert_eq!(result.targets[0].size, 6);
        assert!(!result.targets.iter().any(|t| t.path == keep));
        let _ = std::fs::remove_dir_all(&root);
    }
}
