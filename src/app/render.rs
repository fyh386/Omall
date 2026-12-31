use super::*;

impl Omall {
    pub(super) fn tab_label(&self, tab: &AppTab) -> String {
        if tab.kind == Tab::Files {
            if self.files.file_name.trim().is_empty() {
                "文件管理".to_string()
            } else {
                self.files.file_name.clone()
            }
        } else {
            tab.label.clone()
        }
    }

    pub(super) fn render_app_tabs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.tabs.len() <= 1 {
            return None;
        }
        let mut tabs: Vec<AnyElement> = Vec::new();
        for tab in &self.tabs {
            let id = tab.id;
            let active = id == self.active_tab_id;
            let label = crate::i18n::s(&self.tab_label(tab));
            let icon = tab.kind.icon();
            let closable = true;
            let mut row = div()
                .id(SharedString::from(format!("app-tab-{id}")))
                .max_w(px(210.))
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(theme::radius_sm())
                .border_1()
                .border_color(if active {
                    theme::stroke()
                } else {
                    theme::accent().opacity(0.0)
                })
                .cursor_pointer()
                .text_size(theme::text_meta())
                .when(active, |d| {
                    d.bg(theme::card())
                        .text_color(theme::ink())
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!active, |d| d.text_color(theme::ink2()))
                .hover(|s| s.bg(theme::panel_bg()).text_color(theme::ink()))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.activate_app_tab(id, window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                        this.app_tab_menu =
                            Some((id, ev.position.x.as_f32(), ev.position.y.as_f32()));
                        this.menu_open = false;
                        this.view_context_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_drag(
                    AppTabDrag {
                        id,
                        label: label.clone(),
                    },
                    |drag, _, _, cx| {
                        cx.new(|_| AppTabDragGhost {
                            label: drag.label.clone(),
                        })
                    },
                )
                .on_drop(cx.listener(move |this, drag: &AppTabDrag, _window, cx| {
                    this.reorder_app_tab(drag.id, id);
                    cx.notify();
                }))
                .child(assets::icon(
                    icon,
                    13.,
                    if active {
                        theme::accent()
                    } else {
                        theme::ink2().opacity(0.75)
                    },
                ))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(label),
                );
            if closable {
                row = row.child(
                    div()
                        .id(SharedString::from(format!("app-tab-close-{id}")))
                        .w(px(16.))
                        .h(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_size(theme::text_micro())
                        .text_color(theme::ink2().opacity(0.7))
                        .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.close_app_tab(id, window, cx);
                        }))
                        .child("×"),
                );
            }
            tabs.push(row.into_any_element());
        }
        Some(
            div()
                .h(px(38.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(theme::space_xs())
                .px(px(10.))
                .bg(theme::window_bg())
                .border_b_1()
                .border_color(theme::stroke())
                .overflow_hidden()
                .children(tabs)
                .into_any_element(),
        )
    }

    pub(super) fn render_app_tab_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((tab_id, mx, my)) = self.app_tab_menu else {
            return div().into_any_element();
        };
        let Some(index) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return div().into_any_element();
        };
        let count = self.tabs.len();
        let card = theme::panel_bg();
        let ink = theme::ink();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let item = |id: &'static str, label: &'static str, enabled: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(28.))
                .px(px(9.))
                .rounded(theme::radius_xs())
                .cursor_pointer()
                .when(!enabled, |d| d.opacity(0.4))
                .text_size(theme::text_meta())
                .text_color(ink)
                .when(enabled, |d| d.hover(move |s| s.bg(soft)))
                .child(crate::i18n::t(label))
        };
        let other_ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.id != tab_id)
            .map(|t| t.id)
            .collect();
        let left_ids: Vec<u64> = self.tabs[..index].iter().map(|t| t.id).collect();
        let right_ids: Vec<u64> = self.tabs[index + 1..].iter().map(|t| t.id).collect();
        let all_ids: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        let rows = vec![
            item(
                "app-tab-ctx-other",
                "关闭除此之外全部",
                !other_ids.is_empty(),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.close_app_tabs_batch(&other_ids, Some(tab_id), window, cx);
            }))
            .into_any_element(),
            item("app-tab-ctx-left", "关闭左侧", !left_ids.is_empty())
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.close_app_tabs_batch(&left_ids, Some(tab_id), window, cx);
                }))
                .into_any_element(),
            item("app-tab-ctx-right", "关闭右侧", !right_ids.is_empty())
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.close_app_tabs_batch(&right_ids, Some(tab_id), window, cx);
                }))
                .into_any_element(),
            div().h(px(1.)).bg(line).my(px(3.)).into_any_element(),
            item("app-tab-ctx-all", "关闭所有标签页", count > 0)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.close_app_tabs_batch(&all_ids, None, window, cx);
                }))
                .into_any_element(),
        ];
        div()
            .id("app-tab-ctx-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.app_tab_menu = None;
                    this.menu_open = false;
                    this.view_context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("app-tab-ctx-menu")
                    .absolute()
                    .left(px(mx))
                    .top(px(my))
                    .w(px(180.))
                    .p(px(5.))
                    .rounded(theme::radius_md())
                    .bg(card)
                    .border_1()
                    .border_color(line)
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(rows),
            )
            .into_any_element()
    }

    pub(super) fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let file_name = self.current_file_name();
        let menu_fg = if self.menu_open {
            theme::ink()
        } else {
            theme::ink2()
        };
        let menu_btn = div()
            .id("title-menu-btn")
            .w(px(34.))
            .h(px(32.))
            .mr(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::radius_sm())
            .cursor_pointer()
            .when(self.menu_open, |d| d.bg(theme::hover_strong()))
            .hover(|s| s.bg(theme::hover_strong()))
            .child(assets::icon(Icon::Menu, 16., menu_fg))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.menu_open = !this.menu_open;
                cx.notify();
            }));
        crate::ui::title_bar()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(img(assets::brand_image()).w(px(22.)).h(px(22.)))
                    .child(
                        div()
                            .text_size(theme::text_body())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::ink())
                            .child("omall"),
                    ),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(14.))
                    .mx(theme::space_md())
                    .bg(theme::stroke()),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(theme::text_ui())
                    .text_color(theme::ink2())
                    .child(crate::i18n::s(&file_name)),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(menu_btn)
            .child(caption_button(
                "win-min",
                Icon::WinMin,
                WindowControlArea::Min,
                false,
            ))
            .child(if window.is_maximized() {
                caption_button("win-restore", Icon::WinMax, WindowControlArea::Max, false)
                    .into_any_element()
            } else {
                caption_button("win-max", Icon::WinMax, WindowControlArea::Max, false)
                    .into_any_element()
            })
            .child(caption_button(
                "win-close",
                Icon::WinClose,
                WindowControlArea::Close,
                true,
            ))
    }

    /// 顶部工具菜单栏：根据当前打开的视图，渲染其 manifest 声明的工具栏命令。
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
        // 功能关闭时不渲染该功能的工具栏命令，避免绕过入口门禁。
        if !self.active.enabled_in(cx.global::<Prefs>()) {
            return div();
        }
        let manifest = self.active.manifest(&self.manifests);
        let tab_icon = self.active.icon();
        let commands = manifest.toolbar_commands("viewer.toolbar");
        let title = crate::i18n::s(&manifest.name);
        let version = manifest.version.clone();

        let mut els: Vec<AnyElement> = Vec::new();
        for cmd in commands {
            if cmd.id == "md.toggle" {
                continue;
            }
            if cmd.id == "text.format_json"
                && !(self.active == Tab::Text && self.text.large.is_none() && self.text.is_json())
            {
                continue;
            }
            let icon = command_icon(&cmd.id);
            let label = crate::i18n::s(&cmd.title);
            let is_open = cmd.id.ends_with(".open");
            let fg = if is_open {
                theme::accent()
            } else {
                theme::ink2()
            };
            let cmd_id = cmd.id.clone();
            els.push(
                div()
                    .id(SharedString::from(format!("toolbar-{}", cmd.id)))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .text_size(theme::text_ui())
                    .font_weight(if is_open {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(fg)
                    .when(is_open, |d| d.bg(theme::accent_soft()))
                    .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                    .child(assets::icon(icon, 16., fg))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.handle_command(&cmd_id, window, cx);
                    }))
                    .into_any_element(),
            );
        }

        crate::ui::toolbar()
            .children(els)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(24.))
                    .px(theme::space_xs())
                    .child(assets::icon(tab_icon, 13., theme::ink2().opacity(0.75)))
                    .child(
                        div()
                            .text_size(theme::text_caption())
                            .text_color(theme::ink2())
                            .child(format!("{title} · v{version}")),
                    ),
            )
    }

    pub(super) fn render_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let items = [
            (
                SettingsTab::General,
                "设置",
                Icon::Settings,
                "menu-settings",
            ),
            (SettingsTab::About, "关于", Icon::Info, "menu-about"),
        ];
        let mut rows: Vec<AnyElement> = Vec::new();
        rows.push(
            div()
                .id("menu-files")
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(36.))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .text_size(theme::text_label())
                .text_color(theme::ink())
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(Icon::Files, 15., theme::ink2()))
                .child(crate::i18n::t("文件管理"))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.menu_open = false;
                    this.show_files_tab(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        rows.push(
            div()
                .id("menu-browser")
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(36.))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .text_size(theme::text_label())
                .text_color(theme::ink())
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(Icon::Browser, 15., theme::ink2()))
                .child(crate::i18n::t("浏览器"))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.menu_open = false;
                    this.open_browser_window(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        rows.push(
            div()
                .id("menu-miniapp")
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(36.))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .text_size(theme::text_label())
                .text_color(theme::ink())
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(Icon::Miniapp, 15., theme::ink2()))
                .child(crate::i18n::t("小程序"))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.menu_open = false;
                    this.open_miniapp_home(window, cx);
                    cx.notify();
                }))
                .into_any_element(),
        );
        rows.push(
            div()
                .h(px(1.))
                .bg(theme::stroke_strong())
                .my(px(2.))
                .into_any_element(),
        );
        for (tab, label, icon, id) in items {
            rows.push(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .text_size(theme::text_ui())
                    .text_color(theme::ink())
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(icon, 15., theme::ink2()))
                    .child(crate::i18n::t(label))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.menu_open = false;
                        this.open_settings(window, cx, tab);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        div()
            .id("menu-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    if this.menu_open {
                        this.menu_open = false;
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .id("menu-panel")
                    .absolute()
                    .top(px(34.))
                    .right(px(138.))
                    .w(px(228.))
                    .p(px(6.))
                    .rounded(theme::radius_md())
                    .bg(theme::panel_bg())
                    .border_1()
                    .border_color(theme::stroke_strong())
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(rows),
            )
            .into_any_element()
    }

    pub(super) fn render_history_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.history.entries.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(theme::space_sm())
                .rounded(theme::radius_md())
                .bg(theme::layer())
                .border_1()
                .border_color(theme::stroke())
                .child(assets::icon(Icon::History, 26., theme::ink2()))
                .child(
                    div()
                        .text_size(theme::text_ui())
                        .text_color(theme::ink())
                        .child(crate::i18n::t("还没有打开记录")),
                )
                .child(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(theme::ink2())
                        .child(crate::i18n::t("打开文件后会出现在这里")),
                )
                .into_any_element();
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, entry) in self.history.entries.iter().enumerate() {
            let icon = match entry.kind.as_str() {
                "image" => Icon::Image,
                "markdown" => Icon::Markdown,
                "office" => Icon::Office,
                "archive" => Icon::Archive,
                "media" => Icon::Media,
                "download" => Icon::Download,
                "files" => Icon::Files,
                _ => Icon::Text,
            };
            let path = std::path::PathBuf::from(&entry.path);
            let time = History::format_time(entry.opened_at);
            rows.push(
                div()
                    .id(SharedString::from(format!("history-item-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(theme::space_sm())
                    .py(px(7.))
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(icon, 15., theme::accent()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(theme::text_ui())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::ink())
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(entry.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_micro())
                                    .text_color(theme::ink2())
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(entry.path.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::text_micro())
                            .text_color(theme::ink2())
                            .child(time),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if path.is_file() {
                            this.route_path(path.clone(), window, cx);
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
        }
        div()
            .id("history-scroll")
            .size_full()
            .rounded(theme::radius_md())
            .bg(theme::layer())
            .border_1()
            .border_color(theme::stroke())
            .overflow_y_scroll()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(rows)
            .into_any_element()
    }

    pub(super) fn render_panel(
        &mut self,
        id: PanelId,
        elevated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, icon): (String, Icon) = match id {
            PanelId::History => ("文件历史".to_string(), Icon::History),
            PanelId::Image => (self.manifests.image.name.clone(), Icon::Image),
            PanelId::Text => (self.manifests.text.name.clone(), Icon::Text),
            PanelId::Markdown => (self.manifests.markdown.name.clone(), Icon::Markdown),
            PanelId::Office => (self.manifests.office.name.clone(), Icon::Office),
            PanelId::Archive => (self.manifests.archive.name.clone(), Icon::Archive),
            PanelId::Media => (self.manifests.media.name.clone(), Icon::Media),
            PanelId::Download => (self.manifests.download.name.clone(), Icon::Download),
            PanelId::Files => (self.manifests.files.name.clone(), Icon::Files),
            PanelId::Ai => (self.manifests.ai.name.clone(), Icon::Ai),
            PanelId::Clean => (self.manifests.clean.name.clone(), Icon::Clean),
            PanelId::Notes => (self.manifests.notes.name.clone(), Icon::Markdown),
            PanelId::Monitor => (self.manifests.monitor.name.clone(), Icon::Chip),
            PanelId::Clipboard => (self.manifests.clipboard.name.clone(), Icon::Clipboard),
            PanelId::Desktop => (self.manifests.desktop.name.clone(), Icon::Desktop),
            PanelId::Recommend => (self.manifests.recommend.name.clone(), Icon::Recommend),
        };
        let mut header = div()
            .h(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(7.))
            .px(theme::space_md())
            .bg(if elevated {
                theme::panel_bg()
            } else {
                theme::card()
            })
            .border_b_1()
            .border_color(theme::stroke())
            .child(assets::icon(icon, 14., theme::ink2().opacity(0.75)))
            .child(
                div()
                    .text_size(theme::text_caption())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::ink2())
                    .child(crate::i18n::s(&title)),
            )
            .child(div().flex_1());
        if id == PanelId::History {
            let history_cfg = cx.global::<Prefs>().layout.history;
            if history_cfg.mode == PanelMode::Docked
                && matches!(history_cfg.side, DockSide::Left | DockSide::Right)
            {
                let pinned = cx.global::<Prefs>().history_pinned;
                header = header.child(
                    div()
                        .id("history-pin")
                        .px(px(6.))
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::hover_strong()))
                        .child(assets::icon(
                            Icon::Pin,
                            12.,
                            if pinned {
                                theme::accent()
                            } else {
                                theme::ink2()
                            },
                        ))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            let mut prefs = cx.global::<Prefs>().clone();
                            prefs.history_pinned = !prefs.history_pinned;
                            crate::settings::commit_prefs(cx, &prefs);
                            this.history_hovered = true;
                            cx.notify();
                        })),
                );
            }
            header = header.child(
                div()
                    .id("history-clear")
                    .px(theme::space_sm())
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .text_size(theme::text_micro())
                    .text_color(theme::ink2())
                    .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                    .child(crate::i18n::t("清空"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.history.clear();
                        cx.notify();
                    })),
            );
        }
        let body: AnyElement = match id {
            PanelId::History => self.render_history_body(cx),
            PanelId::Image => self.render_image(window, cx),
            PanelId::Text => self.render_text(window, cx),
            PanelId::Markdown => self.render_markdown(window, cx),
            PanelId::Office => self.render_office(window, cx),
            PanelId::Archive => self.render_archive(window, cx),
            PanelId::Media => self.render_media(window, cx),
            PanelId::Download => self.render_download(window, cx),
            PanelId::Files => self.render_files(window, cx),
            PanelId::Ai => self.render_ai(window, cx),
            PanelId::Clean => self.render_clean(window, cx),
            PanelId::Notes => self.render_notes(window, cx),
            PanelId::Monitor => self.render_monitor(window, cx),
            PanelId::Clipboard => self.render_clipboard(window, cx),
            PanelId::Desktop => self.render_desktop(window, cx),
            PanelId::Recommend => self.render_recommend(window, cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_lg())
            .border_1()
            .border_color(if elevated {
                theme::stroke_strong()
            } else {
                theme::stroke()
            })
            .bg(if elevated {
                theme::panel_bg()
            } else {
                theme::window_bg()
            })
            .overflow_hidden()
            .child(header)
            .child(div().flex_1().min_h_0().p(theme::space_sm()).child(body))
            .into_any_element()
    }

    pub(super) fn render_disabled_feature(&self, cx: &mut Context<Self>) -> AnyElement {
        let icon = self.active.icon();
        let name = crate::i18n::s(&self.active.manifest(&self.manifests).name);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .rounded(theme::radius_lg())
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .w(px(52.))
                    .h(px(52.))
                    .rounded(px(15.))
                    .bg(theme::hover_strong())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(assets::icon(icon, 26., theme::ink2())),
            )
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::ink())
                    .child(crate::i18n::feature_disabled(&name)),
            )
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("可在 设置 → 功能开关 中重新开启该功能")),
            )
            .child(
                div()
                    .id("disabled-open-layout")
                    .mt(px(6.))
                    .h(px(32.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .bg(theme::accent().opacity(0.14))
                    .text_size(theme::text_ui())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::accent())
                    .hover(|s| s.bg(theme::accent().opacity(0.22)))
                    .child(crate::i18n::t("打开功能开关设置"))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_settings(window, cx, SettingsTab::Layout);
                    })),
            )
            .into_any_element()
    }
}

