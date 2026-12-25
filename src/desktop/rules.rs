//! 自动整理规则引擎：条件匹配、预设、按规则把未归属桌面项分配到目标栅栏（不改动文件位置）。

use std::collections::HashSet;

use super::model::{DesktopConfig, DesktopItem, FenceKind, Rule};

/// 内置规则预设（新建规则时可一键套用）。
#[derive(Clone, Copy, Debug)]
pub struct RulePreset {
    pub key: &'static str,
    pub name: &'static str,
    pub ext: &'static [&'static str],
    pub kinds: &'static [&'static str],
}

pub const PRESETS: &[RulePreset] = &[
    RulePreset {
        key: "images",
        name: "图片",
        ext: &[
            "png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "heic", "tif", "tiff",
        ],
        kinds: &[],
    },
    RulePreset {
        key: "documents",
        name: "文档",
        ext: &[
            "doc", "docx", "xls", "xlsx", "ppt", "pptx", "pdf", "txt", "md", "rtf", "csv",
        ],
        kinds: &[],
    },
    RulePreset {
        key: "archives",
        name: "压缩包",
        ext: &["zip", "7z", "rar", "tar", "gz", "xz", "bz2", "zst", "tgz"],
        kinds: &[],
    },
    RulePreset {
        key: "apps",
        name: "程序与快捷方式",
        ext: &["exe", "lnk", "url", "msi", "bat", "cmd", "scr", "appref-ms"],
        kinds: &[],
    },
    RulePreset {
        key: "media",
        name: "视频与音频",
        ext: &[
            "mp4", "mkv", "mov", "avi", "wmv", "webm", "mp3", "flac", "wav", "aac", "m4a", "ogg",
        ],
        kinds: &[],
    },
    RulePreset {
        key: "folders",
        name: "文件夹",
        ext: &[],
        kinds: &["folder"],
    },
];

/// 预设对应的规则骨架（目标栅栏由调用方填写）。
pub fn preset_rule(preset: &RulePreset) -> Rule {
    Rule {
        name: preset.name.into(),
        ext: preset.ext.iter().map(|e| (*e).to_string()).collect(),
        kinds: preset.kinds.iter().map(|k| (*k).to_string()).collect(),
        ..Default::default()
    }
}

/// 桌面项可能属于的类型集合（`file` 表示普通文件，其余为细分类型）。
pub fn item_kinds(item: &DesktopItem) -> Vec<&'static str> {
    if item.is_dir {
        return vec!["folder"];
    }
    let mut kinds = vec!["file"];
    let ext = item.ext.as_str();
    if crate::views::is_image_ext(ext) {
        kinds.push("image");
    } else if crate::views::is_video_ext(ext) {
        kinds.push("video");
    } else if crate::views::is_audio_ext(ext) {
        kinds.push("audio");
    } else if crate::views::is_code_preview_ext(ext) {
        kinds.push("code");
    }
    if matches!(
        ext,
        "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "pdf"
            | "txt"
            | "md"
            | "rtf"
            | "csv"
            | "odt"
            | "ods"
            | "odp"
    ) {
        kinds.push("doc");
    }
    if matches!(
        ext,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" | "tgz" | "iso"
    ) {
        kinds.push("archive");
    }
    if matches!(
        ext,
        "exe" | "lnk" | "url" | "msi" | "msp" | "bat" | "cmd" | "scr" | "com" | "cpl" | "appref-ms"
    ) {
        kinds.push("app");
    }
    kinds
}

/// 名称通配符匹配：`*` 任意多字符、`?` 单字符，不区分大小写，覆盖整个名称。
pub fn glob_match(pattern: &str, text: &str) -> bool {
    if pattern.is_empty() {
        return true;
    }
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn size_mb_matches(item: &DesktopItem, min_mb: Option<u64>, max_mb: Option<u64>) -> bool {
    let mb = item.size as f64 / (1024.0 * 1024.0);
    if let Some(min) = min_mb
        && mb < min as f64
    {
        return false;
    }
    if let Some(max) = max_mb
        && mb > max as f64
    {
        return false;
    }
    true
}

impl Rule {
    /// 判断规则自身条件是否匹配（不检查目标栅栏是否存在）。
    pub fn matches(&self, item: &DesktopItem) -> bool {
        if !self.ext.is_empty() {
            let ext = item.ext.to_ascii_lowercase();
            if !self
                .ext
                .iter()
                .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&ext))
            {
                return false;
            }
        }
        if !self.kinds.is_empty() {
            let kinds = item_kinds(item);
            let wanted: HashSet<String> =
                self.kinds.iter().map(|k| k.to_ascii_lowercase()).collect();
            if !kinds.iter().any(|k| wanted.contains(*k)) {
                return false;
            }
        }
        if !self.name_contains.trim().is_empty() {
            let needle = self.name_contains.to_lowercase();
            let name = item.name.to_lowercase();
            if !needle.split_whitespace().all(|w| name.contains(w)) {
                return false;
            }
        }
        if !self.name_glob.trim().is_empty() && !glob_match(self.name_glob.trim(), &item.name) {
            return false;
        }
        if !size_mb_matches(item, self.min_size_mb, self.max_size_mb) {
            return false;
        }
        if let Some(days) = self.modified_within_days {
            match item.age_days() {
                Some(age) if age <= days as f64 => {}
                _ => return false,
            }
        }
        true
    }
}

