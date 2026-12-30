use super::*;

impl Omall {
    pub(super) fn render_files_topbar(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = theme::card();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let soft = theme::hover_strong();

        let loc = self.files.active_pane().location.clone();
        let can_up = !matches!(loc, Location::Home);
        let path_editing = self.files.path_editing;
        let segments = self.files.path_segments();
        let view_mode = self.files.view_mode;
        let preview_open = self.files.preview_open;
        let split = self.files.has_split();
        let is_recycle = matches!(loc, Location::RecycleBin);
        let selected_count = self.files.selected_count();
        let sort = self.files.sort();
        let has_clipboard = self.files.clipboard_has_files;
        let query_input = self.files.query_input.clone();
        let path_input = self.files.path_input.clone();

        let tool_btn = |id: SharedString, icon: Icon, active: bool, enabled: bool, danger: bool| {
            let fg = if !enabled {
                ink2.opacity(0.35)
            } else if danger {
                theme::danger()
            } else if active {
                accent
            } else {
                ink2
            };
            div()
                .id(id)
                .w(px(32.))
                .h(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .when(active, |d| d.bg(theme::accent_soft()))
                .when(!enabled, |d| d.opacity(0.45))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(icon, 16., fg))
        };

        // 路径栏
        let path_bar: AnyElement = if path_editing {
            div()
                .flex_1()
                .min_w_0()
                .h(px(34.))
                .flex()
                .items_center()
                .rounded(theme::radius_sm())
                .bg(theme::window_bg())
                .border_1()
                .border_color(line)
                .px(px(10.))
                .child(
                    Input::new(&path_input)
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .h(px(28.))
                        .px(px(2.))
                        .text_size(theme::text_label()),
                )
                .into_any_element()
        } else {
            let mut crumbs: Vec<AnyElement> = Vec::new();
            crumbs.push(assets::icon(Icon::ChevronRight, 11., ink2).into_any_element());
            let n = segments.len();
            for (si, (label, seg_loc)) in segments.into_iter().enumerate() {
                let is_last = si + 1 == n;
                let drop_dir = seg_loc.dir().cloned();
                let drop_hi = drop_dir
                    .as_deref()
                    .is_some_and(|p| self.files.drag_hover.as_deref() == Some(p));
                let crumb_el = div()
                    .id(SharedString::from(format!("files-crumb-{si}")))
                    .h(px(26.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .text_size(theme::text_label())
                    .when(is_last, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .text_color(if is_last { ink } else { ink2 })
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.files
                            .navigate_location(seg_loc.clone(), true, window, cx);
                        cx.notify();
                    }));
                crumbs.push(match drop_dir {
                    Some(dir) => super::dnd::with_folder_target(crumb_el, cx, dir, drop_hi)
                        .into_any_element(),
                    None => crumb_el.into_any_element(),
                });
                crumbs.push(
                    assets::icon(Icon::ChevronRight, 10., ink2.opacity(0.8)).into_any_element(),
                );
            }
            // 层级与分隔符区域整块吞掉点击：点击层级跳转，其余不触发编辑；
            // 仅最后一个 > 右侧的空白区冒泡到路径栏本体进入编辑。
            let crumbs_row = div()
                .id("files-crumbs-row")
                .h_full()
                .flex()
                .items_center()
                .gap(px(1.))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let _ = this;
                    cx.stop_propagation();
                }))
                .children(crumbs)
                .into_any_element();
            div()
                .id("files-path-bar")
                .flex_1()
                .min_w_0()
                .h(px(34.))
                .flex()
                .items_center()
                .gap(px(1.))
                .rounded(theme::radius_sm())
                .bg(theme::window_bg())
                .border_1()
                .border_color(line)
                .px(px(5.))
                .overflow_hidden()
                .cursor(CursorStyle::IBeam)
                .child(crumbs_row)
                .child(div().flex_1())
                .child(
                    div()
                        .id("files-path-menu-btn")
                        .w(px(24.))
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::ChevronDown, 13., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            cx.stop_propagation();
                            this.files.path_menu_open = !this.files.path_menu_open;
                            cx.notify();
                        })),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    if this.files.active_pane().location.dir().is_some() {
                        this.files.begin_path_edit(window, cx);
                        cx.notify();
                    }
                }))
                .into_any_element()
        };

        // 搜索框
        let search_box = div()
            .w(px(228.))
            .flex_shrink_0()
            .h(px(34.))
            .flex()
            .items_center()
            .gap(px(7.))
            .px(px(10.))
            .rounded(theme::radius_sm())
            .bg(theme::window_bg())
            .border_1()
            .border_color(line)
            .child(assets::icon(Icon::Search, 15., ink2))
            .child(
                Input::new(&query_input)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h(px(28.))
                    .text_size(theme::text_label()),
            )
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                if ev.keystroke.key == "enter" && this.files.search_active() {
                    this.files.flush_search_debounce();
                    cx.notify();
                }
            }));

        // 所选动作 / 文件夹动作
        let mut actions: Vec<AnyElement> = Vec::new();
        if selected_count > 0 {
            actions.push(
                tool_btn(
                    "files-act-open".into(),
                    if is_recycle {
                        Icon::Up
                    } else {
                        Icon::ArrowRight
                    },
                    false,
                    true,
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    if matches!(this.files.active_pane().location, Location::RecycleBin) {
                        if let Some(entry) = this.files.selected_entry() {
                            this.files.restore_recycle_entry(&entry);
                        }
                    } else if let Some(entry) = this.files.selected_entry() {
                        this.open_files_entry(&entry, window, cx);
                    }
                    cx.notify();
                }))
                .into_any_element(),
            );
            if !is_recycle {
                actions.push(
                    tool_btn("files-act-cut".into(), Icon::Cut, false, true, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.copy_selection(true);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                actions.push(
                    tool_btn("files-act-copy".into(), Icon::Copy, false, true, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.copy_selection(false);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                actions.push(
                    tool_btn("files-act-rename".into(), Icon::Edit, false, true, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.begin_rename(window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            actions.push(
                tool_btn("files-act-delete".into(), Icon::Trash, false, true, true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.begin_delete();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else if !is_recycle {
            actions.push(
                tool_btn(
                    "files-act-paste".into(),
                    Icon::Paste,
                    false,
                    has_clipboard,
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.paste();
                    cx.notify();
                }))
                .into_any_element(),
            );
            actions.push(
                tool_btn("files-act-newfolder".into(), Icon::Plus, false, true, false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.new_folder();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else {
            actions.push(
                tool_btn(
                    "files-act-refresh-recycle".into(),
                    Icon::Refresh,
                    false,
                    true,
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.refresh();
                    cx.notify();
                }))
                .into_any_element(),
            );
        }

        // 视图切换
        let mut view_buttons: Vec<AnyElement> = Vec::new();
        for (mode, icon, id) in [
            (ViewMode::Details, Icon::ViewDetails, "files-view-details"),
            (ViewMode::List, Icon::ViewList, "files-view-list"),
            (ViewMode::Icons, Icon::ViewIcons, "files-view-icons"),
            (ViewMode::Columns, Icon::ViewColumns, "files-view-columns"),
            (ViewMode::Photos, Icon::ViewPhotos, "files-view-photos"),
        ] {
            let active = view_mode == mode;
            view_buttons.push(
                div()
                    .id(id)
                    .w(px(28.))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .when(active, |d| {
                        d.bg(theme::panel_bg()).border_1().border_color(line)
                    })
                    .when(!active, |d| d.hover(move |s| s.bg(soft)))
                    .child(assets::icon(icon, 15., if active { accent } else { ink2 }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.files.set_view_mode(mode, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let view_switcher = div()
            .flex()
            .items_center()
            .gap(px(1.))
            .h(px(30.))
            .px(px(3.))
            .rounded(theme::radius_sm())
            .bg(theme::window_bg())
            .border_1()
            .border_color(line)
            .children(view_buttons)
            .child(
                div()
                    .id("files-view-more")
                    .w(px(22.))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::ChevronDown, 12., ink2))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.cycle_view_mode(cx);
                        cx.notify();
                    })),
            );

        let sort_btn = div()
            .flex()
            .items_center()
            .gap(px(1.))
            .child(
                tool_btn("files-sort".into(), Icon::Sort, false, true, false).on_click(
                    cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.toggle_sort_direction();
                        cx.notify();
                    }),
                ),
            )
            .child(
                div()
                    .id("files-sort-next")
                    .w(px(18.))
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .rounded(theme::radius_xs())
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::ChevronDown, 11., ink2))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let next = match sort {
                            SortKey::Name => SortKey::Modified,
                            SortKey::Modified => SortKey::Kind,
                            SortKey::Kind => SortKey::Size,
                            SortKey::Size => SortKey::Name,
                        };
                        this.files.set_sort(next);
                        cx.notify();
                    })),
            )
            .child(div().w(px(1.)).h(px(18.)).bg(line));

        let preview_btn = tool_btn(
            "files-preview".into(),
            Icon::PreviewPane,
            preview_open,
            true,
            false,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            this.files.toggle_preview();
            cx.notify();
        }));
        let split_btn = tool_btn("files-split".into(), Icon::SplitPane, split, true, false)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.files.toggle_split(window, cx);
                cx.notify();
            }));

        let up_btn = tool_btn("files-up".into(), Icon::Up, false, can_up, false).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                this.files.last_click = None;
                this.files.go_up(window, cx);
                cx.notify();
            }),
        );

        div()
            .h(px(54.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(theme::space_sm())
            .px(px(14.))
            .bg(card)
            .border_b_1()
            .border_color(line)
            .child(up_btn)
            .child(path_bar)
            .child(search_box)
            .child(div().w(px(4.)))
            .children(actions)
            .child(div().w(px(1.)).h(px(18.)).bg(line))
            .child(sort_btn)
            .child(view_switcher)
            .child(div().w(px(1.)).h(px(18.)).bg(line))
            .child(preview_btn)
            .child(split_btn)
            .into_any_element()
    }

    pub(super) fn render_files_inline_bar(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let card = theme::card();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let accent = theme::accent();
        let danger = theme::danger();
        let rename_active = self.files.rename_target.is_some();
        if rename_active {
            return Some(
                div()
                    .h(px(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .px(theme::space_md())
                    .bg(card)
                    .border_b_1()
                    .border_color(line)
                    .child(
                        div()
                            .text_size(theme::text_meta())
                            .text_color(ink2)
                            .child(crate::i18n::t("重命名为")),
                    )
                    .child(
                        div().w(px(260.)).child(
                            Input::new(&self.files.rename_input)
                                .appearance(false)
                                .bordered(true)
                                .w_full()
                                .h(px(28.))
                                .px(theme::space_sm())
                                .text_size(theme::text_meta()),
                        ),
                    )
                    .child(
                        div()
                            .id("files-rename-ok")
                            .h(px(28.))
                            .px(px(11.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_sm())
                            .cursor_pointer()
                            .bg(accent.opacity(0.16))
                            .text_size(theme::text_meta())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(accent)
                            .child(crate::i18n::t("确定"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.confirm_rename(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("files-rename-cancel")
                            .h(px(28.))
                            .px(px(11.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_sm())
                            .cursor_pointer()
                            .bg(soft)
                            .text_size(theme::text_meta())
                            .text_color(ink2)
                            .child(crate::i18n::t("取消"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.cancel_rename();
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        if !self.files.delete_targets.is_empty() {
            let targets = &self.files.delete_targets;
            let is_recycle = matches!(self.files.active_pane().location, Location::RecycleBin);
            let permanent = is_recycle || self.files.delete_permanent;
            let busy = self.files.op_pending.is_some()
                || self.files.transfer_scan_pending.is_some()
                || self.files.conflict_dialog.is_some();
            let msg = if targets.len() == 1 {
                crate::i18n::confirm_delete(&targets[0].name, permanent)
            } else {
                crate::i18n::confirm_delete_many(targets.len(), permanent)
            };
            return Some(
                div()
                    .h(px(40.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(theme::space_md())
                    .bg(danger.opacity(0.08))
                    .border_b_1()
                    .border_color(line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_meta())
                            .text_color(ink)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(msg),
                    )
                    .child(
                        div()
                            .id("files-delete-ok")
                            .h(px(28.))
                            .px(px(11.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_sm())
                            .cursor_pointer()
                            .bg(if busy { soft } else { danger.opacity(0.16) })
                            .text_size(theme::text_meta())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if busy { ink2 } else { danger })
                            .child(if busy {
                                crate::i18n::t("正在处理…").to_string()
                            } else {
                                crate::i18n::t(if permanent {
                                    "永久删除"
                                } else {
                                    "移入回收站"
                                })
                                .to_string()
                            })
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.confirm_delete();
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("files-delete-cancel")
                            .h(px(28.))
                            .px(px(11.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_sm())
                            .cursor_pointer()
                            .bg(soft)
                            .text_size(theme::text_meta())
                            .text_color(ink2)
                            .child(crate::i18n::t("取消"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.cancel_delete();
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        None
    }

    pub(super) fn render_files_path_menu(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = theme::card();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let mut rows: Vec<AnyElement> = Vec::new();
        if self.files.favorites.is_empty() {
            rows.push(
                div()
                    .px(px(10.))
                    .py(px(5.))
                    .text_size(theme::text_micro())
                    .text_color(ink2)
                    .child(crate::i18n::t("暂无收藏，右键文件或文件夹可加入"))
                    .into_any_element(),
            );
        }
        for (fi, fav) in self.files.favorites.clone().into_iter().enumerate() {
            let Some(path) = fav.location.clone() else {
                continue;
            };
            rows.push(
                div()
                    .id(SharedString::from(format!("files-path-menu-fav-{fi}")))
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .text_size(theme::text_meta())
                    .text_color(ink)
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(fav.icon, 13., fav.color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(fav.label.clone()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.path_menu_open = false;
                        this.open_favorite_path(path.clone(), window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let mut items: Vec<(String, Location)> = Vec::new();
        for d in &self.files.drives {
            items.push((d.display_name(), Location::Dir(d.root.clone())));
        }
        for loc in self.files.active_pane().back.iter().rev().take(8) {
            items.push((loc.title(), loc.clone()));
        }
        for (i, (label, loc)) in items.into_iter().enumerate() {
            rows.push(
                div()
                    .id(SharedString::from(format!("files-path-menu-{i}")))
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .text_size(theme::text_meta())
                    .text_color(ink)
                    .hover(move |s| s.bg(soft))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.navigate_location(loc.clone(), true, window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        div()
            .absolute()
            .top(px(42.))
            .left(px(56.))
            .w(px(280.))
            .max_h(px(380.))
            .id("files-path-menu")
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(1.))
            .p(px(6.))
            .rounded(theme::radius_md())
            .bg(card)
            .border_1()
            .border_color(line)
            .children(rows)
            .child(
                div()
                    .px(theme::space_sm())
                    .pt(theme::space_xs())
                    .text_size(theme::text_micro())
                    .text_color(ink2)
                    .child(crate::i18n::t("收藏夹 · 此电脑 · 最近浏览")),
            )
            .into_any_element()
    }
}
