//! 剪贴板历史视图：搜索、置顶、删除、清空与一键复制回系统剪贴板。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::clipboard::{self, ClipItem, ClipKind};
use crate::theme;

struct RowVisual {
    icon: Icon,
}

fn kind_visual(kind: ClipKind) -> RowVisual {
    match kind {
        ClipKind::Text => RowVisual { icon: Icon::Text },
        ClipKind::Link => RowVisual { icon: Icon::Link },
        ClipKind::Image => RowVisual { icon: Icon::Image },
        ClipKind::Files => RowVisual { icon: Icon::Files },
    }
}

fn row_matches(item: &ClipItem, q_lower: &str) -> bool {
    if q_lower.is_empty() {
        return true;
    }
    if item.preview.to_lowercase().contains(q_lower) {
        return true;
    }
    if let Some(text) = &item.text
        && text.to_lowercase().contains(q_lower)
    {
        return true;
    }
    item.files
        .iter()
        .any(|f| f.to_lowercase().contains(q_lower))
}

pub struct ClipboardState {
    pub input: Entity<InputState>,
    pub query: String,
    pub items: Vec<ClipItem>,
    version: u64,
    pub notice: Option<String>,
    pub file_name: String,
    _sub: Subscription,
    image_cache: HashMap<String, Option<Arc<Image>>>,
    pending_image_release: Vec<Arc<Image>>,
    confirm_clear: bool,
}

impl ClipboardState {
    pub fn new(window: &mut Window, cx: &mut Context<Omall>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("搜索剪贴板…")));
        let sub = cx.subscribe_in(
            &input,
            window,
            |this: &mut Omall, input, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.clipboard.query = input.read(cx).value().to_string();
                    this.clipboard.confirm_clear = false;
                    cx.notify();
                }
            },
        );
        Self {
            input,
            query: String::new(),
            items: Vec::new(),
            version: u64::MAX,
            notice: None,
            file_name: "剪贴板".into(),
            _sub: sub,
            image_cache: HashMap::new(),
            pending_image_release: Vec::new(),
            confirm_clear: false,
        }
    }

    pub fn refresh(&mut self) {
        let (version, items) = clipboard::history_snapshot();
        self.version = version;
        self.items = items;
        let blobs: Vec<String> = self
            .items
            .iter()
            .filter_map(|it| it.image_blob.clone())
            .collect();
        let mut dropped = Vec::new();
        self.image_cache.retain(|blob, handle| {
            let keep = blobs.iter().any(|b| b == blob);
            if !keep && let Some(img) = handle.take() {
                dropped.push(img);
            }
            keep
        });
        self.pending_image_release.extend(dropped);
    }

    pub fn drain_image_releases(&mut self, cx: &mut App) {
        for img in self.pending_image_release.drain(..) {
            img.release_asset(cx);
        }
    }

    pub fn ensure_loaded(&mut self) {
        if self.version == u64::MAX {
            self.refresh();
        }
    }

    /// 轮询历史版本变化；有变化返回 true。
    pub fn poll(&mut self) -> bool {
        if clipboard::version() != self.version {
            self.refresh();
            return true;
        }
        false
    }

    pub fn shutdown(&mut self, window: &mut Window, cx: &mut App) {
        self.items.clear();
        for (_, handle) in self.image_cache.drain() {
            if let Some(img) = handle {
                self.pending_image_release.push(img);
            }
        }
        self.drain_image_releases(cx);
        self.query.clear();
        self.input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.notice = None;
        self.confirm_clear = false;
        self.version = u64::MAX;
    }

    fn thumb_for_blob(&mut self, blob: &str) -> Option<Arc<Image>> {
        if !self.image_cache.contains_key(blob) {
            let handle = clipboard::image_bytes(blob)
                .map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Png, bytes)));
            self.image_cache.insert(blob.to_string(), handle);
        }
        self.image_cache.get(blob).cloned().flatten()
    }
}

