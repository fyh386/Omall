//! 智能栅栏查询：把保存的搜索条件应用到桌面项或根目录扫描结果。

use std::path::Path;

use super::model::{DesktopItem, SmartQuery};

/// 内置智能栅栏模板（对应 PecoFence 的模板列表）。
#[derive(Clone, Copy, Debug)]
pub struct SmartTemplate {
    pub key: &'static str,
    pub name: &'static str,
}

pub const TEMPLATES: &[SmartTemplate] = &[
    SmartTemplate {
        key: "recent7",
        name: "最近 7 天修改",
    },
    SmartTemplate {
        key: "images",
        name: "图片",
    },
    SmartTemplate {
        key: "documents",
        name: "文档",
    },
    SmartTemplate {
        key: "archives",
        name: "压缩包",
    },
    SmartTemplate {
        key: "big100",
        name: "大于 100 MB 的文件",
    },
];

pub fn template_query(key: &str) -> SmartQuery {
    match key {
        "recent7" => SmartQuery {
            modified_within_days: Some(7),
            ..Default::default()
        },
        "images" => SmartQuery {
            ext: vec![
                "png".into(),
                "jpg".into(),
                "jpeg".into(),
                "gif".into(),
                "webp".into(),
                "bmp".into(),
                "heic".into(),
            ],
            ..Default::default()
        },
        "documents" => SmartQuery {
            ext: vec![
                "doc".into(),
                "docx".into(),
                "xls".into(),
                "xlsx".into(),
                "ppt".into(),
                "pptx".into(),
                "pdf".into(),
                "txt".into(),
                "md".into(),
            ],
            ..Default::default()
        },
        "archives" => SmartQuery {
            ext: vec![
                "zip".into(),
                "7z".into(),
                "rar".into(),
                "tar".into(),
                "gz".into(),
                "xz".into(),
                "zst".into(),
            ],
            ..Default::default()
        },
        "big100" => SmartQuery {
            min_size_mb: Some(100),
            ..Default::default()
        },
        _ => SmartQuery::default(),
    }
}

impl SmartQuery {
    pub fn matches(&self, item: &DesktopItem) -> bool {
        if item.is_dir {
            if !self.include_folders {
                return false;
            }
        } else if !self.include_files {
            return false;
        }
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
        if !self.name_contains.trim().is_empty() {
            let name = item.name.to_lowercase();
            if !self
                .name_contains
                .to_lowercase()
                .split_whitespace()
                .all(|w| name.contains(w))
            {
                return false;
            }
        }
        let mb = item.size as f64 / (1024.0 * 1024.0);
        if let Some(min) = self.min_size_mb
            && mb < min as f64
        {
            return false;
        }
        if let Some(max) = self.max_size_mb
            && mb > max as f64
        {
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

    /// 汇总条件是否为空（空查询不返回任何项，避免智能栅栏意外列出全盘）。
    pub fn is_empty(&self) -> bool {
        self.ext.is_empty()
            && self.name_contains.trim().is_empty()
            && self.min_size_mb.is_none()
            && self.max_size_mb.is_none()
            && self.modified_within_days.is_none()
    }

    /// 对已有条目集合执行查询（供桌面项检索与测试使用）。
    pub fn filter(&self, items: &[DesktopItem]) -> Vec<DesktopItem> {
        if self.is_empty() {
            return Vec::new();
        }
        items.iter().filter(|i| self.matches(i)).cloned().collect()
    }
}

/// 扫描智能栅栏的结果集：根目录为空时使用桌面目录；
/// `recursive=false` 只扫一层；有上限保护避免误扫超大目录。
pub fn collect(query: &SmartQuery, desktop_dir: &Path, limit: usize) -> Vec<DesktopItem> {
    if query.is_empty() {
        return Vec::new();
    }
    let roots: Vec<std::path::PathBuf> = if query.roots.is_empty() {
        vec![desktop_dir.to_path_buf()]
    } else {
        query
            .roots
            .iter()
            .map(|r| std::path::PathBuf::from(r.trim()))
            .filter(|p| p.is_dir())
            .collect()
    };
    let mut out = Vec::new();
    for root in roots {
        collect_dir(&root, query, limit, 0, &mut out);
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn collect_dir(
    dir: &Path,
    query: &SmartQuery,
    limit: usize,
    depth: usize,
    out: &mut Vec<DesktopItem>,
) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        if out.len() >= limit {
            return;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let meta = entry.metadata().ok();
        let name = entry.file_name().to_string_lossy().to_string();
        let is_dir = file_type.is_dir();
        let ext = if is_dir {
            String::new()
        } else {
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
        };
        let item = DesktopItem {
            path: path.clone(),
            name,
            is_dir,
            size: if is_dir {
                0
            } else {
                meta.as_ref().map(|m| m.len()).unwrap_or(0)
            },
            modified: meta.as_ref().and_then(|m| m.modified().ok()),
            ext,
        };
        if query.matches(&item) {
            out.push(item);
        }
        if is_dir && query.recursive && depth < 8 {
            collect_dir(&path, query, limit, depth + 1, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    fn item(name: &str, is_dir: bool, size: u64, age_days: u64) -> DesktopItem {
        let ext = if is_dir {
            String::new()
        } else {
            name.rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default()
        };
        DesktopItem {
            path: PathBuf::from(format!("C:\\demo\\{name}")),
            name: name.into(),
            is_dir,
            size,
            modified: Some(SystemTime::now() - Duration::from_secs(age_days * 86_400)),
            ext,
        }
    }

    #[test]
    fn empty_query_returns_nothing() {
        let items = vec![item("a.png", false, 10, 0)];
        assert!(SmartQuery::default().filter(&items).is_empty());
    }

    #[test]
    fn query_filters_ext_size_age_and_name() {
        let items = vec![
            item("photo.png", false, 1024, 1),
            item("old.png", false, 1024, 30),
            item("big.pdf", false, 200 * 1024 * 1024, 2),
            item("docs", true, 0, 0),
        ];
        let recent_imgs = SmartQuery {
            ext: vec!["png".into()],
            modified_within_days: Some(7),
            ..Default::default()
        };
        let hit = recent_imgs.filter(&items);
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].name, "photo.png");

        let big = template_query("big100").filter(&items);
        assert_eq!(big.len(), 1);
        assert_eq!(big[0].name, "big.pdf");

        let named = SmartQuery {
            name_contains: "BIG".into(),
            ..Default::default()
        };
        assert_eq!(named.filter(&items).len(), 1);

        let folders = SmartQuery {
            include_files: false,
            include_folders: true,
            name_contains: "doc".into(),
            ..Default::default()
        };
        assert_eq!(folders.filter(&items).len(), 1);
    }

    #[test]
    fn collect_scans_desktop_and_optional_subfolders() {
        let base = std::env::temp_dir().join(format!("omall_desktop_smart_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("sub")).unwrap();
        let mut f = std::fs::File::create(base.join("a.txt")).unwrap();
        f.write_all(b"hello").unwrap();
        let mut f = std::fs::File::create(base.join("sub\\b.txt")).unwrap();
        f.write_all(b"world").unwrap();

        let shallow = SmartQuery {
            ext: vec!["txt".into()],
            ..Default::default()
        };
        let hits = collect(&shallow, &base, 100);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "a.txt");

        let deep = SmartQuery {
            ext: vec!["txt".into()],
            recursive: true,
            ..Default::default()
        };
        assert_eq!(collect(&deep, &base, 100).len(), 2);
        assert_eq!(collect(&deep, &base, 1).len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }
}
