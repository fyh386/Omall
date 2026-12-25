use super::*;
use crate::theme::ThemeOverride;

const ACCENT_PRESETS: [(&str, u32); 12] = [
    ("Arke 橙", 0xd97706),
    ("海洋蓝", 0x0969da),
    ("靛蓝", 0x4f46e5),
    ("紫色", 0x7c3aed),
    ("玫红", 0xdb2777),
    ("赤红", 0xdc2626),
    ("琥珀", 0xb45309),
    ("森林", 0x16a34a),
    ("青色", 0x0d9488),
    ("石墨", 0x64748b),
    ("天蓝", 0x0ea5e9),
    ("靛紫", 0x6366f1),
];

impl SettingsView {
    fn appearance_row(title: &'static str, desc: &'static str, control: AnyElement) -> AnyElement {
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(theme::space_xl())
            .py(theme::space_md())
            .min_h(px(46.))
            .border_b_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(theme::text_label())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(crate::i18n::t(title)),
                    )
                    .child(
                        div()
                            .text_size(theme::text_caption())
                            .line_height(relative(1.5))
                            .text_color(theme::ink2())
                            .child(crate::i18n::t(desc)),
                    ),
            )
            .child(control)
            .into_any_element()
    }

    fn apply_appearance_prefs(
        &mut self,
        prefs: Prefs,
        window: &mut Window,
        cx: &mut Context<Self>,
        message: &str,
    ) {
        super::commit_prefs(cx, &prefs);
        self.prefs = prefs;
        self.message = Some(message.to_string());
        app::apply_component_theme(window, cx);
        cx.notify();
    }

    fn apply_accent_color(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        let color = raw.trim();
        let probe = ThemeOverride {
            accent: Some(color.to_string()),
            content_accent: Some(color.to_string()),
            ..ThemeOverride::default()
        };
        if let Err(err) = probe.validate() {
            self.message = Some(format!("强调色无效：{err}"));
            cx.notify();
            return;
        }
        let normalized = color.to_ascii_uppercase();
        let mut prefs = cx.global::<Prefs>().clone();
        prefs.theme_override.accent = Some(normalized.clone());
        prefs.theme_override.content_accent = Some(normalized);
        self.accent_input
            .update(cx, |st, cx| st.set_value(color, window, cx));
        self.apply_appearance_prefs(prefs, window, cx, "强调色已更新");
    }

    pub(super) fn render_appearance(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut extra: Vec<AnyElement> = Vec::new();

        // ---- 强调色 ----
        let current_accent = self
            .prefs
            .theme_override
            .accent
            .as_deref()
            .map(|v| v.trim().trim_start_matches('#').to_ascii_uppercase());
        let mut swatches: Vec<AnyElement> = Vec::new();
        for (_name, value) in ACCENT_PRESETS {
            let hex = format!("#{value:06X}");
            let color = theme::hex(value);
            let selected = current_accent.as_deref() == Some(hex.trim_start_matches('#'));
            swatches.push(
                div()
                    .id(SharedString::from(format!("accent-preset-{value:06x}")))
                    .w(px(22.))
                    .h(px(22.))
                    .rounded_full()
                    .bg(color)
                    .border_2()
                    .border_color(if selected {
                        theme::accent()
                    } else {
                        theme::stroke()
                    })
                    .cursor_pointer()
                    .hover(|s| s.border_color(theme::ink()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.apply_accent_color(&hex, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        let accent_input_el = div()
            .w(px(132.))
            .h(px(32.))
            .px(px(9.))
            .flex()
            .items_center()
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(theme::stroke())
            .bg(theme::panel_bg())
            .child(
                Input::new(&self.accent_input)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .text_size(theme::text_ui()),
            );
        let accent_apply = Self::general_action("accent-apply-custom", "应用", true).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                let raw = this.accent_input.read(cx).value().trim().to_string();
                this.apply_accent_color(&raw, window, cx);
            }),
        );
        let accent_reset = Self::general_action("accent-reset", "恢复主题默认", false).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                let mut prefs = cx.global::<Prefs>().clone();
                prefs.theme_override.accent = None;
                prefs.theme_override.content_accent = None;
                this.accent_input
                    .update(cx, |st, cx| st.set_value("", window, cx));
                this.apply_appearance_prefs(prefs, window, cx, "已恢复主题默认强调色");
            }),
        );
        extra.push(Self::settings_card(
            "强调色",
            "用于选中项、焦点与主要按钮；可选择预设或输入 #RRGGBB 自定义颜色。",
            vec![
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .flex_wrap()
                    .children(swatches)
                    .into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .child(accent_input_el)
                    .child(accent_apply)
                    .child(accent_reset)
                    .into_any_element(),
            ],
        ));

        // ---- 缩放与密度 ----
        let mut scale_btns: Vec<AnyElement> = Vec::new();
        for percent in [80u16, 90, 100, 110, 125] {
            let active = self.prefs.ui_scale_percent() == percent;
            scale_btns.push(
                Self::seg_btn(
                    format!("ui-scale-{percent}"),
                    &format!("{percent}%"),
                    active,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let mut prefs = cx.global::<Prefs>().clone();
                    prefs.ui_scale_percent = percent;
                    this.apply_appearance_prefs(
                        prefs,
                        window,
                        cx,
                        &format!("界面缩放已设为 {percent}%"),
                    );
                }))
                .into_any_element(),
            );
        }
        let mut density_btns: Vec<AnyElement> = Vec::new();
        for density in crate::prefs::UiDensity::ALL {
            let active = self.prefs.density == density;
            density_btns.push(
                Self::seg_btn(
                    format!("ui-density-{}", density.key()),
                    density.label(),
                    active,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let mut prefs = cx.global::<Prefs>().clone();
                    prefs.density = density;
                    this.apply_appearance_prefs(
                        prefs,
                        window,
                        cx,
                        &format!("列表密度已设为「{}」", density.label()),
                    );
                }))
                .into_any_element(),
            );
        }
        extra.push(Self::settings_card(
            "界面缩放与密度",
            "界面缩放同步调整默认字号与图标；列表密度影响设置行与文件列表行高。",
            vec![
                Self::appearance_row(
                    "界面缩放",
                    "80% / 90% / 100% / 110% / 125%",
                    Self::seg_group(scale_btns),
                ),
                Self::appearance_row(
                    "列表密度",
                    "紧凑、标准或宽松",
                    Self::seg_group(density_btns),
                ),
            ],
        ));

        // ---- 文件管理背景 ----
        let bg_path = self
            .prefs
            .files_background_image
            .clone()
            .unwrap_or_default();
        let bg_label = if bg_path.trim().is_empty() {
            crate::i18n::t("未设置背景图片").to_string()
        } else {
            std::path::Path::new(&bg_path)
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| bg_path.clone())
        };
        let choose_bg = Self::general_action("appearance-bg-choose", "选择图片", false).on_click(
            cx.listener(|_this, _: &ClickEvent, window, cx| {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("图片"),
                            &["png", "jpg", "jpeg", "webp", "bmp", "gif"],
                        )
                    },
                    |picked, this, window, cx| {
                        let Some(path) = picked else {
                            return;
                        };
                        let mut prefs = cx.global::<Prefs>().clone();
                        prefs.files_background_image = Some(path.to_string_lossy().to_string());
                        this.apply_appearance_prefs(prefs, window, cx, "文件管理背景图片已更新");
                    },
                );
            }),
        );
        let clear_bg = Self::general_action("appearance-bg-clear", "清除", false).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                let mut prefs = cx.global::<Prefs>().clone();
                prefs.files_background_image = None;
                this.apply_appearance_prefs(prefs, window, cx, "已清除文件管理背景图片");
            }),
        );
        let mut opacity_btns: Vec<AnyElement> = Vec::new();
        for opacity in [0.15f32, 0.25, 0.40, 0.60] {
            let active = (self.prefs.files_background_opacity() - opacity).abs() < 0.02;
            opacity_btns.push(
                Self::seg_btn(
                    format!("files-bg-opacity-{}", (opacity * 100.0) as u32),
                    &format!("{:.0}%", opacity * 100.0),
                    active,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let mut prefs = cx.global::<Prefs>().clone();
                    prefs.files_background_opacity = opacity;
                    this.apply_appearance_prefs(
                        prefs,
                        window,
                        cx,
                        &format!("背景不透明度已设为 {:.0}%", opacity * 100.0),
                    );
                }))
                .into_any_element(),
            );
        }
        extra.push(Self::settings_card(
            "文件管理背景",
            "在文件列表后方显示自定义背景图片，并调节其不透明度。",
            vec![
                Self::appearance_row(
                    "背景图片",
                    "支持 png / jpg / jpeg / webp / bmp / gif",
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::space_sm())
                        .child(
                            div()
                                .max_w(px(230.))
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(theme::text_meta())
                                .text_color(theme::ink2())
                                .child(bg_label),
                        )
                        .child(choose_bg)
                        .child(clear_bg)
                        .into_any_element(),
                ),
                Self::appearance_row(
                    "不透明度",
                    "低透明度可保持文字清晰",
                    Self::seg_group(opacity_btns),
                ),
            ],
        ));

        let preview = Self::settings_card(
            "字体预览",
            "实际界面字体与字号预览；保存样式后立即应用。",
            vec![
                div()
                    .w_full()
                    .p(px(14.))
                    .rounded(theme::radius_xs())
                    .bg(theme::card())
                    .border_1()
                    .border_color(theme::stroke())
                    .child(
                        div()
                            .font_family(theme::ui_font_family())
                            .text_size(px(theme::ui_font_size()))
                            .text_color(theme::ink())
                            .child(crate::i18n::t(
                                "Aa 字体预览 · 文件管理 · Markdown 0123456789",
                            )),
                    )
                    .into_any_element(),
            ],
        );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(self.render_theme(cx))
            .children(extra)
            .child(preview)
            .child(self.render_style(cx))
            .into_any_element()
    }
}
