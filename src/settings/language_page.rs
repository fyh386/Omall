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
                    .gap(px(10.))
                    .p(px(12.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(if selected {
                        theme::accent().opacity(0.28)
                    } else {
                        theme::stroke()
                    })
                    .bg(if selected {
                        theme::accent().opacity(0.07)
                    } else {
                        theme::layer().opacity(0.35)
                    })
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(
                        div()
                            .w(px(16.))
                            .h(px(16.))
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
                                    div()
                                        .w(px(8.))
                                        .h(px(8.))
                                        .rounded_full()
                                        .bg(theme::accent()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(13.))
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
                                    .text_size(px(11.5))
                                    .line_height(relative(1.55))
                                    .text_color(theme::ink2())
                                    .child(language.description()),
                            ),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.apply_prefs_change(cx, move |prefs| prefs.language = language);
                    }))
                    .into_any_element(),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::page_header(
                "语言与地区",
                "选择后立即应用到所有窗口。",
            ))
            .child(
                div()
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
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(i18n::t("界面语言")),
                    )
                    .children(rows),
            )
            .into_any_element()
    }
}

fn language_code(language: LanguagePref) -> &'static str {
    match language {
        LanguagePref::System => "system",
        LanguagePref::ZhCn => "zh-cn",
        LanguagePref::ZhTw => "zh-tw",
        LanguagePref::En => "en",
    }
}
