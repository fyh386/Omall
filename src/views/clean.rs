//! 磁盘清理视图：选盘 → 空间图（嵌套树图）→ 清理建议（按置信度排序）→ 确认清理；
//! 附规则抽屉（可热重载 / 启停）与 AI 接口面板。状态与后台线程通信见 `CleanState`。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use gpui_kit::prelude::*;
use gpui_kit::*;

use serde_json::{Value, json};

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::clean::rules::{self, RuleSet};
use crate::clean::treemap::{self, Tile};
use crate::clean::{
    self, CleanItem, CleanMode, CleanOutcome, Confidence, FileClass, ScanEvent, ScanProgress,
    ScanSnapshot,
};
use crate::large_text;
use crate::prefs::Prefs;
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CleanView {
    Pick,
    Map,
    Analysis,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RulesTab {
    Rules,
    Ai,
}

#[derive(Clone)]
struct DriveRow {
    letter: char,
    label: String,
    kind_label: String,
    total: u64,
    free: u64,
    used: u64,
    selectable: bool,
}

#[derive(Clone, Copy)]
struct NodeMenu {
    node: u32,
    x: f32,
    y: f32,
}

/// 双击空间图文件夹时按需「深入扫描」该目录的后台任务（对齐 SpaceKnife 的下钻行为）：
/// 初始扫描受深度/节点预算限制，未保存子节点的文件夹在双击时重新向下扫描并并入快照。
struct DeepScan {
    node: u32,
    path: PathBuf,
    rx: Receiver<ScanEvent>,
    cancel: Arc<AtomicBool>,
    progress: ScanProgress,
}

pub struct CleanState {
    pub file_name: String,
    view: CleanView,
    drives: Vec<DriveRow>,
    selected_drives: Vec<char>,
    rules: Arc<RuleSet>,
    // 扫描与空间图
    pub scanning: bool,
    scan_progress: ScanProgress,
    snapshot: Option<Arc<ScanSnapshot>>,
    focus: Option<u32>,
    depth: u8,
    show_free: bool,
    selected_node: Option<u32>,
    menu: Option<NodeMenu>,
    deep_scan: Option<DeepScan>,
    /// 已经深入扫描过但仍没有子文件夹的节点（避免重复扫描）。
    rescanned: HashSet<u32>,
    // 分析
    pub analyzing: bool,
    pub items: Vec<CleanItem>,
    pub selected_items: HashSet<String>,
    expanded: HashSet<String>,
    an_filter: Option<Confidence>,
    // 清理
    pub cleaning: bool,
    confirm: Option<CleanMode>,
    cleaning_ids: Vec<String>,
    // 抽屉
    rules_open: bool,
    rules_tab: RulesTab,
    pub notice: Option<String>,
    // 线程通道
    scan_rx: Option<Receiver<ScanEvent>>,
    analyze_rx: Option<Receiver<Vec<CleanItem>>>,
    clean_rx: Option<Receiver<CleanOutcome>>,
    op_cancel: Arc<AtomicBool>,
}

impl CleanState {
    pub fn new() -> Self {
        let rules = rules::load();
        let (drives, selected_drives) = enumerate_drives();
        Self {
            file_name: "磁盘清理".into(),
            view: CleanView::Pick,
            drives,
            selected_drives,
            rules,
            scanning: false,
            scan_progress: ScanProgress::default(),
            snapshot: None,
            focus: None,
            depth: 4,
            show_free: true,
            selected_node: None,
            menu: None,
            deep_scan: None,
            rescanned: HashSet::new(),
            analyzing: false,
            items: Vec::new(),
            selected_items: HashSet::new(),
            expanded: HashSet::new(),
            an_filter: None,
            cleaning: false,
            confirm: None,
            cleaning_ids: Vec::new(),
            rules_open: false,
            rules_tab: RulesTab::Rules,
            notice: None,
            scan_rx: None,
            analyze_rx: None,
            clean_rx: None,
            op_cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_active(&self) -> bool {
        self.scanning || self.analyzing || self.cleaning || self.deep_scan.is_some()
    }

    /// 打开标签时调用：只刷新磁盘列表，不自动扫描（由用户先选盘）。
    pub fn ensure_started(&mut self) {
        if self.drives.is_empty() {
            let (drives, selected) = enumerate_drives();
            self.drives = drives;
            if self.selected_drives.is_empty() {
                self.selected_drives = selected;
            }
        }
    }

    fn refresh_drives(&mut self) {
        let (drives, selected) = enumerate_drives();
        self.drives = drives;
        // 保留仍然存在的选择；首次则用默认选择
        self.selected_drives.retain(|l| {
            self.drives
                .iter()
                .any(|d| d.letter == *l && d.selectable)
        });
        if self.selected_drives.is_empty() {
            self.selected_drives = selected;
        }
    }

    fn toggle_drive(&mut self, letter: char) {
        if let Some(pos) = self.selected_drives.iter().position(|l| *l == letter) {
            self.selected_drives.remove(pos);
        } else if self
            .drives
            .iter()
            .any(|d| d.letter == letter && d.selectable)
        {
            self.selected_drives.push(letter);
        }
        self.notice = None;
    }

    fn goto_pick(&mut self) {
        if self.scanning {
            self.op_cancel.store(true, Ordering::Relaxed);
            self.scanning = false;
            self.scan_rx = None;
        }
        self.cancel_deep_scan();
        self.view = CleanView::Pick;
        self.focus = None;
        self.selected_node = None;
        self.menu = None;
        self.notice = None;
        self.refresh_drives();
    }

    fn goto_map(&mut self) {
        if self.snapshot.is_some() {
            self.view = CleanView::Map;
        } else {
            self.view = CleanView::Pick;
            self.refresh_drives();
        }
        self.notice = None;
    }

    /// 开始扫描所选磁盘（命令面板 / 选盘页按钮）。
    pub fn start_scan(&mut self) {
        if self.scanning || self.cleaning {
            return;
        }
        self.rules = rules::load();
        if self.selected_drives.is_empty() {
            self.notice = Some(crate::i18n::t("请先选择要扫描的磁盘").to_string());
            self.view = CleanView::Pick;
            return;
        }
        if self.analyzing {
            self.op_cancel.store(true, Ordering::Relaxed);
            self.analyzing = false;
            self.analyze_rx = None;
        }
        self.cancel_deep_scan();
        self.rescanned.clear();
        let letters = self.selected_drives.clone();
        self.view = CleanView::Map;
        self.scanning = true;
        self.scan_progress = ScanProgress::default();
        self.snapshot = None;
        self.focus = None;
        self.selected_node = None;
        self.menu = None;
        self.items.clear();
        self.selected_items.clear();
        self.expanded.clear();
        self.confirm = None;
        self.notice = None;
        self.op_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.op_cancel = cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.scan_rx = Some(rx);
        clean::scan::spawn_scan(letters, tx, cancel);
    }

    fn start_analyze(&mut self) {
        if self.analyzing || self.cleaning {
            return;
        }
        if self.scanning {
            self.notice = Some(crate::i18n::t("扫描尚未完成，请稍候").to_string());
            return;
        }
        self.rules = rules::load();
        self.view = CleanView::Analysis;
        self.analyzing = true;
        self.an_filter = None;
        self.confirm = None;
        self.menu = None;
        self.notice = None;
        self.op_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.op_cancel = cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.analyze_rx = Some(rx);
        let set = self.rules.clone();
        let _ = std::thread::Builder::new()
            .name("omall-clean-analyze".into())
            .spawn(move || {
                let items = clean::analyze_all(&set, &cancel);
                let _ = tx.send(items);
            });
    }

    fn toggle_item(&mut self, id: &str) {
        if !self.selected_items.remove(id) {
            self.selected_items.insert(id.to_string());
        }
        self.confirm = None;
    }

    fn select_all(&mut self) {
        for item in &self.items {
            self.selected_items.insert(item.id.clone());
        }
        self.confirm = None;
    }

    fn select_none(&mut self) {
        self.selected_items.clear();
        self.confirm = None;
    }

    fn toggle_expanded(&mut self, id: &str) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_string());
        }
    }

    /// 「清理所选」（命令面板 / 底部操作条）：打开确认弹窗。
    pub fn request_clean(&mut self) {
        if self.scanning || self.analyzing || self.cleaning {
            return;
        }
        if self.selected_items.is_empty() {
            self.notice = Some(crate::i18n::t("请先勾选要清理的项目").to_string());
            return;
        }
        if self.view != CleanView::Analysis {
            self.view = CleanView::Analysis;
        }
        self.confirm = Some(CleanMode::Auto);
        self.notice = None;
    }

    fn set_confirm_mode(&mut self, mode: CleanMode) {
        if self.confirm.is_some() && !self.cleaning {
            self.confirm = Some(mode);
        }
    }

    fn cancel_confirm(&mut self) {
        if !self.cleaning {
            self.confirm = None;
        }
    }

    fn confirm_clean(&mut self) {
        if self.cleaning {
            return;
        }
        let Some(mode) = self.confirm else {
            return;
        };
        let selected: Vec<&CleanItem> = self
            .items
            .iter()
            .filter(|it| self.selected_items.contains(&it.id))
            .collect();
        if selected.is_empty() {
            self.confirm = None;
            self.notice = Some(crate::i18n::t("所选项目已不存在，请重新分析").to_string());
            return;
        }
        let plan = clean::build_plan(&selected, mode);
        if plan.is_empty() {
            self.confirm = None;
            self.notice = Some(crate::i18n::t("所选项目没有可清理的目标").to_string());
            return;
        }
        self.cleaning = true;
        self.cleaning_ids = plan.item_ids.clone();
        self.notice = None;
        self.op_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.op_cancel = cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.clean_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-clean-run".into())
            .spawn(move || {
                let outcome = clean::run_plan(&plan, &cancel);
                let _ = tx.send(outcome);
            });
    }

    fn select_node(&mut self, node: u32) {
        self.selected_node = Some(node);
        self.menu = None;
    }

    fn zoom_into(&mut self, node: u32) {
        if let Some(snap) = &self.snapshot
            && let Some(n) = snap.node(node)
            && !n.children.is_empty()
        {
            self.focus = Some(node);
            self.selected_node = Some(node);
            self.menu = None;
        }
    }

    fn cancel_deep_scan(&mut self) {
        if let Some(ds) = self.deep_scan.take() {
            ds.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// 双击文件夹：有已保存的子节点就直接进入；没有（受初始扫描深度 / 节点预算限制）则
    /// 在后台重新向下扫描该目录，完成后并入空间图并进入。
    fn activate_node(&mut self, node: u32) {
        let Some(snap) = self.snapshot.clone() else {
            return;
        };
        let Some(n) = snap.node(node) else {
            return;
        };
        if n.kind == FileClass::Free {
            return;
        }
        if !n.children.is_empty() {
            self.zoom_into(node);
            return;
        }
        if self.rescanned.contains(&node) {
            self.notice = Some(crate::i18n::tf(
                "「{name}」下没有子文件夹（只包含文件）",
                &[("name", &n.name)],
            ));
            return;
        }
        if let Some(ds) = &self.deep_scan
            && ds.node == node
        {
            return;
        }
        self.start_deep_scan(node);
    }

    fn start_deep_scan(&mut self, node: u32) {
        let Some(snap) = self.snapshot.clone() else {
            return;
        };
        let Some(n) = snap.node(node) else {
            return;
        };
        if n.kind == FileClass::Free || n.path.as_os_str().is_empty() {
            return;
        }
        self.cancel_deep_scan();
        let path = n.path.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        self.deep_scan = Some(DeepScan {
            node,
            path: path.clone(),
            rx,
            cancel: cancel.clone(),
            progress: ScanProgress::default(),
        });
        self.menu = None;
        self.notice = None;
        clean::scan::spawn_deep_scan(path, tx, cancel);
    }

    fn focus_parent(&mut self) {
        let Some(focus) = self.focus else {
            return;
        };
        if let Some(snap) = &self.snapshot
            && let Some(n) = snap.node(focus)
        {
            self.focus = if n.parent == u32::MAX {
                None
            } else {
                Some(n.parent)
            };
            self.selected_node = Some(focus);
        }
    }

    fn focus_root(&mut self) {
        self.focus = None;
        self.selected_node = None;
        self.menu = None;
    }

    fn set_focus(&mut self, focus: Option<u32>) {
        self.focus = focus;
        self.selected_node = None;
        self.menu = None;
    }

    fn crumb_chain(&self) -> Vec<u32> {
        let mut chain = Vec::new();
        let Some(snap) = &self.snapshot else {
            return chain;
        };
        let mut cur = self.focus;
        while let Some(id) = cur {
            chain.push(id);
            let Some(node) = snap.node(id) else {
                break;
            };
            cur = if node.parent == u32::MAX {
                None
            } else {
                Some(node.parent)
            };
        }
        chain.reverse();
        chain
    }

    fn toggle_rules(&mut self, open: bool, tab: RulesTab) {
        self.rules_open = open;
        self.rules_tab = tab;
    }

    fn reload_rules(&mut self) {
        self.rules = rules::reload();
        let set = &self.rules;
        self.notice = Some(crate::i18n::tf(
            "规则已重新加载：{v} · {n} 条（{w}）",
            &[
                ("v", &set.version),
                ("n", &set.rules.len().to_string()),
                (
                    "w",
                    &if set.warnings.is_empty() {
                        crate::i18n::t("无警告").to_string()
                    } else {
                        set.warnings.join("；")
                    },
                ),
            ],
        ));
    }

    fn toggle_rule(&mut self, id: &str) {
        let enabled = self
            .rules
            .rules
            .iter()
            .find(|r| r.id == id)
            .map(|r| !r.enabled())
            .unwrap_or(true);
        match rules::set_enabled(id, enabled) {
            Ok(set) => {
                let name = set
                    .rules
                    .iter()
                    .find(|r| r.id == id)
                    .map(|r| r.name.clone())
                    .unwrap_or_else(|| id.to_string());
                self.rules = set;
                self.notice = Some(if enabled {
                    crate::i18n::tf("已启用规则「{name}」，重新分析后生效", &[("name", &name)])
                } else {
                    crate::i18n::tf("已停用规则「{name}」，重新分析后生效", &[("name", &name)])
                });
            }
            Err(e) => self.notice = Some(e),
        }
    }

    /// 取消当前操作并清理进行中的状态（关闭功能标签时调用）。
    pub fn cancel(&mut self) {
        self.op_cancel.store(true, Ordering::Relaxed);
        self.scanning = false;
        self.analyzing = false;
        self.cleaning = false;
        self.scan_rx = None;
        self.analyze_rx = None;
        self.clean_rx = None;
        self.confirm = None;
        self.rules_open = false;
        self.notice = None;
        self.cancel_deep_scan();
        self.rescanned.clear();
        self.snapshot = None;
        self.items.clear();
        self.selected_items.clear();
        self.expanded.clear();
        self.focus = None;
        self.selected_node = None;
        self.menu = None;
        self.cleaning_ids.clear();
        self.view = CleanView::Pick;
        self.refresh_drives();
    }

    /// 轮询后台线程事件；返回是否需要重绘。
    pub fn poll(&mut self) -> bool {
        let mut changed = false;

        // ---- 扫描 ----
        let mut scan_events: Vec<ScanEvent> = Vec::new();
        let mut scan_closed = false;
        if let Some(rx) = &self.scan_rx {
            loop {
                match rx.try_recv() {
                    Ok(ev) => scan_events.push(ev),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        scan_closed = true;
                        break;
                    }
                }
            }
        }
        for ev in scan_events {
            match ev {
                ScanEvent::Progress(p) => {
                    self.scan_progress = p;
                    changed = true;
                }
                ScanEvent::Done(snap) => {
                    let secs = snap.elapsed_ms as f64 / 1000.0;
                    let msg = crate::i18n::tf(
                        "扫描完成：{items} 项 · {sec:.1} 秒",
                        &[
                            ("items", &snap.items.to_string()),
                            ("sec", &format!("{secs:.1}")),
                        ],
                    );
                    self.cancel_deep_scan();
                    self.rescanned.clear();
                    self.snapshot = Some(snap);
                    self.scanning = false;
                    self.scan_rx = None;
                    self.focus = None;
                    self.selected_node = None;
                    self.view = CleanView::Map;
                    self.notice = Some(msg);
                    changed = true;
                }
                ScanEvent::Failed(e) => {
                    self.scanning = false;
                    self.scan_rx = None;
                    self.notice = Some(e);
                    changed = true;
                }
            }
        }
        if scan_closed && self.scanning {
            self.scanning = false;
            self.scan_rx = None;
            self.notice = Some(crate::i18n::t("扫描线程意外退出").to_string());
            changed = true;
        }

        // ---- 深入扫描（双击文件夹按需下钻）----
        let mut deep_events: Vec<ScanEvent> = Vec::new();
        let mut deep_closed = false;
        if let Some(ds) = &self.deep_scan {
            loop {
                match ds.rx.try_recv() {
                    Ok(ev) => deep_events.push(ev),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        deep_closed = true;
                        break;
                    }
                }
            }
        }
        for ev in deep_events {
            match ev {
                ScanEvent::Progress(p) => {
                    if let Some(ds) = &mut self.deep_scan {
                        ds.progress = p;
                    }
                    changed = true;
                }
                ScanEvent::Done(local) => {
                    let Some(ds) = self.deep_scan.take() else {
                        continue;
                    };
                    let node = ds.node;
                    let name = self
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.node(node))
                        .map(|n| n.name.clone())
                        .unwrap_or_default();
                    let added = match self.snapshot.as_mut() {
                        Some(snap) => Arc::make_mut(snap).merge_subtree(node, &local),
                        None => 0,
                    };
                    self.rescanned.insert(node);
                    if self.view == CleanView::Map && added > 0 {
                        self.focus = Some(node);
                        self.selected_node = Some(node);
                    }
                    let secs = local.elapsed_ms as f64 / 1000.0;
                    self.notice = Some(if added > 0 {
                        crate::i18n::tf(
                            "已深入扫描「{name}」：{items} 项 · {sec:.1} 秒",
                            &[
                                ("name", &name),
                                ("items", &local.items.to_string()),
                                ("sec", &format!("{secs:.1}")),
                            ],
                        )
                    } else {
                        crate::i18n::tf(
                            "「{name}」下没有子文件夹（只包含文件）",
                            &[("name", &name)],
                        )
                    });
                    changed = true;
                }
                ScanEvent::Failed(e) => {
                    self.deep_scan = None;
                    self.notice = Some(e);
                    changed = true;
                }
            }
        }
        if deep_closed && self.deep_scan.is_some() {
            self.deep_scan = None;
            self.notice = Some(crate::i18n::t("深入扫描线程意外退出").to_string());
            changed = true;
        }

        // ---- 分析 ----
        let mut analyzed: Option<Vec<CleanItem>> = None;
        let mut analyze_closed = false;
        if let Some(rx) = &self.analyze_rx {
            match rx.try_recv() {
                Ok(items) => analyzed = Some(items),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => analyze_closed = true,
            }
        }
        if let Some(items) = analyzed {
            self.analyze_rx = None;
            self.analyzing = false;
            let default_ids: Vec<String> = items
                .iter()
                .filter(|i| i.default_selected)
                .map(|i| i.id.clone())
                .collect();
            self.selected_items = default_ids.into_iter().collect();
            self.expanded.clear();
            self.items = items;
            self.an_filter = None;
            self.notice = Some(crate::i18n::tf(
                "分析完成：{n} 项可清理",
                &[("n", &self.items.len().to_string())],
            ));
            changed = true;
        } else if analyze_closed && self.analyzing {
            self.analyze_rx = None;
            self.analyzing = false;
            self.notice = Some(crate::i18n::t("分析线程意外退出").to_string());
            changed = true;
        }

        // ---- 清理 ----
        let mut outcome: Option<CleanOutcome> = None;
        let mut clean_closed = false;
        if let Some(rx) = &self.clean_rx {
            match rx.try_recv() {
                Ok(o) => outcome = Some(o),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => clean_closed = true,
            }
        }
        if let Some(o) = outcome {
            self.clean_rx = None;
            self.cleaning = false;
            self.confirm = None;
            let removed = std::mem::take(&mut self.cleaning_ids);
            for id in &removed {
                self.items.retain(|it| &it.id != id);
                self.selected_items.remove(id);
                self.expanded.remove(id);
            }
            self.notice = Some(o.summary());
            changed = true;
            if o.failed > 0 {
                // 有失败项：后台重新分析，让剩余体积与条目回到真实状态
                self.start_analyze();
            }
        } else if clean_closed && self.cleaning {
            self.clean_rx = None;
            self.cleaning = false;
            self.confirm = None;
            self.notice = Some(crate::i18n::t("清理线程意外退出").to_string());
            changed = true;
        }
        changed
    }
}

