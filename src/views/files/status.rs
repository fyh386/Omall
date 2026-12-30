use super::*;

impl Omall {
    pub(super) fn render_files_status_bar(&mut self, cx: &mut Context<Omall>) -> AnyElement {
        let accent = theme::accent();
        let pane = self.files.active_pane();
        let mut parts: Vec<String> = Vec::new();
        match &pane.location {
            Location::Home => parts.push(crate::i18n::t("主页").to_string()),
            Location::RecycleBin => {
                parts.push(format!(
                    "{} · {}",
                    crate::i18n::t("回收站"),
                    crate::i18n::items(pane.entries.len())
                ));
            }
            Location::Dir(_) => {
                if pane.loading {
                    parts.push(format!(
                        "{} · {}",
                        crate::i18n::t("正在加载文件夹…"),
                        crate::i18n::items(pane.entries.len())
                    ));
                } else {
                    parts.push(crate::i18n::items(pane.entries.len()));
                    if !pane.show_hidden {
                        let hidden = pane.raw.iter().filter(|e| e.hidden).count();
                        if hidden > 0 {
                            parts.push(crate::i18n::hidden_items(hidden));
                        }
                    }
                }
            }
        }
        let selected = self.files.selected_entries();
        if !selected.is_empty() {
            let size: u64 = selected.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
            let mut line_text = crate::i18n::selected_items(selected.len());
            if size > 0 {
                line_text.push_str(&format!(" · {}", large_text::format_size(size)));
            }
            if selected.len() == 1 {
                let e = &selected[0];
                if let Some(m) = e.modified {
                    line_text.push_str(&format!(
                        " · {}",
                        crate::i18n::modified_at(&format_relative_time(Some(m)))
                    ));
                }
                if let Some(c) = e.created {
                    line_text.push_str(&format!(
                        " · {}",
                        crate::i18n::created_at(&format_relative_time(Some(c)))
                    ));
                }
            }
            parts.push(line_text);
        }
        let notice = self.files.notice.clone();
        let has_pending_copy = self.files.pending_copy.is_some();
        let op_running = self.files.op_pending.is_some();
        let op_label = self
            .files
            .op_label
            .clone()
            .unwrap_or_else(|| crate::i18n::t("文件操作").to_string());
        crate::ui::status_bar()
            .children(
                parts
                    .into_iter()
                    .map(|p| crate::ui::status_text(p).into_any_element()),
            )
            .child(div().flex_1())
            .when(op_running, |d| {
                d.child(
                    div()
                        .h(px(22.))
                        .flex_shrink_0()
                        .px(theme::space_sm())
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(theme::radius_xs())
                        .bg(theme::layer())
                        .text_size(theme::text_caption())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink2())
                        .child(assets::icon(Icon::Refresh, 12., theme::accent()))
                        .child(crate::i18n::op_running(&crate::i18n::s(&op_label))),
                )
            })
            .when_some(notice, |d, n| {
                d.child(
                    div()
                        .h(px(22.))
                        .min_w_0()
                        .px(theme::space_sm())
                        .flex()
                        .items_center()
                        .rounded(theme::radius_xs())
                        .bg(theme::accent_soft())
                        .text_size(theme::text_caption())
                        .text_color(accent)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(n),
                )
            })
            .when(has_pending_copy, |d| {
                d.child(
                    div()
                        .id("files-resume-copy")
                        .h(px(22.))
                        .flex_shrink_0()
                        .px(theme::space_sm())
                        .flex()
                        .items_center()
                        .rounded(theme::radius_xs())
                        .bg(accent)
                        .text_size(theme::text_caption())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::white(1.))
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.88))
                        .child(crate::i18n::t("继续上次复制"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.resume_interrupted_copy();
                            cx.notify();
                        })),
                )
            })
            .into_any_element()
    }
}
