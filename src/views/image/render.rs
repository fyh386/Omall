use super::*;

impl Omall {
    pub(crate) fn open_pdf_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pdf_path) = self.image.current_pdf_path() else {
            self.image.notice = Some(crate::i18n::t("仅 PDF 支持查找").into());
            cx.notify();
            return;
        };
        self.office.find_open = false;
        self.image.pdf_find_open = true;
        self.image.ensure_pdf_text(&pdf_path);
        let query = self.image.pdf_find_query.clone();
        self.find_input.update(cx, |state, cx| {
            state.set_value(query, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn close_pdf_find(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.image.pdf_find_open = false;
        cx.notify();
    }

    pub(crate) fn pdf_find_prev(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.pdf_find_step(-1, cx);
    }

    pub(crate) fn pdf_find_next(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.pdf_find_step(1, cx);
    }

    pub(crate) fn pdf_find_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let query = self.image.pdf_find_query.clone();
        let matches = self.image.pdf_find_matches(&query);
        if matches.is_empty() {
            self.image.pdf_find_current = 0;
            cx.notify();
            return;
        }
        let len = matches.len() as isize;
        let cur = (self.image.pdf_find_current as isize + delta).rem_euclid(len) as usize;
        let (cur, _) = self.image.pdf_find_goto(&query, cur);
        self.image.pdf_find_current = cur;
        cx.notify();
    }

    pub(crate) fn pdf_find_refresh(&mut self, cx: &mut Context<Self>) {
        self.image.pdf_find_current = 0;
        let query = self.image.pdf_find_query.clone();
        let matches = self.image.pdf_find_matches(&query);
        if !matches.is_empty() {
            let (cur, _) = self.image.pdf_find_goto(&query, 0);
            self.image.pdf_find_current = cur;
        }
        cx.notify();
    }

    pub(super) fn set_image_wheel_mode(&mut self, mode: ImageWheelMode, cx: &mut Context<Self>) {
        let mut prefs = cx.global::<Prefs>().clone();
        prefs.image_wheel_mode = mode;
        crate::settings::commit_prefs(cx, &prefs);
        self.image.context_menu = None;
        self.image.notice = Some(format!("已设置：{}", mode.label()));
        cx.notify();
    }

    pub fn render_image(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.image.drain_image_releases(cx);
        self.image.ensure_gif_stream();
        for old in self.image.pending_drop_images.drain(..) {
            let _ = window.drop_image(old);
        }
        if !self.image_focus.is_focused(window) {
            self.image_focus.focus(window, cx);
        }
        self.image.ensure_samples();
        self.image.ensure_rendered(self.image.active);
        self.image.clamp_pan_to_bounds();
        let manifest: &Manifest = &self.manifests.image;
        let style = cx.global::<Prefs>().style_for("image", manifest.style());
        let fields = manifest.status_fields();

        // 暗黑主题保持沉浸深色；白天主题跟随全局浅色样式（不再固定黑底）。
        let palette = theme::view_colors(&style, 0x0b0d12, 0x14171e, 0x252a35);
        let canvas_bg = palette.canvas;
        let panel_bg = palette.panel;
        let ink = palette.ink;
        let muted = palette.muted;
        let accent = palette.accent;
        let line = palette.line;

        let notice = self.image.notice.clone();
        let stream_frame = self
            .image
            .gif_stream
            .as_ref()
            .and_then(|s| s.frame_image.clone());
        let item_handle = self.image.current().handle.clone();
        let render_image = if stream_frame.is_some() {
            stream_frame
        } else {
            item_handle.clone().use_render_image(window, cx)
        };
        let loading = self.image.current().loading;
        let show_loading = loading || render_image.is_none();
        let current = self.image.current();
        let img_w = current.width as f32;
        let img_h = current.height as f32;
        let size_label = current.size_label.clone();
        let frame_index = 0usize;
        let in_gallery = self.image.gallery.len() > 1
            && self.image.gallery_active.is_some()
            && current.pdf.is_none();
        let index_label = if in_gallery {
            let idx = self.image.gallery_active.unwrap_or(0);
            format!("{} / {}", idx + 1, self.image.gallery.len())
        } else {
            format!("{} / {}", self.image.active + 1, self.image.items.len())
        };
        let zoom = self.image.zoom;
        let pan_x = self.image.pan_x;
        let pan_y = self.image.pan_y;
        let panning = self.image.is_panning();
        let drag_hover = self.image.drag_hover;
        let context_menu = self.image.context_menu;
        let current_wheel = cx.global::<Prefs>().image_wheel_mode;
        let is_pdf = current.pdf.is_some();
        let pdf_find_bar = if self.image.pdf_find_open && is_pdf {
            let query = self.image.pdf_find_query.clone();
            let matches = self.image.pdf_find_matches(&query);
            let text_ready = self
                .image
                .current_pdf_path()
                .is_some_and(|p| self.image.pdf_text.as_ref().is_some_and(|(tp, _)| tp == &p));
            let status = if !text_ready && self.image.pdf_text_pending.is_some() {
                crate::i18n::t("正在提取文本…").to_string()
            } else {
                crate::views::find_status(self.image.pdf_find_current, matches.len())
            };
            Some(crate::views::render_find_bar(
                "pdf-find",
                &self.find_input,
                status,
                cx,
                Omall::pdf_find_prev,
                Omall::pdf_find_next,
                Omall::close_pdf_find,
            ))
        } else {
            None
        };

        let entity = cx.entity();
        let bounds_cell = self.image.canvas_bounds.clone();

        // ---- canvas ----
        let canvas_el = canvas(
            |_, _, _| (),
            move |bounds, _, window, _cx| {
                bounds_cell.set(Some((
                    bounds.origin.x.as_f32(),
                    bounds.origin.y.as_f32(),
                    bounds.size.width.as_f32(),
                    bounds.size.height.as_f32(),
                )));

                // 外部文件拖入：在绘制阶段注册窗口级 FileDropEvent 监听
                let entity = entity.clone();
                window.on_mouse_event(move |event: &FileDropEvent, phase, _window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    match event {
                        FileDropEvent::Entered { paths, .. } => {
                            let ps = paths.paths().to_vec();
                            entity.update(cx, |this, cx| {
                                this.image.drop_entered(ps);
                                cx.notify();
                            });
                        }
                        FileDropEvent::Submit { .. } => {
                            entity.update(cx, |this, cx| {
                                let opened = this.image.drop_submit();
                                if !opened.is_empty() {
                                    this.active = crate::app::Tab::Image;
                                    for p in &opened {
                                        this.history.record(p, "image");
                                    }
                                }
                                cx.notify();
                            });
                        }
                        FileDropEvent::Exited | FileDropEvent::Ended => {
                            entity.update(cx, |this, cx| {
                                if this.image.drag_hover || !this.image.drop_paths.is_empty() {
                                    this.image.clear_drop();
                                    cx.notify();
                                }
                            });
                        }
                        FileDropEvent::Pending { .. } => {}
                    }
                });

                let Some(render) = render_image.clone() else {
                    return;
                };
                crate::views::paint_fitted_image(
                    window,
                    bounds,
                    render,
                    frame_index,
                    img_w,
                    img_h,
                    IMAGE_CANVAS_PAD,
                    zoom,
                    pan_x,
                    pan_y,
                    6.0,
                );
            },
        )
        .size_full();

        let canvas_area = div()
            .id("image-canvas")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(canvas_bg)
            .overflow_hidden()
            .cursor(if panning {
                CursorStyle::ClosedHand
            } else if zoom > 1.0 {
                CursorStyle::OpenHand
            } else {
                CursorStyle::Arrow
            })
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _window, cx| {
                let delta_y = match ev.delta {
                    ScrollDelta::Lines(p) => p.y,
                    ScrollDelta::Pixels(p) => p.y.as_f32() / 48.0,
                    ScrollDelta::Pages(p) => p.y * 20.0,
                };
                this.image.wheel_accum += delta_y;
                if this.image.wheel_accum.abs() < 1.0 {
                    return;
                }
                let dir = this.image.wheel_accum.signum();
                this.image.wheel_accum = 0.0;
                let is_pdf = this.image.current().pdf.is_some();
                // PDF 默认滚轮翻页，Ctrl+滚轮缩放；普通图片保持全局滚轮设置。
                if is_pdf && ev.modifiers.control {
                    if dir > 0.0 {
                        this.image.zoom_in();
                    } else {
                        this.image.zoom_out();
                    }
                } else if is_pdf {
                    if dir > 0.0 {
                        this.image.prev();
                    } else {
                        this.image.next();
                    }
                } else {
                    match cx.global::<Prefs>().image_wheel_mode {
                        ImageWheelMode::Zoom => {
                            if dir > 0.0 {
                                this.image.zoom_in();
                            } else {
                                this.image.zoom_out();
                            }
                        }
                        ImageWheelMode::PrevNext => {
                            if dir > 0.0 {
                                this.image.prev();
                            } else {
                                this.image.next();
                            }
                        }
                    }
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    let pos = this
                        .image
                        .canvas_bounds
                        .get()
                        .map(|(ox, oy, w, h)| {
                            let x = (ev.position.x.as_f32() - ox).clamp(4.0, (w - 228.0).max(4.0));
                            let y = (ev.position.y.as_f32() - oy).clamp(4.0, (h - 150.0).max(4.0));
                            (x, y)
                        })
                        .unwrap_or((16.0, 16.0));
                    this.image.context_menu = Some(pos);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    if this.image.context_menu.is_some() {
                        this.image.context_menu = None;
                        cx.notify();
                    }
                    this.image
                        .begin_pan(ev.position.x.as_f32(), ev.position.y.as_f32());
                }),
            )
            .child(canvas_el)
            .when(show_loading, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(theme::text_label())
                        .text_color(muted)
                        .child(crate::i18n::t("正在加载图片…")),
                )
            });

        // ---- status bar ----
        let field_value = |field: &str| -> Option<String> {
            match field {
                "dimensions" => Some(format!("{img_w:.0} × {img_h:.0}")),
                "size" => Some(size_label.clone()),
                "zoom" => Some(crate::i18n::zoom_percent((zoom * 100.).round() as i32)),
                "index" => Some(index_label.clone()),
                _ => None,
            }
        };
        let left_fields: Vec<AnyElement> = fields
            .iter()
            .filter(|f| f.as_str() != "index")
            .filter_map(|f| field_value(f))
            .map(|v| {
                div()
                    .text_size(theme::text_meta())
                    .text_color(muted)
                    .child(v)
                    .into_any_element()
            })
            .collect();
        let right_fields: Vec<AnyElement> = fields
            .iter()
            .filter(|f| f.as_str() == "index")
            .filter_map(|f| field_value(f))
            .map(|v| {
                div()
                    .text_size(theme::text_meta())
                    .text_color(muted)
                    .child(v)
                    .into_any_element()
            })
            .collect();

        let status_bar = div()
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(theme::space_lg())
            .px(px(14.))
            .bg(panel_bg)
            .border_t_1()
            .border_color(line)
            .children(left_fields)
            .when_some(notice, |d, n| {
                d.child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(accent)
                        .child(n),
                )
            })
            .child(div().flex_1())
            .children(right_fields);

        let soft = palette.soft;
        let gallery_pinned = cx.global::<Prefs>().image_gallery_pinned;
        let gallery_expanded = gallery_pinned || self.image.gallery_hovered;
        let gallery_panel: Option<AnyElement> = if self.image.gallery.len() > 1 {
            let mut rows: Vec<AnyElement> = Vec::new();
            let gallery_len = self.image.gallery.len();
            for (i, g) in self.image.gallery.iter().enumerate() {
                let is_sel = self.image.gallery_active == Some(i);
                let thumb: AnyElement = match &g.thumb {
                    ThumbState::Ready(handle) => img(handle.clone())
                        .w_full()
                        .h_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    ThumbState::Loading => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(Icon::Image, 18., muted))
                        .into_any_element(),
                    ThumbState::Failed => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(Icon::File, 18., muted))
                        .into_any_element(),
                };
                rows.push(
                    div()
                        .id(SharedString::from(format!("image-gallery-{i}")))
                        .flex()
                        .items_center()
                        .gap(theme::space_sm())
                        .h(px(56.))
                        .px(px(6.))
                        .rounded(theme::radius_sm())
                        .cursor_pointer()
                        .when(is_sel, |d| d.bg(theme::accent_soft()))
                        .hover(move |s| s.bg(soft))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.image.activate_gallery(i);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .w(px(68.))
                                .h(px(48.))
                                .flex_shrink_0()
                                .rounded(px(4.))
                                .overflow_hidden()
                                .bg(canvas_bg)
                                .border_1()
                                .border_color(if is_sel { accent } else { line })
                                .child(thumb),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(theme::text_meta())
                                .when(is_sel, |d| d.font_weight(FontWeight::MEDIUM))
                                .text_color(if is_sel { ink } else { muted })
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(g.name.clone()),
                        )
                        .into_any_element(),
                );
            }
            let panel = div()
                .w(px(GALLERY_PANEL_W))
                .h_full()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .bg(panel_bg)
                .border_l_1()
                .border_color(line)
                .child(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(10.))
                        .border_b_1()
                        .border_color(line)
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(crate::i18n::sibling_gallery(gallery_len)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme::space_xs())
                                .child(
                                    div()
                                        .id("image-gallery-pin")
                                        .w(px(20.))
                                        .h(px(20.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(soft))
                                        .child(assets::icon(
                                            Icon::Pin,
                                            12.,
                                            if gallery_pinned { accent } else { muted },
                                        ))
                                        .on_click(cx.listener(
                                            |this, _: &ClickEvent, _window, cx| {
                                                let mut prefs = cx.global::<Prefs>().clone();
                                                prefs.image_gallery_pinned =
                                                    !prefs.image_gallery_pinned;
                                                crate::settings::commit_prefs(cx, &prefs);
                                                this.image.gallery_hovered = true;
                                                cx.notify();
                                            },
                                        )),
                                )
                                .child(
                                    div().text_size(theme::text_meta()).text_color(muted).child(
                                        format!(
                                            "{} / {}",
                                            self.image.gallery_active.unwrap_or(0) + 1,
                                            gallery_len
                                        ),
                                    ),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("image-gallery-list")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(px(6.))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .children(rows),
                )
                .into_any_element();
            Some(crate::views::animated_side_panel(
                "image-gallery-side",
                if gallery_expanded {
                    GALLERY_PANEL_W
                } else {
                    0.0
                },
                true,
                GALLERY_PANEL_W,
                0.0,
                panel,
            ))
        } else {
            None
        };

        let menu_row = |id: &'static str, label: String, checked: bool, fg: Hsla| {
            div()
                .id(id)
                .h(px(28.))
                .px(theme::space_sm())
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(theme::radius_xs())
                .cursor_pointer()
                .text_size(theme::text_ui())
                .text_color(fg)
                .hover(move |s| s.bg(soft))
                .child(
                    div()
                        .w(px(12.))
                        .flex_shrink_0()
                        .text_size(theme::text_meta())
                        .text_color(accent)
                        .child(if checked { "✓" } else { "" }),
                )
                .child(crate::i18n::s(&label))
        };
        let menu = context_menu.map(|(mx, my)| {
            div()
                .id("image-context-backdrop")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                        this.image.context_menu = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("image-context-menu")
                        .absolute()
                        .left(px(mx))
                        .top(px(my))
                        .w(px(220.))
                        .p(px(5.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .rounded(theme::radius_md())
                        .bg(panel_bg)
                        .border_1()
                        .border_color(line)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .px(theme::space_sm())
                                .py(theme::space_xs())
                                .text_size(theme::text_caption())
                                .text_color(muted)
                                .child(crate::i18n::t("滚轮操作")),
                        )
                        .child(
                            menu_row(
                                "image-wheel-zoom",
                                ImageWheelMode::Zoom.label().to_string(),
                                current_wheel == ImageWheelMode::Zoom,
                                ink,
                            )
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, _window, cx| {
                                    this.set_image_wheel_mode(ImageWheelMode::Zoom, cx);
                                },
                            )),
                        )
                        .child(
                            menu_row(
                                "image-wheel-nav",
                                ImageWheelMode::PrevNext.label().to_string(),
                                current_wheel == ImageWheelMode::PrevNext,
                                ink,
                            )
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, _window, cx| {
                                    this.set_image_wheel_mode(ImageWheelMode::PrevNext, cx);
                                },
                            )),
                        )
                        .child(div().h(px(1.)).bg(line).my(px(2.)))
                        .child(
                            menu_row("image-menu-fit", "适应窗口".into(), false, ink).on_click(
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.image.fit();
                                    this.image.context_menu = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(div().h(px(1.)).bg(line).my(px(2.)))
                        .child(
                            menu_row("image-menu-print-preview", "打印预览".into(), false, ink)
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.image.context_menu = None;
                                    this.open_print_preview(cx);
                                })),
                        )
                        .child(
                            menu_row("image-menu-print", "打印".into(), false, ink).on_click(
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.image.context_menu = None;
                                    this.print_current(cx);
                                }),
                            ),
                        )
                        .when(is_pdf, |d| {
                            d.child(div().h(px(1.)).bg(line).my(px(2.))).child(
                                menu_row("image-menu-find", "查找".into(), false, ink).on_click(
                                    cx.listener(|this, _: &ClickEvent, window, cx| {
                                        this.image.context_menu = None;
                                        this.open_pdf_find(window, cx);
                                    }),
                                ),
                            )
                        }),
                )
                .into_any_element()
        });

        let drop_overlay = if drag_hover {
            Some(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(canvas_bg.opacity(0.88))
                    .child(
                        div()
                            .px(px(26.))
                            .py(px(18.))
                            .rounded(theme::radius_lg())
                            .border_1()
                            .border_color(accent)
                            .bg(panel_bg)
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.))
                            .child(assets::icon(Icon::Image, 30., accent))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ink)
                                    .child(crate::i18n::t("松开鼠标打开图片")),
                            )
                            .child(div().text_size(theme::text_meta()).text_color(muted).child(
                                crate::i18n::t(
                                    "支持 png / jpg / jpeg / jfif / gif / webp / bmp / pdf",
                                ),
                            )),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .child(canvas_area)
            .when_some(gallery_panel, |d, p| d.child(p));

        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(canvas_bg)
            .overflow_hidden()
            .track_focus(&self.image_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                if ev.keystroke.modifiers.control || ev.keystroke.modifiers.alt {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "left" => {
                        this.image.prev();
                        cx.notify();
                    }
                    "right" => {
                        this.image.next();
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.image_focus.focus(window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                if ev.dragging() {
                    if this
                        .image
                        .drag_pan(ev.position.x.as_f32(), ev.position.y.as_f32())
                    {
                        cx.notify();
                    }
                } else if this.image.is_panning() {
                    this.image.end_pan();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    if this.image.is_panning() {
                        this.image.end_pan();
                        cx.notify();
                    }
                }),
            )
            .when_some(pdf_find_bar, |d, bar| d.child(bar))
            .child(body)
            .child(status_bar)
            .when_some(drop_overlay, |d, o| d.child(o))
            .when_some(menu, |d, m| d.child(m))
            .into_any_element()
    }
}