fn enumerate_drives() -> (Vec<DriveRow>, Vec<char>) {
    let mut rows = Vec::new();
    let mut selected = Vec::new();
    for info in crate::files::list_drives_detailed() {
        let selectable = matches!(
            info.kind,
            crate::files::DriveKind::Local | crate::files::DriveKind::Removable
        ) && info.total > 0;
        let used = info.total.saturating_sub(info.free);
        let label = if info.label.trim().is_empty() {
            info.kind.label().to_string()
        } else {
            info.label.clone()
        };
        rows.push(DriveRow {
            letter: info.letter,
            label,
            kind_label: crate::i18n::s(info.kind.label()),
            total: info.total,
            free: info.free,
            used,
            selectable,
        });
        if selectable && info.kind == crate::files::DriveKind::Local {
            selected.push(info.letter);
        }
    }
    if selected.is_empty() {
        selected = rows
            .iter()
            .filter(|d| d.selectable)
            .map(|d| d.letter)
            .collect();
    }
    (rows, selected)
}

// ============================================================
// 配色与小组件
// ============================================================

#[derive(Clone, Copy)]
struct Ui {
    paper: Hsla,
    ink: Hsla,
    muted: Hsla,
    accent: Hsla,
    line: Hsla,
    card: Hsla,
    softer: Hsla,
    hover: Hsla,
    dark: bool,
}

impl Ui {
    fn from_colors(colors: &theme::ContentColors) -> Self {
        Self {
            paper: colors.paper,
            ink: colors.ink,
            muted: colors.muted,
            accent: colors.accent,
            line: colors.line,
            card: theme::panel_bg(),
            softer: colors.softer,
            hover: colors.soft,
            dark: colors.is_dark,
        }
    }
}

/// 置信度徽标（前景色, 背景色），浅/深色分别取达到对比度要求的取值。
fn level_colors(c: Confidence, dark: bool) -> (Hsla, Hsla) {
    match (c, dark) {
        (Confidence::Safe, false) => (theme::hex(0x166534), theme::hex(0xe8f5ee)),
        (Confidence::Safe, true) => (theme::hex(0x8fe0b4), theme::hex(0x153226)),
        (Confidence::Low, false) => (theme::hex(0x1d5fa8), theme::hex(0xe8f1fd)),
        (Confidence::Low, true) => (theme::hex(0x9cc4ff), theme::hex(0x142238)),
        (Confidence::Medium, false) => (theme::hex(0x8a5a00), theme::hex(0xfdf4e8)),
        (Confidence::Medium, true) => (theme::hex(0xf0c274), theme::hex(0x32240d)),
        (Confidence::High, false) => (theme::hex(0xb3261e), theme::hex(0xfdecea)),
        (Confidence::High, true) => (theme::hex(0xff9b93), theme::hex(0x3a1a18)),
    }
}

fn badge(c: Confidence, dark: bool) -> impl IntoElement {
    let (fg, bg) = level_colors(c, dark);
    div()
        .flex_shrink_0()
        .h(px(20.))
        .px(px(7.))
        .flex()
        .items_center()
        .rounded_full()
        .bg(bg)
        .text_size(theme::text_micro())
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(c.label())
}

fn tile_color(kind: FileClass, dark: bool) -> Hsla {
    match (kind, dark) {
        (FileClass::Prog, false) => theme::hex(0x9fd8cf),
        (FileClass::Prog, true) => theme::hex(0x1f5b54),
        (FileClass::Media, false) => theme::hex(0xa9c6f5),
        (FileClass::Media, true) => theme::hex(0x24447a),
        (FileClass::Doc, false) => theme::hex(0xf2d394),
        (FileClass::Doc, true) => theme::hex(0x6b5320),
        (FileClass::Archive, false) => theme::hex(0xd3c2f0),
        (FileClass::Archive, true) => theme::hex(0x442f6b),
        (FileClass::Cache, false) => theme::hex(0xb5e0bf),
        (FileClass::Cache, true) => theme::hex(0x245235),
        (FileClass::Other, false) => theme::hex(0xd5dce5),
        (FileClass::Other, true) => theme::hex(0x333d4a),
        (FileClass::Free, false) => theme::hex(0xeef2f6),
        (FileClass::Free, true) => theme::hex(0x1c232d),
    }
}

fn tile_ink(dark: bool) -> Hsla {
    if dark {
        theme::hex(0xe9eef5)
    } else {
        theme::hex(0x16212b)
    }
}

fn group_bg(dark: bool) -> Hsla {
    if dark {
        theme::hex(0x1a2029)
    } else {
        theme::hex(0xeef1f5)
    }
}

fn group_line(dark: bool) -> Hsla {
    if dark {
        theme::hex(0x2a3341)
    } else {
        theme::hex(0xd7dde6)
    }
}

fn group_ink(dark: bool) -> Hsla {
    if dark {
        theme::hex(0xaab6c6)
    } else {
        theme::hex(0x3c4654)
    }
}

fn leaf_border(dark: bool) -> Hsla {
    if dark {
        theme::hex(0x12161c).opacity(0.65)
    } else {
        theme::hex(0xffffff).opacity(0.72)
    }
}

fn pct(part: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (part as f64 / total as f64) as f32
    }
}

fn format_compact(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1}", bytes as f64 / 1073741824.0)
    } else if bytes >= 1024 * 1024 {
        format!("{:.0}", bytes as f64 / 1048576.0)
    } else {
        format!("{:.1}", bytes as f64 / 1024.0)
    }
}

// ============================================================
// 渲染：根 + 工具栏 + 状态栏
// ============================================================

impl Omall {
    pub fn render_clean(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let style = {
            let prefs = cx.global::<Prefs>();
            prefs.style_for("clean", self.manifests.clean.style())
        };
        let colors = theme::content_colors(&style);
        let ui = Ui::from_colors(&colors);

        let toolbar = self.clean_toolbar(ui, cx);
        let body = self.clean_body(ui, cx);
        let status = self.clean_statusbar(ui);

        let mut root = div()
            .id("clean-root")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(ui.line)
            .bg(ui.paper)
            .overflow_hidden()
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(body),
            )
            .child(status);

