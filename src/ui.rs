//! Quiet Focus 共享界面构件：标题栏、工具栏、状态栏、卡片与空态。

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::assets::{self, Icon};
use crate::theme;

/// 窗口 / 页面通用标题栏容器（44px，侧栏同色底）。
pub fn title_bar() -> Div {
    div()
        .h(px(44.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .pl(px(14.))
        .bg(theme::window_bg())
        .border_b_1()
        .border_color(theme::stroke())
}

/// 页面通用工具栏容器（54px，主表面底色）。
pub fn toolbar() -> Div {
    div()
        .h(px(54.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(theme::space_xs())
        .px(px(14.))
        .bg(theme::card())
        .border_b_1()
        .border_color(theme::stroke())
}

/// 底部状态栏容器（32px）。
pub fn status_bar() -> Div {
    div()
        .h(px(32.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(14.))
        .px(theme::space_lg())
        .bg(theme::card())
        .border_t_1()
        .border_color(theme::stroke())
}

/// 状态栏文字（11.5px 次要色，不换行）。
pub fn status_text(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_caption())
        .text_color(theme::ink2())
        .whitespace_nowrap()
        .child(text.into())
}

/// 通用圆角卡片容器。
pub fn card() -> Div {
    div()
        .rounded(theme::radius_lg())
        .bg(theme::panel_bg())
        .border_1()
        .border_color(theme::stroke())
}

/// 通用空态：虚线图标卡片 + 标题 + 说明。
pub fn empty_state(icon: Icon, title: &'static str, desc: &'static str) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(theme::space_md())
        .pb(px(28.))
        .child(
            div()
                .w(px(68.))
                .h(px(68.))
                .rounded(theme::radius_xl())
                .bg(theme::card())
                .border_1()
                .border_dashed()
                .border_color(theme::stroke_strong())
                .flex()
                .items_center()
                .justify_center()
                .child(assets::icon(icon, 28., theme::ink2())),
        )
        .child(
            div()
                .text_size(theme::text_body())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::ink())
                .child(crate::i18n::t(title)),
        )
        .child(
            div()
                .max_w(px(210.))
                .text_size(theme::text_meta())
                .line_height(relative(1.55))
                .text_color(theme::ink2())
                .child(crate::i18n::t(desc)),
        )
        .into_any_element()
}
