use super::render::{header_button, menu_button};
use super::*;

impl Render for FenceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scale = window.scale_factor();
        if !self.styled
            && let Some(hwnd) = window_hwnd(window)
        {
            win::apply_fence_window_style(hwnd);
            self.styled = true;
            self.hwnd = hwnd;
            lock(&self.runtime).fence_hwnds.insert(hwnd, self.id);
        }
        let (fence, group_tabs) = {
            let rt = lock(&self.runtime);
            let fence = rt.config.fence(self.id).cloned();
            let tabs = fence
                .as_ref()
                .and_then(|f| f.tab_group)
                .map(|g| {
                    let v: Vec<(u64, String)> = rt
                        .config
                        .fences
                        .iter()
                        .filter(|x| x.tab_group == Some(g))
                        .map(|x| (x.id, x.title.clone()))
                        .collect();
                    v
                })
                .unwrap_or_default();
            (fence, tabs)
        };
        let Some(fence) = fence else {
            return div().size_full().into_any_element();
        };
        let accent = fence_accent(&fence);
        let muted = theme::white(0.55);
        let line = theme::white(0.13);
        let bg_alpha = (fence.opacity * 0.26).clamp(0.10, 0.42);
        let rolled = fence.rolled;
        let locked = fence.locked;
        let view_mode = fence.view;

        // ---- 标题栏 ----
        let mut buttons: Vec<AnyElement> = Vec::new();
        if fence.kind == FenceKind::Folder {
            let has_parent = fence
                .folder
                .as_deref()
                .and_then(|f| Path::new(f).parent())
                .is_some();
            if has_parent {
                buttons.push(
                    header_button(
                        format!("dfence-up-{}", self.id),
                        Icon::Up,
                        cx,
                        |view, _window, cx| {
                            view.folder_up();
                            view.last_scan = Instant::now() - Duration::from_secs(2);
                            cx.notify();
                        },
                    )
                    .into_any_element(),
                );
            }
            buttons.push(
                header_button(
                    format!("dfence-openfolder-{}", self.id),
                    Icon::Open,
                    cx,
                    move |view, _window, cx| {
                        let folder = {
                            lock(&view.runtime)
                                .config
                                .fence(view.id)
                                .and_then(|f| f.folder.clone())
                        };
                        if let Some(folder) = folder {
                            let _ = win::open_path(Path::new(&folder));
                        }
                        cx.notify();
                    },
                )
                .into_any_element(),
            );
        }
        let next_view = match view_mode {
            DesktopViewMode::List => DesktopViewMode::Icons,
            DesktopViewMode::Icons => DesktopViewMode::Details,
            DesktopViewMode::Details => DesktopViewMode::List,
        };
        let view_icon = match next_view {
            DesktopViewMode::List => Icon::ViewList,
            DesktopViewMode::Icons => Icon::ViewIcons,
            DesktopViewMode::Details => Icon::ViewDetails,
        };
        buttons.push(
            header_button(
                format!("dfence-view-{}", self.id),
                view_icon,
                cx,
                move |view, _window, cx| {
                    let mut rt = lock(&view.runtime);
                    if let Some(f) = rt.config.fence_mut(view.id) {
                        f.view = next_view;
                    }
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    cx.notify();
                },
            )
            .into_any_element(),
        );
        buttons.push(
            header_button(
                format!("dfence-roll-{}", self.id),
                if rolled {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                },
                cx,
                move |view, window, cx| {
                    view.set_rolled(!rolled, window, cx);
                    cx.notify();
                },
            )
            .into_any_element(),
        );
        let menu_w = fence.w;
        buttons.push(
            header_button(
                format!("dfence-tabs-{}", self.id),
                Icon::Tabs,
                cx,
                move |view, _window, cx| {
                    view.context_menu = Some(ContextMenuState {
                        path: None,
                        is_dir: false,
                        fence_menu: true,
                        x: (menu_w - 228.0).max(4.0),
                        y: 36.0,
                    });
                    cx.notify();
                },
            )
            .into_any_element(),
        );
        buttons.push(
            header_button(
                format!("dfence-hide-{}", self.id),
                Icon::WinClose,
                cx,
                |view, _window, cx| view.hide_window(cx),
            )
            .into_any_element(),
        );

        let title_bar = div()
            .id(SharedString::from(format!("dfence-title-{}", self.id)))
            .h(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                    view.context_menu = None;
                    view.drag_op = None;
                    if ev.click_count >= 2 {
                        view.set_rolled(!rolled, window, cx);
                    } else if !locked {
                        let hwnd = if view.hwnd != 0 {
                            view.hwnd
                        } else {
                            window_hwnd(window).unwrap_or(0)
                        };
                        if hwnd != 0
                            && let (Some(cur), Some(rect)) =
                                (win::cursor_pos(), win::window_rect(hwnd))
                        {
                            view.drag_op = Some(WindowDragOp::Move {
                                hwnd,
                                start_cursor: cur,
                                start_left: rect.0,
                                start_top: rect.1,
                            });
                        }
                    }
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|view, ev: &MouseDownEvent, _window, cx| {
                    view.context_menu = Some(ContextMenuState {
                        path: None,
                        is_dir: false,
                        fence_menu: true,
                        x: ev.position.x.as_f32(),
                        y: ev.position.y.as_f32(),
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                div()
                    .text_size(theme::text_label())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::white(0.95))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(fence.title.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(theme::text_caption())
                    .text_color(muted)
                    .child(format!("{}", self.items.len())),
            )
            .child(div().flex_1())
            .children(buttons);

        // ---- 分类标签 ----
        let cats = available_categories(&self.items);
        let active_cat = if cats.contains(&self.filter) {
            self.filter
        } else {
            FenceCategory::All
        };
        let tab_bar: Option<AnyElement> = if cats.len() > 1 && !rolled {
            let mut tabs = div()
                .h(px(30.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(14.))
                .px(theme::space_md())
                .border_b_1()
                .border_color(line);
            for cat in cats {
                let active = cat == active_cat;
                tabs = tabs.child(
                    div()
                        .id(SharedString::from(format!(
                            "dfence-tab-{}-{:?}",
                            self.id, cat
                        )))
                        .h_full()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(theme::text_meta())
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active { accent } else { muted })
                        .border_b_1()
                        .border_color(if active { accent } else { theme::white(0.0) })
                        .hover(|s| s.text_color(theme::white(0.9)))
                        .child(category_label(cat))
                        .on_click(cx.listener(move |view, _: &ClickEvent, _window, cx| {
                            view.filter = cat;
                            view.context_menu = None;
                            cx.notify();
                        })),
                );
            }
            Some(tabs.into_any_element())
        } else {
            None
        };

        let visible: Vec<DesktopItem> = self
            .items
            .iter()
            .filter(|item| active_cat == FenceCategory::All || category_of(item) == active_cat)
            .cloned()
            .collect();

        // ---- 项目区域 ----
        let body: AnyElement = if rolled {
            div().into_any_element()
        } else if visible.is_empty() {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::text_meta())
                .text_color(muted)
                .child(crate::i18n::t(if fence.kind == FenceKind::Smart {
                    "没有符合条件的项目"
                } else {
                    "空栅栏"
                }))
                .into_any_element()
        } else {
            let folder_nav = fence.kind == FenceKind::Folder;
            let list_mode = matches!(view_mode, DesktopViewMode::List | DesktopViewMode::Details);
            let container = div()
                .id(SharedString::from(format!("dfence-scroll-{}", self.id)))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p(px(6.));
            if list_mode {
                let mut rows: Vec<AnyElement> = Vec::new();
                if view_mode == DesktopViewMode::Details {
                    rows.push(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::space_sm())
                            .h(px(22.))
                            .px(theme::space_sm())
                            .text_size(theme::text_micro())
                            .text_color(theme::white(0.42))
                            .child(div().flex_1().child(crate::i18n::t("名称")))
                            .child(
                                div()
                                    .w(px(72.))
                                    .flex_shrink_0()
                                    .child(crate::i18n::t("大小")),
                            )
                            .child(
                                div()
                                    .w(px(92.))
                                    .flex_shrink_0()
                                    .child(crate::i18n::t("修改时间")),
                            )
                            .into_any_element(),
                    );
                }
                for (idx, item) in visible.iter().enumerate() {
                    let path = item.path.clone();
                    let is_dir_item = item.is_dir;
                    let selected = self.selected.contains(&item.path);
                    let icon_el = item_icon_el(&self.icons, item, 18., false);
                    let drag_paths: Vec<PathBuf> = if selected && self.selected.len() > 1 {
                        self.selected.iter().cloned().collect()
                    } else {
                        vec![path.clone()]
                    };
                    let drag = DesktopDrag {
                        paths: drag_paths,
                        source_fence: self.id,
                    };
                    let drag_runtime = self.runtime.clone();
                    let path_left = path.clone();
                    let path_right = path.clone();
                    let mut row = div()
                        .id(SharedString::from(format!("dfence-item-{}-{idx}", self.id)))
                        .flex()
                        .items_center()
                        .gap(theme::space_sm())
                        .h(px(28.))
                        .px(theme::space_sm())
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .when(selected, |d| d.bg(accent.opacity(0.20)))
                        .hover(|s| s.bg(theme::white(0.10)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                                let path = path_left.clone();
                                view.context_menu = None;
                                if view.edit.is_none() {
                                    view.focus.focus(window, cx);
                                }
                                if ev.click_count >= 2 {
                                    view.selected.clear();
                                    view.selected.insert(path.clone());
                                    if folder_nav && is_dir_item {
                                        view.navigate_folder(&path);
                                    } else {
                                        let _ = win::open_path(&path);
                                    }
                                } else if ev.modifiers.control || ev.modifiers.shift {
                                    if !view.selected.remove(&path) {
                                        view.selected.insert(path);
                                    }
                                } else {
                                    view.selected.clear();
                                    view.selected.insert(path);
                                }
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |view, ev: &MouseDownEvent, _window, cx| {
                                let path = path_right.clone();
                                if !view.selected.contains(&path) {
                                    view.selected.clear();
                                    view.selected.insert(path.clone());
                                }
                                view.context_menu = Some(ContextMenuState {
                                    path: Some(path),
                                    is_dir: is_dir_item,
                                    fence_menu: false,
                                    x: ev.position.x.as_f32(),
                                    y: ev.position.y.as_f32(),
                                });
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .on_drag(drag.clone(), move |drag, _, _, cx| {
                            if let Ok(mut rt) = drag_runtime.lock() {
                                rt.drag = Some(drag.clone());
                            }
                            cx.new(|_| DesktopDragGhost::new(drag))
                        })
                        .external_drag_payload::<DesktopDrag>(move |drag, _window, _cx| {
                            let entries: Vec<(PathBuf, bool)> =
                                drag.paths.iter().map(|p| (p.clone(), p.is_dir())).collect();
                            Some(gpui_kit::ExternalDragPayload::Files(
                                gpui_kit::FileDragPaths::new(entries),
                            ))
                        })
                        .child(icon_el)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(theme::text_ui())
                                .text_color(theme::white(0.90))
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(item.name.clone()),
                        );
                    if view_mode == DesktopViewMode::Details {
                        row = row
                            .child(
                                div()
                                    .w(px(72.))
                                    .flex_shrink_0()
                                    .text_size(theme::text_caption())
                                    .text_color(muted)
                                    .child(if item.is_dir {
                                        "—".to_string()
                                    } else {
                                        crate::large_text::format_size(item.size)
                                    }),
                            )
                            .child(
                                div()
                                    .w(px(92.))
                                    .flex_shrink_0()
                                    .text_size(theme::text_caption())
                                    .text_color(muted)
                                    .child(format_item_time(item.modified)),
                            );
                    }
                    if folder_nav && is_dir_item {
                        let dest = path.clone();
                        row = row.on_drop(cx.listener(
                            move |view, drag: &DesktopDrag, _window, cx| {
                                view.drop_into_folder(drag, &dest);
                                cx.stop_propagation();
                                cx.notify();
                            },
                        ));
                    }
                    rows.push(row.into_any_element());
                }
                container
                    .child(div().flex().flex_col().gap(px(1.)).children(rows))
                    .into_any_element()
            } else {
                let icon_size = fence.effective_icon_size() as f32;
                let tile_w = icon_size + 22.0;
                let mut tiles: Vec<AnyElement> = Vec::new();
                for (idx, item) in visible.iter().enumerate() {
                    let path = item.path.clone();
                    let is_dir_item = item.is_dir;
                    let selected = self.selected.contains(&item.path);
                    let icon_el = item_icon_el(&self.icons, item, icon_size, true);
                    let drag_paths: Vec<PathBuf> = if selected && self.selected.len() > 1 {
                        self.selected.iter().cloned().collect()
                    } else {
                        vec![path.clone()]
                    };
                    let drag = DesktopDrag {
                        paths: drag_paths,
                        source_fence: self.id,
                    };
                    let drag_runtime = self.runtime.clone();
                    let path_left = path.clone();
                    let path_right = path.clone();
                    let mut tile = div()
                        .id(SharedString::from(format!("dfence-item-{}-{idx}", self.id)))
                        .w(px(tile_w))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(theme::space_xs())
                        .p(px(6.))
                        .rounded(theme::radius_md())
                        .cursor_pointer()
                        .when(selected, |d| d.bg(accent.opacity(0.20)))
                        .hover(|s| s.bg(theme::white(0.10)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, ev: &MouseDownEvent, window, cx| {
                                let path = path_left.clone();
                                view.context_menu = None;
                                if view.edit.is_none() {
                                    view.focus.focus(window, cx);
                                }
                                if ev.click_count >= 2 {
                                    view.selected.clear();
                                    view.selected.insert(path.clone());
                                    if folder_nav && is_dir_item {
                                        view.navigate_folder(&path);
                                    } else {
                                        let _ = win::open_path(&path);
                                    }
                                } else if ev.modifiers.control || ev.modifiers.shift {
                                    if !view.selected.remove(&path) {
                                        view.selected.insert(path);
                                    }
                                } else {
                                    view.selected.clear();
                                    view.selected.insert(path);
                                }
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |view, ev: &MouseDownEvent, _window, cx| {
                                let path = path_right.clone();
                                if !view.selected.contains(&path) {
                                    view.selected.clear();
                                    view.selected.insert(path.clone());
                                }
                                view.context_menu = Some(ContextMenuState {
                                    path: Some(path),
                                    is_dir: is_dir_item,
                                    fence_menu: false,
                                    x: ev.position.x.as_f32(),
                                    y: ev.position.y.as_f32(),
                                });
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .on_drag(drag.clone(), move |drag, _, _, cx| {
                            if let Ok(mut rt) = drag_runtime.lock() {
                                rt.drag = Some(drag.clone());
                            }
                            cx.new(|_| DesktopDragGhost::new(drag))
                        })
                        .external_drag_payload::<DesktopDrag>(move |drag, _window, _cx| {
                            let entries: Vec<(PathBuf, bool)> =
                                drag.paths.iter().map(|p| (p.clone(), p.is_dir())).collect();
                            Some(gpui_kit::ExternalDragPayload::Files(
                                gpui_kit::FileDragPaths::new(entries),
                            ))
                        })
                        .child(icon_el)
                        .child(
                            div()
                                .w_full()
                                .text_size(theme::text_caption())
                                .text_color(theme::white(0.88))
                                .text_center()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(item.name.clone()),
                        );
                    if folder_nav && is_dir_item {
                        let dest = path.clone();
                        tile = tile.on_drop(cx.listener(
                            move |view, drag: &DesktopDrag, _window, cx| {
                                view.drop_into_folder(drag, &dest);
                                cx.stop_propagation();
                                cx.notify();
                            },
                        ));
                    }
                    tiles.push(tile.into_any_element());
                }
                container
                    .child(div().flex().flex_wrap().gap(px(2.)).children(tiles))
                    .into_any_element()
            }
        };

        // ---- 提示条 ----
        let notice_el: Option<AnyElement> = self
            .notice
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(4))
            .map(|(msg, _)| {
                div()
                    .px(theme::space_md())
                    .pb(theme::space_xs())
                    .text_size(theme::text_caption())
                    .text_color(accent)
                    .child(msg.clone())
                    .into_any_element()
            });

        // ---- 右键菜单 ----
        let menu_overlay: Option<AnyElement> = self.context_menu.clone().map(|menu| {
            let mw = if menu.fence_menu { 224.0 } else { 172.0 };
            let mut rows: Vec<AnyElement> = Vec::new();
            if menu.fence_menu {
                let (in_group, others) = {
                    let rt = lock(&self.runtime);
                    let in_group = rt.config.fence(self.id).and_then(|f| f.tab_group).is_some();
                    let others: Vec<(u64, String)> = rt
                        .config
                        .fences
                        .iter()
                        .filter(|f| f.id != self.id)
                        .map(|f| (f.id, f.title.clone()))
                        .collect();
                    (in_group, others)
                };
                if in_group {
                    rows.push(
                        menu_button(
                            format!("dfence-menu-detach-{}", self.id),
                            crate::i18n::t("拆出为独立栅栏"),
                            cx,
                            move |view, _w, cx| {
                                {
                                    let mut rt = lock(&view.runtime);
                                    if rt.config.detach_tab(view.id) {
                                        let _ = store::save(&rt.config);
                                        rt.version += 1;
                                    }
                                }
                                view.context_menu = None;
                                view.set_notice("已拆出为独立栅栏".into());
                                cx.notify();
                            },
                        )
                        .into_any_element(),
                    );
                }
                for (oid, title) in others {
                    let short: String = title.chars().take(10).collect();
                    let label = format!("{}「{}」", crate::i18n::t("合并为标签页：与"), short);
                    rows.push(
                        menu_button(
                            format!("dfence-menu-merge-{}-{oid}", self.id),
                            &label,
                            cx,
                            move |view, _w, cx| {
                                {
                                    let mut rt = lock(&view.runtime);
                                    if rt.config.merge_tabs(view.id, oid) {
                                        if let Some(g) =
                                            rt.config.fence(view.id).and_then(|f| f.tab_group)
                                        {
                                            rt.active_tabs.insert(g, view.id);
                                        }
                                        let _ = store::save(&rt.config);
                                        rt.version += 1;
                                    }
                                }
                                view.context_menu = None;
                                view.set_notice("已合并为标签页，可在顶部标签切换".into());
                                cx.notify();
                            },
                        )
                        .into_any_element(),
                    );
                }
            } else {
                match menu.path.clone() {
                    Some(path) => {
                        let selected_count = self.selected.len().max(1);
                        if selected_count <= 1 {
                            let open_path = path.clone();
                            rows.push(
                                menu_button(
                                    format!("dfence-menu-open-{}", self.id),
                                    crate::i18n::t("打开"),
                                    cx,
                                    move |view, _w, cx| {
                                        view.context_menu = None;
                                        let _ = win::open_path(&open_path);
                                        cx.notify();
                                    },
                                )
                                .into_any_element(),
                            );
                            if menu.is_dir && fence.kind == FenceKind::Folder {
                                let enter_path = path.clone();
                                rows.push(
                                    menu_button(
                                        format!("dfence-menu-enter-{}", self.id),
                                        crate::i18n::t("进入文件夹"),
                                        cx,
                                        move |view, _w, cx| {
                                            view.context_menu = None;
                                            view.navigate_folder(&enter_path);
                                            cx.notify();
                                        },
                                    )
                                    .into_any_element(),
                                );
                            }
                            let rename_path = path.clone();
                            rows.push(
                                menu_button(
                                    format!("dfence-menu-rename-{}", self.id),
                                    crate::i18n::t("重命名"),
                                    cx,
                                    move |view, window, cx| {
                                        view.context_menu = None;
                                        view.begin_rename(rename_path.clone(), window, cx);
                                    },
                                )
                                .into_any_element(),
                            );
                        }
                        if selected_count <= 1 {
                            let reveal_path = path.clone();
                            rows.push(
                                menu_button(
                                    format!("dfence-menu-reveal-{}", self.id),
                                    crate::i18n::t("在资源管理器中显示"),
                                    cx,
                                    move |view, _w, cx| {
                                        view.context_menu = None;
                                        let _ = win::reveal_in_explorer(&reveal_path);
                                        cx.notify();
                                    },
                                )
                                .into_any_element(),
                            );
                        }
                        if matches!(fence.kind, FenceKind::Virtual | FenceKind::Desktop) {
                            let back_paths: Vec<PathBuf> = self.selected.iter().cloned().collect();
                            let label = if selected_count > 1 {
                                format!("{}（{} 项）", crate::i18n::t("移回桌面"), selected_count)
                            } else {
                                crate::i18n::t("移回桌面").to_string()
                            };
                            rows.push(
                                menu_button(
                                    format!("dfence-menu-back-{}", self.id),
                                    &label,
                                    cx,
                                    move |view, _w, cx| {
                                        view.context_menu = None;
                                        for p in &back_paths {
                                            view.move_back_to_desktop(p);
                                        }
                                        cx.notify();
                                    },
                                )
                                .into_any_element(),
                            );
                        }
                        let label = if selected_count > 1 {
                            format!(
                                "{}（{} 项）",
                                crate::i18n::t("删除到回收站"),
                                selected_count
                            )
                        } else {
                            crate::i18n::t("删除到回收站").to_string()
                        };
                        rows.push(
                            menu_button(
                                format!("dfence-menu-delete-{}", self.id),
                                &label,
                                cx,
                                move |view, _w, cx| {
                                    view.context_menu = None;
                                    view.delete_selected();
                                    cx.notify();
                                },
                            )
                            .into_any_element(),
                        );
                    }
                    None => {
                        rows.push(
                            menu_button(
                                format!("dfence-menu-newfolder-{}", self.id),
                                crate::i18n::t("新建文件夹"),
                                cx,
                                move |view, window, cx| {
                                    view.context_menu = None;
                                    view.begin_new_folder(window, cx);
                                },
                            )
                            .into_any_element(),
                        );
                        rows.push(
                            menu_button(
                                format!("dfence-menu-refresh-{}", self.id),
                                crate::i18n::t("刷新"),
                                cx,
                                move |view, _w, cx| {
                                    view.context_menu = None;
                                    view.last_scan = Instant::now() - Duration::from_secs(2);
                                    view.items.clear();
                                    cx.notify();
                                },
                            )
                            .into_any_element(),
                        );
                        rows.push(
                            menu_button(
                                format!("dfence-menu-undo-{}", self.id),
                                crate::i18n::t("撤销上一步"),
                                cx,
                                move |view, _w, cx| {
                                    view.context_menu = None;
                                    view.undo_last();
                                    cx.notify();
                                },
                            )
                            .into_any_element(),
                        );
                    }
                }
            }
            let menu_h = if menu.fence_menu {
                rows.len() as f32 * 27.0 + 10.0
            } else if menu.path.is_some() {
                210.0
            } else {
                108.0
            };
            let win_h = if rolled { Fence::TITLE_HEIGHT } else { fence.h };
            let mx = menu.x.clamp(4.0, (fence.w - mw - 4.0).max(4.0));
            let my = menu.y.clamp(4.0, (win_h - menu_h - 4.0).max(4.0));
            div()
                .id(SharedString::from(format!(
                    "dfence-menu-backdrop-{}",
                    self.id
                )))
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|view, _: &MouseDownEvent, _window, cx| {
                        view.context_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("dfence-menu-{}", self.id)))
                        .absolute()
                        .left(px(mx))
                        .top(px(my))
                        .w(px(mw))
                        .p(theme::space_xs())
                        .rounded(theme::radius_md())
                        .bg(theme::black(0.86))
                        .border_1()
                        .border_color(theme::white(0.18))
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(rows),
                )
                .into_any_element()
        });

        let fence_tab_group = fence.tab_group;
        let fence_tabs_bar: Option<AnyElement> = if group_tabs.len() > 1 {
            let mut row = div()
                .h(px(TABS_BAR_HEIGHT))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(theme::space_md())
                .px(theme::space_md())
                .border_b_1()
                .border_color(line);
            for (tid, title) in group_tabs {
                let active = tid == self.id;
                let drag_payload = TabDragPayload {
                    fence_id: tid,
                    source_window: self.window_key,
                    title: title.clone(),
                };
                let drag_runtime = self.runtime.clone();
                row = row.child(
                    div()
                        .id(SharedString::from(format!(
                            "dfence-ftab-{}-{tid}",
                            self.window_key
                        )))
                        .h_full()
                        .flex()
                        .items_center()
                        .px(px(2.))
                        .cursor_pointer()
                        .text_size(theme::text_meta())
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active { theme::white(0.95) } else { muted })
                        .border_b_1()
                        .border_color(if active { accent } else { theme::white(0.0) })
                        .hover(|s| s.text_color(theme::white(0.9)))
                        .child(title)
                        .on_click(cx.listener(move |view, _: &ClickEvent, _window, cx| {
                            if let Some(g) = fence_tab_group {
                                view.switch_tab(g, tid, cx);
                            }
                        }))
                        .on_drag(drag_payload, move |payload, _, _, cx| {
                            if let Ok(mut rt) = drag_runtime.lock() {
                                rt.tab_drag = Some(payload.clone());
                            }
                            cx.new(|_| DesktopDragGhost::from_label(payload.title.clone()))
                        })
                        .on_drop(cx.listener(
                            move |view, payload: &TabDragPayload, _window, cx| {
                                if payload.source_window == view.window_key {
                                    view.reorder_tab(payload.fence_id, tid);
                                }
                                cx.stop_propagation();
                                cx.notify();
                            },
                        )),
                );
            }
            Some(row.into_any_element())
        } else {
            None
        };

        let edit_overlay: Option<AnyElement> = self.edit.as_ref().map(|edit| {
            let title = match &edit.kind {
                EditKind::Rename(_) => crate::i18n::t("重命名"),
                EditKind::NewFolder => crate::i18n::t("新建文件夹"),
            };
            let error_el = edit.error.clone().map(|e| {
                div()
                    .text_size(theme::text_caption())
                    .text_color(theme::hex(0xff8080))
                    .child(e)
                    .into_any_element()
            });
            div()
                .id(SharedString::from(format!(
                    "dfence-edit-backdrop-{}",
                    self.window_key
                )))
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .w(px(250.))
                        .p(theme::space_md())
                        .rounded(theme::radius_md())
                        .bg(theme::black(0.92))
                        .border_1()
                        .border_color(theme::white(0.22))
                        .flex()
                        .flex_col()
                        .gap(theme::space_sm())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_size(theme::text_ui())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::white(0.95))
                                .child(title),
                        )
                        .child(
                            Input::new(&self.edit_input)
                                .appearance(false)
                                .bordered(true)
                                .w_full()
                                .h(px(30.))
                                .px(theme::space_sm())
                                .text_size(theme::text_ui()),
                        )
                        .children(error_el)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme::space_sm())
                                .child(div().flex_1())
                                .child(menu_button(
                                    format!("dfence-edit-cancel-{}", self.window_key),
                                    crate::i18n::t("取消"),
                                    cx,
                                    |view, window, cx| view.cancel_edit(window, cx),
                                ))
                                .child(menu_button(
                                    format!("dfence-edit-ok-{}", self.window_key),
                                    crate::i18n::t("确定"),
                                    cx,
                                    |view, window, cx| view.confirm_edit(window, cx),
                                )),
                        ),
                )
                .into_any_element()
        });

        div()
            .id(SharedString::from(format!(
                "dfence-root-{}",
                self.window_key
            )))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(theme::black(bg_alpha))
            .overflow_hidden()
            .text_color(theme::white(0.92))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, ev: &KeyDownEvent, window, cx| {
                if view.handle_key(ev, window, cx) {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _: &MouseDownEvent, window, cx| {
                    if view.edit.is_none() {
                        view.focus.focus(window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|view, ev: &MouseDownEvent, _window, cx| {
                    if view.edit.is_none() {
                        view.selected.clear();
                        view.context_menu = Some(ContextMenuState {
                            path: None,
                            is_dir: false,
                            fence_menu: false,
                            x: ev.position.x.as_f32(),
                            y: ev.position.y.as_f32(),
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_drop(
                cx.listener(move |view, paths: &ExternalPaths, _window, cx| {
                    let list: Vec<PathBuf> = paths.paths().to_vec();
                    view.handle_external_drop(&list);
                    cx.notify();
                }),
            )
            .child(title_bar)
            .when_some(fence_tabs_bar, |d, t| d.child(t))
            .when_some(tab_bar, |d, t| d.child(t))
            .when_some(notice_el, |d, n| d.child(n))
            .child(body)
            .when_some(edit_overlay, |d, e| d.child(e))
            .when_some(menu_overlay, |d, m| d.child(m))
            .child(
                div()
                    .id(SharedString::from(format!(
                        "dfence-resize-{}",
                        self.window_key
                    )))
                    .absolute()
                    .right(px(2.))
                    .bottom(px(2.))
                    .w(px(14.))
                    .h(px(14.))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|view, _: &MouseDownEvent, _window, cx| {
                            let hwnd = view.hwnd;
                            if hwnd != 0
                                && let (Some(cur), Some(rect)) =
                                    (win::cursor_pos(), win::window_rect(hwnd))
                            {
                                view.drag_op = Some(WindowDragOp::Resize {
                                    hwnd,
                                    start_cursor: cur,
                                    start_w: rect.2 - rect.0,
                                    start_h: rect.3 - rect.1,
                                });
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }
}