        if let Some(mode) = self.clean.confirm {
            root = root.child(self.clean_confirm_overlay(ui, mode, cx));
        }
        if self.clean.rules_open {
            root = root.child(self.clean_rules_overlay(ui, cx));
        }
        root.into_any_element()
    }

    fn clean_toolbar(&mut self, ui: Ui, cx: &mut Context<Self>) -> AnyElement {
        let view = self.clean.view;
        let mut left: Vec<AnyElement> = Vec::new();
        let mut right: Vec<AnyElement> = Vec::new();

        match view {
            CleanView::Pick => {
                left.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(assets::icon(Icon::Clean, 16., ui.ink))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui.ink)
                                .child(crate::i18n::t("磁盘清理")),
                        )
                        .into_any_element().into_any_element(),
                );
                left.push(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(ui.muted)
                        .child(crate::i18n::t("选择磁盘 · 空间图 · 清理建议"))
                        .into_any_element().into_any_element(),
                );
                right.push(
                    div()
                        .id("clean-open-ai-tools")
                        .h(px(28.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.hover))
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.muted)
                        .child(assets::icon(Icon::Ai, 13., ui.muted))
                        .child(crate::i18n::t("AI 接口"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.clean.toggle_rules(true, RulesTab::Ai);
                            cx.notify();
                        }))
                        .into_any_element().into_any_element(),
                );
                right.push(
                    div()
                        .id("clean-open-rules")
                        .h(px(28.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.hover))
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.muted)
                        .child(assets::icon(Icon::Settings, 13., ui.muted))
                        .child(crate::i18n::t("清理规则"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.clean.toggle_rules(true, RulesTab::Rules);
                            cx.notify();
                        }))
                        .into_any_element().into_any_element(),
                );
            }
            CleanView::Map => {
                left.push(
                    div()
                        .id("clean-back-drives")
                        .h(px(28.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.hover))
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.muted)
                        .child(assets::icon(Icon::ChevronRight, 12., ui.muted))
                        .child(crate::i18n::t("磁盘"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.clean.goto_pick();
                            cx.notify();
                        }))
                        .into_any_element().into_any_element(),
                );
                left.push(div().w(px(1.)).h(px(18.)).bg(ui.line).into_any_element());

                // 面包屑：全部磁盘 › C: › Users › fyh
                let chain = self.clean.crumb_chain();
                let crumb = div()
                    .id("clean-crumb-root")
                    .h(px(26.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .hover(move |s| s.bg(ui.hover))
                    .text_size(theme::text_ui())
                    .text_color(if chain.is_empty() { ui.ink } else { ui.muted })
                    .when(chain.is_empty(), |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(crate::i18n::t("全部磁盘"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.clean.focus_root();
                        cx.notify();
                    }))
                    .into_any_element();
                left.push(crumb);
                let snap = self.clean.snapshot.clone();
                let last_idx = chain.len().saturating_sub(1);
                for (i, id) in chain.iter().enumerate() {
                    let name = snap
                        .as_ref()
                        .and_then(|s| s.node(*id))
                        .map(|n| n.name.clone())
                        .unwrap_or_default();
                    let node_id = *id;
                    let is_last = i == last_idx;
                    left.push(
                        div()
                            .text_size(theme::text_meta())
                            .text_color(ui.muted)
                            .child("/")
                            .into_any_element().into_any_element(),
                    );
                    left.push(
                        div()
                            .id(SharedString::from(format!("clean-crumb-{id}")))
                            .h(px(26.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .hover(move |s| s.bg(ui.hover))
                            .text_size(theme::text_ui())
                            .text_color(if is_last { ui.ink } else { ui.muted })
                            .when(is_last, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .child(crate::i18n::s(&name))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.clean.set_focus(Some(node_id));
                                cx.notify();
                            }))
                            .into_any_element().into_any_element(),
                    );
                }

                // 右侧：层级 -/+、可用空间、分析清理
                let depth = self.clean.depth;
                right.push(
                    div()
                        .flex()
                        .items_center()
                        .h(px(28.))
                        .rounded(theme::radius_xs())
                        .border_1()
                        .border_color(ui.line)
                        .child(
                            div()
                                .id("clean-depth-dec")
                                .w(px(24.))
                                .h(px(26.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(ui.hover))
                                .text_color(ui.muted)
                                .child("−")
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.clean.depth = this.clean.depth.saturating_sub(1).max(1);
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .px(px(6.))
                                .text_size(theme::text_micro())
                                .text_color(ui.muted)
                                .child(crate::i18n::tf(
                                    "层级 {n}",
                                    &[("n", &depth.to_string())],
                                )),
                        )
                        .child(
                            div()
                                .id("clean-depth-inc")
                                .w(px(24.))
                                .h(px(26.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(ui.hover))
                                .text_color(ui.muted)
                                .child("+")
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.clean.depth = (this.clean.depth + 1).min(6);
                                    cx.notify();
                                })),
                        )
                        .into_any_element().into_any_element(),
                );
                let free_on = self.clean.show_free;
                right.push(
                    div()
                        .id("clean-toggle-free")
                        .h(px(28.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.hover))
                        .text_size(theme::text_meta())
                        .text_color(ui.muted)
                        .child(
                            div()
                                .w(px(24.))
                                .h(px(14.))
                                .rounded_full()
                                .bg(if free_on { ui.accent } else { ui.muted.opacity(0.35) })
                                .flex()
                                .items_center()
                                .when(free_on, |d| d.justify_end())
                                .when(!free_on, |d| d.justify_start())
                                .child(
                                    div()
                                        .w(px(10.))
                                        .h(px(10.))
                                        .mx(px(2.))
                                        .rounded_full()
                                        .bg(ui.paper),
                                ),
                        )
                        .child(crate::i18n::t("可用空间"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.clean.show_free = !this.clean.show_free;
                            cx.notify();
                        }))
                        .into_any_element().into_any_element(),
                );
                right.push(
                    div()
                        .id("clean-map-ai-gen-rules")
                        .h(px(28.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(theme::radius_xs())
                        .border_1()
                        .border_color(ui.accent.opacity(0.35))
                        .bg(ui.accent.opacity(0.08))
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.accent.opacity(0.14)))
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.accent)
                        .child(assets::icon(Icon::Ai, 13., ui.accent))
                        .child(crate::i18n::t("AI 生成规则"))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.ask_ai_generate_rules(window, cx);
                        }))
                        .into_any_element().into_any_element(),
                );
                let scanning = self.clean.scanning;
                right.push(
                    div()
                        .id("clean-analyze-btn")
                        .h(px(30.))
                        .px(px(11.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(theme::radius_xs())
                        .when(!scanning, |d| d.cursor_pointer())
                        .bg(if scanning {
                            ui.muted.opacity(0.25)
                        } else {
                            ui.accent
                        })
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if scanning {
                            ui.muted
                        } else {
                            theme::hex(0xffffff)
                        })
                        .child(assets::icon(
                            Icon::Search,
                            13.,
                            if scanning {
                                ui.muted
                            } else {
                                theme::hex(0xffffff)
                            },
                        ))
                        .child(crate::i18n::t("分析清理"))
                        .when(!scanning, |d| {
                            d.hover(move |s| s.opacity(0.9)).on_click(cx.listener(
                                |this, _: &ClickEvent, _window, cx| {
                                    this.clean.start_analyze();
                                    cx.notify();
                                },
                            ))
                        })
                        .into_any_element().into_any_element(),
                );
            }
            CleanView::Analysis => {
                left.push(
                    div()
                        .id("clean-back-map")
                        .h(px(28.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.hover))
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.muted)
                        .child(assets::icon(Icon::ChevronRight, 12., ui.muted))
                        .child(crate::i18n::t("空间图"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.clean.goto_map();
                            cx.notify();
                        }))
                        .into_any_element().into_any_element(),
                );
                left.push(div().w(px(1.)).h(px(18.)).bg(ui.line).into_any_element());
                left.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(assets::icon(Icon::Clean, 15., ui.ink))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui.ink)
                                .child(crate::i18n::t("清理建议")),
                        )
                        .into_any_element().into_any_element(),
                );
                left.push(
                    div()
                        .h(px(20.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .bg(ui.accent.opacity(0.12))
                        .text_size(theme::text_micro())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.accent)
                        .child(format!("{} 项", self.clean.items.len()))
                        .into_any_element().into_any_element(),
                );
                right.push(
                    div()
                        .id("clean-an-ai-tools")
                        .h(px(28.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.hover))
                        .text_size(theme::text_meta())
                        .text_color(ui.muted)
                        .child(assets::icon(Icon::Ai, 13., ui.muted))
                        .child(crate::i18n::t("AI 接口"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.clean.toggle_rules(true, RulesTab::Ai);
                            cx.notify();
                        }))
                        .into_any_element().into_any_element(),
                );
                right.push(
                    div()
                        .id("clean-an-rules")
                        .h(px(28.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.hover))
                        .text_size(theme::text_meta())
                        .text_color(ui.muted)
                        .child(assets::icon(Icon::Settings, 13., ui.muted))
                        .child(crate::i18n::t("清理规则"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.clean.toggle_rules(true, RulesTab::Rules);
                            cx.notify();
                        }))
                        .into_any_element().into_any_element(),
                );
                right.push(
                    div()
                        .id("clean-ai-gen-rules")
                        .h(px(28.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(theme::radius_xs())
                        .border_1()
                        .border_color(ui.accent.opacity(0.35))
                        .bg(ui.accent.opacity(0.08))
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.accent.opacity(0.14)))
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.accent)
                        .child(assets::icon(Icon::Ai, 13., ui.accent))
                        .child(crate::i18n::t("AI 生成规则"))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.ask_ai_generate_rules(window, cx);
                        }))
                        .into_any_element().into_any_element(),
                );
                let busy = self.clean.analyzing || self.clean.cleaning;
                right.push(
                    div()
                        .id("clean-reanalyze")
                        .h(px(28.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(theme::radius_xs())
                        .border_1()
                        .border_color(ui.line)
                        .bg(ui.card)
                        .when(!busy, |d| d.cursor_pointer().hover(move |s| s.bg(ui.hover)))
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if busy { ui.muted } else { ui.ink })
                        .child(assets::icon(Icon::Refresh, 13., ui.muted))
                        .child(crate::i18n::t("重新分析"))
                        .when(!busy, |d| {
                            d.on_click(cx.listener(
                                |this, _: &ClickEvent, _window, cx| {
                                    this.clean.start_analyze();
                                    cx.notify();
                                },
                            ))
                        })
                        .into_any_element().into_any_element(),
                );
            }
        }

        div()
            .h(px(52.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .px(px(14.))
            .bg(ui.paper)
            .border_b_1()
            .border_color(ui.line)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .overflow_hidden()
                    .children(left),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children(right),
            )
            .into_any_element()
    }

    fn clean_statusbar(&mut self, ui: Ui) -> AnyElement {
        let view = self.clean.view;
        let left: String;
        let right: String;
        match view {
            CleanView::Pick => {
                left = crate::i18n::tf(
                    "规则 {v} · {n} 条可删除目录规则 · 支持 %APPDATA%\\omall\\clean 覆盖与热重载",
                    &[
                        ("v", &self.clean.rules.version),
                        ("n", &self.clean.rules.rules.len().to_string()),
                    ],
                );
                right = crate::i18n::t("扫描只读 · 清理前二次确认 · 缓存永久删除 / 个人文件入回收站").to_string();
            }
            CleanView::Map => {
                if self.clean.scanning {
                    left = crate::i18n::t("正在扫描… 只读取文件元数据").to_string();
                } else if let Some(snap) = &self.clean.snapshot {
                    left = crate::i18n::tf(
                        "扫描完成 · {items} 项 · {sec:.1} 秒 · 已选磁盘 {drives}",
                        &[
                            ("items", &snap.items.to_string()),
                            ("sec", &format!("{:.1}", snap.elapsed_ms as f64 / 1000.0)),
                            (
                                "drives",
                                &snap
                                    .selected_drives
                                    .iter()
                                    .map(|l| format!("{l}:"))
                                    .collect::<Vec<_>>()
                                    .join(" "),
                            ),
                        ],
                    );
                } else {
                    left = crate::i18n::t("尚未扫描").to_string();
                }
                right = crate::i18n::t("单击选中 · 双击文件夹深入扫描 · 右键问 AI · 面积 = 占用空间").to_string();
            }
            CleanView::Analysis => {
                left = crate::i18n::t("按置信度排序：安全 → 低风险 → 中等 → 需谨慎").to_string();
                right = crate::i18n::t("「问 AI」只读取证据给建议，不会自动删除").to_string();
            }
        }
        div()
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(14.))
            .bg(ui.card)
            .border_t_1()
            .border_color(ui.line)
            .text_size(theme::text_micro())
            .text_color(ui.muted)
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(left))
            .child(div().flex_shrink_0().child(right))
            .into_any_element()
    }

    fn clean_body(&mut self, ui: Ui, cx: &mut Context<Self>) -> AnyElement {
        let mut children: Vec<AnyElement> = Vec::new();
        if let Some(msg) = self.clean.notice.clone() {
            children.push(
                div()
                    .mx(px(14.))
                    .mt(px(10.))
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(theme::radius_sm())
                    .bg(ui.accent.opacity(0.10))
                    .text_size(theme::text_meta())
                    .text_color(ui.accent)
                    .child(msg)
                    .into_any_element().into_any_element(),
            );
        }
        let view = self.clean.view;
        let content = match view {
            CleanView::Pick => self.clean_pick_view(ui, cx),
            CleanView::Map => self.clean_map_view(ui, cx),
            CleanView::Analysis => self.clean_analysis_view(ui, cx),
        };
        children.push(content);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(children)
            .into_any_element()
    }

    // ---------------- 选盘 ----------------

    fn clean_pick_view(&mut self, ui: Ui, cx: &mut Context<Self>) -> AnyElement {
        let drives = self.clean.drives.clone();
        let selected = self.clean.selected_drives.clone();
        let mut cards: Vec<AnyElement> = Vec::new();
        for d in &drives {
            let letter = d.letter;
            let on = selected.contains(&letter);
            let usable = d.selectable;
            let ratio = pct(d.used, d.total);
            let bar_color = if ratio >= 0.92 {
                theme::hex(0xcf4a43)
            } else if ratio >= 0.80 {
                theme::warning()
            } else {
                ui.muted
            };
            let mut card = div()
                .id(SharedString::from(format!("clean-drive-{letter}")))
                .flex_1()
                .min_w(px(210.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .p(px(14.))
                .rounded(theme::radius_md())
                .border_1()
                .border_color(if on { ui.accent } else if usable { ui.line } else { ui.line.opacity(0.6) })
                .bg(if on {
                    ui.accent.opacity(0.06)
                } else if usable {
                    ui.card
                } else {
                    ui.paper
                })
                .when(!usable, |d| d.opacity(0.55))
                .when(usable, |d| {
                    d.cursor_pointer().hover(move |s| s.border_color(ui.accent.opacity(0.55)))
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .w(px(38.))
                                .h(px(38.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(10.))
                                .bg(if on { ui.accent.opacity(0.14) } else { ui.softer })
                                .text_size(px(16.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if on { ui.accent } else { ui.ink })
                                .child(format!("{letter}:")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .text_size(theme::text_label())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ui.ink)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(crate::i18n::s(&d.label)),
                                )
                                .child(
                                    div()
                                        .text_size(theme::text_caption())
                                        .text_color(ui.muted)
                                        .child(if usable {
                                            d.kind_label.clone()
                                        } else {
                                            crate::i18n::t("不可扫描（网络 / 光驱 / 未就绪）").to_string()
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .w(px(18.))
                                .h(px(18.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(5.))
                                .border_1()
                                .border_color(if on { ui.accent } else { ui.muted.opacity(0.5) })
                                .when(on, |d| d.bg(ui.accent))
                                .text_size(px(11.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme::hex(0xffffff))
                                .child(if on { "✓" } else { "" }),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(6.))
                        .rounded_full()
                        .bg(ui.softer)
                        .overflow_hidden()
                        .child(
                            div()
                                .h(px(6.))
                                .w(relative(ratio.clamp(0.0, 1.0)))
                                .rounded_full()
                                .bg(bar_color),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(theme::text_caption())
                        .text_color(ui.muted)
                        .child(
                            div().child(crate::i18n::tf(
                                "已用 {used} GB / {total} GB",
                                &[
                                    ("used", &format_compact(d.used)),
                                    ("total", &format!("{:.1}", d.total as f64 / 1073741824.0)),
                                ],
                            )),
                        )
                        .child(
                            div().child(crate::i18n::tf(
                                "可用 {free} GB",
                                &[("free", &format_compact(d.free))],
                            )),
                        ),
                );
            if usable {
                card = card.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.clean.toggle_drive(letter);
                    cx.notify();
                }));
            }
            cards.push(card.into_any_element());
        }

        if cards.is_empty() {
            cards.push(
                div()
                    .p(px(18.))
                    .rounded(theme::radius_md())
                    .border_1()
                    .border_color(ui.line)
                    .bg(ui.card)
                    .text_size(theme::text_meta())
                    .text_color(ui.muted)
                    .child(crate::i18n::t("未找到可扫描的本地磁盘"))
                    .into_any_element(),
            );
        }

        let count = self
            .clean
            .selected_drives
            .iter()
            .filter(|l| drives.iter().any(|d| d.letter == **l && d.selectable))
            .count();
        let can_start = count > 0 && !self.clean.scanning;

        let mut start_btn = div()
            .id("clean-start-scan")
            .h(px(34.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(theme::radius_xs())
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM);
        if can_start {
            start_btn = start_btn
                .cursor_pointer()
                .bg(ui.accent)
                .text_color(theme::hex(0xffffff))
                .hover(move |s| s.opacity(0.92))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.clean.start_scan();
                    cx.notify();
                }));
        } else {
            start_btn = start_btn.bg(ui.muted.opacity(0.3)).text_color(ui.muted);
        }
        start_btn = start_btn
            .child(assets::icon(Icon::Search, 14., if can_start { theme::hex(0xffffff) } else { ui.muted }))
            .child(crate::i18n::tf("开始扫描 · {n} 个磁盘", &[("n", &count.to_string())]));

        let rules_count = self.clean.rules.rules.len();
        let version = self.clean.rules.version.clone();

        div()
            .id("clean-pick-scroll")
            .flex_1()
            .overflow_y_scroll()
            .p(px(24.))
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(960.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui.ink)
                                    .child(crate::i18n::t("选择要扫描的磁盘")),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_ui())
                                    .text_color(ui.muted)
                                    .child(crate::i18n::t(
                                        "可多选：多个磁盘会合并到同一张空间图里。扫描全程只读，不会改动任何文件。",
                                    )),
                            ),
                    )
                    .child(div().flex().gap(px(12.)).children(cards))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .p(px(12.))
                            .rounded(theme::radius_md())
                            .border_1()
                            .border_color(ui.line)
                            .bg(ui.card)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(theme::text_meta())
                                    .text_color(ui.muted)
                                    .child(crate::i18n::t(
                                        "标准扫描（无需管理员权限）：只读取目录与文件元数据，被占用的文件会自动跳过。",
                                    )),
                            )
                            .child(start_btn),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(theme::text_caption())
                            .text_color(ui.muted)
                            .child(assets::icon(Icon::Info, 12., ui.muted))
                            .child(crate::i18n::tf(
                                "可删除目录规则 {n} 条 · {v} · 支持在线缓存与用户覆盖热重载",
                                &[("n", &rules_count.to_string()), ("v", &version)],
                            )),
                    ),
            )
            .into_any_element()
    }

    // ---------------- 空间图 ----------------

    fn clean_map_view(&mut self, ui: Ui, cx: &mut Context<Self>) -> AnyElement {
        if self.clean.scanning {
            return self.clean_scan_stage(ui, cx);
        }
        let Some(snapshot) = self.clean.snapshot.clone() else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::text_meta())
                .text_color(ui.muted)
                .child(crate::i18n::t("尚未扫描，请返回磁盘页选择磁盘"))
                .into_any_element();
        };
        let tiles: Vec<Tile> = treemap::layout(
            &snapshot,
            self.clean.focus,
            self.clean.depth,
            "",
        );
        let selected = self.clean.selected_node;
        let mut tile_els: Vec<AnyElement> = Vec::new();
        for t in &tiles {
            let left = relative(t.x);
            let top = relative(t.y);
            let w = relative(t.w);
            let h = relative(t.h);
            let is_sel = t.node.is_some() && t.node == selected;
            let mut el = div()
                .id(SharedString::from(format!(
                    "clean-tile-{}",
                    t.node.map(|n| n.to_string()).unwrap_or_else(|| "agg".to_string())
                )))
                .absolute()
                .left(left)
                .top(top)
                .w(w)
                .h(h)
                .rounded(px(4.))
                .overflow_hidden();
            if t.group {
                el = el
                    .border_1()
                    .border_color(if is_sel { ui.accent } else { group_line(ui.dark) })
                    .bg(group_bg(ui.dark))
                    .cursor_pointer()
                    .when(t.dim, |d| d.opacity(0.18))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .w_full()
                            .h(px(20.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .overflow_hidden()
                            .when(t.show_name, |d| {
                                d.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(group_ink(ui.dark))
                                        .child(crate::i18n::s(&t.name)),
                                )
                            })
                            .when(t.show_size, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(10.5))
                                        .text_color(group_ink(ui.dark))
                                        .child(t.size_text.clone()),
                                )
                            }),
                    );
            } else {
                el = el
                    .border_1()
                    .border_color(if is_sel {
                        ui.accent
                    } else {
                        leaf_border(ui.dark)
                    })
                    .bg(tile_color(t.kind, ui.dark))
                    .when(t.dim, |d| d.opacity(0.18))
                    .when(t.node.is_some(), |d| {
                        d.cursor_pointer().hover(|s| s.opacity(0.92))
                    })
                    .p(px(3.))
                    .flex()
                    .flex_col()
                    .gap(px(1.));
                if t.show_name {
                    el = el.child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tile_ink(ui.dark))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(crate::i18n::s(&t.name)),
                    );
                }
                if t.show_size {
                    el = el.child(
                        div()
                            .text_size(px(10.5))
                            .text_color(tile_ink(ui.dark))
                            .opacity(0.82)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(t.size_text.clone()),
                    );
                }
            }
            if let Some(node_id) = t.node {
                el = el
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            this.clean.select_node(node_id);
                            if ev.click_count >= 2 {
                                this.clean.activate_node(node_id);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            let is_free = this
                                .clean
                                .snapshot
                                .as_ref()
                                .and_then(|s| s.node(node_id))
                                .is_some_and(|n| n.kind == FileClass::Free);
                            if is_free {
                                return;
                            }
                            this.clean.select_node(node_id);
                            this.clean.menu = Some(NodeMenu {
                                node: node_id,
                                x: ev.position.x.as_f32(),
                                y: ev.position.y.as_f32(),
                            });
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    );
            }
            tile_els.push(el.into_any_element());
        }

        let canvas = div()
            .id("clean-tm-canvas")
            .flex_1()
            .min_h_0()
            .relative()
            .rounded(theme::radius_md())
            .border_1()
            .border_color(ui.line)
            .bg(ui.card)
            .overflow_hidden()
            .children(tile_els);

        let side = self.clean_map_side(ui, &snapshot, cx);
        let deep_banner: Option<AnyElement> = self.clean.deep_scan.as_ref().map(|ds| {
            let name = snapshot
                .node(ds.node)
                .map(|n| n.name.clone())
                .unwrap_or_default();
            let path_text = ds.path.to_string_lossy().into_owned();
            let items = ds.progress.items;
            let bytes = ds.progress.bytes;
            let current = if ds.progress.current.is_empty() {
                path_text
            } else {
                ds.progress.current.clone()
            };
            div()
                .flex_shrink_0()
                .mx(px(10.))
                .mt(px(10.))
                .px(px(12.))
                .py(px(8.))
                .rounded(theme::radius_sm())
                .border_1()
                .border_color(ui.accent.opacity(0.45))
                .bg(ui.accent.opacity(0.08))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(assets::icon(Icon::Refresh, 14., ui.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ui.ink)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(crate::i18n::tf(
                                    "正在深入扫描「{name}」：已发现 {items} 项 · 已读取 {size}",
                                    &[
                                        ("name", &name),
                                        ("items", &items.to_string()),
                                        ("size", &large_text::format_size(bytes)),
                                    ],
                                )),
                        )
                        .child(
                            div()
                                .text_size(theme::text_micro())
                                .font_family(theme::FONT_MONO)
                                .text_color(ui.muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(current),
                        ),
                )
                .child(
                    div()
                        .id("clean-deep-cancel")
                        .flex_shrink_0()
                        .h(px(24.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(theme::radius_xs())
                        .border_1()
                        .border_color(ui.line)
                        .bg(ui.card)
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.hover))
                        .text_size(theme::text_caption())
                        .text_color(ui.ink)
                        .child(crate::i18n::t("取消"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.clean.cancel_deep_scan();
                            this.clean.notice =
                                Some(crate::i18n::t("已取消深入扫描").to_string());
                            cx.notify();
                        })),
                )
                .into_any_element()
        });
        let mut wrap = div().flex_1().min_h_0().flex().flex_col();
        if let Some(banner) = deep_banner {
            wrap = wrap.child(banner);
        }
        wrap.child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(div().flex_1().min_w_0().p(px(10.)).flex().child(canvas))
                .child(side),
        )
        .into_any_element()
    }

    fn clean_scan_stage(&mut self, ui: Ui, cx: &mut Context<Self>) -> AnyElement {
        let letters = self
            .clean
            .selected_drives
            .iter()
            .map(|l| format!("{l}:"))
            .collect::<Vec<_>>()
            .join("、");
        let p = &self.clean.scan_progress;
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(
                div()
                    .w_full()
                    .max_w(px(540.))
                    .p(px(22.))
                    .rounded(theme::radius_md())
                    .border_1()
                    .border_color(ui.line)
                    .bg(ui.card)
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ui.ink)
                            .child(assets::icon(Icon::Refresh, 16., ui.accent))
                            .child(crate::i18n::tf("正在扫描 {drives}…", &[("drives", &letters)])),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(ui.softer)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h(px(6.))
                                    .w(relative(0.35))
                                    .rounded_full()
                                    .bg(ui.accent),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(theme::text_meta())
                            .text_color(ui.muted)
                            .child(crate::i18n::tf(
                                "已发现 {items} 项",
                                &[("items", &p.items.to_string())],
                            ))
                            .child(crate::i18n::tf(
                                "已读取 {size}",
                                &[("size", &large_text::format_size(p.bytes))],
                            )),
                    )
                    .child(
                        div()
                            .text_size(theme::text_caption())
                            .font_family(theme::FONT_MONO)
                            .text_color(ui.muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(if p.current.is_empty() {
                                crate::i18n::t("正在读取目录索引…").to_string()
                            } else {
                                p.current.clone()
                            }),
                    )
                    .child(
                        div()
                            .text_size(theme::text_caption())
                            .text_color(ui.muted)
                            .line_height(relative(1.6))
                            .child(crate::i18n::t(
                                "扫描只读取文件元数据（名称、大小、修改时间），不打开文件内容；完成后可在空间图上按文件夹查看占用，或点「分析清理」生成可删除清单。",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .child(
                                div()
                                    .id("clean-scan-cancel")
                                    .h(px(28.))
                                    .px(px(10.))
                                    .flex()
                                    .items_center()
                                    .rounded(theme::radius_xs())
                                    .border_1()
                                    .border_color(ui.line)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(ui.hover))
                                    .text_size(theme::text_meta())
                                    .text_color(ui.ink)
                                    .child(crate::i18n::t("取消扫描"))
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.clean.goto_pick();
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn clean_map_side(
        &mut self,
        ui: Ui,
        snapshot: &Arc<ScanSnapshot>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut children: Vec<AnyElement> = Vec::new();
        let selected = self.clean.selected_node.and_then(|id| snapshot.node(id));
        if let Some(node) = selected {
            let drive = snapshot.roots.iter().find(|r| r.letter == Self::drive_of(snapshot, node.id));
            let parent = if node.parent == u32::MAX {
                None
            } else {
                snapshot.node(node.parent)
            };
            let share_parent = parent
                .map(|p| pct(node.size, p.size) * 100.0)
                .unwrap_or(100.0);
            let share_disk = drive.map(|d| pct(node.size, d.used) * 100.0).unwrap_or(0.0);
            let is_free = node.kind == FileClass::Free;
            let node_id = node.id;
            let has_children = !node.children.is_empty();

            children.push(
                div()
                    .flex()
                    .items_start()
                    .gap(px(9.))
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(34.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(9.))
                            .bg(ui.softer)
                            .child(assets::icon(
                                if is_free { Icon::Drive } else if has_children { Icon::Files } else { Icon::File },
                                16.,
                                ui.muted,
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui.ink)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(crate::i18n::s(&node.name)),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_micro())
                                    .font_family(theme::FONT_MONO)
                                    .text_color(ui.muted)
                                    .when(node.path.as_os_str().is_empty(), |d| {
                                        d.child(crate::i18n::t("未使用的磁盘空间").to_string())
                                    })
                                    .when(!node.path.as_os_str().is_empty(), |d| {
                                        d.child(node.path.to_string_lossy().into_owned())
                                    }),
                            ),
                    ).into_any_element(),
            );
            // 三格统计
            children.push(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(self.side_stat(ui, crate::i18n::t("占用"), &large_text::format_size(node.size)))
                    .child(self.side_stat(
                        ui,
                        crate::i18n::t("占上级"),
                        &format!("{share_parent:.1}%"),
                    ))
                    .child(self.side_stat(
                        ui,
                        crate::i18n::t("文件数"),
                        &if is_free { "—".into() } else { node.files.to_string() },
                    )).into_any_element(),
            );
            // 占磁盘已用比例条
            children.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(theme::text_micro())
                            .text_color(ui.muted)
                            .child(crate::i18n::t("占磁盘已用空间"))
                            .child(format!("{share_disk:.1}%")),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(5.))
                            .rounded_full()
                            .bg(ui.softer)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h(px(5.))
                                    .w(relative(pct(node.size, drive.map(|d| d.used).unwrap_or(node.size)).clamp(0.0, 1.0)))
                                    .rounded_full()
                                    .bg(ui.muted),
                            ),
                    ).into_any_element(),
            );
            if !is_free {
                children.push(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(theme::text_micro())
                        .text_color(ui.muted)
                        .child(crate::i18n::t("最近修改"))
                        .child(crate::clean::scan::format_mtime(node.mtime))
                        .into_any_element(),
                );
            }
            // 命中清理建议
            if !is_free
                && let Some(item) = clean::analyze::find_item_for_path(&self.clean.items, &node.path)
            {
                let item_id = item.id.clone();
                children.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .p(px(9.))
                        .rounded(theme::radius_sm())
                        .border_1()
                        .border_color(ui.line)
                        .bg(ui.card)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(badge(item.confidence, ui.dark))
                                .child(
                                    div()
                                        .text_size(theme::text_meta())
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(ui.ink)
                                        .child(crate::i18n::s(&item.name)),
                                ),
                        )
                        .child(
                            div()
                                .text_size(theme::text_micro())
                                .text_color(ui.muted)
                                .child(crate::i18n::tf(
                                    "该目录属于清理建议，预计可释放 {size}",
                                    &[("size", &large_text::format_size(item.size))],
                                )),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("clean-goto-item-{item_id}")))
                                .h(px(26.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .self_start()
                                .rounded(theme::radius_xs())
                                .border_1()
                                .border_color(ui.line)
                                .cursor_pointer()
                                .hover(move |s| s.bg(ui.hover))
                                .text_size(theme::text_caption())
                                .text_color(ui.accent)
                                .child(crate::i18n::t("查看清理项"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.clean.view = CleanView::Analysis;
                                    this.clean.an_filter = None;
                                    this.clean.expanded.insert(item_id.clone());
                                    this.clean.notice = None;
                                    cx.notify();
                                })),
                        ).into_any_element(),
                );
            }
            // 最大子项
            let top = treemap::top_children(snapshot, node.id, 6);
            if !top.is_empty() {
                children.push(
                    div()
                        .text_size(theme::text_micro())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui.muted)
                        .child(crate::i18n::t("最大子项")).into_any_element(),
                );
                for child_id in top {
                    let Some(child) = snapshot.node(child_id) else {
                        continue;
                    };
                    let ratio = pct(child.size, node.size).clamp(0.02, 1.0);
                    children.push(
                        div()
                            .id(SharedString::from(format!("clean-spc-{child_id}")))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.clean.select_node(child_id);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(theme::text_caption())
                                            .text_color(ui.ink)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(crate::i18n::s(&child.name)),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(theme::text_caption())
                                            .text_color(ui.muted)
                                            .child(large_text::format_size(child.size)),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(ui.softer)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h(px(3.))
                                            .w(relative(ratio))
                                            .rounded_full()
                                            .bg(ui.muted.opacity(0.6)),
                                    ),
                            ).into_any_element(),
                    );
                }
            }
            // 操作按钮
            let mut actions: Vec<AnyElement> = Vec::new();
            if !is_free {
                let zoom_label = if has_children {
                    crate::i18n::t("放大查看")
                } else {
                    crate::i18n::t("深入扫描此文件夹")
                };
                let zoom_id = if has_children {
                    "clean-zoom-sel"
                } else {
                    "clean-deep-sel"
                };
                actions.push(
                    div()
                        .id(zoom_id)
                        .h(px(26.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .rounded(theme::radius_xs())
                        .border_1()
                        .border_color(ui.line)
                        .bg(ui.card)
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.hover))
                        .text_size(theme::text_caption())
                        .text_color(ui.ink)
                        .child(assets::icon(Icon::Search, 12., ui.muted))
                        .child(zoom_label)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.clean.activate_node(node_id);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            if node.parent != u32::MAX {
                actions.push(
                    div()
                        .id("clean-focus-parent")
                        .h(px(26.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .rounded(theme::radius_xs())
                        .border_1()
                        .border_color(ui.line)
                        .bg(ui.card)
                        .cursor_pointer()
                        .hover(move |s| s.bg(ui.hover))
                        .text_size(theme::text_caption())
                        .text_color(ui.ink)
                        .child(assets::icon(Icon::Up, 12., ui.muted))
                        .child(crate::i18n::t("上一级"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.clean.focus_parent();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            if !actions.is_empty() {
                children.push(div().flex().flex_wrap().gap(px(6.)).pt(px(2.)).children(actions).into_any_element());
            }
        } else {
            children.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(34.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(9.))
                            .bg(ui.softer)
                            .child(assets::icon(Icon::Layout, 16., ui.muted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(theme::text_label())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui.ink)
                                    .child(crate::i18n::t("空间分布")),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_micro())
                                    .text_color(ui.muted)
                                    .child(crate::i18n::t("单击选中，双击文件夹深入扫描 / 进入，右键可问 AI")),
                            ),
                    ).into_any_element(),
            );
            children.push(
                div()
                    .text_size(theme::text_caption())
                    .text_color(ui.muted)
                    .line_height(relative(1.6))
                    .child(crate::i18n::t(
                        "方块面积 = 占用空间。带标题的浅色框是文件夹，里面的小块是它的内容；按「分析清理」可按置信度查看可删除清单。",
                    )).into_any_element(),
            );
            children.push(
                div()
                    .text_size(theme::text_micro())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui.muted)
                    .pt(px(2.))
                    .child(crate::i18n::t("图例")).into_any_element(),
            );
            for kind in [
                FileClass::Prog,
                FileClass::Media,
                FileClass::Doc,
                FileClass::Archive,
                FileClass::Cache,
                FileClass::Other,
                FileClass::Free,
            ] {
                children.push(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(
                                    div()
                                        .w(px(9.))
                                        .h(px(9.))
                                        .rounded(px(2.))
                                        .bg(tile_color(kind, ui.dark)),
                                )
                                .child(
                                    div()
                                        .text_size(theme::text_caption())
                                        .text_color(ui.ink)
                                        .child(kind.label()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(theme::text_micro())
                                .text_color(ui.muted)
                                .child(kind.key()),
                        ).into_any_element(),
                );
            }
        }
        div()
            .id("clean-side-scroll")
            .w(px(292.))
            .flex_shrink_0()
            .border_l_1()
            .border_color(ui.line)
            .bg(ui.card)
            .p(px(12.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(children)
            .into_any_element()
    }

    fn drive_of(snapshot: &ScanSnapshot, node_id: u32) -> char {
        let mut cur = Some(node_id);
        let mut letter = snapshot.roots.first().map(|r| r.letter).unwrap_or('C');
        while let Some(id) = cur {
            let Some(node) = snapshot.node(id) else {
                break;
            };
            if node.parent == u32::MAX {
                if let Some(d) = snapshot.roots.iter().find(|r| r.root == id) {
                    letter = d.letter;
                }
                break;
            }
            cur = Some(node.parent);
        }
        letter
    }

    fn side_stat(&self, ui: Ui, label: &'static str, value: &str) -> AnyElement {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(7.))
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(ui.line)
            .bg(ui.softer)
            .child(div().text_size(theme::text_micro()).text_color(ui.muted).child(label))
            .child(
                div()
                    .text_size(theme::text_meta())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui.ink)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(value.to_string()),
            )
            .into_any_element()
    }

    // ---------------- 清理建议清单 ----------------

    fn clean_analysis_view(&mut self, ui: Ui, cx: &mut Context<Self>) -> AnyElement {
        if self.clean.analyzing {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child(assets::icon(Icon::Refresh, 22., ui.accent))
                .child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(ui.muted)
                        .child(crate::i18n::tf(
                            "正在匹配 {n} 条可删除目录规则…",
                            &[(
                                "n",
                                &self
                                    .clean
                                    .rules
                                    .rules
                                    .iter()
                                    .filter(|r| r.enabled())
                                    .count()
                                    .to_string(),
                            )],
                        )),
                )
                .into_any_element();
        }
        if self.clean.items.is_empty() {
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .p(px(24.))
                .child(assets::icon(Icon::Clean, 36., ui.muted))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui.ink)
                        .child(crate::i18n::t("扫描范围内没有可清理项")),
                )
                .child(
                    div()
                        .max_w(px(480.))
                        .text_size(theme::text_meta())
                        .text_color(ui.muted)
                        .line_height(relative(1.6))
                        .child(crate::i18n::t(
                            "可以返回磁盘页重新选择磁盘，或在「清理规则」里检查规则版本并重新加载。",
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(self.small_btn(ui, "clean-empty-rules", crate::i18n::t("清理规则").to_string(), Icon::Settings, false, cx, |this, _w, _cx| {
                            this.clean.toggle_rules(true, RulesTab::Rules);
                        }))
                        .child(self.small_btn(ui, "clean-empty-drives", crate::i18n::t("重新选择磁盘").to_string(), Icon::Drive, true, cx, |this, _w, _cx| {
                            this.clean.goto_pick();
                        })),
                )
                .into_any_element();
        }

        let items = self.clean.items.clone();
        let selected = self.clean.selected_items.clone();
        let expanded = self.clean.expanded.clone();
        let filter = self.clean.an_filter;

        let total_size: u64 = items.iter().map(|i| i.size).sum();
        let total_files: u64 = items.iter().map(|i| i.files).sum();
        let safe_items = items
            .iter()
            .filter(|i| matches!(i.confidence, Confidence::Safe | Confidence::Low));
        let safe_count = safe_items.clone().count();
        let safe_size: u64 = safe_items.map(|i| i.size).sum();
        let sel_items: Vec<&CleanItem> = items
            .iter()
            .filter(|i| selected.contains(&i.id))
            .collect();
        let sel_size: u64 = sel_items.iter().map(|i| i.size).sum();
        let sel_count = sel_items.len();

        let mut counts = [0usize; 4];
        for it in &items {
            counts[match it.confidence {
                Confidence::Safe => 0,
                Confidence::Low => 1,
                Confidence::Medium => 2,
                Confidence::High => 3,
            }] += 1;
        }

        // ---- 顶部汇总卡 ----
        let mut usage_chips: Vec<AnyElement> = Vec::new();
        if let Some(snap) = &self.clean.snapshot {
            for d in &snap.roots {
                let ratio = pct(d.used, d.total);
                let bar = if ratio >= 0.92 {
                    theme::hex(0xcf4a43)
                } else if ratio >= 0.80 {
                    theme::warning()
                } else {
                    ui.muted
                };
                usage_chips.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(9.))
                        .py(px(5.))
                        .rounded(theme::radius_xs())
                        .border_1()
                        .border_color(ui.line)
                        .bg(ui.softer)
                        .text_size(theme::text_caption())
                        .text_color(ui.muted)
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui.ink)
                                .child(format!("{}:", d.letter)),
                        )
                        .child(
                            div()
                                .w(px(96.))
                                .h(px(5.))
                                .rounded_full()
                                .bg(ui.line)
                                .overflow_hidden()
                                .child(div().h(px(5.)).w(relative(ratio.clamp(0.0, 1.0))).rounded_full().bg(bar)),
                        )
                        .child(format!(
                            "{:.1} / {:.0} GB",
                            d.used as f64 / 1073741824.0,
                            d.total as f64 / 1073741824.0
                        ))
                        .into_any_element(),
                );
            }
        }

        let summary = div()
            .flex()
            .flex_col()
            .gap(px(11.))
            .p(px(14.))
            .rounded(theme::radius_md())
            .border_1()
            .border_color(ui.line)
            .bg(ui.card)
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .child(
                                div()
                                    .w(px(36.))
                                    .h(px(36.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(10.))
                                    .bg(theme::success().opacity(0.14))
                                    .child(assets::icon(Icon::Clean, 18., theme::success())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(ui.ink)
                                            .child(crate::i18n::t("磁盘可清理项 · 按置信度排序")),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::text_meta())
                                            .text_color(ui.muted)
                                            .child(crate::i18n::t(
                                                "置信度越高表示删除后对系统与个人数据的影响越小；安全与低风险项默认勾选。",
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .items_end()
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::success())
                                    .child(large_text::format_size(total_size)),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_caption())
                                    .text_color(ui.muted)
                                    .child(crate::i18n::tf(
                                        "可清理 · {n} 项",
                                        &[("n", &items.len().to_string())],
                                    )),
                            ),
                    ),
            )
            .when(!usage_chips.is_empty(), |d| {
                d.child(div().flex().flex_wrap().gap(px(8.)).children(usage_chips))
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(ui.line)
                    .child(self.summary_stat(ui, crate::i18n::t("发现文件"), &format!("{total_files} 个"), ui.ink))
                    .child(self.summary_stat(
                        ui,
                        crate::i18n::t("安全与低风险"),
                        &format!("{} · {} 项", large_text::format_size(safe_size), safe_count),
                        ui.ink,
                    ))
                    .child(self.summary_stat(
                        ui,
                        crate::i18n::t("已选中"),
                        &format!("{} · {} 项", large_text::format_size(sel_size), sel_count),
                        ui.accent,
                    ))
                    .child(self.summary_stat(
                        ui,
                        crate::i18n::t("参与规则"),
                        &crate::i18n::tf(
                            "{n} 条",
                            &[(
                                "n",
                                &self
                                    .clean
                                    .rules
                                    .rules
                                    .iter()
                                    .filter(|r| r.enabled())
                                    .count()
                                    .to_string(),
                            )],
                        ),
                        ui.ink,
                    )),
            );

        // ---- 筛选 chips ----
        let mut chips: Vec<AnyElement> = Vec::new();
        let chip_defs: Vec<(Option<Confidence>, &'static str, usize)> = vec![
            (None, crate::i18n::t("全部"), items.len()),
            (Some(Confidence::Safe), crate::i18n::t("安全"), counts[0]),
            (Some(Confidence::Low), crate::i18n::t("低风险"), counts[1]),
            (Some(Confidence::Medium), crate::i18n::t("中等"), counts[2]),
            (Some(Confidence::High), crate::i18n::t("需谨慎"), counts[3]),
        ];
        for (level, label, n) in chip_defs {
            let on = filter == level;
            chips.push(
                div()
                    .id(SharedString::from(format!(
                        "clean-chip-{}",
                        level.map(|c| c.key()).unwrap_or("all")
                    )))
                    .h(px(28.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded_full()
                    .border_1()
                    .border_color(if on { ui.ink } else { ui.line })
                    .when(on, |d| d.bg(ui.ink))
                    .cursor_pointer()
                    .text_size(theme::text_meta())
                    .font_weight(if on { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if on { ui.paper } else { ui.muted })
                    .child(format!("{label} {n}"))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.clean.an_filter = level;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let shown: Vec<CleanItem> = items
            .iter()
            .filter(|it| filter.is_none_or(|c| c == it.confidence))
            .cloned()
            .collect();
        let mut list_cards: Vec<AnyElement> = Vec::new();
        for it in &shown {
            list_cards.push(clean_item_card(
                it,
                selected.contains(&it.id),
                expanded.contains(&it.id),
                ui,
                cx,
            ));
        }
        if shown.is_empty() {
            list_cards.push(
                div()
                    .p(px(20.))
                    .flex()
                    .justify_center()
                    .text_size(theme::text_meta())
                    .text_color(ui.muted)
                    .child(crate::i18n::t("该置信度下没有条目"))
                    .into_any_element(),
            );
        }

        let scroll = div()
            .id("clean-an-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(14.))
            .pb(px(86.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(summary)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(div().flex().flex_wrap().gap(px(6.)).children(chips))
                    .child(
                        div()
                            .text_size(theme::text_caption())
                            .text_color(ui.muted)
                            .child(crate::i18n::t("排序：安全 → 低风险 → 中等 → 需谨慎")),
                    ),
            )
            .child(div().flex().flex_col().gap(px(8.)).children(list_cards));

        // ---- 底部悬浮操作条 ----
        let mut bar_children: Vec<AnyElement> = Vec::new();
        bar_children.push(
            div()
                .text_size(theme::text_meta())
                .text_color(ui.muted)
                .child(
                    div()
                        .child(crate::i18n::tf(
                            "已选 {n} 项 · {size}",
                            &[
                                ("n", &sel_count.to_string()),
                                ("size", &large_text::format_size(sel_size)),
                            ],
                        )),
                )
                .into_any_element().into_any_element(),
        );
        bar_children.push(self.small_btn(ui, "clean-select-all", crate::i18n::t("全选").to_string(), Icon::ChevronDown, false, cx, |this, _w, _cx| {
            this.clean.select_all();
        }));
        bar_children.push(self.small_btn(ui, "clean-select-none", crate::i18n::t("取消选择").to_string(), Icon::MiniClose, false, cx, |this, _w, _cx| {
            this.clean.select_none();
        }));
        let can_clean = sel_count > 0 && !self.clean.cleaning;
        let clean_btn = div()
            .id("clean-run-btn")
            .h(px(32.))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded_full()
            .bg(if can_clean { theme::danger() } else { ui.muted.opacity(0.3) })
            .when(can_clean, |d| {
                d.cursor_pointer().hover(|s| s.opacity(0.9)).on_click(cx.listener(
                    |this, _: &ClickEvent, _window, cx| {
                        this.clean.request_clean();
                        cx.notify();
                    },
                ))
            })
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(if can_clean {
                theme::hex(0xffffff)
            } else {
                ui.muted
            })
            .child(assets::icon(
                Icon::Trash,
                13.,
                if can_clean { theme::hex(0xffffff) } else { ui.muted },
            ))
            .child(crate::i18n::tf("清理所选（{n}）", &[("n", &sel_count.to_string())]));
        bar_children.push(clean_btn.into_any_element());

        let action_bar = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(14.))
            .flex()
            .justify_center()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(46.))
                    .pl(px(16.))
                    .pr(px(7.))
                    .rounded_full()
                    .border_1()
                    .border_color(ui.line)
                    .bg(ui.card)
                    .children(bar_children),
            )
            .into_any_element();

        div()
            .flex_1()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .child(scroll)
            .child(action_bar)
            .into_any_element()
    }

    fn summary_stat(&self, ui: Ui, label: &'static str, value: &str, value_color: Hsla) -> AnyElement {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(1.))
            .pl(px(10.))
            .border_l_1()
            .border_color(ui.line)
            .child(div().text_size(theme::text_micro()).text_color(ui.muted).child(label))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(value_color)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(value.to_string()),
            )
            .into_any_element()
    }

    fn small_btn<F>(
        &self,
        ui: Ui,
        id: &'static str,
        label: String,
        icon: Icon,
        primary: bool,
        cx: &mut Context<Self>,
        action: F,
    ) -> AnyElement
    where
        F: Fn(&mut Omall, &mut Window, &mut Context<Omall>) + 'static,
    {
        let (bg, fg, border) = if primary {
            (ui.accent, theme::hex(0xffffff), ui.accent)
        } else {
            (ui.card, ui.ink, ui.line)
        };
        div()
            .id(id)
            .h(px(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(border)
            .bg(bg)
            .cursor_pointer()
            .hover(move |s| s.opacity(0.9))
            .text_size(theme::text_caption())
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg)
            .child(assets::icon(icon, 12., fg))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                action(this, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    // ---------------- 确认弹窗 ----------------

    fn clean_confirm_overlay(&mut self, ui: Ui, mode: CleanMode, cx: &mut Context<Self>) -> AnyElement {
        let sel_items: Vec<&CleanItem> = self
            .clean
            .items
            .iter()
            .filter(|it| self.clean.selected_items.contains(&it.id))
            .collect();
        let total: u64 = sel_items.iter().map(|i| i.size).sum();
        let count = sel_items.len();
        let cleaning = self.clean.cleaning;
        let names = sel_items
            .iter()
            .take(4)
            .map(|i| i.name.clone())
            .collect::<Vec<_>>()
            .join("、");
        let names = if count > 4 {
            crate::i18n::tf("{names} 等 {n} 项", &[("names", &names), ("n", &count.to_string())])
        } else {
            names
        };
        let all_delete = sel_items.iter().all(|i| i.disposal == clean::Disposal::Delete);
        let all_recycle = sel_items
            .iter()
            .all(|i| i.disposal == clean::Disposal::Recycle);
        let auto_desc = if all_delete {
            crate::i18n::t("所选均为可重建缓存：直接永久删除，立即释放空间").to_string()
        } else if all_recycle {
            crate::i18n::t("所选均为个人文件类：移入回收站，可恢复").to_string()
        } else {
            crate::i18n::t("可重建缓存直接永久删除；个人文件移入回收站").to_string()
        };

        let mut body: Vec<AnyElement> = Vec::new();
        body.push(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(10.))
                .rounded(theme::radius_sm())
                .border_1()
                .border_color(ui.line)
                .bg(ui.softer)
                .child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(ui.ink)
                        .child(crate::i18n::tf(
                            "预计释放 {size}，来自 {n} 项清理建议。",
                            &[
                                ("size", &large_text::format_size(total)),
                                ("n", &count.to_string()),
                            ],
                        )),
                )
                .child(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(ui.muted)
                        .child(names),
                )
                .into_any_element().into_any_element(),
        );

        if cleaning {
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pt(px(4.))
                    .text_size(theme::text_meta())
                    .text_color(ui.muted)
                    .child(assets::icon(Icon::Refresh, 15., ui.accent))
                    .child(match mode {
                        CleanMode::Auto => crate::i18n::tf(
                            "正在清理 {n} 项：可重建缓存永久删除，个人文件移入回收站；被占用的文件会自动跳过…",
                            &[("n", &count.to_string())],
                        ),
                        CleanMode::Recycle => crate::i18n::tf(
                            "正在将 {n} 项移入回收站；被占用的文件会自动跳过…",
                            &[("n", &count.to_string())],
                        ),
                        CleanMode::Permanent => crate::i18n::tf(
                            "正在永久删除 {n} 项；被占用的文件会自动跳过…",
                            &[("n", &count.to_string())],
                        ),
                    })
                    .into_any_element().into_any_element(),
            );
        } else {
            let mut radios: Vec<AnyElement> = Vec::new();
            for (m, title, desc) in [
                (CleanMode::Auto, crate::i18n::t("按推荐方式清理（默认）"), auto_desc),
                (
                    CleanMode::Recycle,
                    crate::i18n::t("全部移入回收站"),
                    crate::i18n::t("可从回收站恢复；注意：清空回收站之前不会真正释放磁盘空间。").to_string(),
                ),
                (
                    CleanMode::Permanent,
                    crate::i18n::t("全部永久删除"),
                    crate::i18n::t("立即释放空间、不可恢复；适合可重建的缓存与临时文件。").to_string(),
                ),
            ] {
                let on = mode == m;
                radios.push(
                    div()
                        .id(SharedString::from(format!("clean-mode-{}", m.key())))
                        .flex()
                        .items_start()
                        .gap(px(9.))
                        .p(px(9.))
                        .rounded(theme::radius_sm())
                        .border_1()
                        .border_color(if on { ui.accent } else { ui.line })
                        .bg(if on { ui.accent.opacity(0.08) } else { ui.card })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.clean.set_confirm_mode(m);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .w(px(15.))
                                .h(px(15.))
                                .mt(px(2.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(if on { ui.accent } else { ui.muted.opacity(0.5) })
                                .when(on, |d| {
                                    d.child(div().w(px(7.)).h(px(7.)).rounded_full().bg(ui.accent))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .text_size(theme::text_meta())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ui.ink)
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .text_size(theme::text_caption())
                                        .text_color(ui.muted)
                                        .line_height(relative(1.5))
                                        .child(desc),
                                ),
                        )
                        .into_any_element(),
                );
            }
            body.push(div().flex().flex_col().gap(px(6.)).children(radios).into_any_element());
            body.push(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .text_size(theme::text_caption())
                    .text_color(ui.muted)
                    .line_height(relative(1.5))
                    .child(assets::icon(Icon::Info, 12., ui.muted))
                    .child(crate::i18n::t(
                        "清理前会再次校验路径：只允许规则白名单内的目录，跳过重解析点、符号链接与受保护路径；被占用的文件会被跳过并在结果中列出。",
                    ))
                    .into_any_element().into_any_element(),
            );
        }

        let mut foot: Vec<AnyElement> = Vec::new();
        if !cleaning {
            foot.push(
                div()
                    .id("clean-confirm-cancel")
                    .h(px(30.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(theme::radius_xs())
                    .border_1()
                    .border_color(ui.line)
                    .bg(ui.card)
                    .cursor_pointer()
                    .hover(move |s| s.bg(ui.hover))
                    .text_size(theme::text_meta())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui.ink)
                    .child(crate::i18n::t("取消"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.clean.cancel_confirm();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            foot.push(
                div()
                    .id("clean-confirm-yes")
                    .h(px(30.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .rounded(theme::radius_xs())
                    .bg(theme::danger())
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .text_size(theme::text_meta())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::hex(0xffffff))
                    .child(assets::icon(Icon::Trash, 13., theme::hex(0xffffff)))
                    .child(crate::i18n::tf(
                        "确认清理（{size}）",
                        &[("size", &large_text::format_size(total))],
                    ))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.clean.confirm_clean();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let has_foot = !foot.is_empty();
        div()
            .id("clean-confirm-scrim")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::black(0.42))
            .child(
                div()
                    .w(px(470.))
                    .max_w(relative(0.92))
                    .rounded(theme::radius_lg())
                    .border_1()
                    .border_color(ui.line)
                    .bg(ui.card)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(16.))
                            .pt(px(14.))
                            .pb(px(10.))
                            .child(assets::icon(Icon::Trash, 16., theme::danger()))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui.ink)
                                    .child(crate::i18n::tf(
                                        "确认清理 {n} 项？",
                                        &[("n", &count.to_string())],
                                    )),
                            )
                            .child(
                                div()
                                    .id("clean-confirm-close")
                                    .w(px(22.))
                                    .h(px(22.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(theme::radius_xs())
                                    .when(!cleaning, |d| {
                                        d.cursor_pointer()
                                            .hover(move |s| s.bg(ui.hover))
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, _window, cx| {
                                                    this.clean.cancel_confirm();
                                                    cx.notify();
                                                },
                                            ))
                                    })
                                    .text_size(theme::text_meta())
                                    .text_color(ui.muted)
                                    .child("×"),
                            ),
                    )
                    .child(
                        div()
                            .px(px(16.))
                            .pb(px(12.))
                            .flex()
                            .flex_col()
                            .gap(px(9.))
                            .children(body),
                    )
                    .when(has_foot, |d| {
                        d.child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .px(px(16.))
                                .py(px(10.))
                                .bg(ui.softer)
                                .border_t_1()
                                .border_color(ui.line)
                                .children(foot),
                        )
                    }),
            )
            .into_any_element()
    }

    // ---------------- 规则 / AI 接口抽屉 ----------------

    fn clean_rules_overlay(&mut self, ui: Ui, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.clean.rules_tab;
        let rules = self.clean.rules.clone();
        let mut body: Vec<AnyElement> = Vec::new();

        if tab == RulesTab::Rules {
            let warnings = rules.warnings.clone();
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .p(px(10.))
                    .rounded(theme::radius_sm())
                    .border_1()
                    .border_color(ui.line)
                    .bg(ui.softer)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .text_size(theme::text_meta())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui.ink)
                                    .child(assets::icon(Icon::Settings, 13., ui.muted))
                                    .child(crate::i18n::tf(
                                        "规则包 {v} · {n} 条",
                                        &[
                                            ("v", &rules.version),
                                            ("n", &rules.rules.len().to_string()),
                                        ],
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_micro())
                                    .text_color(ui.muted)
                                    .line_height(relative(1.5))
                                    .child(crate::i18n::t(
                                        "内置 plugins/clean/rules.json（只读）→ 在线缓存 rules.cache.json → 用户覆盖 rules.user.json；解析失败自动沿用上一份可用规则。",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("clean-rules-reload")
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .rounded(theme::radius_xs())
                            .border_1()
                            .border_color(ui.line)
                            .bg(ui.card)
                            .cursor_pointer()
                            .hover(move |s| s.bg(ui.hover))
                            .text_size(theme::text_caption())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui.ink)
                            .child(assets::icon(Icon::Refresh, 12., ui.muted))
                            .child(crate::i18n::t("重新加载"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.clean.reload_rules();
                                cx.notify();
                            })),
                    ).into_any_element(),
            );
            if !warnings.is_empty() {
                body.push(
                    div()
                        .p(px(8.))
                        .rounded(theme::radius_xs())
                        .bg(theme::warning().opacity(0.12))
                        .text_size(theme::text_micro())
                        .text_color(theme::warning())
                        .line_height(relative(1.5))
                        .child(warnings.join("；"))
                        .into_any_element().into_any_element(),
                );
            }
            for r in &rules.rules {
                let enabled = r.enabled();
                let id = r.id.clone();
                let first_root = r
                    .matcher
                    .roots
                    .first()
                    .cloned()
                    .unwrap_or_default();
                let meta = format!(
                    "{} · {} · {}",
                    r.source.label(),
                    if r.updated_at.is_empty() {
                        "—".to_string()
                    } else {
                        r.updated_at.clone()
                    },
                    r.min_age_label()
                );
                body.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .p(px(9.))
                        .rounded(theme::radius_sm())
                        .border_1()
                        .border_color(ui.line)
                        .bg(ui.card)
                        .when(!enabled, |d| d.opacity(0.6))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(theme::text_meta())
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(ui.ink)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(crate::i18n::s(&r.name)),
                                )
                                .child(badge(r.confidence, ui.dark))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("clean-rule-toggle-{id}")))
                                        .w(px(28.))
                                        .h(px(16.))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .flex()
                                        .items_center()
                                        .when(enabled, |d| d.justify_end().bg(ui.accent))
                                        .when(!enabled, |d| d.justify_start().bg(ui.muted.opacity(0.4)))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                            this.clean.toggle_rule(&id);
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .w(px(12.))
                                                .h(px(12.))
                                                .mx(px(2.))
                                                .rounded_full()
                                                .bg(ui.paper),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_size(theme::text_micro())
                                .font_family(theme::FONT_MONO)
                                .text_color(ui.muted)
                                .child(first_root),
                        )
                        .child(
                            div()
                                .text_size(theme::text_micro())
                                .text_color(ui.muted)
                                .child(meta),
                        ).into_any_element(),
                );
            }
        } else {
            body.push(
                div()
                    .p(px(9.))
                    .rounded(theme::radius_sm())
                    .border_1()
                    .border_color(ui.line)
                    .bg(ui.softer)
                    .text_size(theme::text_micro())
                    .text_color(ui.muted)
                    .line_height(relative(1.6))
                    .child(crate::i18n::t(
                        "以下工具已注册到 omall 的 AI 工具总表（MCP 风格 JSON Schema），权限沿用只读 / 写入 / 破坏性分级。清单页的「问 AI」会切到 AI 对话并自动发送该条目的上下文；AI 只能读取证据与调整清理篮，真正删除必须调用 clean.run 并经权限卡确认。",
                    ))
                    .into_any_element().into_any_element(),
            );
            for (name, risk, desc) in crate::ai_tools::clean_tool_listing() {
                let risk_color = match risk {
                    "只读" => theme::success(),
                    "写入" => theme::warning(),
                    _ => theme::danger(),
                };
                body.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .p(px(9.))
                        .rounded(theme::radius_sm())
                        .border_1()
                        .border_color(ui.line)
                        .bg(ui.card)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(theme::text_caption())
                                        .font_family(theme::FONT_MONO)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ui.ink)
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .h(px(18.))
                                        .px(px(6.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(5.))
                                        .bg(risk_color.opacity(0.14))
                                        .text_size(theme::text_micro())
                                        .text_color(risk_color)
                                        .child(crate::i18n::t(risk)),
                                ),
                        )
                        .child(
                            div()
                                .text_size(theme::text_micro())
                                .text_color(ui.muted)
                                .line_height(relative(1.55))
                                .child(crate::i18n::s(desc)),
                        ).into_any_element(),
                );
            }
        }

        div()
            .id("clean-rules-overlay")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .flex()
            .justify_end()
            .child(
                div()
                    .id("clean-rules-scrim")
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .bg(theme::black(0.34))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.clean.toggle_rules(false, RulesTab::Rules);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .w(px(420.))
                    .max_w(relative(0.92))
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(ui.card)
                    .border_l_1()
                    .border_color(ui.line)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(px(48.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(14.))
                            .border_b_1()
                            .border_color(ui.line)
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(theme::text_label())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(ui.ink)
                                    .child(crate::i18n::t("可删除目录规则")),
                            )
                            .child(
                                div()
                                    .id("clean-rules-close")
                                    .w(px(24.))
                                    .h(px(24.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(theme::radius_xs())
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(ui.hover))
                                    .text_size(theme::text_meta())
                                    .text_color(ui.muted)
                                    .child("×")
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.clean.toggle_rules(false, RulesTab::Rules);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .px(px(12.))
                            .border_b_1()
                            .border_color(ui.line)
                            .child(rules_tab_btn(ui, crate::i18n::t("规则列表"), tab == RulesTab::Rules, RulesTab::Rules, "rules", cx))
                            .child(rules_tab_btn(ui, crate::i18n::t("AI 接口"), tab == RulesTab::Ai, RulesTab::Ai, "ai", cx)),
                    )
                    .child(
                        div()
                            .id("clean-rules-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(12.))
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .children(body),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(14.))
                            .py(px(8.))
                            .bg(ui.softer)
                            .border_t_1()
                            .border_color(ui.line)
                            .text_size(theme::text_micro())
                            .text_color(ui.muted)
                            .line_height(relative(1.5))
                            .child(crate::i18n::t(
                                "规则只包含目录匹配与清理方式，不含可执行脚本；所有清理路径在删除前会再次复核白名单与重解析点。",
                            )),
                    ),
            )
            .into_any_element()
    }
}

