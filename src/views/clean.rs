//! 系统清理视图：展示用户级可清理分类，支持扫描、勾选、二次确认后清理。

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::clean::{self, CategoryResult};
use crate::large_text;
use crate::prefs::Prefs;
use crate::theme;

enum ScanEvent {
    Category(CategoryResult),
    Done,
}

pub struct CleanState {
    pub file_name: String,
    pub results: Vec<CategoryResult>,
    pub scanning: bool,
    pub cleaning: bool,
    pub selected: HashSet<String>,
    pub expanded: HashSet<String>,
    pub confirm_clean: bool,
    pub notice: Option<String>,
    scanned_once: bool,
    scan_rx: Option<Receiver<ScanEvent>>,
    clean_rx: Option<Receiver<clean::CleanOutcome>>,
    cancel: Arc<AtomicBool>,
}

impl CleanState {
    pub fn new() -> Self {
        Self {
            file_name: "系统清理".into(),
            results: Vec::new(),
            scanning: false,
            cleaning: false,
            selected: HashSet::new(),
            expanded: HashSet::new(),
            confirm_clean: false,
            notice: None,
            scanned_once: false,
            scan_rx: None,
            clean_rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_active(&self) -> bool {
        self.scanning || self.cleaning
    }

    pub fn ensure_started(&mut self) {
        if !self.scanned_once && !self.scanning {
            self.start_scan();
        }
    }

    pub fn start_scan(&mut self) {
        if self.scanning || self.cleaning {
            return;
        }
        self.scanned_once = true;
        self.scanning = true;
        self.results.clear();
        self.selected.clear();
        self.expanded.clear();
        self.confirm_clean = false;
        self.notice = None;
        self.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.scan_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-clean-scan".into())
            .spawn(move || {
                let categories = clean::categories();
                for rule in categories {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let result = clean::scan_category(rule, &cancel);
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    if tx.send(ScanEvent::Category(result)).is_err() {
                        return;
                    }
                }
                let _ = tx.send(ScanEvent::Done);
            });
    }

    pub fn request_clean(&mut self) {
        if self.scanning || self.cleaning {
            return;
        }
        if self.selected.is_empty() {
            self.notice = Some("请先勾选要清理的分类".into());
            return;
        }
        let has_targets = self
            .results
            .iter()
            .any(|r| self.selected.contains(&r.key) && !r.targets.is_empty());
        if !has_targets {
            self.notice = Some("所选分类没有可清理项".into());
            return;
        }
        self.notice = None;
        self.confirm_clean = true;
    }

    pub fn cancel_clean(&mut self) {
        self.confirm_clean = false;
    }

    pub fn start_clean(&mut self) {
        if self.scanning || self.cleaning {
            return;
        }
        self.confirm_clean = false;
        let mut targets = Vec::new();
        for result in &self.results {
            if self.selected.contains(&result.key) {
                targets.extend(result.targets.iter().cloned());
            }
        }
        if targets.is_empty() {
            self.notice = Some("所选分类没有可清理项".into());
            return;
        }
        self.cleaning = true;
        self.notice = None;
        self.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.clean_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-clean-run".into())
            .spawn(move || {
                let outcome = clean::clean_targets(targets, &cancel);
                let _ = tx.send(outcome);
            });
    }

    /// 取消进行中的扫描/清理并释放结果（功能关闭或关闭清理标签时调用）。
    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.scanning = false;
        self.cleaning = false;
        self.scan_rx = None;
        self.clean_rx = None;
        self.confirm_clean = false;
        self.results.clear();
        self.selected.clear();
        self.expanded.clear();
        self.notice = None;
        self.scanned_once = false;
    }

    pub fn toggle_selected(&mut self, key: &str) {
        if !self.selected.remove(key) {
            self.selected.insert(key.to_string());
        }
        self.confirm_clean = false;
    }

    pub fn toggle_expanded(&mut self, key: &str) {
        if !self.expanded.remove(key) {
            self.expanded.insert(key.to_string());
        }
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut events: Vec<ScanEvent> = Vec::new();
        let mut scan_disconnected = false;
        if let Some(rx) = &self.scan_rx {
            loop {
                match rx.try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        scan_disconnected = true;
                        break;
                    }
                }
            }
        }
        let mut scan_done = scan_disconnected;
        for ev in events {
            match ev {
                ScanEvent::Category(result) => {
                    if !self.results.iter().any(|r| r.key == result.key) {
                        self.results.push(result);
                        changed = true;
                    }
                }
                ScanEvent::Done => {
                    scan_done = true;
                }
            }
        }
        if scan_done && self.scanning {
            self.scanning = false;
            self.scan_rx = None;
            self.results.sort_by(|a, b| b.total_size.cmp(&a.total_size));
            changed = true;
        }

