//! 清理建议分析：按规则匹配可删除目标，聚合成 `CleanItem` 并按置信度排序。
//! 分析直接读取文件系统（不依赖空间图快照），扫描与清理互不阻塞。

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::rules::{CleanRule, Confidence, Disposal, MatchKind, RuleSet, RuleSource};
use super::is_reparse;
use crate::files::path_key;

#[derive(Debug, Clone)]
pub struct CleanTarget {
    pub path: std::path::PathBuf,
    pub size: u64,
    pub files: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone)]
pub struct CleanItem {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub confidence: Confidence,
    pub size: u64,
    pub files: u64,
    pub targets: Vec<CleanTarget>,
    pub apps: Vec<String>,
    pub default_selected: bool,
    pub disposal: Disposal,
    pub rule_id: String,
    pub source: RuleSource,
    pub updated_at: String,
    pub why: String,
    pub impact: String,
    pub min_age_label: String,
}

fn cancelled(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Relaxed)
}

fn lower_set(names: &[String]) -> HashSet<String> {
    names.iter().map(|s| s.to_ascii_lowercase()).collect()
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

fn too_recent(meta: &fs::Metadata, min_age_hours: Option<u64>) -> bool {
    let Some(hours) = min_age_hours else {
        return false;
    };
    meta.modified()
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_none_or(|age| age.as_secs() < hours * 3600)
}

/// 大小写不敏感的简单 glob（仅 `*`）。
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let n: Vec<char> = name.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ni) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ni;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

struct MatchCtx<'a> {
    skip: &'a HashSet<String>,
    keep: &'a HashSet<String>,
    names: &'a HashSet<String>,
    min_age: Option<u64>,
    min_size: u64,
    seen: HashSet<String>,
    targets: Vec<CleanTarget>,
    cancel: &'a AtomicBool,
}

impl MatchCtx<'_> {
    fn push(&mut self, path: std::path::PathBuf, size: u64, files: u64, is_dir: bool) {
        if size < self.min_size || size == 0 {
            return;
        }
        if self.seen.insert(path_key(&path)) {
            self.targets.push(CleanTarget {
                path,
                size,
                files,
                is_dir,
            });
        }
    }
}

