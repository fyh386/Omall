use super::*;

impl SettingsView {
    pub(super) fn render_market(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let _ = cx;
        let builtin = manifest::load_builtin();
        let mut cards: Vec<AnyElement> = Vec::new();
        let enabled: [(Icon, &str, String, &str); 8] = [
            (
                Icon::Image,
                &builtin.image.name,
                builtin.image.version.clone(),
                &builtin.image.description,
            ),
            (
                Icon::Text,
                &builtin.text.name,
                builtin.text.version.clone(),
                &builtin.text.description,
            ),
            (
                Icon::Markdown,
                &builtin.markdown.name,
                builtin.markdown.version.clone(),
                &builtin.markdown.description,
            ),
            (
                Icon::Office,
                &builtin.office.name,
                builtin.office.version.clone(),
                &builtin.office.description,
            ),
            (
                Icon::Archive,
                &builtin.archive.name,
                builtin.archive.version.clone(),
                &builtin.archive.description,
            ),
            (
                Icon::Media,
                &builtin.media.name,
                builtin.media.version.clone(),
                &builtin.media.description,
            ),
            (
                Icon::Download,
                &builtin.download.name,
                builtin.download.version.clone(),
                &builtin.download.description,
            ),
            (
                Icon::Files,
                &builtin.files.name,
                builtin.files.version.clone(),
                &builtin.files.description,
            ),
        ];
        for (icon, name, version, desc) in enabled {
            cards.push(Self::market_card(
                icon,
                name,
                &format!("v{version}"),
                desc,
                "已启用",
                true,
            ));
        }
        let planned: [(Icon, &str, &str); 2] = [
            (Icon::Image, "图片格式转换", "PNG / JPEG / WebP 互转，本地完成"),
            (Icon::Link, "哈希校验", "本地计算 SHA-256 / SHA-512"),
        ];
        for (icon, name, desc) in planned {
            cards.push(Self::market_card(icon, name, "", desc, "规划中", false));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::page_header(
                "功能插件市场",
                "所有工具以声明式插件接入：功能注册、文件类型与界面风格均由 manifest 声明。",
            ))
            .children(cards)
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
        let tag_bg = if enabled {
            theme::accent().opacity(0.14)
        } else {
            theme::hover_strong()
        };
        let tag_fg = if enabled {
            theme::accent()
        } else {
            theme::ink2()
        };
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .p(px(14.))
            .rounded(px(10.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .w(px(38.))
                    .h(px(38.))
                    .flex_shrink_0()
                    .rounded(px(10.))
                    .bg(theme::accent().opacity(0.14))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(assets::icon(icon, 18., theme::accent())),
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
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(name.to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::ink2())
                            .child(desc.to_string()),
                    ),
            )
            .when(!version.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme::ink2())
                        .child(version.to_string()),
                )
            })
            .child(
                div()
                    .px(px(9.))
                    .py(px(3.))
                    .rounded_full()
                    .bg(tag_bg)
                    .text_size(px(11.))
                    .text_color(tag_fg)
                    .child(tag.to_string()),
            )
            .into_any_element()
    }
}
