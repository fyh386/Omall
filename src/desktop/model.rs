//! 桌面管理数据模型：栅栏、规则、智能查询、设置、桌面项与路径归属。
//! 对应 PecoFence `core::model`/`rules`/`smart` 的精简原生实现，全部可序列化到桌面配置。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

pub const CONFIG_VERSION: u32 = 1;
/// 桌面项路径归属键：Windows 路径大小写不敏感。
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// 扫描得到的桌面/文件夹条目（由 `files::list_dir` 映射，供规则与智能栅栏使用）。
#[derive(Clone, Debug, PartialEq)]
pub struct DesktopItem {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub ext: String,
}

impl DesktopItem {
    pub fn from_entry(entry: &crate::files::FileEntry) -> Self {
        Self {
            path: entry.path.clone(),
            name: entry.name.clone(),
            is_dir: entry.is_dir,
            size: entry.size,
            modified: entry.modified,
            ext: entry.ext.to_ascii_lowercase(),
        }
    }

    pub fn key(&self) -> String {
        path_key(&self.path)
    }

    pub fn age_days(&self) -> Option<f64> {
        let modified = self.modified?;
        let age = SystemTime::now()
            .duration_since(modified)
            .ok()?
            .as_secs_f64();
        Some(age / 86_400.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FenceKind {
    /// 虚拟栅栏：收纳桌面图标（只改归属，不移动文件）。
    #[default]
    Virtual,
    /// 文件夹门户：显示真实文件夹内容。
    Folder,
    /// 智能栅栏：保存的搜索实时结果。
    Smart,
    /// 桌面栅栏：显示未归入其他虚拟栅栏的桌面项。
    Desktop,
}

impl FenceKind {
    pub fn label(self) -> &'static str {
        match self {
            FenceKind::Virtual => "虚拟栅栏",
            FenceKind::Folder => "文件夹门户",
            FenceKind::Smart => "智能栅栏",
            FenceKind::Desktop => "桌面",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DesktopViewMode {
    Icons,
    #[default]
    List,
    Details,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FenceSort {
    #[default]
    Name,
    Modified,
    Size,
    Kind,
}

impl FenceSort {
    pub fn label(self) -> &'static str {
        match self {
            FenceSort::Name => "名称",
            FenceSort::Modified => "修改时间",
            FenceSort::Size => "大小",
            FenceSort::Kind => "类型",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmartQuery {
    /// 搜索根目录；空表示桌面文件夹。
    pub roots: Vec<String>,
    /// 扩展名（不含点，小写）。
    pub ext: Vec<String>,
    /// 名称包含（不区分大小写，支持空格分词全部匹配）。
    pub name_contains: String,
    pub min_size_mb: Option<u64>,
    pub max_size_mb: Option<u64>,
    /// 最近 N 天内修改。
    pub modified_within_days: Option<u32>,
    pub recursive: bool,
    pub include_files: bool,
    pub include_folders: bool,
}

impl Default for SmartQuery {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            ext: Vec::new(),
            name_contains: String::new(),
            min_size_mb: None,
            max_size_mb: None,
            modified_within_days: None,
            recursive: false,
            include_files: true,
            include_folders: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fence {
    pub id: u64,
    pub title: String,
    pub kind: FenceKind,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// 文件夹门户目标目录。
    pub folder: Option<String>,
    /// 智能栅栏查询条件。
    pub smart: Option<SmartQuery>,
    pub view: DesktopViewMode,
    /// 图标尺寸（px）。
    pub icon_size: u32,
    pub sort: FenceSort,
    pub ascending: bool,
    pub locked: bool,
    /// 收起：只显示标题栏。
    pub rolled: bool,
    /// 隐藏：不在桌面显示。
    pub visible: bool,
    /// 0.2 - 1.0。
    pub opacity: f32,
    /// 可选自定义底色 "#rrggbb"。
    pub color: Option<String>,
    pub monitor: Option<String>,
    /// 标签页栅栏分组 id（同组栅栏合并在一个窗口以标签页切换）。
    pub tab_group: Option<u64>,
}

impl Default for Fence {
    fn default() -> Self {
        Self {
            id: 0,
            title: "栅栏".into(),
            kind: FenceKind::Virtual,
            x: 80.0,
            y: 80.0,
            w: 340.0,
            h: 380.0,
            folder: None,
            smart: None,
            view: DesktopViewMode::List,
            icon_size: 48,
            sort: FenceSort::Name,
            ascending: true,
            locked: false,
            rolled: false,
            visible: true,
            opacity: 0.82,
            color: None,
            monitor: None,
            tab_group: None,
        }
    }
}

impl Fence {
    /// 标题栏高度（与桌面栅栏窗口保持一致）。
    pub const TITLE_HEIGHT: f32 = 32.0;

    pub fn effective_opacity(&self) -> f32 {
        self.opacity.clamp(0.2, 1.0)
    }

    pub fn effective_icon_size(&self) -> u32 {
        self.icon_size.clamp(24, 128)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    /// 扩展名（不含点，小写）；空表示不限。
    pub ext: Vec<String>,
    /// 类型过滤：folder / file / image / doc / archive / video / audio / code / app；空表示不限。
    pub kinds: Vec<String>,
    pub name_contains: String,
    /// 通配符（* 与 ?），对名称全匹配；空表示不限。
    pub name_glob: String,
    pub min_size_mb: Option<u64>,
    pub max_size_mb: Option<u64>,
    /// 最近 N 天内修改的项目才匹配。
    pub modified_within_days: Option<u32>,
    /// 目标栅栏 id。
    pub target_fence: u64,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            id: 0,
            name: "规则".into(),
            enabled: true,
            ext: Vec::new(),
            kinds: Vec::new(),
            name_contains: String::new(),
            name_glob: String::new(),
            min_size_mb: None,
            max_size_mb: None,
            modified_within_days: None,
            target_fence: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopSettings {
    /// 开启桌面管理时隐藏 Windows 桌面图标，由桌面栅栏接管显示。
    pub hide_windows_icons: bool,
    /// 自动把新出现的未归属桌面项交给规则归类。
    pub auto_apply_rules: bool,
    /// 在桌面上显示栅栏窗口。
    pub show_fence_windows: bool,
    /// 关闭桌面管理时恢复 Windows 桌面图标。
    pub restore_icons_on_exit: bool,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            hide_windows_icons: true,
            auto_apply_rules: true,
            show_fence_windows: true,
            restore_icons_on_exit: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopConfig {
    pub version: u32,
    pub settings: DesktopSettings,
    pub fences: Vec<Fence>,
    /// 自动整理规则（按顺序匹配，先命中先归属）。
    pub rules: Vec<Rule>,
    /// 桌面项路径（小写） -> 栅栏 id。
    pub assignments: BTreeMap<String, u64>,
    pub next_id: u64,
    /// 是否已写入过初始栅栏，避免用户删空后被再次填充。
    pub seeded: bool,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            settings: DesktopSettings::default(),
            fences: Vec::new(),
            rules: Vec::new(),
            assignments: BTreeMap::new(),
            next_id: 1,
            seeded: false,
        }
    }
}

impl DesktopConfig {
    pub fn next_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    pub fn fence(&self, id: u64) -> Option<&Fence> {
        self.fences.iter().find(|f| f.id == id)
    }

    pub fn fence_mut(&mut self, id: u64) -> Option<&mut Fence> {
        self.fences.iter_mut().find(|f| f.id == id)
    }

    /// 新建栅栏并分配 id。
    pub fn add_fence(&mut self, mut fence: Fence) -> u64 {
        if self.fences.iter().any(|f| f.id == fence.id) || fence.id == 0 {
            fence.id = self.next_id();
        } else {
            self.next_id = self.next_id.max(fence.id + 1);
        }
        let id = fence.id;
        self.fences.push(fence);
        id
    }

    /// 删除栅栏：同时移除归属到它的桌面项与指向它的规则。
    pub fn remove_fence(&mut self, id: u64) -> bool {
        let before = self.fences.len();
        self.fences.retain(|f| f.id != id);
        if self.fences.len() == before {
            return false;
        }
        self.assignments.retain(|_, target| *target != id);
        self.rules.retain(|r| r.target_fence != id);
        true
    }

    pub fn add_rule(&mut self, mut rule: Rule) -> u64 {
        if self.rules.iter().any(|r| r.id == rule.id) || rule.id == 0 {
            rule.id = self.next_id();
        } else {
            self.next_id = self.next_id.max(rule.id + 1);
        }
        let id = rule.id;
        self.rules.push(rule);
        id
    }

    pub fn remove_rule(&mut self, id: u64) -> bool {
        let before = self.rules.len();
        self.rules.retain(|r| r.id != id);
        self.rules.len() != before
    }

    /// 把两个栅栏（及各自已属标签组）合并为同一标签页组，组 id 取最小已有组 id 或两者较小 id。
    pub fn merge_tabs(&mut self, a: u64, b: u64) -> bool {
        if a == b || self.fence(a).is_none() || self.fence(b).is_none() {
            return false;
        }
        let ga = self.fence(a).and_then(|f| f.tab_group);
        let gb = self.fence(b).and_then(|f| f.tab_group);
        let group = match (ga, gb) {
            (Some(x), Some(y)) => x.min(y),
            (Some(x), None) => x,
            (None, Some(y)) => y,
            (None, None) => a.min(b),
        };
        let mut members: Vec<u64> = vec![a, b];
        for f in &self.fences {
            if f.tab_group == ga && ga.is_some()
                || f.tab_group == gb && gb.is_some()
                || f.tab_group == Some(group)
            {
                members.push(f.id);
            }
        }
        for f in &mut self.fences {
            if members.contains(&f.id) {
                f.tab_group = Some(group);
            }
        }
        true
    }

    /// 把栅栏从标签页组拆出；组内只剩一个成员时自动解散该组。
    pub fn detach_tab(&mut self, id: u64) -> bool {
        let Some(g) = self.fence_mut(id).and_then(|f| f.tab_group.take()) else {
            return false;
        };
        let remaining: Vec<u64> = self
            .fences
            .iter()
            .filter(|f| f.tab_group == Some(g))
            .map(|f| f.id)
            .collect();
        if remaining.len() < 2 {
            for f in &mut self.fences {
                if f.tab_group == Some(g) {
                    f.tab_group = None;
                }
            }
        }
        true
    }

    /// 同一标签组内把 `dragged` 拖到 `target` 位置（插入到 target 之前）。
    pub fn move_tab_to(&mut self, dragged: u64, target: u64) -> bool {
        if dragged == target {
            return false;
        }
        let (Some(gd), Some(gt)) = (
            self.fence(dragged).and_then(|f| f.tab_group),
            self.fence(target).and_then(|f| f.tab_group),
        ) else {
            return false;
        };
        if gd != gt {
            return false;
        }
        let Some(di) = self.fences.iter().position(|f| f.id == dragged) else {
            return false;
        };
        let Some(ti) = self.fences.iter().position(|f| f.id == target) else {
            return false;
        };
        if di == ti {
            return false;
        }
        let fence = self.fences.remove(di);
        let insert_at = self
            .fences
            .iter()
            .position(|f| f.id == target)
            .unwrap_or(self.fences.len());
        self.fences.insert(insert_at, fence);
        true
    }

    /// 首次启用时生成默认栅栏与预设规则（对应 PecoFence 首次运行的四类栅栏）。
    pub fn seed_defaults(&mut self, area: Rect) {
        if self.seeded {
            return;
        }
        self.seeded = true;
        if !self.fences.is_empty() {
            return;
        }
        let gap = 20.0;
        let fw = ((area.w - gap * 3.0) / 2.0).clamp(280.0, 460.0);
        let fh = ((area.h - gap * 3.0) / 2.0).clamp(240.0, 460.0);
        let mut make = |title: &str, kind: FenceKind, col: usize, row: usize| {
            let mut f = Fence {
                title: title.into(),
                kind,
                x: area.x + gap + col as f32 * (fw + gap),
                y: area.y + gap + row as f32 * (fh + gap),
                w: fw,
                h: fh,
                ..Default::default()
            };
            f.id = self.next_id();
            f
        };
        let desktop = make("桌面", FenceKind::Desktop, 0, 0);
        let programs = make("程序", FenceKind::Virtual, 1, 0);
        let folders = make("文件夹", FenceKind::Virtual, 0, 1);
        let docs = make("文档", FenceKind::Virtual, 1, 1);
        let programs_id = programs.id;
        let folders_id = folders.id;
        let docs_id = docs.id;
        self.fences = vec![desktop, programs, folders, docs];
        let rule_programs = self.next_id();
        let rule_folders = self.next_id();
        let rule_docs = self.next_id();
        self.rules.push(Rule {
            id: rule_programs,
            name: "程序".into(),
            enabled: true,
            ext: vec![
                "exe".into(),
                "lnk".into(),
                "url".into(),
                "msi".into(),
                "bat".into(),
                "cmd".into(),
            ],
            target_fence: programs_id,
            ..Default::default()
        });
        self.rules.push(Rule {
            id: rule_folders,
            name: "文件夹".into(),
            enabled: true,
            kinds: vec!["folder".into()],
            target_fence: folders_id,
            ..Default::default()
        });
        self.rules.push(Rule {
            id: rule_docs,
            name: "文档".into(),
            enabled: true,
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
                "rtf".into(),
            ],
            target_fence: docs_id,
            ..Default::default()
        });
    }

    /// 清理无效引用并夹取数值范围。
    pub fn normalize(&mut self) {
        self.version = self.version.max(CONFIG_VERSION);
        let mut max_id = self.next_id.saturating_sub(1);
        for f in &mut self.fences {
            if f.id == 0 {
                f.id = max_id + 1;
            }
            max_id = max_id.max(f.id);
            f.opacity = f.effective_opacity();
            f.icon_size = f.effective_icon_size();
            f.w = f.w.clamp(200.0, 4000.0);
            f.h = f.h.clamp(Fence::TITLE_HEIGHT * 2.0, 3000.0);
        }
        // 修正重复栅栏 id
        let mut seen = std::collections::HashSet::new();
        for i in 0..self.fences.len() {
            if !seen.insert(self.fences[i].id) {
                max_id += 1;
                self.fences[i].id = max_id;
            }
        }
        // 少于两个成员的标签组自动解散
        let mut group_counts = std::collections::HashMap::new();
        for f in &self.fences {
            if let Some(g) = f.tab_group {
                *group_counts.entry(g).or_insert(0usize) += 1;
            }
        }
        for f in &mut self.fences {
            if let Some(g) = f.tab_group
                && group_counts.get(&g).copied().unwrap_or(0) < 2
            {
                f.tab_group = None;
            }
        }
        let fence_ids: std::collections::HashSet<u64> = self.fences.iter().map(|f| f.id).collect();
        for r in &mut self.rules {
            if r.id == 0 {
                max_id += 1;
                r.id = max_id;
            } else {
                max_id = max_id.max(r.id);
            }
            for e in &mut r.ext {
                *e = e.trim().trim_start_matches('.').to_ascii_lowercase();
            }
            r.ext.retain(|e| !e.is_empty());
            r.kinds.retain(|k| !k.trim().is_empty());
        }
        let mut rule_seen = std::collections::HashSet::new();
        for r in &mut self.rules {
            if !rule_seen.insert(r.id) {
                max_id += 1;
                r.id = max_id;
            }
        }
        self.rules
            .retain(|r| r.target_fence == 0 || fence_ids.contains(&r.target_fence));
        self.assignments
            .retain(|_, target| fence_ids.contains(target));
        self.next_id = max_id + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_and_detach_tabs() {
        let mut cfg = DesktopConfig::default();
        let a = cfg.add_fence(Fence {
            title: "A".into(),
            ..Default::default()
        });
        let b = cfg.add_fence(Fence {
            title: "B".into(),
            ..Default::default()
        });
        let c = cfg.add_fence(Fence {
            title: "C".into(),
            ..Default::default()
        });
        assert!(cfg.merge_tabs(a, b));
        let g = a.min(b);
        assert_eq!(cfg.fence(a).unwrap().tab_group, Some(g));
        assert_eq!(cfg.fence(b).unwrap().tab_group, Some(g));
        assert!(cfg.merge_tabs(b, c));
        assert_eq!(cfg.fence(c).unwrap().tab_group, Some(g));
        assert!(cfg.detach_tab(b));
        assert!(cfg.fence(b).unwrap().tab_group.is_none());
        assert!(cfg.detach_tab(c));
        cfg.normalize();
        assert_eq!(cfg.fence(a).unwrap().tab_group, None);
        assert!(!cfg.merge_tabs(a, 9999));
        assert!(!cfg.merge_tabs(a, a));
    }

    #[test]
    fn reorder_tabs_in_group() {
        let mut cfg = DesktopConfig::default();
        let a = cfg.add_fence(Fence {
            title: "A".into(),
            ..Default::default()
        });
        let b = cfg.add_fence(Fence {
            title: "B".into(),
            ..Default::default()
        });
        let c = cfg.add_fence(Fence {
            title: "C".into(),
            ..Default::default()
        });
        assert!(cfg.merge_tabs(a, b));
        assert!(cfg.merge_tabs(b, c));
        assert!(cfg.move_tab_to(c, a));
        let order: Vec<u64> = cfg.fences.iter().map(|f| f.id).collect();
        assert_eq!(order, vec![c, a, b]);
        assert!(!cfg.move_tab_to(c, 9999));
    }
}
