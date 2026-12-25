use super::*;

impl Omall {
    pub(crate) fn open_markdown_find(
        &mut self,
        replace: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.md.mode == MdMode::Read {
            self.md.mode = MdMode::Split;
        }
        self.md
            .editor
            .update(cx, |state, cx| state.open_search(replace, cx));
        cx.notify();
    }

    pub fn render_markdown(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.md.ensure_sample(window, cx);
        let manifest = &self.manifests.markdown;
        let prefs = cx.global::<Prefs>().clone();
        let style = prefs.style_for("markdown", manifest.style());
        let fields = manifest.status_fields();
        let sidebar_width = manifest
            .layout_prop("split", "sidebar_width")
            .and_then(|v| v.as_f64())
            .unwrap_or(220.) as f32;
        let tab_labels: Vec<String> = manifest
            .layout_prop("tabs", "tabs")
            .and_then(|v| {
                v.as_array().map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
            })
            .unwrap_or_else(|| vec!["阅读".into(), "编辑".into(), "分栏".into()]);

        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let serif: SharedString = style
            .preview_font
            .clone()
            .unwrap_or_else(|| theme::FONT_SERIF.to_string())
            .into();
        let text_style = prefs.effective_text_style(style.editor_font.as_deref());
        let _letter_spacing = text_style.letter_spacing;
        let mono: SharedString = text_style.font_family.clone().into();
        let code_bg = colors.code_bg;
        let soft_bg = colors.soft;
        let softer_bg = colors.softer;
        let active_tab_bg = colors.active_tab;
        let hover_text = colors.hover_text;

        let notice = self.md.notice.clone();
        let mode = self.md.mode;
        let value = self.md.editor.read(cx).value();
        let pos = self.md.editor.read(cx).cursor_position();
        if self.md.cached_value != value {
            self.md.cached_meta = views::compute_meta(&value, None);
            self.md.cached_parsed = Rc::new(parse_markdown(&value));
            self.md.cached_value = value;
        }
        let meta = views::TextMeta {
            line: pos.line as usize + 1,
            col: pos.character as usize + 1,
            ..self.md.cached_meta
        };
        let parsed = self.md.cached_parsed.clone();
        let scroll_handle = self.md.scroll.clone();
        let base_dir = self
            .md
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf);
        let parsed_changed = self
            .md
            .image_handles_parsed
            .as_ref()
            .is_none_or(|p| !Rc::ptr_eq(p, &parsed));
        if parsed_changed || self.md.image_handles_base != base_dir {
            let mut handles: HashMap<String, Option<Arc<Image>>> = HashMap::new();
            for src in collect_md_image_srcs(&parsed) {
                let handle = resolve_md_image(&src, base_dir.as_deref(), &mut self.md.image_cache);
                handles.insert(src, handle);
            }
            self.md.image_handles = Rc::new(handles);
            self.md.image_handles_parsed = Some(parsed.clone());
            self.md.image_handles_base = base_dir;
        }
        let image_handles = self.md.image_handles.clone();

