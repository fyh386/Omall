use super::*;
use crate::i18n::{self, LanguagePref};

impl SettingsView {
    pub(super) fn render_language(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.prefs.language;
        let mut rows: Vec<AnyElement> = Vec::new();
        for language in LanguagePref::ALL {
            let selected = current == language;
            let id = format!("settings-language-{}", language_code(language));
            rows.push(
                div()
                    .id(SharedString::from(id))
                    .flex()
                    .items_center()
                    .gap(theme::space_md())
                    .py(theme::space_md())
                    .border_b_1()
                    .border_color(theme::stroke())
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(
                        div()
                            .w(px(15.))
                            .h(px(15.))
                            .flex_shrink_0()
                            .rounded_full()
                            .border_1()
                            .border_color(if selected {
                                theme::accent()
                            } else {
                                theme::stroke_strong()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(selected, |d| {
                                d.child(
                                    div().w(px(7.)).h(px(7.)).rounded_full().bg(theme::accent()),
                                )
                            }),
                    )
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
                                    .font_weight(if selected {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(theme::ink())
                                    .child(language.native_name()),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_caption())
                                    .line_height(relative(1.5))
                                    .text_color(theme::ink2())
                                    .child(language.description()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme::text_meta())
                            .text_color(theme::ink2().opacity(0.85))
                            .child(language.native_name()),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.apply_prefs_change(cx, move |prefs| prefs.language = language);
                    }))
                    .into_any_element(),
            );
        }

        let list = Self::settings_card(
            "界面语言",
            "简体中文、繁體中文与 English 覆盖主要界面与内置文案；切换后立即应用到所有窗口。",
            rows,
        );

        let preview = Self::settings_card(
            "界面语言示例",
            "语言切换即时应用到标题栏、导航、菜单与提示文案。",
            vec![
                div()
                    .w_full()
                    .rounded(theme::radius_sm())
                    .border_1()
                    .border_color(theme::stroke())
                    .overflow_hidden()
                    .bg(theme::panel_bg())
                    .child(
                        div()
                            .h(px(28.))
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .px(px(10.))
                            .bg(theme::card())
                            .border_b_1()
                            .border_color(theme::stroke())
                            .child(img(assets::brand_image()).w(px(14.)).h(px(14.)))
                            .child(
                                div()
                                    .text_size(theme::text_caption())
                                    .text_color(theme::ink2())
                                    .child(format!("omall · {}", i18n::t("设置"))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .child(
                                div()
                                    .w(px(118.))
                                    .flex_shrink_0()
                                    .flex()
                                    .flex_col()
                                    .gap(theme::space_xs())
                                    .p(px(10.))
                                    .border_r_1()
                                    .border_color(theme::stroke())
                                    .child(
                                        div()
                                            .text_size(theme::text_micro())
                                            .text_color(theme::ink2().opacity(0.75))
                                            .child(i18n::t("偏好")),
                                    )
                                    .child(
                                        div()
                                            .h(px(22.))
                                            .px(px(7.))
                                            .flex()
                                            .items_center()
                                            .rounded(theme::radius_xs())
                                            .bg(theme::panel_bg())
                                            .border_1()
                                            .border_color(theme::stroke())
                                            .text_size(theme::text_caption())
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme::ink())
                                            .child(i18n::t("常规")),
                                    )
                                    .child(preview_nav_item(i18n::t("外观")))
                                    .child(preview_nav_item(i18n::t("语言")))
                                    .child(preview_nav_item(i18n::t("快捷键"))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .p(theme::space_md())
                                    .flex()
                                    .flex_col()
                                    .gap(theme::space_xs())
                                    .child(
                                        div()
                                            .text_size(theme::text_label())
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme::ink())
                                            .child(i18n::t("界面语言")),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::text_caption())
                                            .text_color(theme::ink2())
                                            .child(i18n::t(
                                                "选择界面语言，或跟随系统显示语言自动切换。",
                                            )),
                                    )
                                    .child(
                                        div()
                                            .mt(px(6.))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .pt(px(7.))
                                            .border_t_1()
                                            .border_color(theme::stroke())
                                            .child(
                                                div()
                                                    .text_size(theme::text_caption())
                                                    .text_color(theme::ink2())
                                                    .child(i18n::t("点击关闭按钮时")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(theme::text_micro())
                                                    .text_color(theme::ink())
                                                    .child(i18n::t("最小化到任务栏")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .pt(px(7.))
                                            .border_t_1()
                                            .border_color(theme::stroke())
                                            .child(
                                                div()
                                                    .text_size(theme::text_caption())
                                                    .text_color(theme::ink2())
                                                    .child(i18n::t("开机自启")),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.))
                                                    .text_size(theme::text_micro())
                                                    .text_color(theme::success_press())
                                                    .child(
                                                        div()
                                                            .w(px(5.))
                                                            .h(px(5.))
                                                            .rounded_full()
                                                            .bg(theme::success_press()),
                                                    )
                                                    .child(i18n::t("已开启")),
                                            ),
                                    ),
                            ),
                    )
                    .into_any_element(),
            ],
        );

        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(list)
            .child(preview)
            .into_any_element()
    }
}

fn preview_nav_item(label: &str) -> AnyElement {
    div()
        .h(px(22.))
        .px(px(7.))
        .flex()
        .items_center()
        .text_size(theme::text_caption())
        .text_color(theme::ink2())
        .child(label.to_string())
        .into_any_element()
}

fn language_code(language: LanguagePref) -> &'static str {
    match language {
        LanguagePref::System => "system",
        LanguagePref::ZhCn => "zh-cn",
        LanguagePref::ZhTw => "zh-tw",
        LanguagePref::En => "en",
    }
}
