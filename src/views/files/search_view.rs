use super::*;
use gpui_kit::component::scroll::ScrollableElement;

impl Omall {
    /// 搜索范围与提示面板（搜索框非空时显示在顶栏下方）。
    pub(super) fn render_files_search_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ink = theme::ink();
        let muted = theme::ink2();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let accent = theme::accent();
        let card = theme::card();
        let scope = self.files.search_scope;
        let query = self.files.active_pane().query.clone();
        let parsed = self.files.parsed_query();
        let running = self.files.search_running;
        let count = self.files.search_results.len();

        let scope_btn = |s: crate::search::SearchScope| {
            let active = scope == s;
            div()
                .id(SharedString::from(format!("files-search-scope-{:?}", s)))
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(theme::radius_xs())
                .cursor_pointer()
                .text_size(theme::text_caption())
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .when(active, |d| d.bg(accent.opacity(0.16)).text_color(accent))
                .when(!active, |d| {
                    d.text_color(muted).hover(move |st| st.bg(soft))
                })
                .child(s.label())
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.files.set_search_scope(s);
                    cx.notify();
                }))
        };
        let filters_summary = {
            let mut parts: Vec<String> = Vec::new();
            if !parsed.types.is_empty() {
                parts.push(format!("type:{}", parsed.types.join(";")));
            }
            if !parsed.ext.is_empty() {
                parts.push(format!("ext:{}", parsed.ext.join(";")));
            }
            if parsed.size.is_some() {
                parts.push(format!("size:{}", query_len_hint(&query, "size:")));
            }
            if parsed.modified.is_some() {
                parts.push(format!("dm:{}", query_len_hint(&query, "dm:")));
            }
            if parsed.kind_folder {
                parts.push("folder:".into());
            }
            if parsed.kind_file {
                parts.push("file:".into());
            }
            if let Some(c) = parsed.content_needle() {
                parts.push(format!("content:{c}"));
            }
            if !parsed.folder_words.is_empty() {
                parts.push(format!("folder\\{}", parsed.folder_words.join("\\")));
            }
            parts.join(" · ")
        };
        let count_text = if running {
            crate::i18n::searching().to_string()
        } else if count == 0 {
            crate::i18n::no_results().to_string()
        } else {
            crate::i18n::found_results(count)
        };
        let mut info_children: Vec<AnyElement> = vec![
            div()
                .text_size(theme::text_caption())
                .text_color(ink)
                .child(count_text)
                .into_any_element(),
            div().flex_1().into_any_element(),
            div()
                .text_size(theme::text_micro())
                .text_color(muted)
                .child(crate::i18n::t(
                    "支持 type: ext: size: dm: file: folder: content:  * ?  folder\\name",
                ))
                .into_any_element(),
        ];
        if !filters_summary.is_empty() {
            info_children.insert(
                1,
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(theme::radius_xs())
                    .bg(theme::accent_soft())
                    .text_size(theme::text_micro())
                    .text_color(accent)
                    .child(filters_summary)
                    .into_any_element(),
            );
        }

        div()
            .id("files-search-panel")
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(theme::space_md())
            .py(px(7.))
            .bg(card)
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_xs())
                    .child(
                        div()
                            .text_size(theme::text_caption())
                            .text_color(muted)
                            .child(crate::i18n::t("范围")),
                    )
                    .child(scope_btn(crate::search::SearchScope::Current))
                    .child(scope_btn(crate::search::SearchScope::Subfolders))
                    .child(scope_btn(crate::search::SearchScope::Computer)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .children(info_children),
            )
            .into_any_element()
    }

    /// 搜索结果列表（统一列表式结果，带“相似结果”分区）。
    pub(super) fn render_files_search_results(
        &mut self,
        _pane_idx: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let paper = theme::panel_bg();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let hits = self.files.search_results.clone();
        let selected = self.files.search_selected;
        let running = self.files.search_running;
        let query = self.files.active_pane().query.clone();

        let mut rows: Vec<AnyElement> = Vec::new();
        let mut showed_similar_header = false;
        if hits.is_empty() {
            let msg = if running {
                crate::i18n::searching().to_string()
            } else {
                crate::i18n::t("没有找到匹配项，试试调整关键词或筛选项").to_string()
            };
            rows.push(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .pt(px(40.))
                    .text_size(theme::text_ui())
                    .text_color(ink2)
                    .child(msg.to_string())
                    .into_any_element(),
            );
        }
        for (idx, hit) in hits.iter().enumerate() {
            if hit.similar && !showed_similar_header {
                showed_similar_header = true;
                rows.push(
                    div()
                        .mt(px(6.))
                        .px(px(10.))
                        .py(theme::space_xs())
                        .text_size(theme::text_micro())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink2)
                        .child(crate::i18n::t("相似结果"))
                        .into_any_element(),
                );
            }
            let is_sel = idx == selected;
            let hit_click = hit.clone();
            let hit_open = hit.clone();
            let icon = if hit.is_dir { Icon::Files } else { Icon::File };
            let modified = super::format_relative_time(hit.modified);
            let size_text = if hit.is_dir {
                "—".to_string()
            } else {
                crate::large_text::format_size(hit.size)
            };
            let kind_text = if hit.is_dir {
                "文件夹".to_string()
            } else {
                hit.path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_uppercase())
                    .unwrap_or_else(|| "文件".into())
            };
            rows.push(
                div()
                    .id(SharedString::from(format!("files-search-row-{idx}")))
                    .h(px(34.))
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .px(px(10.))
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(accent.opacity(0.14)))
                    .hover(move |s| s.bg(theme::accent_soft()))
                    .child(assets::icon(
                        icon,
                        15.,
                        if hit.is_dir { accent } else { ink2 },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(theme::text_ui())
                                    .text_color(ink)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(hit.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_micro())
                                    .text_color(ink2)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(hit.parent.to_string_lossy().to_string()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .flex_shrink_0()
                            .text_size(theme::text_micro())
                            .text_color(ink2)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(kind_text),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .flex_shrink_0()
                            .text_size(theme::text_micro())
                            .text_color(ink2)
                            .child(modified),
                    )
                    .child(
                        div()
                            .w(px(80.))
                            .flex_shrink_0()
                            .text_size(theme::text_micro())
                            .text_color(ink2)
                            .text_right()
                            .child(size_text),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.files.search_selected = idx;
                            if ev.click_count >= 2 {
                                this.open_search_hit(&hit_open, window, cx);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let _ = &hit_click;
                        this.files.search_selected = idx;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let header = div()
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(theme::space_sm())
            .px(px(10.))
            .bg(theme::window_bg())
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .flex_1()
                    .pl(px(23.))
                    .text_size(theme::text_caption())
                    .text_color(ink2)
                    .child(crate::i18n::t("名称 / 位置")),
            )
            .child(
                div()
                    .w(px(96.))
                    .text_size(theme::text_caption())
                    .text_color(ink2)
                    .child(crate::i18n::t("类型")),
            )
            .child(
                div()
                    .w(px(110.))
                    .text_size(theme::text_caption())
                    .text_color(ink2)
                    .child(crate::i18n::t("修改时间")),
            )
            .child(
                div()
                    .w(px(80.))
                    .pr(px(0.))
                    .text_size(theme::text_caption())
                    .text_color(ink2)
                    .text_right()
                    .child(crate::i18n::t("大小")),
            );
        let _ = (&soft, &query);
        div()
            .id(format!(
                "files-search-results-{}",
                self.files.active_pane_index()
            ))
            .size_full()
            .flex()
            .flex_col()
            .bg(paper)
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .py(theme::space_xs())
                    .children(rows)
                    .overflow_y_scrollbar(),
            )
            .into_any_element()
    }

    pub(crate) fn open_search_hit(
        &mut self,
        hit: &crate::search::SearchHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if hit.is_dir {
            self.files.open_dir(hit.path.clone(), window, cx);
        } else if self.is_omall_managed(&hit.path, cx) {
            self.route_path(hit.path.clone(), window, cx);
            self.files.notice = Some(format!("已在标签页打开：{}", hit.name));
        } else {
            match files::open_with_system(&hit.path) {
                Ok(()) => self.files.notice = Some(format!("已用系统默认程序打开：{}", hit.name)),
                Err(e) => self.files.notice = Some(e),
            }
        }
        cx.notify();
    }
}

fn query_len_hint(query: &str, prefix: &str) -> String {
    for tok in query.split_whitespace() {
        if tok.to_ascii_lowercase().starts_with(prefix) {
            return tok[prefix.len()..].to_string();
        }
    }
    String::new()
}