impl Render for Omall {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        static FIRST_RENDER: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !FIRST_RENDER.swap(true, std::sync::atomic::Ordering::Relaxed)
            && crate::startup::enabled()
        {
            crate::startup::mark("render.first");
            window.on_next_frame(|_, _| crate::startup::mark("render.first_frame_painted"));
        }
        if self.download_prompt.is_some() && !self.download_prompt_focus.is_focused(window) {
            self.download_prompt_focus.focus(window, cx);
        }
        let native_title = format!("omall | {}", crate::i18n::s(&self.current_file_name()));
        if self.native_title != native_title {
            self.native_title = native_title;
            window.set_window_title(&self.native_title);
        }
        if !self.password_prompt_scheduled
            && self.password_prompt.is_none()
            && (self.archive.has_pending_password() || self.files.has_pending_password())
        {
            self.password_prompt_scheduled = true;
            cx.defer_in(window, |this, window, cx| {
                this.password_prompt_scheduled = false;
                this.present_pending_password_request(window, cx);
            });
        }
        // 中间主区域：当前文件对应的功能视图；功能关闭时显示提示。
        let active_enabled = self.active.enabled_in(cx.global::<Prefs>());
        let center: AnyElement = if active_enabled {
            match self.active {
                Tab::Image => self.render_image(window, cx),
                Tab::Text => self.render_text(window, cx),
                Tab::Markdown => self.render_markdown(window, cx),
                Tab::Office => self.render_office(window, cx),
                Tab::Archive => self.render_archive(window, cx),
                Tab::Media => self.render_media(window, cx),
                Tab::Download => self.render_download(window, cx),
                Tab::Files => self.render_files(window, cx),
                Tab::Ai => self.render_ai(window, cx),
                Tab::Clean => self.render_clean(window, cx),
                Tab::Notes => self.render_notes(window, cx),
                Tab::Monitor => self.render_monitor(window, cx),
                Tab::Clipboard => self.render_clipboard(window, cx),
                Tab::Desktop => self.render_desktop(window, cx),
                Tab::Recommend => self.render_recommend(window, cx),
            }
        } else {
            self.render_disabled_feature(cx)
        };
        if crate::fullscreen::is_fullscreen(window) {
            if !self.fullscreen_focus.is_focused(window) {
                self.fullscreen_focus.focus(window, cx);
            }
            let mut base = div()
                .id("omall-root-fullscreen")
                .track_focus(&self.fullscreen_focus)
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .bg(theme::window_bg())
                .font_family(theme::ui_font_family())
                .text_size(px(theme::ui_font_size()))
                .text_color(theme::ink())
                .on_mouse_down(
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Back),
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.handle_mouse_navigation(
                            gpui_kit::NavigationDirection::Back,
                            window,
                            cx,
                        );
                    }),
                )
                .on_mouse_down(
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Forward),
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.handle_mouse_navigation(
                            gpui_kit::NavigationDirection::Forward,
                            window,
                            cx,
                        );
                    }),
                )
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    let key = ev.keystroke.key.as_str();
                    if crate::fullscreen::is_fullscreen(window) {
                        if key.eq_ignore_ascii_case("escape") {
                            crate::fullscreen::exit(window);
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                        if key.eq_ignore_ascii_case("f11") {
                            crate::fullscreen::toggle(window);
                            cx.notify();
                            cx.stop_propagation();
                            return;
                        }
                    }
                    if this.handle_manifest_shortcut(ev, window, cx) {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }))
                .child(div().size_full().min_h_0().min_w_0().child(center));
            if let Some(menu) = self.render_view_context_menu(window, cx) {
                base = base.child(menu);
            }
            if self.app_tab_menu.is_some() {
                base = base.child(self.render_app_tab_menu(cx));
            }
            let base = base.into_any_element();
            return self.wrap_password_modal(base, cx);
        }
        let title = self.render_title_bar(window, cx);
        let app_tabs = self.render_app_tabs(cx);
        let layout = cx.global::<Prefs>().layout;
        let history_cfg = layout.history;
        let history_applies = cx.global::<Prefs>().history_applies_to(self.active.key());
        let is_files = matches!(self.active, Tab::Files);

        // 文件管理采用 Arke 风格整屏布局：标题栏下直接铺满文件管理器（含自有顶栏/侧栏/预览/状态栏），
        // 不再叠加通用工具菜单栏与文件历史侧栏；其余查看器保留原有工具菜单栏与历史栏逻辑。
        if is_files {
            let mut root = div()
                .id("omall-root-files")
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .bg(theme::window_bg())
                .font_family(theme::ui_font_family())
                .text_size(px(theme::ui_font_size()))
                .text_color(theme::ink())
                .on_mouse_down(
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Back),
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.handle_mouse_navigation(
                            gpui_kit::NavigationDirection::Back,
                            window,
                            cx,
                        );
                    }),
                )
                .on_mouse_down(
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Forward),
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.handle_mouse_navigation(
                            gpui_kit::NavigationDirection::Forward,
                            window,
                            cx,
                        );
                    }),
                )
                .child(title)
                .when_some(app_tabs, |d, t| d.child(t))
                .child(div().flex_1().min_h_0().min_w_0().child(center));
            if self.app_tab_menu.is_some() {
                root = root.child(self.render_app_tab_menu(cx));
            }
            let base = root
                .when(self.menu_open, |d| d.child(self.render_menu(cx)))
                .into_any_element();
            return self.wrap_password_modal(base, cx);
        }
        if matches!(self.active, Tab::Notes) {
            let mut root = div()
                .id("omall-root-notes")
                .size_full()
                .relative()
                .flex()
                .flex_col()
                .bg(theme::window_bg())
                .font_family(theme::ui_font_family())
                .text_size(px(theme::ui_font_size()))
                .text_color(theme::ink())
                .child(title)
                .when_some(app_tabs, |d, t| d.child(t))
                .child(div().flex_1().min_h_0().min_w_0().child(center));
            if self.app_tab_menu.is_some() {
                root = root.child(self.render_app_tab_menu(cx));
            }
            let base = root
                .when(self.menu_open, |d| d.child(self.render_menu(cx)))
                .into_any_element();
            return self.wrap_password_modal(base, cx);
        }

        let toolbar = self.render_toolbar(cx);

        // 文件历史栏：可停靠在 上 / 下 / 左 / 右，或悬浮在对应方位。
        let history_docked =
            history_applies && history_cfg.enabled && history_cfg.mode == PanelMode::Docked;
        let history_floating =
            history_applies && history_cfg.enabled && history_cfg.mode == PanelMode::Floating;

        let horizontal_history = matches!(history_cfg.side, DockSide::Top | DockSide::Bottom);
        let history_pinned = cx.global::<Prefs>().history_pinned;
        let history_width = cx.global::<Prefs>().history_width();
        let history_auto_hide = history_docked && !horizontal_history && !history_pinned;
        let history_expanded = !history_auto_hide || self.history_hovered;
        let mut content_children: Vec<AnyElement> = Vec::new();
        if history_docked {
            let history_el = self.render_panel(PanelId::History, false, window, cx);
            if horizontal_history {
                let strip = div()
                    .w_full()
                    .h(px(200.))
                    .flex_shrink_0()
                    .child(history_el)
                    .into_any_element();
                if history_cfg.side == DockSide::Top {
                    content_children.push(strip);
                    content_children
                        .push(div().flex_1().min_h_0().child(center).into_any_element());
                } else {
                    content_children
                        .push(div().flex_1().min_h_0().child(center).into_any_element());
                    content_children.push(strip);
                }
            } else {
                let strip = crate::views::animated_side_panel(
                    "history-side-panel",
                    if history_expanded { history_width } else { 0.0 },
                    history_cfg.side == DockSide::Right,
                    history_width,
                    HISTORY_PANEL_GAP,
                    history_el,
                );
                if history_cfg.side == DockSide::Left {
                    content_children.push(strip);
                    content_children
                        .push(div().flex_1().min_w_0().child(center).into_any_element());
                } else {
                    content_children
                        .push(div().flex_1().min_w_0().child(center).into_any_element());
                    content_children.push(strip);
                }
            }
        } else {
            content_children.push(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(center)
                    .into_any_element(),
            );
        }

        let content = div()
            .flex_1()
            .min_h_0()
            .px(theme::space_md())
            .pb(theme::space_md())
            .flex()
            .gap(px(if history_docked && !horizontal_history {
                0.
            } else {
                8.
            }))
            .when(horizontal_history && history_docked, |d| d.flex_col())
            .children(content_children);

        let mut root = div()
            .id("omall-root")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .font_family(theme::ui_font_family())
            .text_size(px(theme::ui_font_size()))
            .text_color(theme::ink())
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                let width = window.bounds().size.width.as_f32();
                this.update_side_hover_from_pointer(
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    width,
                    cx,
                );
            }))
            .on_mouse_exit(cx.listener(|this, _, _, cx| {
                this.clear_side_hover(cx);
            }))
            .on_mouse_down(
                MouseButton::Navigate(gpui_kit::NavigationDirection::Back),
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.handle_mouse_navigation(gpui_kit::NavigationDirection::Back, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(gpui_kit::NavigationDirection::Forward),
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.handle_mouse_navigation(
                        gpui_kit::NavigationDirection::Forward,
                        window,
                        cx,
                    );
                }),
            )
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.handle_manifest_shortcut(ev, window, cx) {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(title)
            .when_some(app_tabs, |d, t| d.child(t))
            .child(toolbar)
            .child(content);

        if history_floating {
            let el = self.render_panel(PanelId::History, true, window, cx);
            let (w, h) = if horizontal_history {
                (px(560.), px(240.))
            } else {
                (px(300.), px(380.))
            };
            let base = div().absolute().w(w).h(h);
            let pos = match history_cfg.side {
                DockSide::Top => base.top(px(66.)).left(px(280.)),
                DockSide::Bottom => base.bottom(px(24.)).left(px(280.)),
                DockSide::Left => base.left(px(20.)).top(px(92.)),
                DockSide::Right => base.right(px(20.)).top(px(92.)),
            };
            root = root.child(pos.child(el));
        }
        if self.active == Tab::Archive && self.archive.context_menu.is_some() {
            let menu = self.render_archive_context_menu(window, cx);
            root = root.child(menu);
        }
        if let Some(menu) = self.render_view_context_menu(window, cx) {
            root = root.child(menu);
        }
        if let Some(menu) = self.render_clean_context_menu(window, cx) {
            root = root.child(menu);
        }
        if self.app_tab_menu.is_some() {
            root = root.child(self.render_app_tab_menu(cx));
        }
        let base = root
            .when(self.menu_open, |d| d.child(self.render_menu(cx)))
            .into_any_element();
        self.wrap_password_modal(base, cx)
    }
}
