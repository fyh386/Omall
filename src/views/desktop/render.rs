use super::*;

pub(super) fn header_button(
    id: String,
    icon: Icon,
    cx: &mut Context<FenceView>,
    on_click: impl Fn(&mut FenceView, &mut Window, &mut Context<FenceView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .w(px(24.))
        .h(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::radius_xs())
        .cursor_pointer()
        .hover(|s| s.bg(theme::white(0.14)))
        .child(assets::icon(icon, 13., theme::white(0.78)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
            on_click(view, window, cx);
        }))
}

pub(super) fn menu_button(
    id: String,
    label: &str,
    cx: &mut Context<FenceView>,
    on_click: impl Fn(&mut FenceView, &mut Window, &mut Context<FenceView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .h(px(26.))
        .px(px(9.))
        .flex()
        .items_center()
        .rounded(theme::radius_xs())
        .cursor_pointer()
        .text_size(theme::text_meta())
        .text_color(theme::white(0.9))
        .hover(|s| s.bg(theme::white(0.14)))
        .child(label.to_string())
        .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
            on_click(view, window, cx);
        }))
}

pub(super) fn action_btn(id: String, label: &str, primary: bool) -> Stateful<Div> {
    let (bg, hover_bg, fg, border) = if primary {
        (
            theme::success(),
            theme::success_press(),
            theme::hex(0xffffff),
            theme::success(),
        )
    } else {
        (
            theme::panel_bg(),
            theme::card(),
            theme::ink(),
            theme::stroke(),
        )
    };
    div()
        .id(SharedString::from(id))
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(5.))
        .flex_shrink_0()
        .rounded(theme::radius_xs())
        .border_1()
        .border_color(border)
        .cursor_pointer()
        .text_size(theme::text_meta())
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .bg(bg)
        .hover(move |s| s.bg(hover_bg))
        .child(label.to_string())
}

pub(super) fn format_layout_time(secs: u64) -> String {
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(secs as i64) else {
        return secs.to_string();
    };
    let t = time::OffsetDateTime::now_local()
        .map(|n| t.to_offset(n.offset()))
        .unwrap_or(t);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    )
}

pub(super) fn card(title: &'static str, children: Vec<AnyElement>) -> AnyElement {
    crate::ui::card()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(14.))
        .bg(theme::card())
        .child(
            div()
                .text_size(theme::text_body())
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink())
                .child(crate::i18n::t(title)),
        )
        .children(children)
        .into_any_element()
}

pub(super) fn row(label: &'static str, controls: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(theme::space_sm())
        .min_h(px(28.))
        .flex_wrap()
        .child(
            div()
                .text_size(theme::text_meta())
                .text_color(theme::ink2())
                .child(crate::i18n::t(label)),
        )
        .children(controls)
        .into_any_element()
}

impl Omall {
    pub fn render_desktop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.desktop.activate();
        let (config, item_count, active, icons_hidden, open_count, desktop_dir, hidden_all) = {
            let rt = lock(&self.desktop.runtime);
            (
                rt.config.clone(),
                rt.items.len(),
                rt.active,
                rt.icons_hidden,
                rt.open_fences.len(),
                rt.desktop_dir.clone(),
                rt.hidden_all,
            )
        };
        let notice = self.desktop.notice.clone();

        let accent = theme::accent();
        let ink2 = theme::ink2();

