use super::*;

impl Omall {
    pub fn render_files(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // 首次进入文件管理时才启动目录读取与驱动器加载线程，避免启动期阻塞首帧。
        self.files.ensure_started();
        self.files.maybe_start_pending_rename(window, cx);
        let bg = theme::window_bg();
        let card = theme::card();
        let files_prefs = cx.global::<Prefs>().clone();
        let bg_image = files_prefs
            .files_background_image
            .clone()
            .and_then(|path| self.files.background_image_state(&path).1);
        let bg_opacity = files_prefs.files_background_opacity();
        let ink = theme::ink();
        let line = theme::stroke();

        let sidebar = self.render_files_sidebar(window, cx);
        let topbar = self.render_files_topbar(window, cx);
        let inline_bar = self.render_files_inline_bar(window, cx);

        let loc = self.files.active_pane().location.clone();
        let active_pane_idx = self.files.active_pane_index();
        let is_home = matches!(loc, Location::Home);
        let search_active = self.files.search_active();
        let search_panel = if search_active {
            Some(self.render_files_search_panel(cx))
        } else {
            None
        };
        let panes_area: AnyElement = if search_active {
            self.render_files_search_results(active_pane_idx, cx)
        } else if is_home {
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
                            .when(pane_idx + 1 < pane_count, |d| {
                                d.border_r_1().border_color(line)
                            })
                            .child(pane)
                            .into_any_element(),
                    );
                }
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .children(els)
                    .into_any_element()
            } else {
                self.render_files_pane(active_pane_idx, true, window, cx)
            }
        };

        let show_preview = self.files.preview_open
            && matches!(self.files.active_pane().location, Location::Dir(_));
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

        let status_bar = self.render_files_status_bar(cx);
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
        let lock_dialog = self.render_lock_dialog(cx);
        let assoc_dialog = self.render_assoc_dialog(cx);
        let drop_ask = self.render_drop_ask(cx);
        let external_hint = self.files.external_drop_paths.is_some().then(|| {
            div()
                .id("files-external-drop-hint")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme::accent().opacity(0.10))
                .child(
                    div()
                        .px(px(18.))
                        .py(theme::space_md())
                        .rounded(theme::radius_md())
                        .bg(theme::panel_bg())
                        .border_1()
                        .border_color(theme::accent())
                        .text_size(theme::text_label())
                        .text_color(theme::ink())
                        .child(crate::i18n::t("松开鼠标，将文件复制到当前文件夹")),
                )
                .into_any_element()
        });
        let root_probe = {
            let cell = self.files.root_bounds.clone();
            let entity = cx.entity();
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    cell.set(Some((
                        bounds.origin.x.as_f32(),
                        bounds.origin.y.as_f32(),
                        bounds.size.width.as_f32(),
                        bounds.size.height.as_f32(),
                    )));
                    let entity = entity.clone();
                    window.on_mouse_event(move |event: &FileDropEvent, phase, _window, cx| {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        match event {
                            FileDropEvent::Entered { paths, .. } => {
                                let ps = paths.paths().to_vec();
                                entity.update(cx, |this: &mut Omall, cx| {
                                    this.files.external_drop_paths = Some(ps);
                                    cx.notify();
                                });
                            }
                            FileDropEvent::Pending { .. } => {}
                            FileDropEvent::Submit { .. } => {
                                entity.update(cx, |this: &mut Omall, cx| {
                                    if let Some(paths) = this.files.external_drop_paths.take() {
                                        this.files.perform_external_drop(paths);
                                        cx.notify();
                                    }
                                });
                            }
                            FileDropEvent::Exited | FileDropEvent::Ended => {
                                entity.update(cx, |this: &mut Omall, cx| {
                                    if this.files.external_drop_paths.take().is_some() {
                                        cx.notify();
                                    }
                                });
                            }
                        }
                    });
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
            .font_family(theme::ui_font_family())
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
                    .when_some(bg_image, |d, handle| {
                        d.child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .size_full()
                                .overflow_hidden()
                                .child(
                                    img(handle)
                                        .size_full()
                                        .object_fit(ObjectFit::Cover)
                                        .opacity(bg_opacity),
                                ),
                        )
                    })
                    .child(topbar)
                    .when_some(search_panel, |d, panel| d.child(panel))
                    .when_some(inline_bar, |d, bar| d.child(bar))
                    .child(content_row)
                    .child(status_bar)
                    .when_some(path_menu, |d, menu| d.child(menu)),
            )
            .when_some(context_menu, |d, menu| d.child(menu))
            .when_some(conflict_dialog, |d, dialog| d.child(dialog))
            .when_some(lock_dialog, |d, dialog| d.child(dialog))
            .when_some(assoc_dialog, |d, dialog| d.child(dialog))
            .when_some(drop_ask, |d, menu| d.child(menu))
            .when_some(external_hint, |d, hint| d.child(hint))
            .into_any_element()
    }
}