/// 清理建议卡片（自由函数，便于在列表里按条目渲染）。
fn clean_item_card(
    it: &CleanItem,
    is_sel: bool,
    is_open: bool,
    ui: Ui,
    cx: &mut Context<Omall>,
) -> AnyElement {
    let id_check = it.id.clone();
    let id_expand = it.id.clone();
    let id_ai = it.id.clone();

    let mut main_row = div()
        .id(SharedString::from(format!("clean-item-row-{}", it.id)))
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .py(px(10.))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            this.clean.toggle_expanded(&id_expand);
            cx.notify();
        }))
        .child(
            div()
                .w(px(18.))
                .h(px(18.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .text_color(ui.muted)
                .child(assets::icon(
                    if is_open {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    },
                    13.,
                    ui.muted,
                )),
        )
        .child(
            div()
                .id(SharedString::from(format!("clean-item-check-{}", it.id)))
                .w(px(16.))
                .h(px(16.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(if is_sel { ui.accent } else { ui.muted.opacity(0.5) })
                .when(is_sel, |d| d.bg(ui.accent))
                .cursor_pointer()
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .text_color(theme::hex(0xffffff))
                .child(if is_sel { "✓" } else { "" })
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.clean.toggle_item(&id_check);
                    cx.stop_propagation();
                    cx.notify();
                })),
        )
        .child(
            div()
                .w(px(34.))
                .h(px(34.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(9.))
                .bg(theme::success().opacity(0.14))
                .child(assets::icon(Icon::Clean, 16., theme::success())),
        );

    // 文本块
    let mut text_col = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .flex_wrap()
                .child(
                    div()
                        .text_size(theme::text_label())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui.ink)
                        .child(crate::i18n::s(&it.name)),
                )
                .child(badge(it.confidence, ui.dark))
                .when(!it.category.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(theme::text_micro())
                            .text_color(ui.muted)
                            .child(crate::i18n::s(&it.category)),
                    )
                }),
        )
        .child(
            div()
                .text_size(theme::text_meta())
                .text_color(ui.muted)
                .line_height(relative(1.45))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(crate::i18n::s(&it.description)),
        );
    if !it.apps.is_empty() {
        let mut app_row = div()
            .flex()
            .items_center()
            .gap(px(5.))
            .flex_wrap()
            .child(
                div()
                    .text_size(theme::text_micro())
                    .text_color(ui.muted)
                    .child(crate::i18n::t("关联软件")),
            );
        for app in it.apps.iter().take(5) {
            app_row = app_row.child(
                div()
                    .h(px(19.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .border_1()
                    .border_color(ui.line)
                    .bg(ui.softer)
                    .text_size(theme::text_micro())
                    .text_color(ui.muted)
                    .child(crate::i18n::s(app)),
            );
        }
        if it.apps.len() > 5 {
            app_row = app_row.child(
                div()
                    .text_size(theme::text_micro())
                    .text_color(ui.muted)
                    .child(format!("+{}", it.apps.len() - 5)),
            );
        }
        text_col = text_col.child(app_row);
    }
    main_row = main_row.child(text_col);

    main_row = main_row
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui.ink)
                        .child(large_text::format_size(it.size)),
                )
                .child(
                    div()
                        .text_size(theme::text_micro())
                        .text_color(if is_sel { ui.accent } else { ui.muted })
                        .child(if is_sel {
                            crate::i18n::tf("{n} 个文件 · 已选", &[("n", &it.files.to_string())])
                        } else {
                            crate::i18n::tf("{n} 个文件", &[("n", &it.files.to_string())])
                        }),
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!("clean-ask-ai-{}", it.id)))
                .h(px(28.))
                .px(px(9.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(5.))
                .rounded(theme::radius_xs())
                .border_1()
                .border_color(ui.line)
                .bg(ui.card)
                .cursor_pointer()
                .hover(move |s| s.bg(ui.hover).border_color(ui.accent))
                .text_size(theme::text_caption())
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.accent)
                .child(assets::icon(Icon::Ai, 13., ui.accent))
                .child(crate::i18n::t("问 AI"))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let name = this
                        .clean
                        .items
                        .iter()
                        .find(|i| i.id == id_ai)
                        .map(|i| i.name.clone())
                        .unwrap_or_else(|| id_ai.clone());
                    let item = this.clean.items.iter().find(|i| i.id == id_ai).cloned();
                    let detail = item
                        .as_ref()
                        .map(|it| {
                            format!(
                                "（置信度 {}，占用 {}，{} 个文件，关联软件：{}）",
                                it.confidence.label(),
                                large_text::format_size(it.size),
                                it.files,
                                if it.apps.is_empty() {
                                    "未知".to_string()
                                } else {
                                    it.apps.join("、")
                                }
                            )
                        })
                        .unwrap_or_default();
                    let prompt = crate::i18n::tf(
                        "请帮我判断「{name}」{detail}是否值得清理，会影响哪些正在使用的软件？请先调用 clean.item_detail 查看证据，再给出建议。",
                        &[("name", &name), ("detail", &detail)],
                    );
                    cx.stop_propagation();
                    this.show_ai_tab(window, cx);
                    this.ai.send_text(prompt, cx);
                    cx.notify();
                })),
        );

    let mut card = div()
        .id(SharedString::from(format!("clean-item-{}", it.id)))
        .flex()
        .flex_col()
        .rounded(theme::radius_sm())
        .border_1()
        .border_color(ui.line)
        .bg(ui.card)
        .child(main_row);

    if is_open {
        let mut path_rows: Vec<AnyElement> = Vec::new();
        for target in it.targets.iter().take(4) {
            path_rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(24.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_micro())
                            .font_family(theme::FONT_MONO)
                            .text_color(ui.muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(target.path.to_string_lossy().into_owned()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::text_micro())
                            .text_color(ui.muted)
                            .child(large_text::format_size(target.size)),
                    )
                    .into_any_element(),
            );
        }
        if it.targets.len() > 4 {
            path_rows.push(
                div()
                    .text_size(theme::text_micro())
                    .text_color(ui.muted)
                    .child(crate::i18n::tf(
                        "… 另有 {n} 项目标（清理时会一并处理）",
                        &[("n", &(it.targets.len() - 4).to_string())],
                    ))
                    .into_any_element(),
            );
        }
        let detail_left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(
                div()
                    .text_size(theme::text_micro())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui.muted)
                    .child(crate::i18n::tf(
                        "将被清理的路径（{n}）",
                        &[("n", &it.targets.len().to_string())],
                    )),
            )
            .children(path_rows);

        let detail_right = div()
            .w(px(236.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(5.))
            .text_size(theme::text_micro())
            .text_color(ui.muted)
            .line_height(relative(1.5))
            .child(kv_row(crate::i18n::t("规则"), &it.rule_id))
            .child(kv_row(
                crate::i18n::t("来源"),
                &crate::i18n::tf(
                    "{src}规则 · 更新于 {date}",
                    &[
                        ("src", &crate::i18n::s(it.source.label())),
                        (
                            "date",
                            &if it.updated_at.is_empty() {
                                "—".to_string()
                            } else {
                                it.updated_at.clone()
                            },
                        ),
                    ],
                ),
            ))
            .child(kv_row(crate::i18n::t("时间限制"), &it.min_age_label))
            .when(!it.why.is_empty(), |d| {
                d.child(
                    div()
                        .p(px(7.))
                        .rounded(theme::radius_xs())
                        .border_1()
                        .border_color(ui.line)
                        .bg(ui.card)
                        .child(crate::i18n::s(&it.why)),
                )
            });

        card = card.child(
            div()
                .flex()
                .gap(px(14.))
                .px(px(12.))
                .pt(px(9.))
                .pb(px(11.))
                .border_t_1()
                .border_color(ui.line)
                .bg(ui.softer)
                .child(detail_left)
                .child(detail_right),
        );
    }
    card.into_any_element()
}

