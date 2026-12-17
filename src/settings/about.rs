use super::*;

impl SettingsView {
    pub(super) fn render_about(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let bullets = [
            "Rust + GPUI 原生绘制，不使用 WebView2",
            if cfg!(target_os = "macos") {
                "应用包运行（媒体播放需随包附带 libmpv.dylib）"
            } else {
                "主程序单文件绿色运行（媒体播放需同目录 libmpv-2.dll）"
            },
            "插件以 manifest 声明命令、文件绑定、界面配置与风格 token",
            "本地优先：文件默认留在本机",
            "视觉基准参考 Argus / Arke 的开源实现思路",
        ];
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .pt(px(26.))
            .child(
                div()
                    .w(px(76.))
                    .h(px(76.))
                    .rounded(px(20.))
                    .bg(theme::accent().opacity(0.14))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(img(assets::brand_image()).w(px(52.)).h(px(52.))),
            )
            .child(
                div()
                    .text_size(px(22.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::ink())
                    .child("omall"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(theme::ink2())
                    .child(concat!(
                        "v",
                        env!("CARGO_PKG_VERSION"),
                        " · 一个入口，装下所有小工具"
                    )),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme::ink2())
                    .child("作者 @fangyihang · 全程使用 deepseek-flash 制作"),
            )
            .child(
                div()
                    .mt(px(8.))
                    .w(px(520.))
                    .max_w_full()
                    .p(px(16.))
                    .rounded(px(10.))
                    .bg(theme::card())
                    .border_1()
                    .border_color(theme::stroke())
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(bullets.iter().map(|b| {
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(
                                div()
                                    .mt(px(7.))
                                    .w(px(5.))
                                    .h(px(5.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(theme::accent()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .line_height(relative(1.7))
                                    .text_color(theme::ink2())
                                    .child((*b).to_string()),
                            )
                            .into_any_element()
                    })),
            )
            .into_any_element()
    }
}