        // ---- outline sidebar ----
        let mut outline_rows: Vec<AnyElement> = Vec::new();
        if parsed.outline.is_empty() {
            outline_rows.push(
                div()
                    .px(px(14.))
                    .py(theme::space_sm())
                    .text_size(theme::text_ui())
                    .text_color(muted)
                    .child(crate::i18n::t("暂无标题"))
                    .into_any_element(),
            );
        }
        for (i, item) in parsed.outline.iter().enumerate() {
            let indent = (item.level.saturating_sub(1) as f32) * 12.;
            let selected = self.md.selected_heading == Some(i);
            let block = item.block;
            let sh = scroll_handle.clone();
            outline_rows.push(
                div()
                    .id(SharedString::from(format!("md-outline-{i}")))
                    .w_full()
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .pl(px(12. + indent))
                    .pr(px(10.))
                    .rounded(theme::radius_xs())
                    .overflow_hidden()
                    .cursor_pointer()
                    .text_size(theme::text_label())
                    .text_color(if selected { accent } else { ink })
                    .when(selected, |d| d.bg(soft_bg))
                    .hover(move |s| s.bg(softer_bg))
                    .child(
                        div()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(item.text.clone()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.md.selected_heading = Some(i);
                        sh.scroll_to_item(block);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let sidebar = div()
            .w(px(sidebar_width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(toolbar_bg)
            .border_r_1()
            .border_color(line)
            .child(
                div()
                    .px(px(14.))
                    .pt(theme::space_md())
                    .pb(theme::space_sm())
                    .text_size(theme::text_meta())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(crate::i18n::t("大纲")),
            )
            .child(
                div()
                    .id("md-outline-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(6.))
                    .pb(px(10.))
                    .children(outline_rows),
            );

        // ---- segmented read/edit/split tabs ----
        let mut tab_els: Vec<AnyElement> = Vec::new();
        let tab_modes = [MdMode::Read, MdMode::Edit, MdMode::Split];
        for (i, label) in tab_labels.iter().enumerate() {
            let target = tab_modes.get(i).copied().unwrap_or(MdMode::Read);
            let active = mode == target;
            let icon = match target {
                MdMode::Read => Icon::Read,
                MdMode::Edit => Icon::Edit,
                MdMode::Split => Icon::SplitPane,
            };
            tab_els.push(
                div()
                    .id(SharedString::from(format!("md-tab-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(26.))
                    .px(px(11.))
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .text_size(theme::text_ui())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if active { ink } else { muted })
                    .when(active, |d| {
                        d.bg(active_tab_bg).border_1().border_color(line)
                    })
                    .when(!active, |d| d.hover(move |s| s.text_color(hover_text)))
                    .child(assets::icon(icon, 13., if active { accent } else { muted }))
                    .child(crate::i18n::s(label))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.md.mode = target;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let tabs_row = div()
            .h(px(42.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .px(px(18.))
            .bg(paper)
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded(theme::radius_sm())
                    .bg(soft_bg)
                    .children(tab_els),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(muted)
                    .child(match mode {
                        MdMode::Read => "衬线阅读预览",
                        MdMode::Edit => "Markdown 源码编辑",
                        MdMode::Split => "编辑与实时预览同屏",
                    }),
            );

        // ---- content ----
        let render_preview = |scroll: ScrollHandle| -> AnyElement {
            let mut children: Vec<AnyElement> = Vec::new();
            let body_size = 15.0f32;
            for block in &parsed.blocks {
                let el = match block {
                    MdBlock::Heading { level, text } => {
                        let (size, top) = match level {
                            1 => (28.0, 4.0),
                            2 => (22.0, 18.0),
                            3 => (18.0, 14.0),
                            4 => (16.0, 10.0),
                            _ => (15.0, 8.0),
                        };
                        div()
                            .w_full()
                            .max_w(px(780.))
                            .mx_auto()
                            .mt(px(top))
                            .child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .line_height(relative(1.35))
                                    .child(render_rich_text(
                                        text,
                                        serif.clone(),
                                        size,
                                        ink,
                                        mono.clone(),
                                        code_bg,
                                        &image_handles,
                                    )),
                            )
                            .into_any_element()
                    }
                    MdBlock::Paragraph(text) => div()
                        .w_full()
                        .max_w(px(780.))
                        .mx_auto()
                        .line_height(relative(1.85))
                        .child(render_rich_text(
                            text,
                            serif.clone(),
                            body_size,
                            ink,
                            mono.clone(),
                            code_bg,
                            &image_handles,
                        ))
                        .into_any_element(),
                    MdBlock::Quote(text) => div()
                        .w_full()
                        .max_w(px(780.))
                        .mx_auto()
                        .flex()
                        .gap(theme::space_md())
                        .child(
                            div()
                                .w(px(3.))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(accent.opacity(0.45)),
                        )
                        .child(div().flex_1().min_w_0().line_height(relative(1.8)).child(
                            render_rich_text(
                                text,
                                serif.clone(),
                                body_size,
                                muted,
                                mono.clone(),
                                code_bg,
                                &image_handles,
                            ),
                        ))
                        .into_any_element(),
                    MdBlock::Code { lang, text } => div()
                        .w_full()
                        .max_w(px(780.))
                        .mx_auto()
                        .rounded(theme::radius_sm())
                        .bg(code_bg)
                        .px(px(14.))
                        .py(px(11.))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .when(!lang.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(theme::text_caption())
                                    .text_color(muted)
                                    .child(lang.clone()),
                            )
                        })
                        .child(
                            div()
                                .font_family(mono.clone())
                                .text_size(theme::text_label())
                                .line_height(relative(1.65))
                                .text_color(ink)
                                .child(text.clone()),
                        )
                        .into_any_element(),
                    MdBlock::List { ordered, items } => {
                        let mut rows: Vec<AnyElement> = Vec::new();
                        for (i, item) in items.iter().enumerate() {
                            let bullet = if *ordered {
                                format!("{}.", i + 1)
                            } else {
                                "•".to_string()
                            };
                            rows.push(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(theme::space_sm())
                                    .child(
                                        div()
                                            .w(px(20.))
                                            .flex_shrink_0()
                                            .text_size(px(14.))
                                            .text_color(muted)
                                            .child(bullet),
                                    )
                                    .child(
                                        div().flex_1().min_w_0().line_height(relative(1.8)).child(
                                            render_rich_text(
                                                item,
                                                serif.clone(),
                                                body_size,
                                                ink,
                                                mono.clone(),
                                                code_bg,
                                                &image_handles,
                                            ),
                                        ),
                                    )
                                    .into_any_element(),
                            );
                        }
                        div()
                            .w_full()
                            .max_w(px(780.))
                            .mx_auto()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .pl(px(6.))
                            .children(rows)
                            .into_any_element()
                    }
                    MdBlock::Rule => div()
                        .w_full()
                        .max_w(px(780.))
                        .mx_auto()
                        .my(px(6.))
                        .h(px(1.))
                        .bg(line)
                        .into_any_element(),
                    MdBlock::Table { head, rows } => {
                        let mut table_rows: Vec<AnyElement> = Vec::new();
                        let render_row = |cells: &[String], is_head: bool| -> AnyElement {
                            let mut row = div()
                                .flex()
                                .w_full()
                                .border_b_1()
                                .border_color(line)
                                .when(is_head, |d| d.bg(softer_bg));
                            for c in cells {
                                row = row.child(
                                    div().flex_1().min_w_0().px(px(10.)).py(px(6.)).child(
                                        render_rich_text(
                                            c,
                                            serif.clone(),
                                            13.5,
                                            ink,
                                            mono.clone(),
                                            code_bg,
                                            &image_handles,
                                        ),
                                    ),
                                );
                            }
                            row.into_any_element()
                        };
                        table_rows.push(render_row(head, true));
                        for r in rows {
                            table_rows.push(render_row(r, false));
                        }
                        div()
                            .w_full()
                            .max_w(px(780.))
                            .mx_auto()
                            .rounded(theme::radius_sm())
                            .border_1()
                            .border_color(line)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .children(table_rows)
                            .into_any_element()
                    }
                };
                children.push(el);
            }

            div()
                .id("md-preview-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .px(px(40.))
                .py(px(26.))
                .bg(paper)
                .children(children)
                .into_any_element()
        };
        let render_editor = || -> AnyElement {
            div()
                .size_full()
                .bg(paper)
                .overflow_hidden()
                .child(
                    Textarea::new(&self.md.editor)
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .h_full()
                        .px(px(26.))
                        .py(px(18.))
                        .font_family(mono.clone())
                        .text_size(px(text_style.font_size))
                        .line_height(relative(text_style.line_height))
                        .text_color(ink),
                )
                .into_any_element()
        };
        let content: AnyElement = match mode {
            MdMode::Read => render_preview(scroll_handle.clone()),
            MdMode::Edit => render_editor(),
            MdMode::Split => {
                let ratio = self.md.split_ratio.clamp(SPLIT_MIN_RATIO, SPLIT_MAX_RATIO);
                let width_cell = self.md.split_width.clone();
                let resizer = div()
                    .id("markdown-split-resizer")
                    .w(px(5.))
                    .h_full()
                    .flex_shrink_0()
                    .cursor(CursorStyle::ResizeColumn)
                    .bg(line)
                    .hover(move |s| s.bg(accent.opacity(0.45)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                            this.md.split_drag_origin =
                                Some((ev.position.x.as_f32(), this.md.split_ratio));
                            cx.stop_propagation();
                        }),
                    )
                    .on_drag(MdSplitResizeDrag, |_, _, _, cx| {
                        cx.new(|_| MdSplitResizeGhost)
                    })
                    .on_drag_move(cx.listener(
                        |this, e: &DragMoveEvent<MdSplitResizeDrag>, _window, cx| {
                            let Some((origin_x, origin_ratio)) = this.md.split_drag_origin else {
                                return;
                            };
                            let width = this.md.split_width.get().max(1.0);
                            let next = split_ratio_for_drag(
                                origin_ratio,
                                e.event.position.x.as_f32() - origin_x,
                                width,
                            );
                            if (next - this.md.split_ratio).abs() > 0.0005 {
                                this.md.split_ratio = next;
                                cx.notify();
                            }
                        },
                    ))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.md.split_drag_origin = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.md.split_drag_origin = None;
                            cx.notify();
                        }),
                    );
                div()
                    .size_full()
                    .relative()
                    .flex()
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, _, _| {
                                width_cell.set(bounds.size.width.as_f32());
                            },
                        )
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full(),
                    )
                    .child(
                        div()
                            .w(relative(ratio))
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(render_editor()),
                    )
                    .child(resizer)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(render_preview(scroll_handle.clone())),
                    )
                    .into_any_element()
            }
        };

        let format_toolbar: Option<AnyElement> = if mode == MdMode::Read {
            None
        } else {
            let buttons: Vec<(&'static str, &'static str, MdFormat)> = vec![
                ("md-fmt-heading", "H", MdFormat::Heading),
                ("md-fmt-bold", "B", MdFormat::Bold),
                ("md-fmt-italic", "I", MdFormat::Italic),
                ("md-fmt-strike", "S", MdFormat::Strike),
                ("md-fmt-code", "`代码`", MdFormat::Code),
                ("md-fmt-codeblock", "```代码块```", MdFormat::CodeBlock),
                ("md-fmt-quote", "引用", MdFormat::Quote),
                ("md-fmt-bullet", "• 列表", MdFormat::Bullet),
                ("md-fmt-ordered", "1. 列表", MdFormat::Ordered),
                ("md-fmt-link", "链接", MdFormat::Link),
                ("md-fmt-image", "图片", MdFormat::Image),
                ("md-fmt-table", "表格", MdFormat::Table),
                ("md-fmt-rule", "分隔线", MdFormat::Rule),
            ];
            let mut els: Vec<AnyElement> = Vec::new();
            for (id, label, fmt) in buttons {
                els.push(
                    div()
                        .id(id)
                        .h(px(26.))
                        .px(theme::space_sm())
                        .flex()
                        .items_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .hover(move |s| s.bg(softer_bg))
                        .child(crate::i18n::s(label))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.md.apply_format(fmt, window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            Some(
                div()
                    .h(px(36.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .px(theme::space_md())
                    .bg(toolbar_bg)
                    .border_b_1()
                    .border_color(line)
                    .children(els)
                    .into_any_element(),
            )
        };

        let main_col = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(tabs_row)
            .when_some(format_toolbar, |d, t| d.child(t))
            .child(div().flex_1().min_h_0().child(content));

        // ---- status bar ----
        let field_text = |field: &str| -> Option<String> {
            match field {
                "cursor" => Some(crate::i18n::cursor_label(meta.line, meta.col)),
                "lines" => Some(crate::i18n::line_count(meta.lines)),
                "chars" => Some(crate::i18n::char_count(meta.chars)),
                "words" => Some(crate::i18n::word_count(meta.words)),
                "encoding" => Some("UTF-8".into()),
                "mode" => Some(
                    match mode {
                        MdMode::Read => crate::i18n::t("阅读模式"),
                        MdMode::Edit => crate::i18n::t("编辑模式"),
                        MdMode::Split => crate::i18n::t("分栏模式"),
                    }
                    .into(),
                ),
                _ => None,
            }
        };
        let status_items: Vec<AnyElement> = fields
            .iter()
            .filter_map(|f| field_text(f))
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
            .bg(toolbar_bg)
            .border_t_1()
            .border_color(line)
            .children(status_items)
            .when_some(notice, |d, n| {
                d.child(div().flex_1()).child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(accent)
                        .child(n),
                )
            });

        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(sidebar)
                    .child(main_col),
            )
            .child(status_bar)
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                this.begin_view_context_menu(ev, cx);
            }))
            .into_any_element()
    }
}