fn kv_row(label: &'static str, value: &str) -> AnyElement {
    div()
        .flex()
        .gap(px(6.))
        .child(div().w(px(52.)).flex_shrink_0().child(label))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(theme::ink())
                .child(value.to_string()),
        )
        .into_any_element()
}


/// 给 AI 的空间图摘要：各已扫描磁盘的占用与顶层 2 层最大目录（带真实路径与大小）。
fn rules_space_digest(snap: &ScanSnapshot) -> String {
    let mut out = String::new();
    let mut roots: Vec<&crate::clean::scan::DriveScan> = snap.roots.iter().collect();
    roots.sort_by_key(|d| d.letter);
    for d in roots {
        out.push_str(&format!(
            "- {}: 已用 {} / 共 {}（可用 {}）\n",
            d.letter,
            large_text::format_size(d.used),
            large_text::format_size(d.total),
            large_text::format_size(d.free),
        ));
        let Some(root) = snap.node(d.root) else {
            continue;
        };
        let mut kids: Vec<u32> = root
            .children
            .iter()
            .copied()
            .filter(|id| {
                snap.node(*id)
                    .is_some_and(|n| n.kind != FileClass::Free && n.size > 0)
            })
            .collect();
        kids.sort_by(|a, b| {
            let sa = snap.node(*a).map(|n| n.size).unwrap_or(0);
            let sb = snap.node(*b).map(|n| n.size).unwrap_or(0);
            sb.cmp(&sa)
        });
        for id in kids.into_iter().take(8) {
            let Some(n) = snap.node(id) else {
                continue;
            };
            let path_text = n.path.to_string_lossy();
            out.push_str(&format!(
                "  - {} · {}\n",
                path_text,
                large_text::format_size(n.size)
            ));
            // 用户目录再展开一层（Users\<name>），便于定位 AppData
            if path_text.to_ascii_lowercase().ends_with("\\users") {
                let mut sub: Vec<u32> = n
                    .children
                    .iter()
                    .copied()
                    .filter(|sid| snap.node(*sid).is_some_and(|c| c.size > 0))
                    .collect();
                sub.sort_by(|a, b| {
                    let sa = snap.node(*a).map(|c| c.size).unwrap_or(0);
                    let sb = snap.node(*b).map(|c| c.size).unwrap_or(0);
                    sb.cmp(&sa)
                });
                for sid in sub.into_iter().take(4) {
                    if let Some(c) = snap.node(sid) {
                        out.push_str(&format!(
                            "    - {} · {}\n",
                            c.path.to_string_lossy(),
                            large_text::format_size(c.size)
                        ));
                    }
                }
            }
        }
    }
    out
}

