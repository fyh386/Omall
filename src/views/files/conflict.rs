use super::*;

fn side_details(side: &files::ConflictSide, time: &dyn Fn(Option<SystemTime>) -> String) -> String {
    let what = if side.is_dir {
        crate::i18n::t("文件夹").to_string()
    } else {
        large_text::format_size(side.size)
    };
    match side.modified {
        Some(_) => format!("{what} · {}", time(side.modified)),
        None => what,
    }
}

fn choice_label(choice: files::ConflictChoice) -> &'static str {
    match choice {
        files::ConflictChoice::KeepBoth => crate::i18n::t("两者都保留"),
        files::ConflictChoice::Replace => crate::i18n::t("替换"),
        files::ConflictChoice::Skip => crate::i18n::t("跳过"),
    }
}

impl Omall {
    /// 冲突对话框（对照 Arke conflict_dialog.rs）：逐项选择、全部按钮、显示两侧信息与“较新”标记。
    pub(super) fn render_conflict_dialog(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.files.conflict_dialog.as_ref()?;
        let conflicts = dialog.scan.conflicts.clone();
        let choices = dialog.choices.clone();
        let cursor = dialog.cursor;
        let merges = dialog.scan.merges;
        let dest_name = dialog
            .scan
            .dest
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| dialog.scan.dest.display().to_string());
        let count = conflicts.len();
        let mut body = if count == 1 {
            format!("“{dest_name}”中已有名为“{}”的项目。", conflicts[0].rel)
        } else {
            format!("有 {count} 个项目的名称在“{dest_name}”中已被占用。")
        };
        if merges {
            body.push_str("同名的文件夹会合并，其中同名的项目也列在下面。");
        }

        let panel = theme::panel_bg();
        let ink = theme::ink();
        let muted = theme::ink2();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let accent = theme::accent();
        let danger = theme::danger();

        let time = |t: Option<SystemTime>| {
            t.map(|v| format_relative_time(Some(v)))
                .unwrap_or_else(|| "—".into())
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        for (ix, conflict) in conflicts.iter().enumerate() {
            let at_cursor = ix == cursor;
            let current = choices
                .get(ix)
                .copied()
                .unwrap_or(files::ConflictChoice::KeepBoth);
            let newer = conflict.incoming_newer();
            let incoming_line = format!("此项目：{}", side_details(&conflict.incoming, &time));
            let existing_line = format!("已有的：{}", side_details(&conflict.existing, &time));
            let line_el = |label: String, mark: bool| {
                div()
                    .flex()
                    .gap(theme::space_xs())
                    .text_size(theme::text_caption())
                    .text_color(muted)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(label),
                    )
                    .when(mark, |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .text_color(accent)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(crate::i18n::t("较新")),
                        )
                    })
            };
            let mut choice_buttons: Vec<AnyElement> = Vec::new();
            for (k, choice) in files::ConflictChoice::ALL.into_iter().enumerate() {
                let active = choice == current;
                let enabled = conflict.allows(choice);
                let mut btn = div()
                    .id(SharedString::from(format!("conflict-{ix}-{k}")))
                    .h(px(24.))
                    .px(theme::space_sm())
                    .flex()
                    .items_center()
                    .rounded(theme::radius_xs())
                    .text_size(theme::text_caption())
                    .whitespace_nowrap()
                    .when(active, |d| {
                        d.bg(accent.opacity(0.16))
                            .text_color(accent)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!active && enabled, |d| {
                        d.text_color(muted).cursor_pointer().hover(|s| s.bg(soft))
                    })
                    .when(!active && !enabled, |d| d.text_color(muted.opacity(0.35)))
                    .child(choice_label(choice));
                if enabled && !active {
                    btn = btn.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.files.conflict_choose_at(ix, choice);
                        cx.notify();
                        cx.stop_propagation();
                    }));
                }
                choice_buttons.push(btn.into_any_element());
            }
            let row = div()
                .id(SharedString::from(format!("conflict-row-{ix}")))
                .flex()
                .items_center()
                .gap(px(10.))
                .w_full()
                .px(theme::space_sm())
                .py(px(6.))
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .when(at_cursor, |d| d.bg(soft))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    if let Some(d) = &mut this.files.conflict_dialog {
                        d.cursor = ix;
                    }
                    cx.notify();
                }))
                .child(div().flex_shrink_0().child(assets::icon(
                    if conflict.incoming.is_dir {
                        Icon::Files
                    } else {
                        Icon::File
                    },
                    15.,
                    muted,
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .text_color(ink)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(conflict.rel.clone()),
                        )
                        .child(line_el(incoming_line, newer == Some(true)))
                        .child(line_el(existing_line, newer == Some(false))),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .children(choice_buttons),
                )
                .into_any_element();
            rows.push(row);
        }

        let all_btn = |id: &'static str, label: &'static str, choice: files::ConflictChoice| {
            div()
                .id(id)
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .text_size(theme::text_caption())
                .text_color(ink)
                .bg(soft)
                .hover(move |s| s.bg(accent.opacity(0.16)))
                .child(crate::i18n::t(label))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.files.conflict_choose_all(choice);
                    cx.notify();
                }))
        };
        let all_row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(theme::space_sm())
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(muted)
                    .child(crate::i18n::t("全部：")),
            )
            .child(all_btn(
                "conflict-all-keep",
                "全部保留两者",
                files::ConflictChoice::KeepBoth,
            ))
            .child(all_btn(
                "conflict-all-replace",
                "全部替换",
                files::ConflictChoice::Replace,
            ))
            .child(all_btn(
                "conflict-all-skip",
                "全部跳过",
                files::ConflictChoice::Skip,
            ));

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(theme::space_sm())
            .child(
                div()
                    .id("conflict-cancel")
                    .h(px(30.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .bg(soft)
                    .text_size(theme::text_meta())
                    .text_color(ink)
                    .hover(|s| s.bg(line))
                    .child(crate::i18n::t("取消"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.conflict_dialog = None;
                        this.files.notice = Some("已取消".into());
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("conflict-go")
                    .h(px(30.))
                    .px(theme::space_lg())
                    .flex()
                    .items_center()
                    .rounded(theme::radius_sm())
                    .cursor_pointer()
                    .bg(accent.opacity(0.16))
                    .text_size(theme::text_meta())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(accent)
                    .hover(|s| s.bg(accent.opacity(0.24)))
                    .child(crate::i18n::t("继续"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.conflict_go();
                        cx.notify();
                    })),
            );

        let _ = danger;
        Some(
            div()
                .id("conflict-backdrop")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme::hex(0x0b0d12).opacity(0.42))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| {
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .id("conflict-dialog")
                        .w(px(640.))
                        .max_w(relative(0.94))
                        .max_h(relative(0.86))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .p(theme::space_lg())
                        .rounded(theme::radius_lg())
                        .bg(panel)
                        .border_1()
                        .border_color(line)
                        .text_size(theme::text_ui())
                        .text_color(ink)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::BOLD)
                                .child(crate::i18n::t("有些名称已被占用")),
                        )
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .text_color(muted)
                                .child(body),
                        )
                        .child(all_row)
                        .child(
                            div()
                                .id("conflict-list")
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .max_h(px(300.))
                                .overflow_y_scroll()
                                .border_t_1()
                                .border_b_1()
                                .border_color(line)
                                .py(theme::space_xs())
                                .children(rows),
                        )
                        .child(footer),
                )
                .into_any_element(),
        )
    }
}
