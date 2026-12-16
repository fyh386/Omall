use super::*;

impl SettingsView {
    pub(super) fn render_theme(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.prefs.theme;
        let options = [
            (
                ThemePref::Light,
                "白天",
                "全局采用暖纸面浅色样式，内联文本查看与 Markdown 阅读 / 编辑为截图的纸面色彩。",
                Icon::Sun,
            ),
            (
                ThemePref::Dark,
                "暗黑",
                "全局采用 Argus 暗色样式，文本查看与 Markdown 编辑同样保持暗色一致。",
                Icon::Moon,
            ),
        ];
        let mut cards: Vec<AnyElement> = Vec::new();
        for (pref, title, desc, icon) in options {
            let selected = current == pref;
            let is_light = pref == ThemePref::Light;
            let (pv_bg, pv_ink, pv_muted, pv_accent) = if is_light {
                (
                    theme::hex(0xfaf7f0),
                    theme::hex(0x26231d),
                    theme::hex(0x8c8475),
                    theme::hex(0xb45309),
                )
            } else {
                (
                    theme::hex(0x17191d),
                    theme::hex(0xe7e9ef),
                    theme::hex(0x4a5060),
                    theme::hex(0x4cc2ff),
                )
            };
            let preview = div()
                .w_full()
                .h(px(104.))
                .rounded(px(8.))
                .bg(pv_bg)
                .border_1()
                .border_color(theme::stroke())
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(
                    div()
                        .w(px(98.))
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
                        .w(px(170.))
                        .h(px(5.))
                        .rounded_full()
                        .bg(pv_muted),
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
                    .id(SharedString::from(if is_light {
                        "theme-light"
                    } else {
                        "theme-dark"
                    }))
                    .w(px(286.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(14.))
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
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::ink())
                                    .child(title),
                            )
                            .child(div().flex_1())
                            .when(selected, |d| {
                                d.child(
                                    div()
                                        .px(px(8.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(theme::accent().opacity(0.14))
                                        .text_size(px(11.))
                                        .text_color(theme::accent())
                                        .child("当前使用"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(relative(1.7))
                            .text_color(theme::ink2())
                            .child(desc),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        let mut prefs = cx.global::<Prefs>().clone();
                        prefs.theme = pref;
                        prefs.save();
                        theme::set_dark(prefs.theme == ThemePref::Dark);
                        cx.set_global(prefs.clone());
                        this.prefs = prefs;
                        app::apply_component_theme(window, cx);
                        cx.refresh_windows();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(Self::page_header(
                "主题设置",
                "切换后立即生效并同步到所有窗口。",
            ))
            .child(div().flex().gap(px(14.)).children(cards))
            .into_any_element()
    }
}
