use super::*;

use crate::theme::ThemeOverride;

impl SettingsView {
    pub(super) fn render_theme(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.prefs.theme;
        let mut cards: Vec<AnyElement> = Vec::new();
        for pref in ThemePref::ALL {
            let selected = current == pref;
            let (pv_bg, pv_ink, pv_muted, pv_accent) = theme::preview_colors(pref);
            let icon = if pref.is_dark() {
                Icon::Moon
            } else {
                Icon::Sun
            };
            cards.push(
                div()
                    .id(SharedString::from(format!("theme-{}", pref.key())))
                    .w(px(238.))
                    .flex()
                    .flex_col()
                    .gap(theme::space_sm())
                    .p(px(10.))
                    .rounded(theme::radius_md())
                    .bg(theme::panel_bg())
                    .border_1()
                    .border_color(if selected {
                        theme::accent()
                    } else {
                        theme::stroke()
                    })
                    .cursor_pointer()
                    .hover(|s| s.border_color(theme::accent()))
                    .child(
                        div()
                            .w_full()
                            .h(px(68.))
                            .rounded(theme::radius_xs())
                            .bg(pv_bg)
                            .border_1()
                            .border_color(pv_muted.opacity(0.3))
                            .p(px(9.))
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .child(div().w(px(70.)).h(px(7.)).rounded_full().bg(pv_ink))
                            .child(div().w_full().h(px(4.)).rounded_full().bg(pv_muted))
                            .child(
                                div()
                                    .w(px(120.))
                                    .h(px(4.))
                                    .rounded_full()
                                    .bg(pv_muted.opacity(0.65)),
                            )
                            .child(div().w(px(48.)).h(px(5.)).rounded_full().bg(pv_accent)),
                    )
                    .child(
                        div()
                            .px(theme::space_xs())
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(assets::icon(icon, 13., theme::ink2().opacity(0.7)))
                            .child(
                                div()
                                    .text_size(theme::text_meta())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::ink())
                                    .child(pref.label()),
                            )
                            .child(div().flex_1())
                            .when(selected, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(theme::space_xs())
                                        .text_size(theme::text_micro())
                                        .text_color(theme::accent())
                                        .child(
                                            div()
                                                .w(px(4.))
                                                .h(px(4.))
                                                .rounded_full()
                                                .bg(theme::accent()),
                                        )
                                        .child(crate::i18n::t("当前")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .px(theme::space_xs())
                            .pb(px(2.))
                            .text_size(theme::text_caption())
                            .line_height(relative(1.55))
                            .text_color(theme::ink2())
                            .child(pref.description()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        let mut prefs = cx.global::<Prefs>().clone();
                        prefs.theme = pref;
                        super::commit_prefs(cx, &prefs);
                        this.prefs = prefs;
                        app::apply_component_theme(window, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let editor = self.theme_editor.clone();
        let save_btn = Self::general_action("theme-override-save", "保存样式注入", true).on_click(
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                let raw = this.theme_editor.read(cx).value().trim().to_string();
                let parsed = if raw.is_empty() {
                    Ok(ThemeOverride::default())
                } else {
                    serde_json::from_str::<ThemeOverride>(&raw)
                };
                let overlay = match parsed {
                    Ok(v) => v,
                    Err(e) => {
                        this.message = Some(format!("主题样式 JSON 无效：{e}"));
                        cx.notify();
                        return;
                    }
                };
                if let Err(e) = overlay.validate() {
                    this.message = Some(e);
                    cx.notify();
                    return;
                }
                let mut prefs = cx.global::<Prefs>().clone();
                prefs.theme_override = overlay;
                super::commit_prefs(cx, &prefs);
                this.prefs = prefs;
                app::apply_component_theme(window, cx);
                this.message = Some("自定义样式注入已保存，立即生效".into());
                cx.notify();
            }),
        );
        let clear_btn = Self::general_action("theme-override-clear", "恢复默认", false).on_click(
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.theme_editor
                    .update(cx, |state, cx| state.set_value("", window, cx));
                let mut prefs = cx.global::<Prefs>().clone();
                prefs.theme_override = ThemeOverride::default();
                super::commit_prefs(cx, &prefs);
                this.prefs = prefs;
                app::apply_component_theme(window, cx);
                this.message = Some("已清除自定义样式注入".into());
                cx.notify();
            }),
        );
        let hint = "使用 JSON 覆盖当前主题的样式 token（留空保存即恢复默认），例如：\n{ \"accent\": \"#7aa2f7\", \"window_bg\": \"#16161e\", \"content_ink\": \"#c0caf5\" }\n可用键：window_bg、card、panel_bg、layer、ink、ink2、accent、hover_strong、press、stroke、stroke_strong；内容区：paper、toolbar、content_layer、content_stroke、content_ink、content_muted、content_accent、content_line、code_bg、soft、softer、active_tab、hover_text、canvas、view_panel、view_soft。颜色支持 #RRGGBB / #RRGGBBAA。";
        let mut injection = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(18.))
            .rounded(theme::radius_md())
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .text_size(theme::text_body())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::ink())
                    .child(crate::i18n::t("自定义样式注入")),
            )
            .child(
                div()
                    .text_size(theme::text_meta())
                    .line_height(relative(1.65))
                    .text_color(theme::ink2())
                    .child(hint),
            )
            .child(
                div().w_full().min_h(px(108.)).max_h(px(200.)).flex().child(
                    Textarea::new(&editor)
                        .appearance(false)
                        .bordered(true)
                        .w_full()
                        .min_h(px(108.))
                        .px(px(9.))
                        .py(px(6.))
                        .text_size(theme::text_ui()),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .child(save_btn)
                    .child(clear_btn),
            );
        if let Some(msg) = &self.message {
            injection = injection.child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(theme::accent())
                    .child(msg.clone()),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(theme::space_lg())
            .child(Self::page_header(
                "主题设置",
                "内置主流主题预设与全局自定义样式注入，切换后立即生效并同步到所有窗口。",
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme::space_md())
                    .children(cards),
            )
            .child(injection)
            .into_any_element()
    }
}
