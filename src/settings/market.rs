use super::*;

use crate::app::Tab;

impl SettingsView {
    pub(super) fn render_market(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let builtin = manifest::builtin();
        let mut items: Vec<AnyElement> = Vec::new();
        for tab in Tab::ALL {
            let m = tab.manifest(builtin);
            items.push(Self::market_card(
                tab.icon(),
                &m.name,
                &format!("v{}", m.version),
                &m.description,
                "已启用",
                true,
            ));
        }
        let planned: [(Icon, &str, &str); 2] = [
            (
                Icon::Image,
                "图片格式转换",
                "PNG / JPEG / WebP 互转，本地完成",
            ),
            (Icon::Link, "哈希校验", "本地计算 SHA-256 / SHA-512"),
        ];
        for (icon, name, desc) in planned {
            items.push(Self::market_card(icon, name, "", desc, "规划中", false));
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut iter = items.into_iter();
        loop {
            let Some(first) = iter.next() else {
                break;
            };
            let second = iter.next();
            let mut row = div()
                .w_full()
                .flex()
                .items_stretch()
                .gap(theme::space_md())
                .child(div().flex_1().min_w_0().child(first));
            if let Some(second) = second {
                row = row.child(div().flex_1().min_w_0().child(second));
            } else {
                row = row.child(div().flex_1().min_w_0());
            }
            rows.push(row.into_any_element());
        }
        div()
            .flex()
            .flex_col()
            .gap(theme::space_md())
            .children(rows)
            .into_any_element()
    }

    pub(super) fn market_card(
        icon: Icon,
        name: &str,
        version: &str,
        desc: &str,
        tag: &str,
        enabled: bool,
    ) -> AnyElement {
        let tag_fg = if enabled {
            theme::accent()
        } else {
            theme::ink2()
        };
        let tag_bg = if enabled {
            theme::accent_soft()
        } else {
            theme::panel_bg()
        };
        let tag_border = if enabled {
            theme::accent().opacity(0.3)
        } else {
            theme::stroke()
        };
        div()
            .w_full()
            .flex()
            .items_start()
            .gap(px(11.))
            .p(px(14.))
            .rounded(theme::radius_sm())
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .w(px(32.))
                    .h(px(32.))
                    .flex_shrink_0()
                    .rounded(theme::radius_sm())
                    .bg(theme::panel_bg())
                    .border_1()
                    .border_color(theme::stroke())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(assets::icon(icon, 16., theme::ink2())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(theme::space_xs())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(theme::text_ui())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::ink())
                                    .child(crate::i18n::s(name)),
                            )
                            .when(!version.is_empty(), |d| {
                                d.child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(theme::text_micro())
                                        .text_color(theme::ink2())
                                        .child(version.to_string()),
                                )
                            })
                            .child(div().flex_1())
                            .child(
                                div()
                                    .h(px(21.))
                                    .px(px(7.))
                                    .flex()
                                    .items_center()
                                    .rounded(theme::radius_xs())
                                    .border_1()
                                    .border_color(tag_border)
                                    .bg(tag_bg)
                                    .text_size(theme::text_micro())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tag_fg)
                                    .child(crate::i18n::s(tag)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .max_h(px(34.))
                            .overflow_hidden()
                            .text_size(theme::text_caption())
                            .line_height(relative(1.55))
                            .text_color(theme::ink2())
                            .child(crate::i18n::s(desc)),
                    ),
            )
            .into_any_element()
    }
}