fn match_contents(root: &Path, ctx: &mut MatchCtx) {
    let Ok(rd) = fs::read_dir(root) else {
        return;
    };
    for entry in rd.flatten() {
        if cancelled(ctx.cancel) {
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
        if too_recent(&meta, ctx.min_age) {
            continue;
        }
        if ft.is_dir() {
            let (size, files) = dir_stats(&path, ctx.cancel);
            ctx.push(path, size, files, true);
        } else if ft.is_file() {
            ctx.push(path, meta.len(), 1, false);
        }
    }
}

fn match_whitelist_dirs(root: &Path, max_depth: usize, ctx: &mut MatchCtx) {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if cancelled(ctx.cancel) {
            return;
        }
        if depth >= max_depth.max(1) {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if cancelled(ctx.cancel) {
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
            if ctx.keep.contains(&name) {
                continue;
            }
            if ctx.names.contains(&name) {
                if too_recent(&meta, ctx.min_age) {
                    continue;
                }
                let (size, files) = dir_stats(&path, ctx.cancel);
                ctx.push(path, size, files, true);
                continue;
            }
            if ctx.skip.contains(&name) {
                continue;
            }
            stack.push((path, depth + 1));
        }
    }
}

fn match_glob_files(root: &Path, patterns: &[String], max_depth: usize, ctx: &mut MatchCtx) {
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if cancelled(ctx.cancel) {
            return;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if cancelled(ctx.cancel) {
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
            let name = entry.file_name().to_string_lossy().to_string();
            if ft.is_dir() {
                let lower = name.to_ascii_lowercase();
                if ctx.skip.contains(&lower) || ctx.keep.contains(&lower) {
                    continue;
                }
                if depth + 1 < max_depth.max(1) {
                    stack.push((path, depth + 1));
                }
            } else if ft.is_file()
                && patterns.iter().any(|p| glob_match(p, &name))
            {
                if too_recent(&meta, ctx.min_age) {
                    continue;
                }
                ctx.push(path, meta.len(), 1, false);
            }
        }
    }
}

fn match_rule(rule: &CleanRule, set: &RuleSet, cancel: &AtomicBool) -> Vec<CleanTarget> {
    let skip = lower_set(&set.skip_names);
    let keep = lower_set(&rule.keep_names);
    let names = lower_set(&rule.matcher.dir_names);
    let mut targets = Vec::new();
    let mut seen = HashSet::new();
    for raw in &rule.matcher.roots {
        if cancelled(cancel) {
            break;
        }
        let Some(root) = super::rules::expand_path(raw) else {
            continue;
        };
        if !root.is_dir() || !seen.insert(format!("root:{}", path_key(&root))) {
            continue;
        }
        let mut ctx = MatchCtx {
            skip: &skip,
            keep: &keep,
            names: &names,
            min_age: rule.matcher.min_age_hours(),
            min_size: rule.matcher.min_size_bytes(),
            seen: HashSet::new(),
            targets: Vec::new(),
            cancel,
        };
        match rule.matcher.kind {
            MatchKind::Contents => match_contents(&root, &mut ctx),
            MatchKind::WhitelistDirs => {
                match_whitelist_dirs(&root, rule.matcher.max_depth, &mut ctx)
            }
            MatchKind::GlobFiles => {
                match_glob_files(&root, &rule.matcher.files, rule.matcher.max_depth, &mut ctx)
            }
        }
        targets.extend(ctx.targets);
    }
    targets.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    targets
}

/// 分析全部启用规则，返回按“置信度 → 大小降序 → 名称”排序的清理建议（只含非空条目）。
pub fn analyze_all(set: &RuleSet, cancel: &AtomicBool) -> Vec<CleanItem> {
    let mut items = Vec::new();
    for rule in set.rules.iter().filter(|r| r.enabled()) {
        if cancelled(cancel) {
            break;
        }
        let targets = match_rule(rule, set, cancel);
        if targets.is_empty() {
            continue;
        }
        let total_size: u64 = targets.iter().map(|t| t.size).sum();
        let total_files: u64 = targets.iter().map(|t| t.files).sum();
        if total_size == 0 {
            continue;
        }
        items.push(CleanItem {
            id: rule.id.clone(),
            name: rule.name.clone(),
            category: rule.category.clone(),
            description: rule.description.clone(),
            confidence: rule.confidence,
            size: total_size,
            files: total_files,
            targets,
            apps: rule.associated_apps.clone(),
            default_selected: rule.default_selected(),
            disposal: rule.disposal,
            rule_id: rule.id.clone(),
            source: rule.source,
            updated_at: rule.updated_at.clone(),
            why: rule.why.clone(),
            impact: rule.impact.clone(),
            min_age_label: rule.min_age_label(),
        });
    }
    items.sort_by(|a, b| {
        a.confidence
            .cmp(&b.confidence)
            .then_with(|| b.size.cmp(&a.size))
            .then_with(|| a.name.cmp(&b.name))
    });
    items
}

/// 在现有清理建议中查找包含指定路径的条目（空间图右侧详情使用）。
pub fn find_item_for_path<'a>(items: &'a [CleanItem], path: &Path) -> Option<&'a CleanItem> {
    let key = path_key(path);
    items.iter().find(|item| {
        item.targets.iter().any(|t| {
            let tk = path_key(&t.path);
            key == tk || key.starts_with(&format!("{tk}\\"))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule_from(value: serde_json::Value) -> CleanRule {
        serde_json::from_value(value).expect("valid rule")
    }

    #[test]
    fn glob_match_basics() {
        assert!(glob_match("thumbcache_*.db", "thumbcache_96.db"));
        assert!(glob_match("*.EXE", "setup.exe"));
        assert!(!glob_match("*.exe", "setup.exe.bak"));
        assert!(glob_match("*", "anything"));
    }

    #[test]
    fn contents_whitelist_and_glob_collect_expected_targets() {
        let root = std::env::temp_dir().join(format!("omall_clean_an_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let contents = root.join("contents");
        let white = root.join("white");
        let globs = root.join("globs");
        fs::create_dir_all(contents.join("sub")).unwrap();
        fs::write(contents.join("sub").join("a.bin"), vec![0u8; 4096]).unwrap();
        fs::write(contents.join("b.tmp"), vec![0u8; 2048]).unwrap();

        fs::create_dir_all(white.join("Default").join("Cache")).unwrap();
        fs::create_dir_all(white.join("Default").join("WebStorage")).unwrap();
        fs::create_dir_all(white.join("Default").join("Cache").join("nested")).unwrap();
        fs::write(white.join("Default").join("Cache").join("c.dat"), vec![0u8; 8192]).unwrap();
        fs::write(white.join("Default").join("WebStorage").join("keep.dat"), b"keep").unwrap();

        fs::create_dir_all(&globs).unwrap();
        fs::write(globs.join("thumbcache_96.db"), vec![0u8; 4096]).unwrap();
        fs::write(globs.join("other.db"), vec![0u8; 4096]).unwrap();

        let base = json!({
            "id": "t", "name": "t", "confidence": "safe",
            "match": { "type": "contents", "roots": [contents.to_string_lossy()] }
        });
        let rule = rule_from(base.clone());
        let set = RuleSet {
            version: "t".into(),
            updated_at: String::new(),
            skip_names: vec![],
            protected_paths: vec![],
            rules: vec![rule],
            warnings: vec![],
        };
        let items = analyze_all(&set, &AtomicBool::new(false));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].targets.len(), 2);
        assert_eq!(items[0].files, 2);

        let white_rule = rule_from(json!({
            "id": "w", "name": "w", "confidence": "low",
            "match": {
                "type": "whitelist_dirs",
                "roots": [white.to_string_lossy()],
                "dir_names": ["Cache"],
                "max_depth": 3
            }
        }));
        let set = RuleSet {
            version: "t".into(),
            updated_at: String::new(),
            skip_names: vec!["WebStorage".into()],
            protected_paths: vec![],
            rules: vec![white_rule],
            warnings: vec![],
        };
        let items = analyze_all(&set, &AtomicBool::new(false));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].targets.len(), 1);
        assert!(items[0].targets[0].path.ends_with("Cache"));
        assert_eq!(items[0].size, 8192);

        let glob_rule = rule_from(json!({
            "id": "g", "name": "g", "confidence": "medium",
            "match": {
                "type": "glob_files",
                "roots": [globs.to_string_lossy()],
                "files": ["thumbcache_*.db"],
                "max_depth": 2
            }
        }));
        let set = RuleSet {
            version: "t".into(),
            updated_at: String::new(),
            skip_names: vec![],
            protected_paths: vec![],
            rules: vec![glob_rule],
            warnings: vec![],
        };
        let items = analyze_all(&set, &AtomicBool::new(false));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].targets.len(), 1);
        assert!(items[0].targets[0].path.ends_with("thumbcache_96.db"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sorting_prefers_confidence_then_size() {
        let mk = |id: &str, c: &str, size: u64| CleanItem {
            id: id.into(),
            name: id.into(),
            category: String::new(),
            description: String::new(),
            confidence: Confidence::parse(c).unwrap(),
            size,
            files: 1,
            targets: vec![],
            apps: vec![],
            default_selected: true,
            disposal: Disposal::Delete,
            rule_id: id.into(),
            source: RuleSource::Builtin,
            updated_at: String::new(),
            why: String::new(),
            impact: String::new(),
            min_age_label: String::new(),
        };
        let mut items = vec![mk("b", "low", 10), mk("a", "safe", 1), mk("c", "safe", 9), mk("d", "medium", 99)];
        items.sort_by(|a, b| a.confidence.cmp(&b.confidence).then_with(|| b.size.cmp(&a.size)));
        let order: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(order, vec!["c", "a", "b", "d"]);
    }
}
