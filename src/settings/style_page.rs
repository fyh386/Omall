use super::*;

use crate::prefs::StylePrefs;

fn parse_optional_f32(label: &str, raw: &str) -> Result<Option<f32>, String> {
    let v = raw.trim();
    if v.is_empty() {
        return Ok(None);
    }
    let n: f32 = v
        .parse()
        .map_err(|_| format!("{label} 需要填写数字：{v}"))?;
    if !n.is_finite() {
        return Err(format!("{label} 需要填写有效数字：{v}"));
    }
    Ok(Some(n))
}

fn style_button(id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(30.))
        .px(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .cursor_pointer()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if primary { theme::accent() } else { theme::ink() })
        .bg(if primary {
            theme::accent().opacity(0.14)
        } else {
            theme::hover_strong()
        })
        .hover(move |s| {
            if primary {
                s.bg(theme::accent().opacity(0.22))
            } else {
                s.bg(theme::stroke())
            }
        })
        .child(crate::i18n::t(label))
}

fn style_section(title: &'static str, hint: &'static str, rows: Vec<AnyElement>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(14.))
        .rounded(px(10.))
        .bg(theme::card())
        .border_1()
        .border_color(theme::stroke())
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink())
                .child(crate::i18n::t(title)),
        )
        .child(
            div()
                .text_size(px(11.5))
                .line_height(relative(1.65))
                .text_color(theme::ink2())
                .child(crate::i18n::t(hint)),
        )
        .children(rows)
        .into_any_element()
}

fn style_field(
    label: &'static str,
    state: &Entity<InputState>,
    placeholder_width: f32,
    extras: Vec<AnyElement>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(theme::ink2())
                .child(crate::i18n::t(label)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .flex_wrap()
                .child(
                    div()
                        .w(px(placeholder_width))
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .child(
                            Input::new(state)
                                .appearance(false)
                                .bordered(true)
                                .w_full()
                                .h(px(32.))
                                .px(px(9.))
                                .text_size(px(12.)),
                        ),
                )
                .children(extras),
        )
        .into_any_element()
}

impl SettingsView {
    fn apply_style_prefs(
        &mut self,
        prefs: Prefs,
        window: &mut Window,
        cx: &mut Context<Self>,
        message: &str,
    ) {
        prefs.save();
        crate::style_fonts::apply(cx, &prefs);
        cx.set_global(prefs.clone());
        self.prefs = prefs;
        self.message = Some(message.to_string());
        crate::app::apply_component_theme(window, cx);
        cx.refresh_windows();
        cx.notify();
    }

