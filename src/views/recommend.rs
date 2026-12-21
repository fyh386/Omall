//! 软件推荐视图：卡片展示近期值得关注的轻量原生 Windows 软件最新版，可打开项目主页或下载。

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::prefs::Prefs;
use crate::recommend::{self, SoftwareRec};
use crate::theme;

pub struct RecommendState {
    pub file_name: String,
    pub notice: Option<String>,
}

impl RecommendState {
    pub fn new() -> Self {
        Self {
            file_name: "软件推荐".into(),
            notice: None,
        }
    }

    pub fn shutdown(&mut self) {
        self.notice = None;
    }
}

impl Default for RecommendState {
    fn default() -> Self {
        Self::new()
    }
}

impl Omall {
    fn open_recommend_url(&mut self, url: &str) {
        match crate::files::shell_execute_async("open", std::ffi::OsStr::new(url)) {
            Ok(()) => self.recommend.notice = Some(format!("已在浏览器打开：{url}")),
            Err(e) => self.recommend.notice = Some(format!("打开链接失败：{e}")),
        }
    }

    /// 命令 / AI 控制入口：打开指定软件的最新版下载页。
    pub fn open_recommend_target(&mut self, key: &str) {
        let Some(rec) = recommend::by_key(key) else {
            self.recommend.notice = Some(format!("未找到推荐项：{key}"));
            return;
        };
        self.open_recommend_url(rec.download_url);
    }

    #[allow(clippy::too_many_arguments)]
    fn recommend_card(
        rec: &'static SoftwareRec,
        card_bg: Hsla,
        line: Hsla,
        ink: Hsla,
        muted: Hsla,
        accent: Hsla,
        soft: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let badge = div()
            .w(px(42.))
            .h(px(42.))
            .flex_shrink_0()
            .rounded(px(11.))
            .bg(theme::hex(rec.color))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(15.))
            .font_weight(FontWeight::BOLD)
            .text_color(theme::hex(0xffffff))
            .child(rec.monogram);
        let heading = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(
                        div()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(rec.name),
                    )
                    .child(
                        div()
                            .px(px(7.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(accent.opacity(0.14))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(accent)
                            .child(rec.version),
                    )
                    .child(
                        div()
                            .px(px(7.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(soft)
                            .text_size(px(10.5))
                            .text_color(muted)
                            .child(crate::i18n::t(rec.category)),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child(format!(
                        "GitHub ★ {} · {} · {}",
                        rec.stars,
                        rec.license,
                        rec.updated
                    )),
            );
        let top = div()
            .flex()
            .items_start()
            .gap(px(11.))
            .child(badge)
            .child(div().flex_1().min_w_0().child(heading));

        let mut bullets: Vec<AnyElement> = Vec::new();
        for item in rec.highlights.iter() {
            bullets.push(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(
                        div()
                            .mt(px(6.))
                            .w(px(4.))
                            .h(px(4.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(accent),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.5))
                            .line_height(relative(1.55))
                            .text_color(muted)
                            .child(crate::i18n::s(item)),
                    )
                    .into_any_element(),
            );
        }

        let repo_url = rec.repo_url;
        let repo_btn = div()
            .id(SharedString::from(format!("recommend-repo-{}", rec.key)))
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(px(7.))
            .cursor_pointer()
            .bg(soft)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .hover(|s| s.opacity(0.85))
            .child(assets::icon(Icon::Link, 12., ink))
            .child(crate::i18n::t("项目主页"))
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.open_recommend_url(repo_url);
                cx.notify();
            }));
        let download_url = rec.download_url;
        let dl_btn = div()
            .id(SharedString::from(format!("recommend-download-{}", rec.key)))
            .h(px(28.))
            .px(px(11.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(px(7.))
            .cursor_pointer()
            .bg(accent.opacity(0.14))
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(accent)
            .hover(move |s| s.bg(accent.opacity(0.22)))
            .child(assets::icon(Icon::Download, 12., accent))
            .child(crate::i18n::t("下载最新版"))
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.open_recommend_url(download_url);
                cx.notify();
            }));

        div()
            .id(SharedString::from(format!("recommend-card-{}", rec.key)))
            .flex()
            .flex_col()
            .gap(px(9.))
            .p(px(14.))
            .rounded(px(12.))
            .bg(card_bg)
            .border_1()
            .border_color(line)
            .hover(move |s| s.border_color(accent.opacity(0.35)))
            .child(top)
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(relative(1.55))
                    .text_color(ink)
                    .child(crate::i18n::s(rec.tagline)),
            )
            .child(div().flex().flex_col().gap(px(4.)).children(bullets))
            .child(div().flex().items_center().gap(px(8.)).child(repo_btn).child(dl_btn))
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(muted)
                    .child(crate::i18n::s(rec.download_label)),
            )
            .into_any_element()
    }

    pub fn render_recommend(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest = &self.manifests.recommend;
        let style = cx.global::<Prefs>().style_for("recommend", manifest.style());
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let soft = colors.softer;
        let card_bg = theme::card();
        let notice = self.recommend.notice.clone();

        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(ink)
                            .child(crate::i18n::t("软件推荐")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(crate::i18n::t(
                                "精选近期值得关注的轻量原生 Windows 软件 · 当前最新版",
                            )),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .px(px(8.))
                    .py(px(3.))
                    .rounded_full()
                    .bg(accent.opacity(0.12))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(accent)
                    .child(format!("{} {}", crate::i18n::t("版本快照"), recommend::SNAPSHOT_DATE)),
            );

        let mut cards: Vec<AnyElement> = Vec::with_capacity(recommend::SOFTWARE.len());
        for rec in recommend::SOFTWARE {
            cards.push(Self::recommend_card(
                rec, card_bg, line, ink, muted, accent, soft, cx,
            ));
        }
        let grid = div()
            .w_full()
            .grid()
            .grid_cols(2)
            .gap(px(14.))
            .children(cards);

        let mut children: Vec<AnyElement> = vec![header.into_any_element()];
        if let Some(msg) = notice {
            children.push(
                div()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(7.))
                    .bg(accent.opacity(0.10))
                    .text_size(px(11.5))
                    .text_color(accent)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(msg)
                    .into_any_element(),
            );
        }
        children.push(
            div()
                .id("recommend-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(grid)
                .into_any_element(),
        );
        children.push(
            div()
                .text_size(px(10.5))
                .text_color(muted)
                .child(crate::i18n::t(
                    "推荐信息与版本号来自各项目 GitHub Releases（2026-12-21 快照）；点击「下载最新版」将打开对应发布文件，细节以项目发布页为准。",
                ))
                .into_any_element(),
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden()
            .p(px(16.))
            .gap(px(12.))
            .children(children)
            .into_any_element()
    }
}
