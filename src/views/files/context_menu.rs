use super::*;

impl Omall {
    pub(super) fn render_files_context_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let card = theme::panel_bg();
        let ink = theme::ink();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let danger = theme::danger();
        let (mx, my) = self.files.context_menu.unwrap_or((16.0, 16.0));
        let entries = self.files.selected_entries();
        let single = if entries.len() == 1 {
            entries.first().cloned()
        } else {
            None
        };
        let is_recycle = matches!(self.files.active_pane().location, Location::RecycleBin);
        let feature = single
            .as_ref()
            .filter(|e| !e.is_dir)
            .and_then(|e| self.omall_feature_for(&e.path, cx));

        let hidden_menu = cx.global::<Prefs>().context_menu_hidden.clone();
        let item = |id: &'static str, label: String, is_danger: bool| {
            if hidden_menu.iter().any(|hidden| hidden == id) {
                return div().id(id).w(px(0.)).h(px(0.)).overflow_hidden();
            }
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .px(px(9.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(if is_danger { danger } else { ink })
                .hover(move |s| s.bg(soft))
                .child(crate::i18n::s(&label))
        };
        let separator = || div().h(px(1.)).bg(line).my(px(3.)).into_any_element();

        let mut rows: Vec<AnyElement> = Vec::new();
        if is_recycle {
            if let Some(entry) = &single {
                let e = entry.clone();
                rows.push(
                    item("files-ctx-recycle-restore", "还原".into(), false)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.restore_recycle_entry(&e);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                item("files-ctx-recycle-restore-all", "还原全部".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.restore_all_recycle();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if single.is_some() {
                rows.push(
                    item("files-ctx-recycle-delete", "永久删除".into(), true)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.begin_delete();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                item("files-ctx-recycle-empty", "清空回收站".into(), true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.empty_recycle_bin();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else if entries.is_empty() {
            rows.push(
                item("files-ctx-new-folder", "新建文件夹".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.new_folder();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(
                item("files-ctx-new-text", "新建文本文档".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.new_text_file();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(separator());
            rows.push(
                item("files-ctx-blank-paste", "粘贴".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.paste();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(
                item("files-ctx-blank-refresh", "刷新".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.refresh();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(separator());
            rows.push(
                item("files-ctx-blank-terminal", "在终端中打开".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.open_current_in_terminal();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else {
            let undo_label = self
                .files
                .undo_entries
                .last()
                .map(|e| crate::i18n::undo_action(&crate::i18n::s(&e.verb())));
            if let Some(label) = undo_label {
                rows.push(
                    item("files-ctx-undo", label, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.undo();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            let redo_label = self
                .files
                .redo_entries
                .last()
                .map(|e| crate::i18n::redo_action(&crate::i18n::s(&e.verb())));
            if let Some(label) = redo_label {
                rows.push(
                    item("files-ctx-redo", label, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.redo();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            if self.files.undo_entries.last().is_some() || self.files.redo_entries.last().is_some() {
                rows.push(separator());
            }
            if let Some(entry) = &single {
                if entry.is_dir {
                    let e = entry.clone();
                    rows.push(
                        item("files-ctx-open-dir", "打开文件夹".into(), false)
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.files.context_menu = None;
                                this.files.open_dir(e.path.clone(), window, cx);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    rows.push(separator());
                } else {
                    if let Some(feat) = feature {
                        let label = crate::assoc::open_verb_label(feat);
                        let e = entry.clone();
                        rows.push(
                            item("files-ctx-omall-open", label.into(), false)
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.files.context_menu = None;
                                    this.route_path(e.path.clone(), window, cx);
                                    this.files.notice = Some(format!(
                                        "已在标签页打开：{}",
                                        e.name
                                    ));
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                        if feat == "archive" {
                            rows.push(
                                item("files-ctx-omall-extract", "使用 omall 解压…".into(), false)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.files.context_menu = None;
                                        this.extract_selected_file_dialog(cx);
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            );
                        }
                    }
                    let e = entry.clone();
                    rows.push(
                        item("files-ctx-system-open", "用系统默认程序打开".into(), false)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.files.context_menu = None;
                                match crate::files::open_with_system(&e.path) {
                                    Ok(()) => {
                                        this.files.notice = Some(format!(
                                            "已用系统默认程序打开：{}",
                                            e.name
                                        ))
                                    }
                                    Err(err) => this.files.notice = Some(err),
                                }
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    rows.push(
                        item("files-ctx-open-with", "打开方式…".into(), false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.context_menu = None;
                                this.files.open_selected_with_dialog();
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    rows.push(separator());
                }
            }
            let all_favorite = entries
                .iter()
                .filter(|e| !e.is_drive)
                .all(|e| self.files.is_favorite(&e.path));
            let favorite_label = if all_favorite {
                "从收藏夹移除"
            } else {
                "加入收藏夹"
            };
            rows.push(
                item("files-ctx-favorite", favorite_label.into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.toggle_selected_favorites(cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            let n = entries.len();
            rows.push(
                item(
                    "files-ctx-copy",
                    if n > 1 { crate::i18n::copy_selected(n) } else { crate::i18n::t("复制").into() },
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.context_menu = None;
                    this.files.copy_selection(false);
                    cx.notify();
                }))
                .into_any_element(),
            );
            rows.push(
                item(
                    "files-ctx-cut",
                    if n > 1 { crate::i18n::cut_selected(n) } else { crate::i18n::t("剪切").into() },
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.context_menu = None;
                    this.files.copy_selection(true);
                    cx.notify();
                }))
                .into_any_element(),
            );
            if single.is_some() {
                rows.push(
                    item("files-ctx-rename", "重命名".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.context_menu = None;
                            this.files.begin_rename(window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                item("files-ctx-delete", "删除到回收站".into(), true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.begin_delete();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(
                item("files-ctx-delete-permanent", "永久删除".into(), true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.begin_permanent_delete();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(
                item("files-ctx-move-new-folder", "移到新文件夹".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.move_to_new_folder();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if self.files.active_tab().panes.len() > 1 {
                rows.push(
                    item("files-ctx-copy-other-pane", "复制到另一窗格".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.copy_move_to_other_pane(false);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                rows.push(
                    item("files-ctx-move-other-pane", "移到另一窗格".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.copy_move_to_other_pane(true);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                item("files-ctx-compress-zip", "压缩为 ZIP".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.compress_selected_to_zip();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if single.is_some() {
                rows.push(
                    item("files-ctx-reveal", "在资源管理器中显示".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.reveal_selected_in_explorer();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(separator());
            rows.push(
                item("files-ctx-copy-path", "复制路径".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.copy_selected_path();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(
                item("files-ctx-copy-rel-path", "复制相对路径".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.copy_relative_paths();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if single.is_some() {
                rows.push(
                    item("files-ctx-properties", "属性".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.open_entry_properties();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
        }

        div()
            .id("files-ctx-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.files.context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("files-ctx-menu")
                    .absolute()
                    .left(px(mx))
                    .top(px(my))
                    .w(px(super::CONTEXT_MENU_W))
                    .max_h(px(super::CONTEXT_MENU_MAX_H))
                    .overflow_y_scroll()
                    .p(px(5.))
                    .rounded(px(9.))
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

    pub(super) fn render_files_tab_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some((tab_idx, mx, my)) = self.files.tab_menu else {
            return div().into_any_element();
        };
        let card = theme::panel_bg();
        let ink = theme::ink();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let count = self.files.tabs.len();
        let item = |id: &'static str, label: &'static str, enabled: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(28.))
                .px(px(9.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(!enabled, |d| d.opacity(0.4))
                .text_size(px(12.))
                .text_color(ink)
                .when(enabled, |d| d.hover(move |s| s.bg(soft)))
                .child(crate::i18n::t(label))
        };
        let rows = vec![
            item("files-tab-ctx-other", "关闭除此之外全部", count > 1)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.files.close_other_tabs(tab_idx, window, cx);
                    this.files.tab_menu = None;
                    cx.notify();
                }))
                .into_any_element(),
            item("files-tab-ctx-left", "关闭左侧", tab_idx > 0)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.files.close_tabs_left(tab_idx, window, cx);
                    this.files.tab_menu = None;
                    cx.notify();
                }))
                .into_any_element(),
            item("files-tab-ctx-right", "关闭右侧", tab_idx + 1 < count)
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.files.close_tabs_right(tab_idx, window, cx);
                    this.files.tab_menu = None;
                    cx.notify();
                }))
                .into_any_element(),
            div().h(px(1.)).bg(line).my(px(3.)).into_any_element(),
            item("files-tab-ctx-all", "关闭所有标签页", count > 1)
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.files.close_all_tabs(window, cx);
                    this.files.tab_menu = None;
                    cx.notify();
                }))
                .into_any_element(),
        ];
        div()
            .id("files-tab-ctx-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.files.tab_menu = None;
                    this.files.path_menu_open = false;
                    this.files.context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("files-tab-ctx-menu")
                    .absolute()
                    .left(px(mx))
                    .top(px(my))
                    .w(px(180.))
                    .p(px(5.))
                    .rounded(px(9.))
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
}
