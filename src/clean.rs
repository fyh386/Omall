//! 磁盘清理后端：可删除目录规则（v2）、磁盘扫描快照（空间图）、清理建议分析与清理执行。
//!
//! 界面层在 `views/clean.rs`，AI 工具在 `ai_tools.rs`（`clean.*`）。

pub mod analyze;
pub mod cleanup;
pub mod rules;
pub mod scan;
pub mod treemap;

pub use analyze::{CleanItem, analyze_all};
pub use cleanup::{CleanMode, CleanOutcome, build_plan, run_plan};
pub use rules::{Confidence, Disposal};
pub use scan::{FileClass, ScanEvent, ScanProgress, ScanSnapshot};

use std::fs;

/// NTFS 重解析点（junction / 挂载点等）：扫描、统计与删除一律跳过，避免越界或循环。
pub(crate) fn is_reparse(meta: &fs::Metadata) -> bool {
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

/// 清理与扫描共用的受保护根目录判断（只用于防御性复核）。
pub(crate) fn looks_like_drive_root(path: &std::path::Path) -> bool {
    let s = path.to_string_lossy();
    let bytes = s.as_bytes();
    (bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || (bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_config_parses_with_safe_roots() {
        let set = rules::load_for_test();
        assert!(!set.rules.is_empty());
        assert!(set.rules.iter().all(|r| !r.matcher.roots.is_empty()));
        for r in &set.rules {
            assert!(
                r.id.len() >= 3 && r.id.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "规则的 id 不合法：{}",
                r.id
            );
            for raw in &r.matcher.roots {
                let lower = raw.to_ascii_lowercase();
                assert!(!lower.contains("windows\\temp"), "{}: {raw}", r.id);
                assert!(!lower.contains("system32"), "{}: {raw}", r.id);
                assert!(!lower.contains("program files"), "{}: {raw}", r.id);
                assert!(!lower.contains("%windir%"), "{}: {raw}", r.id);
            }
        }
        // 规则 id 唯一
        let mut ids = std::collections::HashSet::new();
        for r in &set.rules {
            assert!(ids.insert(r.id.clone()), "重复规则 id：{}", r.id);
        }
    }
}