        let mut outcome = None;
        let mut clean_disconnected = false;
        if let Some(rx) = &self.clean_rx {
            match rx.try_recv() {
                Ok(o) => outcome = Some(o),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => clean_disconnected = true,
            }
        }
        if let Some(o) = outcome {
            self.clean_rx = None;
            self.cleaning = false;
            changed = true;
            let summary = if o.failed > 0 {
                format!(
                    "已清理 {} 项（{} 个文件），释放 {}；{} 项因占用或无权限失败{}",
                    o.removed_items,
                    o.removed_files,
                    large_text::format_size(o.freed_bytes),
                    o.failed,
                    o.first_error
                        .as_ref()
                        .map(|e| format!("（{e}）"))
                        .unwrap_or_default()
                )
            } else {
                format!(
                    "已清理 {} 项（{} 个文件），释放 {}",
                    o.removed_items,
                    o.removed_files,
                    large_text::format_size(o.freed_bytes)
                )
            };
            self.start_scan();
            self.notice = Some(summary);
        } else if clean_disconnected && self.cleaning {
            self.clean_rx = None;
            self.cleaning = false;
            self.notice = Some("清理线程意外退出".into());
            changed = true;
        }
        changed
    }
}

fn risk_label(risk: u8) -> &'static str {
    match risk {
        0 | 1 => crate::i18n::t("安全"),
        2 => crate::i18n::t("需谨慎"),
        _ => crate::i18n::t("较高风险"),
    }
}

