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
        let network_drives: Vec<DriveInfo> = drives.iter().filter(|d| d.kind.is_network()).cloned().collect();
        let network_places: Vec<crate::files::NetworkPlace> = self
            .files
            .network_places
            .iter()
            .filter(|place| {
                let path = place.path.to_string_lossy();
                let path = path.trim_end_matches(['\\', '/']);
                !network_drives.iter().any(|d| {
                    d.unc
                        .as_deref()
                        .is_some_and(|u| u.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(path))
                })
            })
            .cloned()
            .collect();
        let local_drives: Vec<DriveInfo> = drives.iter().filter(|d| !d.kind.is_network()).cloned().collect();
        let expanded = self.files.expanded.clone();
        let tree_children = self.files.tree_children.clone();
        let profile = home_dir();
        let profile_name = profile
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "用户".into());
        let shelf = self.files.shelf.clone();
        let shelf_expanded = self.files.shelf_expanded;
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
                .w(px(26.))
                .h(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .when(!enabled, |d| d.opacity(0.35))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(icon, 14., ink2))
        };
        let header = div()
            .h(px(36.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(1.))
            .px(px(8.))
            .child(nav_btn("files-back", Icon::Prev, has_back).on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    this.files.last_click = None;
                    this.files.go_back(window, cx);
                    cx.notify();
                },
            )))
            .child(nav_btn("files-forward", Icon::Next, has_forward).on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    this.files.last_click = None;
                    this.files.go_forward(window, cx);
                    cx.notify();
                },
            )))
            .child(nav_btn("files-refresh", Icon::Refresh, true).on_click(cx.listener(
                |this, _: &ClickEvent, _window, cx| {
                    this.files.refresh();
                    cx.notify();
                },
            )))
            .child(nav_btn("files-edit-path", Icon::Edit, true).on_click(cx.listener(
                |this, _: &ClickEvent, window, cx| {
                    this.files.begin_path_edit(window, cx);
                    cx.notify();
                },
            )));

        // ---- 侧栏内容 ----
        let mut rows: Vec<AnyElement> = Vec::new();

        // 主页
        let home_active = matches!(current_loc, Location::Home);
        rows.push(
            div()
                .id("files-side-home")
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .px(px(10.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(home_active, |d| d.bg(soft))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(Icon::Home, 16., accent))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child("主页"),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.files.open_home(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        rows.push(div().h(px(1.)).bg(line).mx(px(4.)).into_any_element());

        // 收藏夹
        let fav_header_children: Vec<AnyElement> = vec![
            assets::icon(Icon::Pin, 13., ink2).into_any_element(),
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child("收藏夹")
                .into_any_element(),
        ];
        rows.push(
            div()
                .id("files-fav-header")
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(26.))
                .px(px(6.))
                .rounded(px(6.))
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
            for (i, fav) in favorites.iter().enumerate() {
                let is_sel = fav
                    .location
                    .as_ref()
                    .is_some_and(|p| current_loc.dir() == Some(p));
                let loc = fav.location.clone();
                let fav_hi = loc
                    .as_deref()
                    .is_some_and(|p| self.files.drag_hover.as_deref() == Some(p));
                let loc_drop = loc.clone();
                let fav_el = div()
                        .id(SharedString::from(format!("files-fav-{i}")))
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .h(px(30.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .when(is_sel, |d| d.bg(soft))
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(fav.icon, 15., fav.color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.5))
                                .text_color(if is_sel { ink } else { ink2 })
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(fav.label.clone()),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            if let Some(p) = &loc {
                                this.files.open_dir(p.clone(), window, cx);
                            }
                            cx.notify();
                        }));
                rows.push(match loc_drop {
                    Some(dir) => super::dnd::with_folder_target(fav_el, cx, dir, fav_hi)
                        .into_any_element(),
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
                .gap(px(8.))
                .h(px(32.))
                .px(px(10.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(recycle_active, |d| d.bg(soft))
                .hover(move |s| s.bg(soft))
                .child(assets::icon(Icon::Trash, 16., if recycle_active { danger } else { ink2 }))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(ink)
                        .child("回收站"),
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.files.open_recycle_bin(window, cx);
                    cx.notify();
                })),
                cx,
                "recycle",
                0,
                recycle_hi,
            )
            .into_any_element(),
        );

        // 暂存架
        let shelf_hi = self.files.drag_special_hover.as_deref() == Some("shelf");
        rows.push(
            super::dnd::with_special_target(
                div()
                .id("files-side-shelf")
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .px(px(10.))
                .rounded(px(7.))
                .cursor_pointer()
                .hover(move |s| s.bg(soft))
                .child(assets::icon(Icon::Shelf, 15., ink2))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(ink)
                        .child(format!("暂存架{}", if shelf.is_empty() { String::new() } else { format!(" ({})", shelf.len()) })),
                )
                .child(assets::icon(
                    if shelf_expanded { Icon::ChevronDown } else { Icon::ChevronRight },
                    12.,
                    ink2,
                ))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.shelf_expanded = !this.files.shelf_expanded;
                    if this.files.shelf_expanded {
                        let existing: Vec<PathBuf> = this
                            .files
                            .shelf
                            .iter()
                            .filter(|p| p.exists())
                            .cloned()
                            .collect();
                        this.files.shelf = existing;
                    }
                    cx.notify();
                })),
                cx,
                "shelf",
                1,
                shelf_hi,
            )
            .into_any_element(),
        );
        if shelf_expanded {
            let mut shelf_items: Vec<AnyElement> = Vec::new();
            if shelf.is_empty() {
                shelf_items.push(
                    div()
                        .px(px(12.))
                        .py(px(3.))
                        .text_size(px(11.))
                        .text_color(ink2)
                        .child("选中文件后按 Ctrl+Shift+A 加入暂存架")
                        .into_any_element(),
                );
            } else {
                for (i, p) in shelf.iter().enumerate() {
                    let path_rm = p.clone();
                    let label = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.to_string_lossy().to_string());
                    let missing = !p.exists();
                    shelf_items.push(
                        div()
                            .id(SharedString::from(format!("files-shelf-item-{i}")))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .h(px(26.))
                            .pl(px(12.))
                            .pr(px(4.))
                            .rounded(px(6.))
                            .hover(move |s| s.bg(soft))
                            .child(assets::icon(Icon::File, 13., if missing { ink2.opacity(0.5) } else { ink2 }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .text_color(if missing { ink2 } else { ink })
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(label),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("files-shelf-rm-{i}")))
                                    .w(px(18.))
                                    .h(px(18.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .text_size(px(12.))
                                    .text_color(ink2)
                                    .hover(move |s| s.bg(soft).text_color(ink))
                                    .child("×")
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                        this.files.remove_shelf_item(&path_rm, cx);
                                        cx.notify();
                                    })),
                            )
                            .into_any_element(),
                    );
                }
                shelf_items.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(10.))
                        .py(px(4.))
                        .child(
                            div()
                                .id("files-shelf-copy")
                                .flex()
                                .items_center()
                                .h(px(24.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .bg(soft)
                                .text_size(px(11.))
                                .text_color(ink)
                                .hover(move |s| s.bg(soft))
                                .child("复制到此处")
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.files.shelf_apply(false);
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .id("files-shelf-move")
                                .flex()
                                .items_center()
                                .h(px(24.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .bg(soft)
                                .text_size(px(11.))
                                .text_color(ink)
                                .hover(move |s| s.bg(soft))
                                .child("移动到此处")
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.files.shelf_apply(true);
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
            }
            rows.push(div().flex().flex_col().gap(px(1.)).children(shelf_items).into_any_element());
        }
        rows.push(div().h(px(1.)).bg(line).mx(px(4.)).into_any_element());

        // 此电脑
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(6.))
                .child(assets::icon(Icon::Drive, 13., ink2))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child("此电脑"),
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
                    .h(px(28.))
                    .pr(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(soft))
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
                                if is_expanded { Icon::ChevronDown } else { Icon::ChevronRight },
                                11.,
                                ink2,
                            ))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.files.toggle_tree(&home_key);
                                cx.stop_propagation();
                                cx.notify();
                            })),
                    )
                    .child(assets::icon(Icon::User, 14., accent))
                    .child(div().w(px(4.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.5))
                            .text_color(ink)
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
                                .gap(px(6.))
                                .h(px(26.))
                                .pl(px(28.))
                                .pr(px(6.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .when(sel, |d| d.bg(soft))
                                .hover(move |s| s.bg(soft))
                                .child(assets::icon(Icon::Files, 13., theme::hex(0xd4a72c)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12.))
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
                            .text_size(px(11.))
                            .text_color(ink2)
                            .child("正在加载…")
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
                    let children = tree_children.get(&d.root).cloned().unwrap_or_default();
                    let children_loaded = tree_children.contains_key(&d.root);
                    let mut col: Vec<AnyElement> = Vec::new();
                    col.push(
                        div()
                            .id(SharedString::from(format!("files-drive-row-{prefix}-{di}")))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .h(px(40.))
                            .pr(px(6.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .when(is_sel, |d| d.bg(soft))
                            .hover(move |s| s.bg(soft))
                            .child(
                                div()
                                    .id(SharedString::from(format!("files-drive-toggle-{prefix}-{di}")))
                                    .w(px(18.))
                                    .h(px(30.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(assets::icon(
                                        if is_expanded { Icon::ChevronDown } else { Icon::ChevronRight },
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
                            .child(assets::icon(Icon::Drive, 15., ink2))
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
                                            .gap(px(4.))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(12.))
                                                    .text_color(ink)
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .whitespace_nowrap()
                                                    .child(name),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(ink2)
                                                    .flex_shrink_0()
                                                    .child(free),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(112.))
                                            .h(px(3.))
                                            .rounded_full()
                                            .bg(line)
                                            .child(
                                                div()
                                                    .w(px((112.0 * ratio).max(1.0)))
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
                                    .text_size(px(11.))
                                    .text_color(ink2)
                                    .child("正在加载…")
                                    .into_any_element(),
                            );
                        }
                        for (ci, child) in children.iter().enumerate() {
                            let p = child.clone();
                            let cname = p
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            let sel = current_loc.dir() == Some(&p);
                            col.push(
                                div()
                                    .id(SharedString::from(format!("files-tree-drive-{prefix}-{di}-{ci}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .h(px(26.))
                                    .pl(px(28.))
                                    .pr(px(6.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .when(sel, |d| d.bg(soft))
                                    .hover(move |s| s.bg(soft))
                                    .child(assets::icon(Icon::Files, 13., theme::hex(0xd4a72c)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.))
                                            .text_color(ink)
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .whitespace_nowrap()
                                            .child(cname),
                                    )
                                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        this.files.open_dir(p.clone(), window, cx);
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            );
                        }
                    }
                    div().flex().flex_col().children(col).into_any_element()
                })
                .collect()
        };
        rows.extend(drive_rows(&local_drives, "local"));

        rows.push(div().h(px(1.)).bg(line).mx(px(4.)).into_any_element());
        // 网络
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(6.))
                .child(assets::icon(Icon::Network, 13., ink2))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child("网络"),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .id("files-side-net-refresh")
                        .w(px(20.))
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Refresh, 12., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.notice = Some("正在发现网络位置…".into());
                            this.files.refresh_network();
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id("files-side-net-add")
                        .w(px(20.))
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Plus, 12., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.notice = Some(
                                "在地址栏输入网络共享路径（如 \\\\server\\share）并回车打开".into(),
                            );
                            this.files.begin_path_edit(window, cx);
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        if network_drives.is_empty() && network_places.is_empty() {
            rows.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .px(px(10.))
                    .pb(px(4.))
                    .text_size(px(11.))
                    .text_color(ink2)
                    .child("未发现网络位置")
                    .child(
                        div()
                            .text_size(px(10.5))
                            .child("映射驱动器或 Windows 网络位置会显示在这里"),
                    )
                    .into_any_element(),
            );
        } else {
            rows.extend(drive_rows(&network_drives, "net"));
            if !network_places.is_empty() {
                rows.push(
                    div()
                        .px(px(10.))
                        .pt(px(3.))
                        .pb(px(1.))
                        .text_size(px(10.5))
                        .text_color(ink2)
                        .child("网络位置")
                        .into_any_element(),
                );
                for (i, place) in network_places.into_iter().enumerate() {
                    let path = place.path.clone();
                    rows.push(
                        div()
                            .id(SharedString::from(format!("net-place-{i}")))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_h(px(36.))
                            .px(px(10.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(soft))
                            .child(assets::icon(Icon::Network, 13., accent))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(ink)
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .whitespace_nowrap()
                                            .child(place.label),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(ink2)
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .whitespace_nowrap()
                                            .child(place.path.to_string_lossy().to_string()),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.files.open_dir(path.clone(), window, cx);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
            }
        }

        rows.push(div().h(px(1.)).bg(line).mx(px(4.)).into_any_element());

        // 标签页
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .h(px(26.))
                .px(px(6.))
                .child(assets::icon(Icon::Tabs, 13., ink2))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child("标签页"),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .id("files-new-tab")
                        .w(px(22.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Plus, 13., ink2))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.new_tab(window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id("files-duplicate-tab")
                        .w(px(22.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(soft))
                        .child(assets::icon(Icon::Copy, 13., ink2))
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
                    .gap(px(6.))
                    .h(px(32.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(soft))
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Files, 14., theme::hex(0xd4a72c)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                            .text_color(ink)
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
                            .text_size(px(12.))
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
                    .gap(px(1.))
                    .px(px(6.))
                    .pb(px(8.))
                    .children(rows),
            )
            .child(
                div()
                    .h(px(1.))
                    .bg(line),
            )
            .child(
                div()
                    .id("files-side-ai")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(36.))
                    .px(px(14.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Ai, 15., ink2))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(ink)
                            .child("AI 对话"),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.menu_open = false;
                        this.show_ai_tab(window, cx);
                    })),
            )
            .child(
                div()
                    .id("files-side-download")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(36.))
                    .px(px(14.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Download, 15., ink2))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(ink)
                            .child("文件下载"),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.menu_open = false;
                        this.show_download_tab(window, cx);
                    })),
            )
            .child(
                div()
                    .id("files-side-settings")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(38.))
                    .px(px(14.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .child(assets::icon(Icon::Settings, 15., ink2))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(ink)
                            .child("设置"),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_settings(window, cx, crate::settings::SettingsTab::Layout);
                    })),
            )
            .into_any_element()
    }
}