fn rules_tab_btn(
    ui: Ui,
    label: &'static str,
    active: bool,
    tab: RulesTab,
    id: &'static str,
    cx: &mut Context<Omall>,
) -> AnyElement {
    div()
        .id(SharedString::from(format!("clean-rtab-{id}")))
        .h(px(34.))
        .px(px(10.))
        .flex()
        .items_center()
        .border_b_2()
        .border_color(if active { ui.accent } else { theme::white(0.0) })
        .cursor_pointer()
        .text_size(theme::text_ui())
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active { ui.accent } else { ui.muted })
        .child(label)
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            this.clean.toggle_rules(true, tab);
            cx.notify();
        }))
        .into_any_element()
}

// ============================================================
// AI 接口：把清理状态投影成受控 JSON（供 ai_tools.rs 的 clean.* 调用）
// ============================================================

fn confidence_key(c: Confidence) -> &'static str {
    c.key()
}

impl CleanState {
    /// 「AI 生成规则」发给 AI 的提示词：附带当前规则快照、扫描摘要与规则文件路径/schema，
    /// 引导 AI 用现有工具（text.read/clean.rules/clean.items/clean.treemap/files.list/text.write/
    /// clean.rules_update/clean.analyze）在限定轮次内新增/调整用户规则。
    fn ai_rules_generation_prompt(&self) -> String {
        let today = {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            crate::clean::scan::format_mtime(secs)
        };
        let max_rounds = crate::ai_tools::load_config().max_rounds.clamp(1, 32);
        let explore_rounds = max_rounds.saturating_sub(3).max(1);
        let user_file = rules::app_clean_dir()
            .map(|d| d.join("rules.user.json").to_string_lossy().into_owned())
            .unwrap_or_else(|| "%APPDATA%\\omall\\clean\\rules.user.json".to_string());

        let mut m = String::new();
        m.push_str("请为 omall「磁盘清理」执行「AI 生成规则」：基于当前电脑的磁盘占用与现有清理规则，\n");
        m.push_str("主动分析并新增 / 调整用户级可删除目录规则（%APPDATA%\\omall\\clean\\rules.user.json）。\n\n");

        m.push_str("【当前状态】\n");
        m.push_str(&format!("- 今天日期：{today}（updated_at 用这个日期）\n"));
        m.push_str(&format!(
            "- 工具轮次预算：最多 {max_rounds} 轮（请把多个只读调用放在同一轮并行发出；探索最多用前 {explore_rounds} 轮，必须给写文件、热重载与收尾留出轮次）。\n"
        ));
        m.push_str(&format!("- 用户规则文件绝对路径：`{user_file}`\n"));
        let user_rule_cnt = self
            .rules
            .rules
            .iter()
            .filter(|r| r.source == rules::RuleSource::User)
            .count();
        if user_rule_cnt > 0 {
            m.push_str(&format!(
                "- 该文件已存在，当前含 {user_rule_cnt} 条用户规则；写入前必须用 text.read 读取并保留已有规则与 disabled 数组。\n"
            ));
        } else {
            m.push_str("- 该文件可能不存在或没有用户规则；若 text.read 失败可直接新建（disabled 写 []）。\n");
        }
        m.push_str(&format!(
            "- 当前生效规则：v{}，共 {} 条（内置 / 在线 / 我的 合并后，id · 名称 · 置信度）：\n",
            self.rules.version,
            self.rules.rules.len()
        ));
        for r in &self.rules.rules {
            m.push_str(&format!(
                "  - [{}] {} · {} · {}\n",
                r.source.label(),
                r.id,
                r.name,
                r.confidence.key()
            ));
        }
        if let Some(snap) = &self.snapshot {
            m.push_str("- 空间图已扫描完成（以下摘要可直接使用；不要调用 clean.scan_start，它会重置当前扫描与清理建议）：\n");
            m.push_str(&rules_space_digest(snap));
        }
        m.push_str("\n");

        m.push_str("【目标与保守原则】\n");
        m.push_str("1. 找出「现有规则未覆盖、本机确实存在且占用可观、删除安全 / 可重建」的缓存、日志、临时、下载包、更新残留等目录，写成用户规则；也可以调整、完善已有用户规则（让参数更精确、风险更准确、impact 更清楚）。\n");
        m.push_str("2. 严禁涉及：聊天记录、登录态、Cookie、凭据、密钥、用户文档/图片/视频/项目源码、已安装程序本体、Windows 系统目录。不要把整个用户目录或宽泛目录（如 %USERPROFILE%、%LOCALAPPDATA%、%APPDATA% 本身）作为内容清理的 roots；不确定的宁可不加，或标 medium / high 且 default_selected=false。\n");
        m.push_str("3. 每条规则必须有实际观察依据（在 why 中写清目录路径与占用大小），impact 写清删除后的影响；不要编造不存在的目录。\n");
        m.push_str("4. 新增规则 id 必须以 `custom_` 开头，只能是小写字母 / 数字 / 下划线，长度 3–40，不能与已有 id 重复。\n");
        m.push_str("5. 常规期望新增或调整 3–8 条高质量规则即可；不要为凑数添加低价值规则。\n\n");

        m.push_str("【规则文件格式（schema v2）】\n");
        m.push_str("整文件结构：`{\"schema\":2,\"disabled\":[],\"rules\":[ ... ]}`，用 text.write 一次写入完整、合法的 JSON（不要分多次写）。\n");
        m.push_str("每条规则字段：id, name, category, confidence（\"safe\"|\"low\"|\"medium\"|\"high\"）, description, match, keep_names（字符串数组）, associated_apps（字符串数组）, default_selected, disposal（\"delete\" 用于可重建缓存/日志/临时；\"recycle\" 用于较个人化的文件）, why, impact, updated_at（\"" );
        m.push_str(&today);
        m.push_str("\"）。\n");
        m.push_str("default_selected：safe / low 通常 true，medium / high 必须 false。\n");
        m.push_str("match 的写法：\n");
        m.push_str("  - type=\"contents\"：清理 roots 下的每个直接子项（文件或目录整体算一个目标）；适合临时 / 日志 / 缓存目录，可配 min_age_hours、min_size_mb。\n");
        m.push_str("  - type=\"whitelist_dirs\"：在 roots 下最多 max_depth 层（默认 3）按目录名 dir_names（大小写不敏感）匹配并整体清理；keep_names 中的目录名一律跳过；适合已知应用缓存（如 Cache、GPUCache、Crashpad、CachedExtensionVSIXs 等）。\n");
        m.push_str("  - type=\"glob_files\"：在 roots 下最多 max_depth 层按 files（文件名通配符，仅支持 `*` 与 `?`）匹配文件。\n");
        m.push_str("  - roots 用环境变量写法：%LOCALAPPDATA%、%APPDATA%、%USERPROFILE%、%TEMP%、%PROGRAMDATA% 等，并尽量精确到应用/项目目录。\n\n");

        m.push_str("【工具调用流程（用现有接口，尽量并行批处理）】\n");
        m.push_str("- 第 1 轮（并行）：`text.read`（读取用户规则文件）、`clean.rules`、`clean.items`（limit=100, include_paths=false）、`clean.drives`、`clean.scan_status`。\n");
        m.push_str("- 第 2~N 轮（探索，每轮尽量并行多个调用）：用 `clean.treemap` 下钻占用大的目录（分别传不同 path，可一次发多个）；候选目录用 `files.list` / `files.stat` 核实存在与占用（不要用 files.search，较慢）。优先看 %LOCALAPPDATA%、%APPDATA%、%USERPROFILE% 下的应用目录、ProgramData、以及其他已扫描盘的大目录。\n");
        m.push_str("- 写规则：探索完成后，用一次 `text.write` 写入完整 rules.user.json（写入时会弹出权限确认，请等待用户允许；若用户拒绝就结束并说明）。\n");
        m.push_str("- 重载与刷新：调用 `clean.rules_update` 检查返回的 warnings 为空、rules 包含你写入的规则；若解析失败先修正再写；然后调用 `clean.analyze` 触发界面后台重新分析。\n");
        m.push_str("- 收尾：用中文总结——新增 / 调整了哪些规则（名称、置信度、预估可释放空间、观察依据）、哪些候选因风险未加入；提醒用户可在「清理规则」抽屉查看 / 停用。禁止调用 clean.run、clean.select、clean.plan、files.delete* 等删除或勾选类工具。\n");
        m
    }

