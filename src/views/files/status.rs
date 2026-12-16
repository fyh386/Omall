use super::*;

impl OneSoft {
    pub(super) fn render_files_status_bar(&self) -> AnyElement {
        let card = theme::card();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let line = theme::stroke();
        let pane = self.files.active_pane();
        let mut parts: Vec<String> = Vec::new();
        match &pane.location {
            Location::Home => parts.push("主页".into()),
            Location::RecycleBin => {
                parts.push(format!("回收站 · {} 个项目", pane.entries.len()));
            }
            Location::Dir(_) => {
                parts.push(format!("{} 个项目", pane.entries.len()));
                if !pane.show_hidden {
                    let hidden = pane.raw.iter().filter(|e| e.hidden).count();
                    if hidden > 0 {
                        parts.push(format!("另有 {hidden} 个隐藏项 (Ctrl+H 显示)"));
                    }
                }
            }
        }
        let selected = self.files.selected_entries();
        if !selected.is_empty() {
            let size: u64 = selected.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
            let mut line_text = format!("已选择 {} 个", selected.len());
            if size > 0 {
                line_text.push_str(&format!(" · {}", large_text::format_size(size)));
            }
            if selected.len() == 1 {
                let e = &selected[0];
                if let Some(m) = e.modified {
                    line_text.push_str(&format!(" · 修改于 {}", format_relative_time(Some(m))));
                }
                if let Some(c) = e.created {
                    line_text.push_str(&format!(" · 创建于 {}", format_relative_time(Some(c))));
                }
            }
            parts.push(line_text);
        }
        let notice = self.files.notice.clone();
        div()
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(14.))
            .px(px(14.))
            .bg(card)
            .border_t_1()
            .border_color(line)
            .children(parts.into_iter().map(|p| {
                div()
                    .text_size(px(11.5))
                    .text_color(ink2)
                    .whitespace_nowrap()
                    .child(p)
                    .into_any_element()
            }))
            .when_some(notice, |d, n| {
                d.child(div().flex_1()).child(
                    div()
                        .text_size(px(11.5))
                        .text_color(accent)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(n),
                )
            })
            .into_any_element()
    }
}