        // ---- 顶部工具栏 ----
        let title_input = self.desktop.new_title.clone();
        let add_virtual = action_btn("desktop-add-fence".into(), "新建栅栏", true).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                let raw = this.desktop.new_title.read(cx).value().trim().to_string();
                let area = app_work_area(cx);
                let mut rt = lock(&this.desktop.runtime);
                let id = rt.config.next_id();
                let title = if raw.is_empty() {
                    format!("栅栏 {id}")
                } else {
                    raw
                };
                let offset = ((id as f32) % 6.0) * 28.0;
                let fence = Fence {
                    id,
                    title,
                    kind: FenceKind::Virtual,
                    x: area.x + 60.0 + offset,
                    y: area.y + 60.0 + offset,
                    ..Default::default()
                };
                rt.config.add_fence(fence);
                let _ = store::save(&rt.config);
                rt.version += 1;
                drop(rt);
                this.desktop
                    .new_title
                    .update(cx, |st, cx| st.set_value("", window, cx));
                this.desktop.notice = Some("已创建栅栏".into());
                cx.notify();
            }),
        );
        let add_folder = action_btn("desktop-add-folder".into(), "新建文件夹门户", false).on_click(
            cx.listener(|_this, _: &ClickEvent, window, cx| {
                crate::dialog::pick_folder(
                    window,
                    cx,
                    |dialog| dialog.set_title(crate::i18n::t("选择作为门户的文件夹")),
                    |picked, this, _window, cx| {
                        let Some(dir) = picked else {
                            return;
                        };
                        let area = app_work_area(cx);
                        let title = dir
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "文件夹".into());
                        let mut rt = lock(&this.desktop.runtime);
                        let id = rt.config.next_id();
                        let fence = Fence {
                            id,
                            title,
                            kind: FenceKind::Folder,
                            folder: Some(dir.to_string_lossy().to_string()),
                            x: area.x + 90.0,
                            y: area.y + 90.0,
                            ..Default::default()
                        };
                        rt.config.add_fence(fence);
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        this.desktop.notice = Some("已创建文件夹门户".into());
                        cx.notify();
                    },
                );
            }),
        );
        let apply_rules_btn = action_btn("desktop-apply-rules".into(), "立即应用规则", false)
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                let mut rt = lock(&this.desktop.runtime);
                let items = rt.items.clone();
                let changed = rules::apply_rules(&mut rt.config, &items);
                let _ = store::save(&rt.config);
                rt.version += 1;
                drop(rt);
                this.desktop.notice = Some(format!("已应用规则：{changed} 项发生变化"));
                cx.notify();
            }));
        let snap_btn = action_btn("desktop-snapshot-save".into(), "保存布局快照", false).on_click(
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                let name = format!("布局 {}", store::now_secs());
                let rt = lock(&this.desktop.runtime);
                let res = store::save_snapshot_to(&store::dir(), &rt.config, &name);
                drop(rt);
                match res {
                    Ok(info) => {
                        this.desktop.refresh_meta();
                        this.desktop.notice = Some(format!("已保存快照：{}", info.name));
                    }
                    Err(e) => this.desktop.notice = Some(e),
                }
                cx.notify();
            }),
        );
        let backup_btn = action_btn("desktop-backup-now".into(), "立即备份", false).on_click(
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                let rt = lock(&this.desktop.runtime);
                let res = store::daily_backup(&rt.config);
                drop(rt);
                match res {
                    Ok(Some(_)) => {
                        this.desktop.refresh_meta();
                        this.desktop.notice = Some("已生成今日备份".into());
                    }
                    Ok(None) => {
                        this.desktop.refresh_meta();
                        this.desktop.notice = Some("今日备份已存在".into());
                    }
                    Err(e) => this.desktop.notice = Some(e),
                }
                cx.notify();
            }),
        );
        let export_btn = action_btn("desktop-export".into(), "导出配置", false).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                let rt = lock(&this.desktop.runtime);
                let json = store::export_json(&rt.config);
                drop(rt);
                match json {
                    Ok(text) => crate::dialog::save_file(
                        window,
                        cx,
                        |dialog| {
                            dialog
                                .set_title(crate::i18n::t("导出桌面配置"))
                                .set_file_name("omall-desktop.json")
                        },
                        move |picked, this, _window, cx| {
                            let Some(path) = picked else {
                                return;
                            };
                            match std::fs::write(&path, &text) {
                                Ok(()) => {
                                    this.desktop.notice =
                                        Some(format!("桌面配置已导出：{}", path.display()))
                                }
                                Err(e) => this.desktop.notice = Some(format!("导出失败：{e}")),
                            }
                            cx.notify();
                        },
                    ),
                    Err(e) => this.desktop.notice = Some(e),
                }
            }),
        );
        let import_btn = action_btn("desktop-import".into(), "导入配置", false).on_click(
            cx.listener(|_this, _: &ClickEvent, window, cx| {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog
                            .set_title(crate::i18n::t("导入桌面配置"))
                            .add_filter("JSON", &["json"])
                    },
                    |picked, this, _window, cx| {
                        let Some(path) = picked else {
                            return;
                        };
                        let text = match std::fs::read_to_string(&path) {
                            Ok(t) => t,
                            Err(e) => {
                                this.desktop.notice = Some(format!("读取失败：{e}"));
                                cx.notify();
                                return;
                            }
                        };
                        match store::import_json(&text) {
                            Ok(mut cfg) => {
                                cfg.seeded = true;
                                let mut rt = lock(&this.desktop.runtime);
                                rt.config = cfg;
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                                drop(rt);
                                this.desktop.notice = Some("桌面配置已导入".into());
                            }
                            Err(e) => this.desktop.notice = Some(e),
                        }
                        cx.notify();
                    },
                );
            }),
        );

        let toolbar = div()
            .w_full()
            .flex()
            .items_center()
            .gap(theme::space_sm())
            .flex_wrap()
            .child(
                div()
                    .w(px(220.))
                    .h(px(30.))
                    .px(theme::space_sm())
                    .flex()
                    .items_center()
                    .rounded(theme::radius_sm())
                    .border_1()
                    .border_color(theme::stroke())
                    .bg(theme::window_bg())
                    .child(
                        Input::new(&title_input)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .text_size(theme::text_meta()),
                    ),
            )
            .child(add_virtual)
            .child(add_folder)
            .child(apply_rules_btn)
            .child(snap_btn)
            .child(backup_btn)
            .child(export_btn)
            .child(import_btn);

        // ---- 状态概览 ----
        let icon_vis = win::desktop_icons_visible();
        let status_text = format!(
            "{} · {} · Windows 桌面图标：{} · 桌面项 {} · 已打开栅栏 {}",
            if active { "运行中" } else { "未激活" },
            if icons_hidden {
                "图标已隐藏"
            } else {
                "图标显示中"
            },
            match icon_vis {
                Some(true) => "可见",
                Some(false) => "已隐藏",
                None => "未找到",
            },
            item_count,
            open_count
        );
        let show_toggle = action_btn(
            "desktop-toggle-show-fences".into(),
            if config.settings.show_fence_windows {
                "暂停显示桌面栅栏"
            } else {
                "显示桌面栅栏"
            },
            false,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            let mut rt = lock(&this.desktop.runtime);
            rt.config.settings.show_fence_windows = !rt.config.settings.show_fence_windows;
            let _ = store::save(&rt.config);
            rt.version += 1;
            drop(rt);
            cx.notify();
        }));
        let hide_all_btn = action_btn(
            "desktop-toggle-hide-all".into(),
            if hidden_all {
                "显示全部栅栏"
            } else {
                "隐藏全部栅栏"
            },
            false,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            let mut rt = lock(&this.desktop.runtime);
            rt.hidden_all = !rt.hidden_all;
            rt.version += 1;
            drop(rt);
            cx.notify();
        }));
        let auto_rules = action_btn(
            "desktop-toggle-auto-rules".into(),
            if config.settings.auto_apply_rules {
                "自动整理：开"
            } else {
                "自动整理：关"
            },
            false,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            let mut rt = lock(&this.desktop.runtime);
            rt.config.settings.auto_apply_rules = !rt.config.settings.auto_apply_rules;
            let _ = store::save(&rt.config);
            rt.version += 1;
            drop(rt);
            cx.notify();
        }));
        let status_card = card(
            "桌面整理状态",
            vec![
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .flex_wrap()
                    .child(
                        div()
                            .text_size(theme::text_meta())
                            .text_color(ink2)
                            .child(status_text),
                    )
                    .into_any_element(),
                row(
                    "桌面图标与显示",
                    vec![
                        show_toggle.into_any_element(),
                        hide_all_btn.into_any_element(),
                        auto_rules.into_any_element(),
                    ],
                ),
                row(
                    "桌面目录",
                    vec![
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_meta())
                            .text_color(ink2)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(desktop_dir.display().to_string())
                            .into_any_element(),
                    ],
                ),
            ],
        );

        // ---- 栅栏列表 ----
        let mut fence_rows: Vec<AnyElement> = Vec::new();
        for fence in &config.fences {
            let id = fence.id;
            let selected = self.desktop.selected_fence == Some(id);
            let mut controls: Vec<AnyElement> = Vec::new();
            controls.push(
                action_btn(
                    format!("desktop-fence-vis-{id}"),
                    if fence.visible { "隐藏" } else { "显示" },
                    false,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let mut rt = lock(&this.desktop.runtime);
                    if let Some(f) = rt.config.fence_mut(id) {
                        f.visible = !f.visible;
                    }
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    cx.notify();
                }))
                .into_any_element(),
            );
            controls.push(
                action_btn(
                    format!("desktop-fence-roll-{id}"),
                    if fence.rolled { "展开" } else { "收起" },
                    false,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let mut rt = lock(&this.desktop.runtime);
                    if let Some(f) = rt.config.fence_mut(id) {
                        f.rolled = !f.rolled;
                    }
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    cx.notify();
                }))
                .into_any_element(),
            );
            controls.push(
                action_btn(
                    format!("desktop-fence-lock-{id}"),
                    if fence.locked { "解锁" } else { "锁定" },
                    false,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let mut rt = lock(&this.desktop.runtime);
                    if let Some(f) = rt.config.fence_mut(id) {
                        f.locked = !f.locked;
                    }
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    cx.notify();
                }))
                .into_any_element(),
            );
            controls.push(
                action_btn(format!("desktop-fence-select-{id}"), "选项", selected)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.desktop.selected_fence = if this.desktop.selected_fence == Some(id) {
                            None
                        } else {
                            Some(id)
                        };
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            controls.push(
                action_btn(format!("desktop-fence-delete-{id}"), "删除", false)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let mut rt = lock(&this.desktop.runtime);
                        let removed = rt.config.remove_fence(id);
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        if removed {
                            this.desktop.selected_fence = None;
                            this.desktop.notice = Some("已删除栅栏".into());
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            fence_rows.push(
                div()
                    .id(SharedString::from(format!("desktop-fence-{id}")))
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .min_h(px(34.))
                    .px(theme::space_sm())
                    .rounded(theme::radius_sm())
                    .bg(if selected {
                        theme::accent_soft()
                    } else {
                        theme::layer()
                    })
                    .border_1()
                    .border_color(if selected {
                        accent.opacity(0.5)
                    } else {
                        theme::stroke()
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(theme::radius_xs())
                            .bg(accent.opacity(0.14))
                            .text_size(theme::text_caption())
                            .text_color(accent)
                            .child(fence.kind.label()),
                    )
                    .child(
                        div()
                            .min_w(px(120.))
                            .text_size(theme::text_ui())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(fence.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(theme::text_caption())
                            .text_color(ink2)
                            .child(format!(
                                "{}×{} @ {},{}",
                                fence.w as i32, fence.h as i32, fence.x as i32, fence.y as i32
                            )),
                    )
                    .when(fence.kind == FenceKind::Virtual, |d| {
                        d.child(
                            div()
                                .text_size(theme::text_caption())
                                .text_color(ink2)
                                .child(format!(
                                    "{} 项",
                                    config.assignments.values().filter(|v| **v == id).count()
                                )),
                        )
                    })
                    .child(div().flex_1())
                    .children(controls)
                    .into_any_element(),
            );
        }
        if fence_rows.is_empty() {
            fence_rows.push(
                div()
                    .text_size(theme::text_meta())
                    .text_color(ink2)
                    .child(crate::i18n::t("暂无栅栏，点击上方「新建栅栏」开始整理桌面"))
                    .into_any_element(),
            );
        }

        // 选中栅栏的选项面板
        if let Some(id) = self.desktop.selected_fence
            && let Some(fence) = config.fence(id).cloned()
        {
            let mut opts: Vec<AnyElement> = Vec::new();
            let mut view_btns: Vec<AnyElement> = Vec::new();
            for (mode, label) in [
                (DesktopViewMode::Icons, "图标"),
                (DesktopViewMode::List, "列表"),
                (DesktopViewMode::Details, "详情"),
            ] {
                let active_mode = fence.view == mode;
                view_btns.push(
                    action_btn(format!("desktop-opt-view-{id}-{label}"), label, active_mode)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let mut rt = lock(&this.desktop.runtime);
                            if let Some(f) = rt.config.fence_mut(id) {
                                f.view = mode;
                            }
                            let _ = store::save(&rt.config);
                            rt.version += 1;
                            drop(rt);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            let mut size_btns: Vec<AnyElement> = Vec::new();
            for size in ICON_SIZE_PRESETS {
                let active_size = fence.icon_size == *size;
                size_btns.push(
                    action_btn(
                        format!("desktop-opt-size-{id}-{size}"),
                        &format!("{size}"),
                        active_size,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let mut rt = lock(&this.desktop.runtime);
                        if let Some(f) = rt.config.fence_mut(id) {
                            f.icon_size = *size;
                        }
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        cx.notify();
                    }))
                    .into_any_element(),
                );
            }
            let mut opacity_btns: Vec<AnyElement> = Vec::new();
            for op in OPACITY_PRESETS {
                let active_op = (fence.opacity - *op).abs() < 0.01;
                opacity_btns.push(
                    action_btn(
                        format!("desktop-opt-opacity-{id}-{op}"),
                        &format!("{:.0}%", op * 100.0),
                        active_op,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let mut rt = lock(&this.desktop.runtime);
                        if let Some(f) = rt.config.fence_mut(id) {
                            f.opacity = *op;
                        }
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        cx.notify();
                    }))
                    .into_any_element(),
                );
            }
            let mut sort_btns: Vec<AnyElement> = Vec::new();
            for s in [
                FenceSort::Name,
                FenceSort::Modified,
                FenceSort::Size,
                FenceSort::Kind,
            ] {
                let active_sort = fence.sort == s;
                sort_btns.push(
                    action_btn(
                        format!("desktop-opt-sort-{id}-{}", s.label()),
                        s.label(),
                        active_sort,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let mut rt = lock(&this.desktop.runtime);
                        if let Some(f) = rt.config.fence_mut(id) {
                            f.sort = s;
                        }
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        cx.notify();
                    }))
                    .into_any_element(),
                );
            }
            opts.push(
                div()
                    .text_size(theme::text_meta())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::ink())
                    .child(format!("当前栅栏：{}（id {}）", fence.title, fence.id))
                    .into_any_element(),
            );
            opts.push(row("视图", view_btns));
            opts.push(row("图标大小", size_btns));
            opts.push(row("不透明度", opacity_btns));
            let mut size_preset_btns: Vec<AnyElement> = Vec::new();
            for (label, w, h) in [
                ("小", 300.0f32, 340.0f32),
                ("中", 360.0, 420.0),
                ("大", 460.0, 560.0),
            ] {
                let active_size = (fence.w - w).abs() < 2.0 && (fence.h - h).abs() < 2.0;
                size_preset_btns.push(
                    action_btn(
                        format!("desktop-opt-size-preset-{id}-{label}"),
                        label,
                        active_size,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let mut rt = lock(&this.desktop.runtime);
                        if let Some(f) = rt.config.fence_mut(id) {
                            f.w = w;
                            f.h = h;
                        }
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        cx.notify();
                    }))
                    .into_any_element(),
                );
            }
            opts.push(row("尺寸", size_preset_btns));
            let mut tab_btns: Vec<AnyElement> = Vec::new();
            if fence.tab_group.is_some() {
                tab_btns.push(
                    action_btn(format!("desktop-opt-detach-{id}"), "拆出标签页", true)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let mut rt = lock(&this.desktop.runtime);
                            if rt.config.detach_tab(id) {
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                            }
                            drop(rt);
                            this.desktop.notice = Some("已拆出标签页".into());
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            for other in config.fences.iter().filter(|f| f.id != id) {
                let other_id = other.id;
                let short: String = other.title.chars().take(8).collect();
                let active_tab = fence.tab_group.is_some() && fence.tab_group == other.tab_group;
                tab_btns.push(
                    action_btn(
                        format!("desktop-opt-merge-{id}-{other_id}"),
                        &format!("与「{short}」合并"),
                        active_tab,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let mut rt = lock(&this.desktop.runtime);
                        if rt.config.merge_tabs(id, other_id) {
                            if let Some(g) = rt.config.fence(id).and_then(|f| f.tab_group) {
                                rt.active_tabs.insert(g, id);
                            }
                            let _ = store::save(&rt.config);
                            rt.version += 1;
                        }
                        drop(rt);
                        this.desktop.notice = Some("已合并为标签页".into());
                        cx.notify();
                    }))
                    .into_any_element(),
                );
            }
            if !tab_btns.is_empty() {
                opts.push(row("标签页", tab_btns));
            }
            opts.push(row("排序", sort_btns));
            fence_rows.push(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(10.))
                    .rounded(theme::radius_md())
                    .bg(theme::card())
                    .border_1()
                    .border_color(accent.opacity(0.4))
                    .children(opts)
                    .into_any_element(),
            );
        }

        let fences_card = card("栅栏", fence_rows);

        // ---- 智能栅栏模板 ----
        let mut smart_btns: Vec<AnyElement> = Vec::new();
        for tpl in smart::TEMPLATES {
            let key = tpl.key;
            let name = tpl.name;
            smart_btns.push(
                action_btn(format!("desktop-smart-{key}"), name, false)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let area = app_work_area(cx);
                        let mut rt = lock(&this.desktop.runtime);
                        let id = rt.config.next_id();
                        let fence = Fence {
                            id,
                            title: name.to_string(),
                            kind: FenceKind::Smart,
                            smart: Some(smart::template_query(key)),
                            x: area.x + 120.0 + (id % 5) as f32 * 24.0,
                            y: area.y + 120.0,
                            ..Default::default()
                        };
                        rt.config.add_fence(fence);
                        let _ = store::save(&rt.config);
                        rt.version += 1;
                        drop(rt);
                        this.desktop.notice = Some(format!("已创建智能栅栏：{name}"));
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let smart_card = card(
            "智能栅栏（保存的搜索）",
            vec![
                div()
                    .text_size(theme::text_meta())
                    .text_color(ink2)
                    .child(crate::i18n::t(
                        "智能栅栏实时显示符合条件的桌面项（不移动文件）；点击模板立即创建：",
                    ))
                    .into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .flex_wrap()
                    .children(smart_btns)
                    .into_any_element(),
            ],
        );

        // ---- 自动整理规则 ----
        let mut rule_children: Vec<AnyElement> = Vec::new();
        for rule in &config.rules {
            let id = rule.id;
            let target_title = config
                .fence(rule.target_fence)
                .map(|f| f.title.clone())
                .unwrap_or_else(|| "（目标已删除）".into());
            let cond = {
                let mut parts: Vec<String> = Vec::new();
                if !rule.ext.is_empty() {
                    parts.push(format!("扩展名 {}", rule.ext.join(" ")));
                }
                if !rule.kinds.is_empty() {
                    parts.push(format!("类型 {}", rule.kinds.join(" ")));
                }
                if !rule.name_contains.trim().is_empty() {
                    parts.push(format!("名称含「{}」", rule.name_contains));
                }
                if !rule.name_glob.trim().is_empty() {
                    parts.push(format!("通配 {}", rule.name_glob));
                }
                if let Some(d) = rule.modified_within_days {
                    parts.push(format!("近 {d} 天"));
                }
                if let Some(m) = rule.min_size_mb {
                    parts.push(format!("≥{m}MB"));
                }
                if let Some(m) = rule.max_size_mb {
                    parts.push(format!("≤{m}MB"));
                }
                parts.join(" · ")
            };
            rule_children.push(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .min_h(px(30.))
                    .px(theme::space_sm())
                    .rounded(theme::radius_sm())
                    .bg(theme::layer())
                    .border_1()
                    .border_color(theme::stroke())
                    .child(
                        div()
                            .text_size(theme::text_meta())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(rule.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_caption())
                            .text_color(ink2)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(format!(
                                "→ {target_title} · {}",
                                if cond.is_empty() {
                                    "无条件".to_string()
                                } else {
                                    cond
                                }
                            )),
                    )
                    .child(
                        action_btn(
                            format!("desktop-rule-toggle-{id}"),
                            if rule.enabled {
                                "已启用"
                            } else {
                                "已停用"
                            },
                            rule.enabled,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let mut rt = lock(&this.desktop.runtime);
                            if let Some(r) = rt.config.rules.iter_mut().find(|r| r.id == id) {
                                r.enabled = !r.enabled;
                            }
                            let _ = store::save(&rt.config);
                            rt.version += 1;
                            drop(rt);
                            cx.notify();
                        }))
                        .into_any_element(),
                    )
                    .child(
                        action_btn(format!("desktop-rule-del-{id}"), "删除", false)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let mut rt = lock(&this.desktop.runtime);
                                rt.config.remove_rule(id);
                                let _ = store::save(&rt.config);
                                rt.version += 1;
                                drop(rt);
                                cx.notify();
                            }))
                            .into_any_element(),
                    )
                    .into_any_element(),
            );
        }
        if rule_children.is_empty() {
            rule_children.push(
                div()
                    .text_size(theme::text_meta())
                    .text_color(ink2)
                    .child(crate::i18n::t("暂无规则"))
                    .into_any_element(),
            );
        }
        let mut preset_btns: Vec<AnyElement> = Vec::new();
        for preset in rules::PRESETS {
            let preset_copy = *preset;
            preset_btns.push(
                action_btn(
                    format!("desktop-rule-preset-{}", preset.key),
                    &format!("+ {}", preset.name),
                    false,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let mut rt = lock(&this.desktop.runtime);
                    let target = rt
                        .config
                        .fences
                        .iter()
                        .find(|f| f.kind == FenceKind::Virtual)
                        .map(|f| f.id);
                    let Some(target) = target else {
                        this.desktop.notice = Some("请先新建一个虚拟栅栏作为整理目标".into());
                        return;
                    };
                    let mut rule = rules::preset_rule(&preset_copy);
                    rule.target_fence = target;
                    rt.config.add_rule(rule);
                    let _ = store::save(&rt.config);
                    rt.version += 1;
                    drop(rt);
                    this.desktop.notice = Some(format!("已添加规则预设：{}", preset_copy.name));
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        rule_children.push(
            div()
                .text_size(theme::text_meta())
                .text_color(ink2)
                .child(crate::i18n::t("添加预设规则（目标为第一个虚拟栅栏）："))
                .into_any_element(),
        );
        rule_children.push(
            div()
                .flex()
                .items_center()
                .gap(theme::space_sm())
                .flex_wrap()
                .children(preset_btns)
                .into_any_element(),
        );
        let rules_card = card("自动整理规则", rule_children);

        // ---- 快照与备份 ----
        let mut snap_children: Vec<AnyElement> = Vec::new();
        for snap in &self.desktop.snapshots {
            let id = snap.id.clone();
            snap_children.push(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .min_h(px(28.))
                    .px(theme::space_sm())
                    .rounded(theme::radius_sm())
                    .bg(theme::layer())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_meta())
                            .text_color(theme::ink())
                            .child(format!("{} · {} 个栅栏", snap.name, snap.fence_count)),
                    )
                    .child(
                        action_btn(format!("desktop-snap-restore-{id}"), "恢复", false)
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _: &ClickEvent, _window, cx| {
                                    let mut rt = lock(&this.desktop.runtime);
                                    let res = store::restore_snapshot_to(
                                        &store::dir(),
                                        &mut rt.config,
                                        &id,
                                    );
                                    match res {
                                        Ok(()) => {
                                            let _ = store::save(&rt.config);
                                            rt.version += 1;
                                            this.desktop.notice = Some("已恢复布局快照".into());
                                        }
                                        Err(e) => this.desktop.notice = Some(e),
                                    }
                                    cx.notify();
                                }
                            }))
                            .into_any_element(),
                    )
                    .child(
                        action_btn(format!("desktop-snap-del-{id}"), "删除", false)
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _: &ClickEvent, _window, cx| {
                                    if let Err(e) = store::delete_snapshot_from(&store::dir(), &id)
                                    {
                                        this.desktop.notice = Some(e);
                                    }
                                    this.desktop.refresh_meta();
                                    cx.notify();
                                }
                            }))
                            .into_any_element(),
                    )
                    .into_any_element(),
            );
        }
        if snap_children.is_empty() {
            snap_children.push(
                div()
                    .text_size(theme::text_meta())
                    .text_color(ink2)
                    .child(crate::i18n::t("暂无布局快照"))
                    .into_any_element(),
            );
        }
        if let Some(latest) = self.desktop.backups.first() {
            let path = latest.path.clone();
            snap_children.push(row(
                "最近备份",
                vec![
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme::text_meta())
                        .text_color(ink2)
                        .child(format!(
                            "{} · {}",
                            latest.name,
                            crate::large_text::format_size(latest.size)
                        ))
                        .into_any_element(),
                    action_btn("desktop-backup-restore".into(), "从该备份恢复", false)
                        .on_click(cx.listener({
                            let path = path.clone();
                            move |this, _: &ClickEvent, _window, cx| {
                                match store::restore_backup_file(Path::new(&path)) {
                                    Ok(mut cfg) => {
                                        cfg.seeded = true;
                                        let mut rt = lock(&this.desktop.runtime);
                                        rt.config = cfg;
                                        let _ = store::save(&rt.config);
                                        rt.version += 1;
                                        drop(rt);
                                        this.desktop.notice = Some("已从备份恢复桌面配置".into());
                                    }
                                    Err(e) => this.desktop.notice = Some(e),
                                }
                                cx.notify();
                            }
                        }))
                        .into_any_element(),
                ],
            ));
        }
        let snapshot_card = card("布局快照与备份", snap_children);

        // ---- 桌面图标排版（真实 Windows 桌面）----
        let pattern_input = self.desktop.icon_pattern.clone();
        let pattern_input_text = self.desktop.icon_pattern.clone();
        let grid_btn = action_btn("desktop-icons-grid".into(), "整理为网格", true).on_click(
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.desktop.run_icon_layout("整理图标网格", || {
                crate::desktop::icons::apply_grid(&crate::desktop::icons::GridOptions::default())
            });
                cx.notify();
            }),
        );
        let restore_btn = action_btn("desktop-icons-restore".into(), "恢复上次布局", false)
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.desktop.run_icon_layout(
                    "恢复桌面图标布局",
                    crate::desktop::icons::restore_last_layout,
                );
                cx.notify();
            }));
        let mut pattern_btns: Vec<AnyElement> = Vec::new();
        for (key, label) in [
            ("heart", "心形"),
            ("star", "星形"),
            ("circle", "圆形"),
            ("spiral", "螺旋"),
            ("wave", "波浪"),
        ] {
            pattern_btns.push(
                action_btn(format!("desktop-icons-pattern-{key}"), label, false)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        let key = key.to_string();
                        this.desktop
                            .run_icon_layout(&format!("{label}图案排版"), move || {
                                crate::desktop::icons::apply_pattern(
                                    &crate::desktop::icons::PatternOptions {
                                        pattern: key,
                                        ..Default::default()
                                    },
                                )
                            });
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let text_pattern_btn = action_btn("desktop-icons-pattern-text".into(), "文字排版", false)
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                let text = pattern_input_text.read(cx).value().trim().to_string();
                this.desktop.run_icon_layout("文字图案排版", move || {
                    crate::desktop::icons::apply_pattern(&crate::desktop::icons::PatternOptions {
                        pattern: "text".into(),
                        text: Some(text),
                        ..Default::default()
                    })
                });
                cx.notify();
            }));
        let icon_hint = if hidden_all || icons_hidden {
            "当前真实桌面图标被栅栏隐藏，排版仍会写入桌面坐标，隐藏栅栏后即可看到结果。"
        } else {
            "对真实 Windows 桌面图标排版；若桌面开启了「自动排列图标」，请先在桌面右键 → 查看中取消勾选。排版前会自动备份原布局。若 360桌面助手等工具接管了桌面图标，请先退出后再排版。"
        };
        let mut icon_children = vec![
            div()
                .text_size(theme::text_meta())
                .text_color(ink2)
                .child(crate::i18n::t(icon_hint))
                .into_any_element(),
            row(
                "网格 / 恢复",
                vec![grid_btn.into_any_element(), restore_btn.into_any_element()],
            ),
            row("图案", pattern_btns),
            row(
                "文字图案",
                vec![
                    div()
                        .w(px(200.))
                        .h(px(30.))
                        .px(theme::space_sm())
                        .flex()
                        .items_center()
                        .rounded(theme::radius_sm())
                        .border_1()
                        .border_color(theme::stroke())
                        .bg(theme::window_bg())
                        .child(
                            Input::new(&pattern_input)
                                .appearance(false)
                                .bordered(false)
                                .w_full()
                                .text_size(theme::text_meta()),
                        )
                        .into_any_element(),
                    text_pattern_btn.into_any_element(),
                ],
            ),
        ];
        let history = crate::desktop::icons::list_history();
        if !history.is_empty() {
            icon_children.push(row(
                "历史备份",
                vec![
                    div()
                        .text_size(theme::text_meta())
                        .text_color(ink2)
                        .child(format!(
                            "共 {} 份，可恢复到任意一份（保留最近 50 份）",
                            history.len()
                        ))
                        .into_any_element(),
                ],
            ));
            for snap in history.into_iter().take(6) {
                let id = snap.id.clone();
                let desc = format!(
                    "{} · {} · {} 个图标",
                    format_layout_time(snap.created),
                    snap.label,
                    snap.count
                );
                icon_children.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::space_sm())
                        .min_h(px(28.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(theme::text_meta())
                                .text_color(ink2)
                                .child(desc),
                        )
                        .child(
                            action_btn(
                                format!("desktop-icons-restore-snap-{}", snap.id),
                                "恢复",
                                false,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _window, cx| {
                                    let id = id.clone();
                                    this.desktop.run_icon_layout("恢复历史布局", move || {
                                        crate::desktop::icons::restore_snapshot(&id)
                                    });
                                    cx.notify();
                                },
                            )),
                        )
                        .into_any_element(),
                );
            }
        }
        let icon_card = card("桌面图标排版", icon_children);

        let notice_el = notice.map(|n| {
            div()
                .text_size(theme::text_meta())
                .text_color(accent)
                .child(n)
                .into_any_element()
        });

        let content = div()
            .id("desktop-control-scroll")
            .size_full()
            .overflow_y_scroll()
            .p(theme::space_md())
            .flex()
            .flex_col()
            .gap(theme::space_md())
            .child(toolbar)
            .children(notice_el)
            .child(status_card)
            .child(fences_card)
            .child(smart_card)
            .child(rules_card)
            .child(icon_card)
            .child(snapshot_card)
            .child(
                div()
                    .text_size(theme::text_caption())
                    .text_color(ink2)
                    .child(crate::i18n::t(
                        "提示：桌面栅栏窗口可直接拖动标题栏移动、拖动边缘缩放、双击标题栏收起/展开；在设置 → 功能开关中关闭「桌面」会停止管理并恢复 Windows 桌面图标。",
                    )),
            );
        let _ = window;
        let _ = cx;
        content.into_any_element()
    }
}