impl Omall {
    pub fn render_clean(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest = &self.manifests.clean;
        let style = cx.global::<Prefs>().style_for("clean", manifest.style());
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let softer = colors.softer;

        let scanning = self.clean.scanning;
        let cleaning = self.clean.cleaning;
        let confirm_clean = self.clean.confirm_clean;
        let results = self.clean.results.clone();
        let selected = self.clean.selected.clone();
        let expanded = self.clean.expanded.clone();
        let notice = self.clean.notice.clone();

        let total_size: u64 = results.iter().map(|r| r.total_size).sum();
        let total_files: u64 = results.iter().map(|r| r.file_count).sum();
        let selected_size: u64 = results
            .iter()
            .filter(|r| selected.contains(&r.key))
            .map(|r| r.total_size)
            .sum();
        let selected_cats = results.iter().filter(|r| selected.contains(&r.key)).count();
        let has_selected = selected_cats > 0 && !scanning && !cleaning;

        let scan_btn = div()
            .id("clean-scan-btn")
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(theme::stroke())
            .cursor_pointer()
            .bg(theme::panel_bg())
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::ink())
            .hover(|s| s.bg(theme::card()))
            .child(assets::icon(Icon::Refresh, 13., theme::ink2()))
            .child(crate::i18n::t(if scanning {
                "正在扫描…"
            } else if results.is_empty() {
                "开始扫描"
            } else {
                "重新扫描"
            }))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.clean.start_scan();
                cx.notify();
            }));

        let (clean_bg, clean_hover, clean_fg, clean_border) = if has_selected {
            (
                theme::success(),
                theme::success_press(),
                theme::hex(0xffffff),
                theme::success(),
            )
        } else {
            (theme::card(), theme::card(), muted, line)
        };
        let clean_btn = div()
            .id("clean-clean-btn")
            .h(px(28.))
            .px(px(11.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(clean_border)
            .when(has_selected, |d| d.cursor_pointer())
            .bg(clean_bg)
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(clean_fg)
            .when(has_selected, move |d| d.hover(move |s| s.bg(clean_hover)))
            .child(assets::icon(Icon::Trash, 13., clean_fg))
            .child(if cleaning {
                crate::i18n::cleaning().to_string()
            } else if selected_cats > 0 {
                crate::i18n::clean_selected(selected_cats, &large_text::format_size(selected_size))
            } else {
                crate::i18n::t("清理所选").to_string()
            })
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.clean.request_clean();
                cx.notify();
            }));

        let summary = if scanning {
            crate::i18n::t("正在扫描当前用户可写的缓存与临时目录…").to_string()
        } else if results.is_empty() {
            crate::i18n::t("尚未扫描").to_string()
        } else {
            crate::i18n::scan_summary(
                results.len(),
                total_files as usize,
                &large_text::format_size(total_size),
            )
        };

        let mut header_children: Vec<AnyElement> = Vec::new();
        header_children.push(
            div()
                .flex()
                .items_center()
                .gap(theme::space_md())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .text_size(px(19.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink)
                                .child(crate::i18n::t("系统清理")),
                        )
                        .child(div().text_size(theme::text_meta()).text_color(muted).child(
                            crate::i18n::t(
                                "仅扫描当前用户可写目录（无需管理员权限），清理前会二次确认",
                            ),
                        )),
                )
                .child(div().flex_1())
                .child(scan_btn)
                .child(clean_btn)
                .into_any_element(),
        );
        header_children.push(
            div()
                .text_size(theme::text_meta())
                .text_color(muted)
                .child(summary)
                .into_any_element(),
        );

        let mut list_children: Vec<AnyElement> = Vec::new();
        if results.is_empty() && !scanning {
            list_children.push(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .child(assets::icon(Icon::Clean, 40., muted))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(crate::i18n::t("点击「开始扫描」检查可清理缓存")),
                    )
                    .child(
                        div()
                            .max_w(px(520.))
                            .text_size(theme::text_meta())
                            .line_height(relative(1.6))
                            .text_color(muted)
                            .child(crate::i18n::t("覆盖用户临时文件、浏览器缓存、AI 工具缓存、社交软件缓存、GPU 着色器缓存与崩溃转储；不会触碰聊天记录、登录状态与个人文件。")),
                    )
                    .into_any_element(),
            );
        }
        for result in results.iter() {
            let key = result.key.clone();
            let key_check = key.clone();
            let key_expand = key.clone();
            let is_sel = selected.contains(&key);
            let is_expanded = expanded.contains(&key);
            let risk = risk_label(result.risk);
            let risk_color = if result.risk <= 1 {
                theme::success_press()
            } else {
                theme::warning()
            };

            let checkbox = div()
                .id(SharedString::from(format!("clean-check-{key}")))
                .w(px(15.))
                .h(px(15.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(if is_sel { accent } else { line })
                .when(is_sel, move |d| d.bg(accent))
                .cursor_pointer()
                .when(is_sel, |d| {
                    d.child(
                        div()
                            .text_size(theme::text_meta())
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::hex(0xffffff))
                            .child("✓"),
                    )
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.clean.toggle_selected(&key_check);
                    cx.notify();
                    cx.stop_propagation();
                }));

            let mut card = div()
                .id(SharedString::from(format!("clean-cat-{key}")))
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(14.))
                .py(px(11.))
                .rounded(theme::radius_sm())
                .bg(theme::panel_bg())
                .border_1()
                .border_color(if is_sel { accent } else { line })
                .cursor_pointer()
                .hover(move |s| s.bg(softer))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.clean.toggle_expanded(&key_expand);
                    cx.notify();
                }));

            let header_row = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(checkbox)
                .child(
                    div()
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
                                .child(
                                    div()
                                        .text_size(theme::text_label())
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(ink)
                                        .child(crate::i18n::s(&result.name)),
                                )
                                .child(
                                    div()
                                        .px(px(6.))
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(risk_color.opacity(0.14))
                                        .text_size(theme::text_micro())
                                        .text_color(risk_color)
                                        .child(risk),
                                ),
                        )
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .line_height(relative(1.5))
                                .text_color(muted)
                                .child(crate::i18n::s(&result.description)),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(theme::text_label())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if result.total_size > 0 { ink } else { muted })
                                .child(large_text::format_size(result.total_size)),
                        )
                        .child(
                            div()
                                .text_size(theme::text_caption())
                                .text_color(muted)
                                .child(crate::i18n::category_counts(
                                    result.file_count as usize,
                                    result.targets.len(),
                                )),
                        ),
                )
                .child(assets::icon(
                    if is_expanded {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    },
                    14.,
                    muted,
                ));
            card = card.child(header_row);

            if is_expanded {
                let mut detail: Vec<AnyElement> = Vec::new();
                let shown = result.targets.len().min(40);
                for target in result.targets.iter().take(shown) {
                    detail.push(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::space_sm())
                            .h(px(24.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(theme::text_caption())
                                    .text_color(ink)
                                    .font_family(theme::FONT_MONO)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(target.path.to_string_lossy().into_owned()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(theme::text_caption())
                                    .text_color(muted)
                                    .child(large_text::format_size(target.size)),
                            )
                            .into_any_element(),
                    );
                }
                if result.targets.is_empty() {
                    detail.push(
                        div()
                            .text_size(theme::text_meta())
                            .text_color(muted)
                            .child(crate::i18n::t("未在当前用户目录找到该分类的缓存"))
                            .into_any_element(),
                    );
                } else if result.targets.len() > shown {
                    detail.push(
                        div()
                            .text_size(theme::text_caption())
                            .text_color(muted)
                            .child(crate::i18n::more_targets(shown, result.targets.len()))
                            .into_any_element(),
                    );
                }
                card = card.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .p(theme::space_sm())
                        .rounded(theme::radius_sm())
                        .bg(softer)
                        .children(detail),
                );
            }
            list_children.push(card.into_any_element());
        }

        let mut children: Vec<AnyElement> = Vec::new();
        children.push(
            div()
                .flex()
                .flex_col()
                .gap(theme::space_sm())
                .children(header_children)
                .into_any_element(),
        );
        if let Some(msg) = notice {
            children.push(
                div()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(theme::radius_sm())
                    .bg(theme::accent_soft())
                    .text_size(theme::text_meta())
                    .text_color(accent)
                    .child(msg)
                    .into_any_element(),
            );
        }
        if confirm_clean {
            children.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(theme::space_md())
                    .py(px(9.))
                    .rounded(theme::radius_sm())
                    .bg(theme::warning().opacity(0.10))
                    .border_1()
                    .border_color(theme::warning().opacity(0.32))
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::text_meta())
                            .text_color(ink)
                            .child(crate::i18n::confirm_clean(
                                selected_cats,
                                &large_text::format_size(selected_size),
                            )),
                    )
                    .child(
                        div()
                            .id("clean-confirm-yes")
                            .h(px(28.))
                            .px(theme::space_md())
                            .flex()
                            .items_center()
                            .rounded(theme::radius_sm())
                            .cursor_pointer()
                            .bg(theme::danger())
                            .text_size(theme::text_meta())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::hex(0xffffff))
                            .hover(|s| s.opacity(0.86))
                            .child(crate::i18n::t("确认清理"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.clean.start_clean();
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("clean-confirm-no")
                            .h(px(28.))
                            .px(theme::space_md())
                            .flex()
                            .items_center()
                            .rounded(theme::radius_sm())
                            .cursor_pointer()
                            .bg(softer)
                            .text_size(theme::text_meta())
                            .text_color(ink)
                            .hover(|s| s.bg(line))
                            .child(crate::i18n::t("取消"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.clean.cancel_clean();
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        children.push(
            div()
                .id("clean-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(theme::space_sm())
                .children(list_children)
                .into_any_element(),
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden()
            .p(theme::space_lg())
            .gap(theme::space_md())
            .children(children)
            .into_any_element()
    }
}
