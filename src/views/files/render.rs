use super::*;

impl Omall {
    pub fn render_files(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // 首次进入文件管理时才启动目录读取与驱动器加载线程，避免启动期阻塞首帧。
        self.files.ensure_started();
        self.files.maybe_start_pending_rename(window, cx);
        let bg = theme::window_bg();
        let card = theme::card();
        let ink = theme::ink();
        let line = theme::stroke();

        let sidebar = self.render_files_sidebar(window, cx);
        let topbar = self.render_files_topbar(window, cx);
        let inline_bar = self.render_files_inline_bar(window, cx);

        let loc = self.files.active_pane().location.clone();
        let active_pane_idx = self.files.active_pane_index();
        let is_home = matches!(loc, Location::Home);
        let panes_area: AnyElement = if is_home {
            self.render_files_home(window, cx)
        } else {
            let pane_count = self.files.active_tab().panes.len();
            if pane_count > 1 {
                let mut els: Vec<AnyElement> = Vec::new();
                for pane_idx in 0..pane_count {
                    let active = pane_idx == active_pane_idx;
                    let pane = self.render_files_pane(pane_idx, active, window, cx);
                    els.push(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .when(pane_idx + 1 < pane_count, |d| d.border_r_1().border_color(line))
                            .child(pane)
                            .into_any_element(),
                    );
                }
                div().flex_1().min_w_0().h_full().flex().children(els).into_any_element()
            } else {
                self.render_files_pane(active_pane_idx, true, window, cx)
            }
        };

        let show_preview =
            self.files.preview_open && matches!(self.files.active_pane().location, Location::Dir(_));
        let preview_el = if show_preview {
            Some(self.render_files_preview(window, cx))
        } else {
            None
        };

        let preview_resizer = if show_preview {
            Some(self.render_files_preview_resizer(cx))
        } else {
            None
        };
        let content_row = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .child(panes_area)
            .when_some(preview_resizer, |d, r| d.child(r))
            .when_some(preview_el, |d, p| d.child(p));

        let status_bar = self.render_files_status_bar();
        let path_menu = if self.files.path_menu_open {
            Some(self.render_files_path_menu(window, cx))
        } else {
            None
        };
        let context_menu = if self.files.context_menu.is_some() {
            Some(self.render_files_context_menu(cx))
        } else {
            None
        };
        let conflict_dialog = self.render_conflict_dialog(cx);
        let root_probe = {
            let cell = self.files.root_bounds.clone();
            canvas(
                |_, _, _| (),
                move |bounds, _, _, _| {
                    cell.set(Some((
                        bounds.origin.x.as_f32(),
                        bounds.origin.y.as_f32(),
                        bounds.size.width.as_f32(),
                        bounds.size.height.as_f32(),
                    )));
                },
            )
            .absolute()
            .left_0()
            .top_0()
            .size_full()
        };

        div()
            .size_full()
            .relative()
            .flex()
            .bg(bg)
            .text_color(ink)
            .font_family(theme::FONT_UI)
            .child(root_probe)
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .relative()
                    .bg(card)
                    .child(topbar)
                    .when_some(inline_bar, |d, bar| d.child(bar))
                    .child(content_row)
                    .child(status_bar)
                    .when_some(path_menu, |d, menu| d.child(menu)),
            )
            .when_some(context_menu, |d, menu| d.child(menu))
            .when_some(conflict_dialog, |d, dialog| d.child(dialog))
            .into_any_element()
    }
}