/// 应用规则：清理失效归属；仅给未归属项按规则顺序分配（手动放置优先）。
/// 返回发生变化的条目数；调用方据返回值决定是否保存配置。
pub fn apply_rules(config: &mut DesktopConfig, items: &[DesktopItem]) -> usize {
    let existing: HashSet<String> = items.iter().map(|i| i.key()).collect();
    let before = config.assignments.len();
    config.assignments.retain(|k, _| existing.contains(k));
    let mut changed = before.saturating_sub(config.assignments.len());

    let rules: Vec<Rule> = config.rules.iter().filter(|r| r.enabled).cloned().collect();
    if rules.is_empty() {
        return changed;
    }
    let targets: HashSet<u64> = config
        .fences
        .iter()
        .filter(|f| matches!(f.kind, FenceKind::Virtual))
        .map(|f| f.id)
        .collect();
    for item in items {
        let key = item.key();
        if config.assignments.contains_key(&key) {
            continue;
        }
        if let Some(rule) = rules
            .iter()
            .find(|r| targets.contains(&r.target_fence) && r.matches(item))
        {
            config.assignments.insert(key, rule.target_fence);
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::model::{DesktopConfig, Fence};
    use std::path::PathBuf;

    fn item(name: &str, is_dir: bool, size: u64) -> DesktopItem {
        let ext = if is_dir {
            String::new()
        } else {
            name.rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default()
        };
        DesktopItem {
            path: PathBuf::from(format!("C:\\Users\\demo\\Desktop\\{name}")),
            name: name.into(),
            is_dir,
            size,
            modified: None,
            ext,
        }
    }

    #[test]
    fn glob_match_basic_wildcards() {
        assert!(glob_match("", "anything"));
        assert!(glob_match("*.png", "Photo.PNG"));
        assert!(glob_match("report*", "Report-2026.docx"));
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "ac"));
        assert!(!glob_match("*.pdf", "notes.txt"));
        assert!(glob_match("*.*", "a.b"));
    }

    #[test]
    fn rule_matches_ext_kind_name_size() {
        let mut rule = Rule {
            ext: vec!["png".into(), ".JPG".into()],
            ..Default::default()
        };
        // 规则构造侧 normalize 会清理 ext；匹配本身保持大小写不敏感
        assert!(rule.matches(&item("a.png", false, 10)));
        assert!(rule.matches(&item("b.JPG", false, 10)));
        assert!(!rule.matches(&item("c.txt", false, 10)));
        rule.ext.clear();
        rule.kinds = vec!["folder".into()];
        assert!(rule.matches(&item("Docs", true, 0)));
        assert!(!rule.matches(&item("a.png", false, 10)));
        rule.kinds = vec!["image".into()];
        assert!(rule.matches(&item("a.png", false, 10)));
        rule.kinds.clear();
        rule.name_contains = "report 2026".into();
        assert!(rule.matches(&item("Report-2026 Final.docx", false, 10)));
        assert!(!rule.matches(&item("Report-2025 Final.docx", false, 10)));
        rule.name_contains.clear();
        rule.min_size_mb = Some(2);
        rule.max_size_mb = Some(4);
        assert!(!rule.matches(&item("small.bin", false, 1024)));
        assert!(rule.matches(&item("ok.bin", false, 3 * 1024 * 1024)));
        assert!(!rule.matches(&item("big.bin", false, 8 * 1024 * 1024)));
    }

    #[test]
    fn apply_rules_respects_manual_placement_and_order() {
        let mut cfg = DesktopConfig::default();
        let apps = cfg.add_fence(Fence {
            title: "程序".into(),
            ..Default::default()
        });
        let docs = cfg.add_fence(Fence {
            title: "文档".into(),
            ..Default::default()
        });
        cfg.add_rule(Rule {
            name: "先文档".into(),
            ext: vec!["txt".into()],
            target_fence: docs,
            ..Default::default()
        });
        cfg.add_rule(Rule {
            name: "后程序".into(),
            ext: vec!["exe".into(), "txt".into()],
            target_fence: apps,
            ..Default::default()
        });
        let items = vec![
            item("readme.txt", false, 100),
            item("app.exe", false, 100),
            item("manual.txt", false, 100),
        ];
        // 手动放置优先：manual.txt 已归属 apps，不被规则改写
        cfg.assignments.insert(items[2].key(), apps);
        let changed = apply_rules(&mut cfg, &items);
        assert_eq!(changed, 2);
        assert_eq!(cfg.assignments.get(&items[0].key()), Some(&docs));
        assert_eq!(cfg.assignments.get(&items[1].key()), Some(&apps));
        assert_eq!(cfg.assignments.get(&items[2].key()), Some(&apps));
        // 再次应用无变化
        assert_eq!(apply_rules(&mut cfg, &items), 0);
        // 失效归属被清理
        let fewer = vec![items[0].clone()];
        assert_eq!(apply_rules(&mut cfg, &fewer), 2);
        assert_eq!(cfg.assignments.len(), 1);
    }

    #[test]
    fn presets_produce_working_rules() {
        let images = PRESETS.iter().find(|p| p.key == "images").unwrap();
        let rule = preset_rule(images);
        assert!(rule.enabled);
        assert!(rule.matches(&item("x.webp", false, 5)));
        let folders = PRESETS.iter().find(|p| p.key == "folders").unwrap();
        assert!(preset_rule(folders).matches(&item("Dir", true, 0)));
    }
}
