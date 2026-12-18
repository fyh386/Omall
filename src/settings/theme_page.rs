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
            let preview = div()
                .w_full()
                .h(px(96.))
                .rounded(px(8.))
                .bg(pv_bg)
                .border_1()
                .border_color(pv_muted.opacity(0.35))
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(
                    div()
                        .w(px(94.))
                        .h(px(9.))
                        .rounded_full()
                        .bg(pv_ink),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(5.))
                        .rounded_full()
                        .bg(pv_muted),
                )
                .child(
                    div()
                        .w(px(160.))
                        .h(px(5.))
                        .rounded_full()
                        .bg(pv_muted.opacity(0.65)),
                )
                .child(
                    div()
                        .w(px(64.))
                        .h(px(6.))
                        .rounded_full()
                        .bg(pv_accent),
                );

            cards.push(
                div()
                    .id(SharedString::from(format!("theme-{}", pref.key())))
                    .w(px(238.))
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .p(px(13.))
                    .rounded(px(12.))
                    .bg(theme::card())
                    .border_1()
                    .border_color(if selected {
                        theme::accent()
                    } else {
                        theme::stroke()
                    })
                    .cursor_pointer()
                    .hover(|s| s.border_color(theme::accent()))
                    .child(preview)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(assets::icon(icon, 16., theme::accent()))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::ink())
                                    .child(pref.label()),
                            )
                            .child(div().flex_1())
                            .when(selected, |d| {
                                d.child(
                                    div()
                                        .px(px(7.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(theme::accent().opacity(0.14))
                                        .text_size(px(10.5))
                                        .text_color(theme::accent())
                                        .child(crate::i18n::t("当前")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(relative(1.6))
                            .text_color(theme::ink2())
                            .child(pref.description()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        let mut prefs = cx.global::<Prefs>().clone();
                        prefs.theme = pref;
                        prefs.save();
                        theme::configure(prefs.theme, &prefs.theme_override);
                        cx.set_global(prefs.clone());
                        this.prefs = prefs;
                        app::apply_component_theme(window, cx);
                        cx.refresh_windows();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let editor = self.theme_editor.clone();
        let save_btn = div()
            .id("theme-override-save")
            .px(px(12.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(theme::accent())
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if theme::is_dark() {
                theme::hex(0x101418)
            } else {
                theme::hex(0xffffff)
            })
            .cursor_pointer()
            .hover(|s| s.opacity(0.9))
            .child(crate::i18n::t("保存样式注入"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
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
                prefs.save();
                theme::configure(prefs.theme, &prefs.theme_override);
                cx.set_global(prefs.clone());
                this.prefs = prefs;
                app::apply_component_theme(window, cx);
                cx.refresh_windows();
                this.message = Some("自定义样式注入已保存，立即生效".into());
                cx.notify();
            }));
        let clear_btn = div()
            .id("theme-override-clear")
            .px(px(12.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .text_size(px(12.))
            .text_color(theme::ink())
            .cursor_pointer()
            .hover(|s| s.bg(theme::hover_strong()))
            .child(crate::i18n::t("恢复默认"))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.theme_editor
                    .update(cx, |state, cx| state.set_value("", window, cx));
                let mut prefs = cx.global::<Prefs>().clone();
                prefs.theme_override = ThemeOverride::default();
                prefs.save();
                theme::configure(prefs.theme, &prefs.theme_override);
                cx.set_global(prefs.clone());
                this.prefs = prefs;
                app::apply_component_theme(window, cx);
                cx.refresh_windows();
                this.message = Some("已清除自定义样式注入".into());
                cx.notify();
            }));
        let hint = "使用 JSON 覆盖当前主题的样式 token（留空保存即恢复默认），例如：\n{ \"accent\": \"#7aa2f7\", \"window_bg\": \"#16161e\", \"content_ink\": \"#c0caf5\" }\n可用键：window_bg、card、panel_bg、layer、ink、ink2、accent、hover_strong、press、stroke、stroke_strong；内容区：paper、toolbar、content_layer、content_stroke、content_ink、content_muted、content_accent、content_line、code_bg、soft、softer、active_tab、hover_text、canvas、view_panel、view_soft。颜色支持 #RRGGBB / #RRGGBBAA。";
        let mut injection = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded(px(12.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::ink())
                    .child(crate::i18n::t("自定义样式注入")),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(relative(1.65))
                    .text_color(theme::ink2())
                    .child(hint),
            )
            .child(
                div()
                    .w_full()
                    .min_h(px(108.))
                    .max_h(px(200.))
                    .flex()
                    .child(
                        Textarea::new(&editor)
                            .appearance(false)
                            .bordered(true)
                            .w_full()
                            .min_h(px(108.))
                            .px(px(9.))
                            .py(px(6.))
                            .text_size(px(12.)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(save_btn)
                    .child(clear_btn),
            );
        if let Some(msg) = &self.message {
            injection = injection.child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::accent())
                    .child(msg.clone()),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(Self::page_header(
                "主题设置",
                "内置主流主题预设与全局自定义样式注入，切换后立即生效并同步到所有窗口。",
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(12.))
                    .children(cards),
            )
            .child(injection)
            .into_any_element()
    }
}