    fn selected_letter_list(&self) -> Vec<String> {
        self.selected_drives.iter().map(|l| format!("{l}:")).collect()
    }

    pub fn ai_drives(&self) -> Value {
        let arr: Vec<Value> = self
            .drives
            .iter()
            .map(|d| {
                json!({
                    "letter": format!("{}:", d.letter),
                    "label": d.label,
                    "kind": d.kind_label,
                    "total": d.total,
                    "used": d.used,
                    "free": d.free,
                    "selectable": d.selectable,
                    "selected": self.selected_drives.contains(&d.letter),
                })
            })
            .collect();
        json!({"drives": arr, "selected": self.selected_letter_list()})
    }

    pub fn ai_start_scan(&mut self, drives: Option<Vec<String>>) -> Result<Value, String> {
        if self.cleaning {
            return Err("清理正在进行中，请等待完成".into());
        }
        if self.scanning {
            return Ok(json!({"started": true, "state": "scanning", "drives": self.selected_letter_list()}));
        }
        if let Some(list) = drives {
            let mut letters: Vec<char> = Vec::new();
            for raw in &list {
                let c = raw
                    .trim()
                    .trim_end_matches(':')
                    .chars()
                    .next()
                    .map(|c| c.to_ascii_uppercase())
                    .ok_or_else(|| format!("无效盘符：{raw}"))?;
                let ok = self.drives.iter().any(|d| d.letter == c && d.selectable);
                if !ok {
                    return Err(format!("磁盘 {c}: 不存在或不可扫描"));
                }
                if !letters.contains(&c) {
                    letters.push(c);
                }
            }
            if !letters.is_empty() {
                self.selected_drives = letters;
            }
        }
        if self.selected_drives.is_empty() {
            return Err("未选择任何磁盘；请先调用 clean.drives 查看可扫描的盘符并通过 drives 参数指定".into());
        }
        self.start_scan();
        if !self.scanning {
            return Err("扫描未能启动，请检查当前状态".into());
        }
        Ok(json!({"started": true, "state": "scanning", "drives": self.selected_letter_list()}))
    }

    pub fn ai_scan_status(&self) -> Value {
        if self.scanning {
            json!({
                "state": "scanning",
                "items": self.scan_progress.items,
                "bytes": self.scan_progress.bytes,
                "current": self.scan_progress.current,
                "drives": self.selected_letter_list(),
            })
        } else if let Some(snap) = &self.snapshot {
            json!({
                "state": "done",
                "items": snap.items,
                "elapsed_ms": snap.elapsed_ms,
                "drives": snap.selected_drives.iter().map(|l| format!("{l}:")).collect::<Vec<_>>(),
            })
        } else {
            json!({"state": "idle", "hint": "尚未扫描，请调用 clean.scan_start"})
        }
    }

    pub fn ai_treemap(&self, path: Option<&str>, limit: usize) -> Result<Value, String> {
        let Some(snap) = &self.snapshot else {
            return Ok(json!({
                "state": "no_scan",
                "hint": "尚未扫描完成：请先调用 clean.scan_start，再轮询 clean.scan_status 直到 state=done"
            }));
        };
        let limit = limit.clamp(1, 50);
        let focus = match path.map(str::trim).filter(|s| !s.is_empty() && *s != "*") {
            None => None,
            Some(p) => {
                let key = p.trim_end_matches('\\').to_ascii_lowercase();
                let found = snap.nodes.iter().find(|n| {
                    !n.path.as_os_str().is_empty()
                        && n.path
                            .to_string_lossy()
                            .trim_end_matches('\\')
                            .to_ascii_lowercase()
                            == key
                });
                match found {
                    Some(n) => Some(n.id),
                    None => return Err(format!("未找到路径：{p}")),
                }
            }
        };
        let mut child_ids = snap.children_of(focus);
        child_ids.sort_by(|a, b| {
            let sa = snap.node(*a).map(|n| n.size).unwrap_or(0);
            let sb = snap.node(*b).map(|n| n.size).unwrap_or(0);
            sb.cmp(&sa)
        });
        let total: u64 = match focus.and_then(|id| snap.node(id)) {
            Some(n) => n.size,
            None => snap.roots.iter().map(|r| r.used + r.free).sum(),
        };
        let children: Vec<Value> = child_ids
            .into_iter()
            .take(limit)
            .filter_map(|id| {
                let n = snap.node(id)?;
                let ci = clean::analyze::find_item_for_path(&self.items, &n.path);
                Some(json!({
                    "name": n.name,
                    "path": if n.kind == FileClass::Free { Value::Null } else { json!(n.path.to_string_lossy()) },
                    "size": n.size,
                    "files": n.files,
                    "kind": n.kind.key(),
                    "share": if total > 0 { ((n.size as f64 / total as f64) * 1000.0).round() / 1000.0 } else { 0.0 },
                    "has_children": !n.children.is_empty(),
                    "clean_item": ci.map(|i| json!({"id": i.id, "name": i.name, "confidence": confidence_key(i.confidence)})),
                }))
            })
            .collect();
        Ok(json!({
            "state": "done",
            "path": path,
            "total": total,
            "children": children,
        }))
    }

    pub fn ai_start_analyze(&mut self) -> Result<Value, String> {
        if self.scanning {
            return Err("扫描尚未完成，请先轮询 clean.scan_status 直到 state=done".into());
        }
        if self.cleaning {
            return Err("清理正在进行中，请等待完成".into());
        }
        if self.analyzing {
            return Ok(json!({"analyzing": true, "hint": "分析进行中，请稍后调用 clean.items"}));
        }
        self.start_analyze();
        Ok(json!({
            "started": self.analyzing,
            "analyzing": self.analyzing,
            "rules_version": self.rules.version,
            "hint": "分析在后台进行：稍后调用 clean.items 查看结果（analyzing=false 即完成）"
        }))
    }

    pub fn ai_items(
        &self,
        level: Option<&str>,
        limit: usize,
        include_paths: bool,
    ) -> Result<Value, String> {
        let filter = match level.map(str::trim) {
            None | Some("") | Some("all") => None,
            Some(raw) => Some(
                Confidence::parse(raw)
                    .ok_or_else(|| format!("无效置信度：{raw}（可选 safe/low/medium/high/all）"))?,
            ),
        };
        let limit = limit.clamp(1, 100);
        let filtered: Vec<&CleanItem> = self
            .items
            .iter()
            .filter(|it| filter.is_none_or(|c| c == it.confidence))
            .collect();
        let items: Vec<Value> = filtered
            .iter()
            .take(limit)
            .map(|it| {
                let mut v = json!({
                    "id": it.id,
                    "name": it.name,
                    "category": it.category,
                    "confidence": confidence_key(it.confidence),
                    "confidence_label": it.confidence.label(),
                    "size": it.size,
                    "files": it.files,
                    "path_count": it.targets.len(),
                    "apps": it.apps,
                    "default_selected": it.default_selected,
                    "disposal": it.disposal.key(),
                    "selected": self.selected_items.contains(&it.id),
                    "rule": it.rule_id,
                    "source": it.source.label(),
                    "updated_at": it.updated_at,
                });
                if include_paths {
                    v["paths"] = json!(it
                        .targets
                        .iter()
                        .take(20)
                        .map(|t| json!({"path": t.path.to_string_lossy(), "size": t.size, "is_dir": t.is_dir}))
                        .collect::<Vec<_>>());
                    v["more_paths"] = json!(it.targets.len().saturating_sub(20));
                }
                v
            })
            .collect();
        let state = if self.analyzing {
            "analyzing"
        } else if self.items.is_empty() {
            "empty"
        } else {
            "ready"
        };
        Ok(json!({
            "state": state,
            "analyzing": self.analyzing,
            "cleaning": self.cleaning,
            "rules_version": self.rules.version,
            "total": filtered.len(),
            "items": items,
            "hint": if self.analyzing { Some("分析进行中，请稍后重试") } else if state == "empty" { Some("尚未分析或没有可清理项：请先调用 clean.analyze") } else { None },
        }))
    }

