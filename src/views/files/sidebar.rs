use super::*;

impl Omall {
    pub(super) fn render_files_sidebar(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bg = theme::window_bg();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let danger = theme::danger();

        let current_loc = self.files.active_pane().location.clone();
        let favorites = self.files.favorites.clone();
        let favorites_collapsed = self.files.favorites_collapsed;
        let drives = self.files.drives.clone();
        let local_drives: Vec<DriveInfo> = drives
            .iter()
            .filter(|d| !d.kind.is_network())
            .cloned()
            .collect();
        let expanded = &self.files.expanded;
        let tree_children = &self.files.tree_children;
        let profile = home_dir();
        let profile_name = profile
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "用户".into());
        let tabs: Vec<(String, bool)> = self
            .files
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| (t.active().location.title(), i == self.files.active_tab))
            .collect();
        let has_back = self.files.has_back();
        let has_forward = self.files.has_forward();

        // ---- 顶部导航区（类似 Arke 侧栏顶栏）----
        let nav_btn = |id: &'static str, icon: Icon, enabled: bool| {
            div()
                .id(id)
                .w(px(28.))
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .when(!enabled, |d| d.opacity(0.35))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(icon, 15., ink2))
        };
        let header = div()
            .h(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(10.))
            .child(
                nav_btn("files-back", Icon::Prev, has_back).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| {
                        this.files.last_click = None;
                        this.files.go_back(window, cx);
                        cx.notify();
                    },
                )),
            )
            .child(
                nav_btn("files-forward", Icon::Next, has_forward).on_click(cx.listener(
                    |this, _: &ClickEvent, window, cx| {
                        this.files.last_click = None;
                        this.files.go_forward(window, cx);
                        cx.notify();
                    },
                )),
            )
            .child(
                nav_btn("files-refresh", Icon::Refresh, true).on_click(cx.listener(
                    |this, _: &ClickEvent, _window, cx| {
                        this.files.refresh();
                        cx.notify();
                    },
                )),
            );

        // ---- 侧栏内容 ----
        let mut rows: Vec<AnyElement> = Vec::new();

        // 主页
        let home_active = matches!(current_loc, Location::Home);
        rows.push(
            div()
                .id("files-side-home")
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(34.))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .when(home_active, |d| d.bg(theme::accent_soft()))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(
                    Icon::Home,
                    16.,
                    if home_active { accent } else { ink2 },
                ))
                .child(
                    div()
                        .text_size(theme::text_body())
                        .font_weight(if home_active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if home_active { accent } else { ink })
                        .child(crate::i18n::t("主页")),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.files.open_home(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        rows.push(
            div()
                .h(px(1.))
                .bg(line)
                .mx(theme::space_xs())
                .into_any_element(),
        );

        // 直达
        let direct_collapsed = self.files.direct_collapsed;
        rows.push(
            div()
                .id("files-direct-header")
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(30.))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .hover(move |s| s.bg(soft))
                .child(assets::icon(Icon::Link, 16., ink2))
                .child(
                    div()
                        .text_size(theme::text_body())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("直达")),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.direct_collapsed = !this.files.direct_collapsed;
                    cx.notify();
                }))
                .into_any_element(),
        );
        if !direct_collapsed {
            for (i, fav) in direct_places().into_iter().enumerate() {
                let Some(loc) = fav.location.clone() else {
                    continue;
                };
                let is_sel = current_loc.dir() == Some(&loc);
                let fav_hi = self.files.drag_hover.as_deref() == Some(loc.as_path());
                let loc_drop = loc.clone();
                let fav_el = div()
                    .id(SharedString::from(format!("files-direct-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(theme::accent_soft()))
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(fav.icon, 16., fav.color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_label())
                            .when(is_sel, |d| d.font_weight(FontWeight::MEDIUM))
                            .text_color(if is_sel { accent } else { ink })
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(crate::i18n::s(&fav.label)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.files.open_dir(loc.clone(), window, cx);
                        cx.notify();
                    }));
                rows.push(
                    super::dnd::with_folder_target(fav_el, cx, loc_drop, fav_hi).into_any_element(),
                );
            }
        }

        // 收藏夹
        let fav_header_children: Vec<AnyElement> = vec![
            assets::icon(Icon::Pin, 16., ink2).into_any_element(),
            div()
                .text_size(theme::text_body())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(crate::i18n::t("收藏夹"))
                .into_any_element(),
        ];
        rows.push(
            div()
                .id("files-fav-header")
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(30.))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .hover(move |s| s.bg(soft))
                .children(fav_header_children)
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.favorites_collapsed = !this.files.favorites_collapsed;
                    cx.notify();
                }))
                .into_any_element(),
        );
        if !favorites_collapsed {
            if favorites.is_empty() {
                rows.push(
                    div()
                        .px(px(14.))
                        .py(px(3.))
                        .text_size(theme::text_meta())
                        .text_color(ink2)
                        .child(crate::i18n::t("右键文件或文件夹可加入收藏夹"))
                        .into_any_element(),
                );
            }
            for (i, fav) in favorites.iter().enumerate() {
                let is_sel = fav
                    .location
                    .as_ref()
                    .is_some_and(|p| current_loc.dir() == Some(p));
                let fav_path = fav.location.clone();
                let fav_hi = fav_path
                    .as_deref()
                    .filter(|p| p.is_dir())
                    .is_some_and(|p| self.files.drag_hover.as_deref() == Some(p));
                let drop_dir = fav_path.as_ref().filter(|p| p.is_dir()).cloned();
                let path_rm = fav_path.clone();
                let fav_el = div()
                    .id(SharedString::from(format!("files-fav-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(theme::accent_soft()))
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(fav.icon, 16., fav.color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_label())
                            .when(is_sel, |d| d.font_weight(FontWeight::MEDIUM))
                            .text_color(if is_sel { accent } else { ink })
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(fav.label.clone()),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("files-fav-rm-{i}")))
                            .w(px(20.))
                            .h(px(20.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .text_size(theme::text_meta())
                            .text_color(ink2.opacity(0.75))
                            .hover(move |s| s.bg(soft).text_color(ink))
                            .child("×")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                if let Some(p) = &path_rm {
                                    this.files.remove_favorite(p, cx);
                                }
                                cx.stop_propagation();
                                cx.notify();
                            })),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if let Some(p) = &fav_path {
                            this.open_favorite_path(p.clone(), window, cx);
                        }
                        cx.notify();
                    }));
                rows.push(match drop_dir {
                    Some(dir) => {
                        super::dnd::with_folder_target(fav_el, cx, dir, fav_hi).into_any_element()
                    }
                    None => fav_el.into_any_element(),
                });
            }
        }

        // 回收站
        let recycle_active = matches!(current_loc, Location::RecycleBin);
        let recycle_hi = self.files.drag_special_hover.as_deref() == Some("recycle");
        rows.push(
            super::dnd::with_special_target(
                div()
                    .id("files-side-recycle")
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .when(recycle_active, |d| d.bg(theme::accent_soft()))
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(
                        Icon::Trash,
                        16.,
                        if recycle_active { accent } else { ink2 },
                    ))
                    .child(
                        div()
                            .text_size(theme::text_body())
                            .text_color(if recycle_active { accent } else { ink })
                            .child(crate::i18n::t("回收站")),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.files.open_recycle_bin(window, cx);
                        cx.notify();
                    })),
                cx,
                "recycle",
                recycle_hi,
            )
            .into_any_element(),
        );

        rows.push(
            div()
                .h(px(1.))
                .bg(line)
                .mx(theme::space_xs())
                .into_any_element(),
        );

        // 此电脑
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(30.))
                .px(px(10.))
                .child(assets::icon(Icon::Drive, 16., ink2))
                .child(
                    div()
                        .text_size(theme::text_body())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("此电脑")),
                )
                .into_any_element(),
        );
        if let Some(home) = profile {
            let is_expanded = expanded.contains(&home);
            let is_sel = current_loc.dir() == Some(&home);
            let home_key = home.clone();
            rows.push(
                div()
                    .id("files-side-profile")
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .h(px(32.))
                    .pr(theme::space_sm())
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(theme::accent_soft()))
                    .hover(move |s| s.bg(soft))
                    .child(
                        div()
                            .id("files-side-profile-toggle")
                            .w(px(18.))
                            .h(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(assets::icon(
                                if is_expanded {
                                    Icon::ChevronDown
                                } else {
                                    Icon::ChevronRight
                                },
                                11.,
                                ink2,
                            ))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.files.toggle_tree(&home_key);
                                cx.stop_propagation();
                                cx.notify();
                            })),
                    )
                    .child(assets::icon(
                        Icon::User,
                        15.,
                        if is_sel { accent } else { ink2 },
                    ))
                    .child(div().w(px(4.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_label())
                            .text_color(if is_sel { accent } else { ink })
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(profile_name.clone()),
                    )
                    .on_click(cx.listener({
                        let home_click = home.clone();
                        move |this, _: &ClickEvent, window, cx| {
                            this.files.open_dir(home_click.clone(), window, cx);
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
            if is_expanded {
                if let Some(children) = tree_children.get(&home) {
                    for (ci, child) in children.iter().enumerate() {
                        let p = child.clone();
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        let sel = current_loc.dir() == Some(&p);
                        rows.push(
                            div()
                                .id(SharedString::from(format!("files-tree-home-{ci}")))
                                .flex()
                                .items_center()
                                .gap(px(7.))
                                .h(px(30.))
                                .pl(px(30.))
                                .pr(theme::space_sm())
                                .rounded(theme::radius_sm())
                                .cursor_pointer()
                                .when(sel, |d| d.bg(theme::accent_soft()))
                                .hover(move |s| s.bg(soft))
                                .child(assets::icon(
                                    Icon::Files,
                                    14.,
                                    if sel { accent } else { ink2 },
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(theme::text_ui())
                                        .text_color(ink)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(name),
                                )
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.files.open_dir(p.clone(), window, cx);
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                    }
                } else {
                    rows.push(
                        div()
                            .h(px(26.))
                            .pl(px(28.))
                            .flex()
                            .items_center()
                            .text_size(theme::text_meta())
                            .text_color(ink2)
                            .child(crate::i18n::t("正在加载…"))
                            .into_any_element(),
                    );
                }
            }
        }

        // 驱动器行（带容量条）
        let drive_rows = |drives: &[DriveInfo], prefix: &'static str| -> Vec<AnyElement> {
            drives
                .iter()
                .enumerate()
                .map(|(di, d)| {
                    let is_sel = current_loc.dir() == Some(&d.root);
                    let root = d.root.clone();
                    let is_expanded = expanded.contains(&d.root);
                    let ratio = d.used_ratio();
                    let name = d.display_name();
                    let free = d.free_label();
                    let bar_color = if ratio >= 0.9 { danger } else { accent };
                    let children = tree_children.get(&d.root);
                    let children_loaded = children.is_some();
                    let mut col: Vec<AnyElement> = Vec::new();
                    col.push(
                        div()
                            .id(SharedString::from(format!("files-drive-row-{prefix}-{di}")))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .h(px(44.))
                            .pr(theme::space_sm())
                            .rounded(theme::radius_sm())
                            .cursor_pointer()
                            .when(is_sel, |d| d.bg(theme::accent_soft()))
                            .hover(move |s| s.bg(soft))
                            .child(
                                div()
                                    .id(SharedString::from(format!(
                                        "files-drive-toggle-{prefix}-{di}"
                                    )))
                                    .w(px(18.))
                                    .h(px(30.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(assets::icon(
                                        if is_expanded {
                                            Icon::ChevronDown
                                        } else {
                                            Icon::ChevronRight
                                        },
                                        11.,
                                        ink2,
                                    ))
                                    .on_click(cx.listener({
                                        let key = d.root.clone();
                                        move |this, _: &ClickEvent, _window, cx| {
                                            this.files.toggle_tree(&key);
                                            cx.stop_propagation();
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(assets::icon(Icon::Drive, 16., ink2))
                            .child(div().w(px(6.)))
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
                                            .gap(theme::space_xs())
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(theme::text_label())
                                                    .text_color(ink)
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .whitespace_nowrap()
                                                    .child(name),
                                            )
                                            .child(
                                                div()
                                                    .text_size(theme::text_caption())
                                                    .text_color(ink2)
                                                    .flex_shrink_0()
                                                    .child(free),
                                            ),
                                    )
                                    .child(
                                        div().w(px(126.)).h(px(4.)).rounded_full().bg(line).child(
                                            div()
                                                .w(px((126.0 * ratio).max(1.0)))
                                                .h_full()
                                                .rounded_full()
                                                .bg(bar_color),
                                        ),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.files.open_dir(root.clone(), window, cx);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    if is_expanded {
                        if !children_loaded {
                            col.push(
                                div()
                                    .h(px(26.))
                                    .pl(px(28.))
                                    .flex()
                                    .items_center()
                                    .text_size(theme::text_meta())
                                    .text_color(ink2)
                                    .child(crate::i18n::t("正在加载…"))
                                    .into_any_element(),
                            );
                        }
                        if let Some(children) = children {
                            for (ci, child) in children.iter().enumerate() {
                                let p = child.clone();
                                let cname = p
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_default();
                                let sel = current_loc.dir() == Some(&p);
                                col.push(
                                    div()
                                        .id(SharedString::from(format!(
                                            "files-tree-drive-{prefix}-{di}-{ci}"
                                        )))
                                        .flex()
                                        .items_center()
                                        .gap(px(7.))
                                        .h(px(30.))
                                        .pl(px(30.))
                                        .pr(theme::space_sm())
                                        .rounded(theme::radius_sm())
                                        .cursor_pointer()
                                        .when(sel, |d| d.bg(theme::accent_soft()))
                                        .hover(move |s| s.bg(soft))
                                        .child(assets::icon(
                                            Icon::Files,
                                            14.,
                                            if sel { accent } else { ink2 },
                                        ))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(theme::text_label())
                                                .text_color(ink)
                                                .overflow_hidden()
                                                .text_ellipsis()
                                                .whitespace_nowrap()
                                                .child(cname),
                                        )
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                this.files.open_dir(p.clone(), window, cx);
                                                cx.notify();
                                            },
                                        ))
                                        .into_any_element(),
                                );
                            }
                        }
                    }
                    div().flex().flex_col().children(col).into_any_element()
                })
                .collect()
        };
        rows.extend(drive_rows(&local_drives, "local"));

        rows.push(
            div()
                .h(px(1.))
                .bg(line)
                .mx(theme::space_xs())
                .into_any_element(),
        );

        // 标签页
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(30.))
                .px(px(10.))
                .child(assets::icon(Icon::Tabs, 16., ink2))
                .child(
                    div()
                        .text_size(theme::text_body())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("标签页")),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .id("files-new-tab")
                        .w(px(24.))
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Plus, 14., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.new_tab(window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id("files-duplicate-tab")
                        .w(px(24.))
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Copy, 14., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.duplicate_tab(window, cx);
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        for (ti, (title, active)) in tabs.into_iter().enumerate() {
            let tab_dir = self
                .files
                .tabs
                .get(ti)
                .and_then(|t| t.active().location.dir().cloned());
            let tab_hi = tab_dir
                .as_deref()
                .is_some_and(|p| self.files.drag_hover.as_deref() == Some(p));
            let tab_el = div()
                .id(SharedString::from(format!("files-tab-{ti}")))
                .flex()
                .items_center()
                .gap(theme::space_sm())
                .h(px(34.))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .when(active, |d| d.bg(theme::accent_soft()))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(
                    Icon::Files,
                    15.,
                    if active { accent } else { ink2 },
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme::text_ui())
                        .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .text_color(if active { accent } else { ink })
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(title),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("files-tab-close-{ti}")))
                        .w(px(18.))
                        .h(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_size(theme::text_meta())
                        .text_color(ink2)
                        .hover(move |s| s.bg(soft).text_color(ink))
                        .child("×")
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.files.close_tab(ti, window, cx);
                            cx.stop_propagation();
                            cx.notify();
                        })),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.files.switch_tab(ti, window, cx);
                    cx.notify();
                }));
            rows.push(match tab_dir {
                Some(dir) => {
                    super::dnd::with_folder_target(tab_el, cx, dir, tab_hi).into_any_element()
                }
                None => tab_el.into_any_element(),
            });
        }

        // 侧栏滚动 + 底部设置按钮
        div()
            .w(px(SIDEBAR_W))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(bg)
            .border_r_1()
            .border_color(line)
            .child(header)
            .child(
                div()
                    .id("files-sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(px(10.))
                    .pb(px(10.))
                    .children(rows),
            )
            .child(div().h(px(1.)).bg(line))
            .child(
                div()
                    .id("files-side-more")
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(38.))
                    .px(px(14.))
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Plus, 16., ink2))
                    .child(
                        div()
                            .text_size(theme::text_body())
                            .text_color(ink)
                            .child(crate::i18n::t("更多功能")),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.more_menu_open = !this.more_menu_open;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("files-side-settings")
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(38.))
                    .px(px(14.))
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Settings, 16., ink2))
                    .child(
                        div()
                            .text_size(theme::text_body())
                            .text_color(ink)
                            .child(crate::i18n::t("设置")),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_settings(window, cx, crate::settings::SettingsTab::Layout);
                    })),
            )
            .into_any_element()
    }
}