impl Omall {
    pub fn render_clipboard(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.clipboard.drain_image_releases(cx);
        self.clipboard.ensure_loaded();
        let panel = theme::panel_bg();
        let card_bg = theme::card();
        let line = theme::stroke();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let soft = theme::hover_strong();

        let paused = clipboard::is_paused();
        let query_input = self.clipboard.input.clone();
        let search_bar = div()
            .w(px(280.))
            .h(px(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(theme::radius_xs())
            .bg(theme::panel_bg())
            .border_1()
            .border_color(line)
            .child(assets::icon(Icon::Search, 13., ink2.opacity(0.75)))
            .child(
                Input::new(&query_input)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h(px(24.))
                    .text_size(theme::text_ui()),
            );

        let pause_label = if paused {
            "继续监听"
        } else {
            "暂停监听"
        };
        let pause_btn = div()
            .id("clipboard-pause")
            .h(px(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(if paused { accent.opacity(0.35) } else { line })
            .cursor_pointer()
            .bg(if paused {
                accent.opacity(0.06)
            } else {
                theme::panel_bg()
            })
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(if paused { accent } else { ink })
            .hover(|s| s.bg(card_bg))
            .child(assets::icon(
                if paused { Icon::Play } else { Icon::Pause },
                12.,
                if paused { accent } else { ink2 },
            ))
            .child(crate::i18n::t(pause_label))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                let next = !clipboard::is_paused();
                clipboard::set_paused(next);
                this.clipboard.notice = Some(if next {
                    crate::i18n::t("已暂停监听剪贴板").to_string()
                } else {
                    crate::i18n::t("已恢复监听剪贴板").to_string()
                });
                cx.notify();
            }));

        let confirming = self.clipboard.confirm_clear;
        let clear_btn = div()
            .id("clipboard-clear")
            .h(px(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(if confirming {
                theme::danger().opacity(0.35)
            } else {
                line
            })
            .cursor_pointer()
            .bg(if confirming {
                theme::danger().opacity(0.06)
            } else {
                theme::panel_bg()
            })
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(if confirming { theme::danger() } else { ink })
            .hover(|s| s.bg(card_bg))
            .child(assets::icon(
                Icon::Trash,
                12.,
                if confirming { theme::danger() } else { ink2 },
            ))
            .child(crate::i18n::t(if confirming {
                "确认清空"
            } else {
                "清空全部"
            }))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                if this.clipboard.confirm_clear {
                    clipboard::clear_all();
                    this.clipboard.confirm_clear = false;
                    this.clipboard.refresh();
                    this.clipboard.notice = Some(crate::i18n::t("已清空剪贴板历史").to_string());
                } else {
                    this.clipboard.confirm_clear = true;
                    this.clipboard.notice =
                        Some(crate::i18n::t("再次点击确认清空全部剪贴板历史").to_string());
                }
                cx.notify();
            }));

        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(crate::i18n::t("剪贴板")),
                    )
                    .child(div().text_size(theme::text_meta()).text_color(ink2).child(
                        crate::i18n::t(if paused {
                            "监听已暂停；点击「继续监听」恢复自动记录"
                        } else {
                            "自动记录复制的文本、链接、图片与文件列表；点击条目即可复制回剪贴板"
                        }),
                    )),
            )
            .child(div().flex_1())
            .child(search_bar)
            .child(pause_btn)
            .child(clear_btn);

        let q_lower = self.clipboard.query.trim().to_lowercase();
        let filtered: Vec<usize> = self
            .clipboard
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| row_matches(it, &q_lower))
            .map(|(idx, _)| idx)
            .collect();
        let total = self.clipboard.items.len();
        let shown = filtered.len();
        let count_text = if self.clipboard.query.trim().is_empty() {
            crate::i18n::clipboard_total(total)
        } else {
            crate::i18n::clipboard_matched(shown, total)
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        if filtered.is_empty() {
            let (icon, title, desc) = if total == 0 {
                (
                    Icon::Clipboard,
                    "暂无剪贴板记录",
                    "复制文本、图片或文件后会自动保存在本机；历史文件位于 %APPDATA%\\omall\\clipboard",
                )
            } else {
                (Icon::Search, "没有匹配的记录", "试试调整搜索关键词")
            };
            rows.push(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .child(assets::icon(icon, 38., ink2))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(crate::i18n::t(title)),
                    )
                    .child(
                        div()
                            .max_w(px(480.))
                            .text_size(theme::text_meta())
                            .line_height(relative(1.6))
                            .text_color(ink2)
                            .child(crate::i18n::t(desc)),
                    )
                    .into_any_element(),
            );
        }
        for idx in filtered {
            let (hash, kind, pinned, created_at, bytes, preview, image_blob) = {
                let item = &self.clipboard.items[idx];
                (
                    item.hash.clone(),
                    item.kind,
                    item.pinned,
                    item.created_at,
                    item.bytes,
                    item.preview.clone(),
                    item.image_blob.clone(),
                )
            };
            let visual = kind_visual(kind);
            let hash_copy = hash.clone();
            let hash_pin = hash.clone();
            let hash_del = hash.clone();
            let created = UNIX_EPOCH + Duration::from_secs(created_at.max(0) as u64);
            let time_text = crate::views::files::format_relative_time(Some(created));
            let size_text = crate::views::format_size(bytes as usize);
            let thumb = if kind == ClipKind::Image {
                image_blob
                    .as_deref()
                    .and_then(|blob| self.clipboard.thumb_for_blob(blob))
            } else {
                None
            };
            let kind_label = match kind {
                ClipKind::Text => crate::i18n::t("文本"),
                ClipKind::Link => crate::i18n::t("链接"),
                ClipKind::Image => crate::i18n::t("图片"),
                ClipKind::Files => crate::i18n::t("文件"),
            };
            let row = div()
                .id(SharedString::from(format!("clip-row-{hash}")))
                .w_full()
                .min_h(px(44.))
                .px(theme::space_sm())
                .py(px(5.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(theme::radius_xs())
                .cursor_pointer()
                .hover(move |s| s.bg(card_bg))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    match clipboard::copy_hash_to_clipboard(&hash_copy, kind) {
                        Ok(()) => {
                            this.clipboard.notice =
                                Some(crate::i18n::t("已复制到剪贴板").to_string());
                        }
                        Err(e) => {
                            this.clipboard.notice =
                                Some(format!("{}：{e}", crate::i18n::t("复制失败")));
                        }
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(30.))
                        .h(px(30.))
                        .flex_shrink_0()
                        .rounded(theme::radius_xs())
                        .bg(theme::card())
                        .border_1()
                        .border_color(line)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when_some(thumb, |d, handle| {
                            d.child(
                                img(handle)
                                    .w(px(30.))
                                    .h(px(30.))
                                    .rounded(theme::radius_xs()),
                            )
                        })
                        .when(kind != ClipKind::Image, |d| {
                            d.child(assets::icon(visual.icon, 15., ink2))
                        }),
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
                                .text_size(theme::text_label())
                                .text_color(ink)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(preview),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(theme::text_caption())
                                .text_color(ink2)
                                .child(crate::i18n::t(kind_label))
                                .child("·")
                                .child(size_text)
                                .child("·")
                                .child(time_text),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("clip-pin-{hash_pin}")))
                        .w(px(26.))
                        .h(px(26.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .when(pinned, |d| d.bg(accent.opacity(0.14)))
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(
                            Icon::Pin,
                            13.,
                            if pinned { accent } else { ink2 },
                        ))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            clipboard::set_pinned(&hash_pin, kind, !pinned);
                            this.clipboard.refresh();
                            this.clipboard.notice = Some(
                                crate::i18n::t(if pinned {
                                    "已取消置顶"
                                } else {
                                    "已置顶"
                                })
                                .to_string(),
                            );
                            cx.stop_propagation();
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("clip-del-{hash_del}")))
                        .w(px(26.))
                        .h(px(26.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Trash, 13., ink2))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            clipboard::remove_item(&hash_del, kind);
                            this.clipboard.refresh();
                            this.clipboard.notice = Some(crate::i18n::t("已删除").to_string());
                            cx.stop_propagation();
                            cx.notify();
                        })),
                );
            let _ = hash_copy;
            rows.push(row.into_any_element());
        }

        let notice_el = self.clipboard.notice.clone().map(|msg| {
            div()
                .mb(px(6.))
                .text_size(theme::text_meta())
                .text_color(accent)
                .child(msg)
                .into_any_element()
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(panel)
            .p(px(18.))
            .gap(px(10.))
            .child(header)
            .children(notice_el)
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(ink2)
                    .child(count_text),
            )
            .child(
                div()
                    .id("clipboard-list")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .rounded(theme::radius_lg())
                    .bg(card_bg)
                    .border_1()
                    .border_color(line)
                    .overflow_y_scroll()
                    .p(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(rows),
            )
            .into_any_element()
    }
}