    pub fn ai_item_detail(&self, id: &str) -> Result<Value, String> {
        let Some(it) = self.items.iter().find(|i| i.id == id) else {
            let available: Vec<&str> = self.items.iter().take(20).map(|i| i.id.as_str()).collect();
            return Err(format!(
                "未找到清理项「{id}」；可用 id：{}（如尚未分析请先调用 clean.analyze 再 clean.items）",
                if available.is_empty() { "无".to_string() } else { available.join(", ") }
            ));
        };
        let mut evidence: Vec<String> = Vec::new();
        evidence.push(format!(
            "规则 {}（来源：{}，更新：{}）",
            it.rule_id,
            it.source.label(),
            if it.updated_at.is_empty() { "—" } else { &it.updated_at }
        ));
        evidence.push(format!(
            "匹配 {} 个目标，合计 {}，{} 个文件",
            it.targets.len(),
            large_text::format_size(it.size),
            it.files
        ));
        if !it.why.is_empty() {
            evidence.push(format!("判定依据：{}", it.why));
        }
        if !it.impact.is_empty() {
            evidence.push(format!("删除后影响：{}", it.impact));
        }
        Ok(json!({
            "id": it.id,
            "name": it.name,
            "category": it.category,
            "description": it.description,
            "confidence": confidence_key(it.confidence),
            "confidence_label": it.confidence.label(),
            "size": it.size,
            "files": it.files,
            "apps": it.apps,
            "default_selected": it.default_selected,
            "selected": self.selected_items.contains(&it.id),
            "disposal": it.disposal.key(),
            "rule": it.rule_id,
            "source": it.source.label(),
            "updated_at": it.updated_at,
            "min_age": it.min_age_label,
            "why": it.why,
            "impact": it.impact,
            "evidence": evidence,
            "paths": it.targets.iter().take(20).map(|t| json!({
                "path": t.path.to_string_lossy(),
                "size": t.size,
                "files": t.files,
                "is_dir": t.is_dir,
            })).collect::<Vec<_>>(),
            "more_paths": it.targets.len().saturating_sub(20),
        }))
    }

    pub fn ai_select(&mut self, ids: &[String], selected: bool) -> Result<Value, String> {
        let mut unknown: Vec<String> = Vec::new();
        for id in ids {
            if !self.items.iter().any(|it| &it.id == id) {
                unknown.push(id.clone());
                continue;
            }
            if selected {
                self.selected_items.insert(id.clone());
            } else {
                self.selected_items.remove(id);
            }
        }
        if !unknown.is_empty() {
            return Err(format!("以下清理项不存在：{}", unknown.join(", ")));
        }
        self.confirm = None;
        let planned_bytes: u64 = self
            .items
            .iter()
            .filter(|it| self.selected_items.contains(&it.id))
            .map(|it| it.size)
            .sum();
        Ok(json!({
            "selected": self.selected_items.iter().cloned().collect::<Vec<_>>(),
            "count": self.selected_items.len(),
            "planned_bytes": planned_bytes,
        }))
    }

    pub fn ai_plan(&self, mode: Option<&str>) -> Result<Value, String> {
        let mode = match mode {
            None | Some("") => CleanMode::Auto,
            Some(raw) => CleanMode::parse(raw)
                .ok_or_else(|| format!("无效 mode：{raw}（可选 auto/recycle/permanent）"))?,
        };
        let selected: Vec<&CleanItem> = self
            .items
            .iter()
            .filter(|it| self.selected_items.contains(&it.id))
            .collect();
        let plan = clean::build_plan(&selected, mode);
        let items: Vec<Value> = selected
            .iter()
            .map(|it| {
                let action = clean::cleanup::action_for(it, mode);
                json!({
                    "id": it.id,
                    "name": it.name,
                    "size": it.size,
                    "disposal": it.disposal.key(),
                    "action": match action { clean::cleanup::TargetAction::Delete => "delete", clean::cleanup::TargetAction::Recycle => "recycle" },
                })
            })
            .collect();
        let preview: Vec<Value> = plan
            .targets
            .iter()
            .take(30)
            .map(|p| json!({
                "path": p.target.path.to_string_lossy(),
                "size": p.target.size,
                "action": match p.action { clean::cleanup::TargetAction::Delete => "delete", clean::cleanup::TargetAction::Recycle => "recycle" },
                "item": p.item_id,
            }))
            .collect();
        Ok(json!({
            "mode": mode.key(),
            "item_count": selected.len(),
            "target_count": plan.targets.len(),
            "bytes": plan.bytes,
            "files": plan.files,
            "delete_count": plan.delete_count,
            "recycle_count": plan.recycle_count,
            "items": items,
            "paths_preview": preview,
            "more_paths": plan.targets.len().saturating_sub(30),
            "hint": "执行前请确认；调用 clean.run 会经过权限确认",
        }))
    }

    pub fn ai_run(&mut self, mode: Option<&str>) -> Result<Value, String> {
        if self.scanning {
            return Err("扫描正在进行中，无法清理".into());
        }
        if self.analyzing {
            return Err("分析正在进行中，请等待 clean.items 就绪".into());
        }
        if self.cleaning {
            return Err("清理正在进行中".into());
        }
        let mode = match mode {
            None | Some("") => CleanMode::Auto,
            Some(raw) => CleanMode::parse(raw)
                .ok_or_else(|| format!("无效 mode：{raw}（可选 auto/recycle/permanent）"))?,
        };
        if self
            .items
            .iter()
            .all(|it| !self.selected_items.contains(&it.id))
        {
            return Err("清理篮为空：请先调用 clean.items 查看并按需 clean.select".into());
        }
        self.confirm = Some(mode);
        self.confirm_clean();
        if !self.cleaning {
            return Err(self
                .notice
                .clone()
                .unwrap_or_else(|| "未能开始清理".to_string()));
        }
        Ok(json!({
            "started": true,
            "mode": mode.key(),
            "items": self.cleaning_ids,
            "hint": "清理在后台执行（界面会显示确认弹窗进度）；稍后可用 clean.items 查看剩余项或向用户汇报界面提示",
        }))
    }

    pub fn ai_cancel(&mut self) -> Value {
        self.cancel();
        json!({"ok": true})
    }

    pub fn ai_rules(&self) -> Value {
        let rules: Vec<Value> = self
            .rules
            .rules
            .iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "name": r.name,
                    "confidence": confidence_key(r.confidence),
                    "enabled": r.enabled(),
                    "source": r.source.label(),
                    "updated_at": r.updated_at,
                    "roots": r.matcher.roots,
                })
            })
            .collect();
        json!({
            "version": self.rules.version,
            "updated_at": self.rules.updated_at,
            "warnings": self.rules.warnings,
            "count": rules.len(),
            "rules": rules,
        })
    }

    pub fn ai_rules_reload(&mut self) -> Value {
        self.reload_rules();
        let mut v = self.ai_rules();
        v["reloaded"] = json!(true);
        v["notice"] = json!(self.notice);
        v
    }
}


// ============================================================
// 空间图右键菜单：问 AI / 放大 / 上一级 / 复制路径（挂载于窗口根，坐标与鼠标一致）
// ============================================================

fn ctx_menu_row<F>(
    id: &'static str,
    icon: Option<Icon>,
    label: String,
    color: Hsla,
    ui: Ui,
    cx: &mut Context<Omall>,
    action: F,
) -> AnyElement
where
    F: Fn(&mut Omall, &mut Window, &mut Context<Omall>) + 'static,
{
    let mut row = div()
        .id(id)
        .h(px(30.))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(7.))
        .rounded(theme::radius_xs())
        .cursor_pointer()
        .hover(move |s| s.bg(ui.hover))
        .text_size(theme::text_meta())
        .font_weight(FontWeight::MEDIUM)
        .text_color(color);
    if let Some(ic) = icon {
        row = row.child(assets::icon(ic, 13., color));
    }
    row.child(label)
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            action(this, window, cx);
            cx.stop_propagation();
            cx.notify();
        }))
        .into_any_element()
}

impl Omall {
    /// 「AI 生成规则」：切到 AI 对话并自动发送任务提示词，让 AI 用现有工具分析磁盘占用、
    /// 写入 / 调整 `rules.user.json`，再热重载并刷新清理分析。
    fn ask_ai_generate_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clean.scanning || self.clean.snapshot.is_none() {
            self.clean.notice =
                Some(crate::i18n::t("请先完成磁盘扫描，再让 AI 生成规则").to_string());
            cx.notify();
            return;
        }
        if self.clean.cleaning {
            self.clean.notice =
                Some(crate::i18n::t("清理进行中，请等待完成后再生成规则").to_string());
            cx.notify();
            return;
        }
        if self.ai.is_active() {
            self.clean.notice = Some(
                crate::i18n::t("AI 正在处理当前对话，请等待完成或先停止后再生成规则").to_string(),
            );
            self.show_ai_tab(window, cx);
            cx.notify();
            return;
        }
        let prompt = self.clean.ai_rules_generation_prompt();
        self.clean.notice = Some(
            crate::i18n::t("已把磁盘占用与现有规则交给 AI：正在分析并生成 / 调整清理规则…")
                .to_string(),
        );
        self.clean.menu = None;
        self.show_ai_tab(window, cx);
        self.ai.send_text(prompt, cx);
        cx.notify();
    }

    /// 「问 AI」一个空间图节点：切到 AI 对话并自动发送带节点上下文的问题。
    fn ask_ai_about_node(&mut self, node_id: u32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snap) = self.clean.snapshot.clone() else {
            return;
        };
        let Some(node) = snap.node(node_id) else {
            return;
        };
        let name = node.name.clone();
        let path = node.path.clone();
        let path_text = path.to_string_lossy().into_owned();
        let size = node.size;
        let files = node.files;
        let kind_label = node.kind.label().to_string();
        // 占所在磁盘已用空间比例：沿父链找到磁盘根
        let mut pct_used = 0.0f32;
        let mut cur = Some(node_id);
        while let Some(id) = cur {
            let Some(n) = snap.node(id) else {
                break;
            };
            if n.parent == u32::MAX {
                if let Some(d) = snap.roots.iter().find(|r| r.root == id)
                    && d.used > 0
                {
                    pct_used = (size as f64 / d.used as f64 * 100.0) as f32;
                }
                break;
            }
            cur = Some(n.parent);
        }
        let hit = clean::analyze::find_item_for_path(&self.clean.items, &path).map(|it| {
            (
                it.id.clone(),
                it.name.clone(),
                it.confidence.label().to_string(),
                it.size,
            )
        });
        let ask = if let Some((item_id, item_name, conf, item_size)) = hit {
            format!(
                "该目录命中清理建议「{item_name}」（置信度 {conf}，预计可释放 {}）。请先调用 clean.item_detail {{\"id\":\"{item_id}\"}} 读取证据（路径、规则来源、为什么是这个置信度），再判断这个目录是否可以清理；",
                large_text::format_size(item_size)
            )
        } else {
            "当前清理建议里没有直接匹配它的规则。请先调用 clean.treemap（path 传该目录路径）查看它的子项构成；若子项命中清理建议，再用 clean.item_detail 核对证据；若整体不在可删除规则内，请明确说明「不在可删除规则内，不建议直接删除」，并解释它可能是什么、删除有什么风险；".to_string()
        };
        let prompt = format!(
            "我在磁盘清理的空间图里选中了「{name}」（路径：{path_text}，占用 {}，{} 个文件，类型：{kind_label}，占所在磁盘已用空间 {pct_used:.1}%）。请判断它是否可以清理：{ask}不要执行任何删除操作，只给出建议和依据。",
            large_text::format_size(size),
            files
        );
        self.show_ai_tab(window, cx);
        self.ai.send_text(prompt, cx);
    }

    pub(crate) fn render_clean_context_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.active != crate::app::Tab::Clean {
            return None;
        }
        let menu = self.clean.menu?;
        if self.clean.view != CleanView::Map
            || self.clean.rules_open
            || self.clean.confirm.is_some()
        {
            return None;
        }
        let snap = self.clean.snapshot.clone()?;
        let node = snap.node(menu.node)?;
        let style = {
            let prefs = cx.global::<Prefs>();
            prefs.style_for("clean", self.manifests.clean.style())
        };
        let colors = theme::content_colors(&style);
        let ui = Ui::from_colors(&colors);

        let node_id = node.id;
        let name = node.name.clone();
        let size_text = large_text::format_size(node.size);
        let files_text = crate::i18n::tf("{n} 个文件", &[("n", &node.files.to_string())]);
        let path_text = node.path.to_string_lossy().into_owned();
        let has_children = !node.children.is_empty() && node.kind != FileClass::Free;
        let parent_id = if node.parent == u32::MAX {
            None
        } else {
            Some(node.parent)
        };

        let win = window.bounds().size;
        let x = menu.x.clamp(4.0, (win.width.as_f32() - 236.0).max(4.0));
        let y = menu.y.clamp(4.0, (win.height.as_f32() - 230.0).max(4.0));

        let mut rows: Vec<AnyElement> = Vec::new();
        rows.push(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .px(px(9.))
                .pt(px(6.))
                .pb(px(6.))
                .child(
                    div()
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui.ink)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(crate::i18n::s(&name)),
                )
                .child(
                    div()
                        .text_size(theme::text_micro())
                        .text_color(ui.muted)
                        .child(format!("{size_text} · {files_text}")),
                )
                .into_any_element(),
        );
        rows.push(
            div()
                .h(px(1.))
                .mx(px(5.))
                .mb(px(3.))
                .bg(ui.line)
                .into_any_element(),
        );
        rows.push(ctx_menu_row(
            "clean-ctx-ask-ai",
            Some(Icon::Ai),
            crate::i18n::t("问 AI：这个能清理吗").to_string(),
            ui.accent,
            ui,
            cx,
            move |this, window, cx| {
                this.clean.menu = None;
                this.ask_ai_about_node(node_id, window, cx);
            },
        ));
        if node.kind != FileClass::Free {
            let zoom_label = if has_children {
                crate::i18n::t("放大查看（双击）").to_string()
            } else {
                crate::i18n::t("重新向下扫描此文件夹（双击）").to_string()
            };
            rows.push(ctx_menu_row(
                "clean-ctx-zoom",
                Some(Icon::Search),
                zoom_label,
                ui.ink,
                ui,
                cx,
                move |this, _window, _cx| {
                    this.clean.menu = None;
                    this.clean.activate_node(node_id);
                },
            ));
        }
        if let Some(pid) = parent_id {
            rows.push(ctx_menu_row(
                "clean-ctx-parent",
                Some(Icon::Up),
                crate::i18n::t("返回上一级").to_string(),
                ui.ink,
                ui,
                cx,
                move |this, _window, _cx| {
                    this.clean.menu = None;
                    this.clean.focus = Some(pid);
                    this.clean.selected_node = Some(node_id);
                },
            ));
        }
        if !path_text.is_empty() {
            let copy_path = path_text.clone();
            rows.push(ctx_menu_row(
                "clean-ctx-copy",
                Some(Icon::Copy),
                crate::i18n::t("复制路径").to_string(),
                ui.ink,
                ui,
                cx,
                move |this, _window, _cx| {
                    this.clean.menu = None;
                    let ok = crate::files::set_clipboard_text(&copy_path).is_ok();
                    this.clean.notice = Some(if ok {
                        crate::i18n::t("已复制路径").to_string()
                    } else {
                        crate::i18n::t("复制路径失败").to_string()
                    });
                },
            ));
        }

        let backdrop = div()
            .id("clean-ctx-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.clean.menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.clean.menu = None;
                    cx.notify();
                }),
            );

        let card = div()
            .id("clean-ctx-menu")
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(228.))
            .p(px(5.))
            .rounded(theme::radius_md())
            .border_1()
            .border_color(ui.line)
            .bg(ui.card)
            .flex()
            .flex_col()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .children(rows);

        Some(
            div()
                .id("clean-ctx-layer")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .child(backdrop)
                .child(card)
                .into_any_element(),
        )
    }
}
