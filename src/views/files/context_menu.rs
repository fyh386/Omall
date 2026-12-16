use super::*;

impl OneSoft {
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
            .and_then(|e| self.onesoft_feature_for(&e.path, cx));

        let item = |id: &'static str, label: String, is_danger: bool| {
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
                .child(label)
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
                item("files-ctx-recycle-delete", "永久删除".into(), true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.begin_delete();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else {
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
                        let label = match feat {
                            "image" | "office" => "使用 OneSoft 查看",
                            "text" | "markdown" => "使用 OneSoft 编辑",
                            "media" => "使用 OneSoft 播放",
                            "download" => "使用 OneSoft 下载",
                            _ => "使用 OneSoft 打开",
                        };
                        let e = entry.clone();
                        rows.push(
                            item("files-ctx-onesoft-open", label.into(), false)
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.files.context_menu = None;
                                    match crate::files::spawn_viewer_window(&e.path) {
                                        Ok(pid) => {
                                            this.files.notice = Some(format!(
                                                "已使用 OneSoft 打开：{}（进程 {pid}）",
                                                e.name
                                            ))
                                        }
                                        Err(err) => this.files.notice = Some(err),
                                    }
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                        if feat == "archive" {
                            rows.push(
                                item("files-ctx-onesoft-extract", "使用 OneSoft 解压…".into(), false)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.files.context_menu = None;
                                        this.files.extract_archive_selected();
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
                    rows.push(separator());
                }
            }
            let n = entries.len();
            rows.push(
                item(
                    "files-ctx-copy",
                    if n > 1 { format!("复制所选 {n} 项") } else { "复制".into() },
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
                    if n > 1 { format!("剪切所选 {n} 项") } else { "剪切".into() },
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
                item("files-ctx-shelf", "加入暂存架".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.add_to_shelf(cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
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
                    .w(px(224.))
                    .max_h(px(440.))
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
}