    pub(super) fn sync_style_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>, prefs: &Prefs) {
        self.style_font_size.update(cx, |st, cx| {
            st.set_value(format!("{}", prefs.style_font_size()), window, cx)
        });
        self.style_font_family.update(cx, |st, cx| {
            st.set_value(&prefs.style.font_family, window, cx)
        });
        let text_size = prefs
            .style
            .text
            .font_size
            .map(|v| v.to_string())
            .unwrap_or_default();
        self.style_text_font_size
            .update(cx, |st, cx| st.set_value(&text_size, window, cx));
        let text_family = prefs
            .style
            .text
            .font_family
            .clone()
            .unwrap_or_default();
        self.style_text_font_family
            .update(cx, |st, cx| st.set_value(&text_family, window, cx));
        let line_height = prefs
            .style
            .text
            .line_height
            .map(|v| v.to_string())
            .unwrap_or_default();
        self.style_text_line_height
            .update(cx, |st, cx| st.set_value(&line_height, window, cx));
        let letter_spacing = prefs
            .style
            .text
            .letter_spacing
            .map(|v| v.to_string())
            .unwrap_or_default();
        self.style_text_letter_spacing
            .update(cx, |st, cx| st.set_value(&letter_spacing, window, cx));
        self.style_font_picker = None;
    }

    fn font_picker_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (target, fonts) = self.style_font_picker.clone()?;
        let query = self.font_search_text.trim().to_lowercase();
        let fonts: Vec<String> = fonts
            .into_iter()
            .filter(|font| query.is_empty() || font.to_lowercase().contains(&query))
            .collect();
        let title = match target {
            StyleFontTarget::Global => "选择系统字体（全局默认）",
            StyleFontTarget::Text => "选择系统字体（文本编辑器）",
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        for font in fonts {
            let name = font.clone();
            rows.push(
                div()
                    .id(SharedString::from(format!("style-font-{font}")))
                    .w_full()
                    .h(px(28.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(theme::ink())
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(font)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        let mut prefs = cx.global::<Prefs>().clone();
                        match target {
                            StyleFontTarget::Global => {
                                prefs.style.font_family = name.clone();
                                prefs.style.font_file = None;
                                this.style_font_family.update(cx, |st, cx| {
                                    st.set_value(&name, window, cx)
                                });
                            }
                            StyleFontTarget::Text => {
                                prefs.style.text.font_family = Some(name.clone());
                                prefs.style.text.font_file = None;
                                this.style_text_font_family.update(cx, |st, cx| {
                                    st.set_value(&name, window, cx)
                                });
                            }
                        }
                        this.style_font_picker = None;
                        this.apply_style_prefs(prefs, window, cx, "字体已更新");
                    }))
                    .into_any_element(),
            );
        }
        Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.))
                .p(px(10.))
                .rounded(px(8.))
                .bg(theme::window_bg())
                .border_1()
                .border_color(theme::stroke())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::ink())
                                .child(title),
                        )
                        .child(
                            div()
                                .id("style-font-picker-close")
                                .px(px(8.))
                                .py(px(2.))
                                .rounded(px(5.))
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(theme::ink2())
                                .hover(|s| s.bg(theme::hover_strong()))
                                .child(crate::i18n::t("关闭"))
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.style_font_picker = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .h(px(30.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(7.))
                        .bg(theme::window_bg())
                        .border_1()
                        .border_color(theme::stroke())
                        .child(assets::icon(Icon::Search, 13., theme::ink2()))
                        .child(
                            Input::new(&self.font_search)
                                .appearance(false)
                                .bordered(false)
                                .w_full()
                                .text_size(px(12.)),
                        ),
                )
                .child(
                    div()
                        .id("style-font-list")
                        .w_full()
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(rows),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_style(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let prefs = cx.global::<Prefs>().clone();

        let global_size_state = self.style_font_size.clone();
        let global_family_state = self.style_font_family.clone();
        let text_size_state = self.style_text_font_size.clone();
        let text_family_state = self.style_text_font_family.clone();
        let text_line_state = self.style_text_line_height.clone();
        let text_letter_state = self.style_text_letter_spacing.clone();

        let pick_global_file = cx.listener(|_this, _: &ClickEvent, window, cx| {
            crate::dialog::pick_file(
                window,
                cx,
                |dialog| dialog.add_filter("字体文件", &["ttf", "otf", "ttc"]),
                |picked, this, window, cx| {
                    let Some(path) = picked else {
                        return;
                    };
                    let family = match crate::style_fonts::load_font_file(cx, &path) {
                        Ok(f) => f,
                        Err(e) => {
                            this.message = Some(e);
                            cx.notify();
                            return;
                        }
                    };
                    let mut prefs = cx.global::<Prefs>().clone();
                    prefs.style.font_family = family.clone();
                    prefs.style.font_file = Some(path.to_string_lossy().to_string());
                    this.style_font_family.update(cx, |st, cx| {
                        st.set_value(&family, window, cx)
                    });
                    this.style_font_picker = None;
                    this.apply_style_prefs(
                        prefs,
                        window,
                        cx,
                        &format!("已加载字体：{family}"),
                    );
                },
            );
        });
        let pick_text_file = cx.listener(|_this, _: &ClickEvent, window, cx| {
            crate::dialog::pick_file(
                window,
                cx,
                |dialog| dialog.add_filter("字体文件", &["ttf", "otf", "ttc"]),
                |picked, this, window, cx| {
                    let Some(path) = picked else {
                        return;
                    };
                    let family = match crate::style_fonts::load_font_file(cx, &path) {
                        Ok(f) => f,
                        Err(e) => {
                            this.message = Some(e);
                            cx.notify();
                            return;
                        }
                    };
                    let mut prefs = cx.global::<Prefs>().clone();
                    prefs.style.text.font_family = Some(family.clone());
                    prefs.style.text.font_file = Some(path.to_string_lossy().to_string());
                    this.style_text_font_family.update(cx, |st, cx| {
                        st.set_value(&family, window, cx)
                    });
                    this.style_font_picker = None;
                    this.apply_style_prefs(
                        prefs,
                        window,
                        cx,
                        &format!("已加载字体：{family}"),
                    );
                },
            );
        });

        let global_file_hint = prefs
            .style
            .font_file
            .as_ref()
            .map(|p| {
                std::path::Path::new(p)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| p.clone())
            })
            .unwrap_or_default();
        let text_file_hint = prefs
            .style
            .text
            .font_file
            .as_ref()
            .map(|p| {
                std::path::Path::new(p)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| p.clone())
            })
            .unwrap_or_default();

        let mut global_rows: Vec<AnyElement> = vec![
            style_field(
                "默认字体大小（px，范围 10–28）",
                &global_size_state,
                150.0,
                vec![div()
                    .text_size(px(11.))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("图标大小会随默认字体大小同步缩放"))
                    .into_any_element()],
            ),
            style_field(
                "默认字体",
                &global_family_state,
                280.0,
                vec![
                    style_button("style-font-system-global", "选择系统字体", false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            if this
                                .style_font_picker
                                .as_ref()
                                .is_some_and(|(t, _)| *t == StyleFontTarget::Global)
                            {
                                this.style_font_picker = None;
                            } else {
                                let fonts = cx.text_system().all_font_names();
                                this.style_font_picker =
                                    Some((StyleFontTarget::Global, fonts));
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                    style_button("style-font-file-global", "选择字体文件", false)
                        .on_click(pick_global_file)
                        .into_any_element(),
                ],
            ),
        ];
        if !global_file_hint.is_empty() {
            global_rows.push(
                div()
                    .text_size(px(11.))
                    .text_color(theme::ink2())
                    .child(format!("当前字体文件：{global_file_hint}"))
                    .into_any_element(),
            );
        }
        if let Some(picker) = self.font_picker_section(cx)
            && self
                .style_font_picker
                .as_ref()
                .is_some_and(|(t, _)| *t == StyleFontTarget::Global)
        {
            global_rows.push(picker);
        }

        let mut editor_rows: Vec<AnyElement> = vec![
            style_field(
                "字体大小（px，留空跟随全局默认）",
                &text_size_state,
                150.0,
                vec![],
            ),
            style_field(
                "字体（留空跟随全局默认字体）",
                &text_family_state,
                280.0,
                vec![
                    style_button("style-font-system-text", "选择系统字体", false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            if this
                                .style_font_picker
                                .as_ref()
                                .is_some_and(|(t, _)| *t == StyleFontTarget::Text)
                            {
                                this.style_font_picker = None;
                            } else {
                                let fonts = cx.text_system().all_font_names();
                                this.style_font_picker =
                                    Some((StyleFontTarget::Text, fonts));
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                    style_button("style-font-file-text", "选择字体文件", false)
                        .on_click(pick_text_file)
                        .into_any_element(),
                ],
            ),
            style_field(
                "行间距（倍数，留空跟随默认 1.65）",
                &text_line_state,
                150.0,
                vec![],
            ),
            style_field(
                "字间距（px，留空跟随默认 0）",
                &text_letter_state,
                150.0,
                vec![],
            ),
        ];
        if !text_file_hint.is_empty() {
            editor_rows.push(
                div()
                    .text_size(px(11.))
                    .text_color(theme::ink2())
                    .child(format!("当前文本字体文件：{text_file_hint}"))
                    .into_any_element(),
            );
        }
        if let Some(picker) = self.font_picker_section(cx)
            && self
                .style_font_picker
                .as_ref()
                .is_some_and(|(t, _)| *t == StyleFontTarget::Text)
        {
            editor_rows.push(picker);
        }

        let save_btn = style_button("style-save", "保存样式设置", true).on_click(cx.listener(
            |this, _: &ClickEvent, window, cx| {
                let parse_size = |label: &str, raw: &str| parse_optional_f32(label, raw);
                let g_raw = this.style_font_size.read(cx).value().trim().to_string();
                let global_size = match parse_size("默认字体大小", &g_raw) {
                    Ok(Some(v)) if (10.0..=28.0).contains(&v) => v,
                    Ok(Some(v)) => {
                        this.message = Some(format!("默认字体大小需在 10–28 之间：{v}"));
                        cx.notify();
                        return;
                    }
                    Ok(None) => crate::theme::DEFAULT_UI_FONT_SIZE,
                    Err(e) => {
                        this.message = Some(e);
                        cx.notify();
                        return;
                    }
                };
                let text_size_raw = this.style_text_font_size.read(cx).value().trim().to_string();
                let text_size = match parse_size("文本字体大小", &text_size_raw) {
                    Ok(Some(v)) if (8.0..=40.0).contains(&v) => Some(v),
                    Ok(Some(v)) => {
                        this.message = Some(format!("文本字体大小需在 8–40 之间：{v}"));
                        cx.notify();
                        return;
                    }
                    Ok(None) => None,
                    Err(e) => {
                        this.message = Some(e);
                        cx.notify();
                        return;
                    }
                };
                let line_raw = this.style_text_line_height.read(cx).value().trim().to_string();
                let line_height = match parse_size("行间距", &line_raw) {
                    Ok(Some(v)) if (1.0..=3.0).contains(&v) => Some(v),
                    Ok(Some(v)) => {
                        this.message = Some(format!("行间距需在 1.0–3.0 之间：{v}"));
                        cx.notify();
                        return;
                    }
                    Ok(None) => None,
                    Err(e) => {
                        this.message = Some(e);
                        cx.notify();
                        return;
                    }
                };
                let letter_raw = this
                    .style_text_letter_spacing
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                let letter_spacing = match parse_size("字间距", &letter_raw) {
                    Ok(Some(v)) if (-2.0..=10.0).contains(&v) => Some(v),
                    Ok(Some(v)) => {
                        this.message = Some(format!("字间距需在 -2–10 之间：{v}"));
                        cx.notify();
                        return;
                    }
                    Ok(None) => None,
                    Err(e) => {
                        this.message = Some(e);
                        cx.notify();
                        return;
                    }
                };
                let global_family = this.style_font_family.read(cx).value().trim().to_string();
                let text_family_raw = this
                    .style_text_font_family
                    .read(cx)
                    .value()
                    .trim()
                    .to_string();
                let text_family = if text_family_raw.is_empty() {
                    None
                } else {
                    Some(text_family_raw)
                };

                let mut prefs = cx.global::<Prefs>().clone();
                let old_global_family = prefs.style.font_family.clone();
                let old_text_family = prefs.style.text.font_family.clone();
                prefs.style.font_size = global_size;
                prefs.style.font_family = global_family.clone();
                if global_family.is_empty()
                    || (!old_global_family.is_empty() && global_family != old_global_family)
                {
                    prefs.style.font_file = None;
                }
                prefs.style.text.font_size = text_size;
                prefs.style.text.font_family = text_family.clone();
                if text_family.is_none()
                    || (old_text_family.is_some() && text_family != old_text_family)
                {
                    prefs.style.text.font_file = None;
                }
                prefs.style.text.line_height = line_height;
                prefs.style.text.letter_spacing = letter_spacing;
                this.style_font_picker = None;
                this.apply_style_prefs(prefs, window, cx, "样式设置已保存，立即生效");
            },
        ));
        let reset_btn = style_button("style-reset", "恢复默认设置", false).on_click(cx.listener(
            |this, _: &ClickEvent, window, cx| {
                let mut prefs = cx.global::<Prefs>().clone();
                prefs.style = StylePrefs::default();
                this.sync_style_inputs(window, cx, &prefs);
                this.apply_style_prefs(prefs, window, cx, "已恢复默认样式设置");
            },
        ));

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::page_header(
                "样式设置",
                "配置全局默认字体 / 字体大小（图标大小同步跟随），以及文本编辑器独立字体、行间距与字间距；空项跟随全局默认。",
            ))
            .child(style_section(
                "全局默认样式",
                "默认字体可选择系统字体、输入字体名或选择本地字体文件（ttf / otf / ttc）；默认字体大小改变后界面图标同步缩放。",
                global_rows,
            ))
            .child(style_section(
                "文本编辑器独立样式",
                "仅作用于文本编辑器（含大文件视图与 Markdown 编辑区）；配置为空则跟随全局默认设置。",
                editor_rows,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(save_btn)
                    .child(reset_btn)
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::accent())
                            .child(self.message.clone().unwrap_or_default()),
                    ),
            )
            .into_any_element()
    }
}
