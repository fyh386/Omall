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
        index: usize,
        paper: Hsla,
        line: Hsla,
        ink: Hsla,
        muted: Hsla,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mark = div()
            .w(px(108.))
            .h(px(108.))
            .flex_shrink_0()
            .rounded(px(14.))
            .border_1()
            .border_color(line)
            .bg(paper)
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .font_family(theme::FONT_SERIF)
                    .text_size(px(42.))
                    .text_color(ink.opacity(0.82))
                    .child(rec.monogram),
            );

        let title_row = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(rec.name),
            )
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(theme::text_caption())
                    .text_color(muted)
                    .child(rec.version),
            )
            .child(
                div()
                    .px(px(7.))
                    .py(px(2.))
                    .rounded_full()
                    .bg(theme::accent_soft())
                    .text_size(theme::text_caption())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(accent)
                    .child(crate::i18n::t(rec.category)),
            );

        let meta = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(theme::card())
                    .text_size(theme::text_micro())
                    .text_color(muted)
                    .child(format!("GitHub ★ {}", rec.stars)),
            )
            .child(
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(theme::card())
                    .text_size(theme::text_micro())
                    .text_color(muted)
                    .child(rec.license),
            )
            .child(
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(theme::card())
                    .text_size(theme::text_micro())
                    .text_color(muted)
                    .child(rec.updated),
            );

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
                            .bg(muted.opacity(0.55)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_meta())
                            .line_height(relative(1.6))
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
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(line)
            .cursor_pointer()
            .bg(paper)
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .hover(move |s| s.bg(theme::card()))
            .child(assets::icon(Icon::Link, 12., ink))
            .child(crate::i18n::t("项目主页"))
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.open_recommend_url(repo_url);
                cx.notify();
            }));
        let download_url = rec.download_url;
        let dl_btn = div()
            .id(SharedString::from(format!(
                "recommend-download-{}",
                rec.key
            )))
            .h(px(28.))
            .px(px(11.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(theme::radius_xs())
            .cursor_pointer()
            .bg(theme::success())
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::hex(0xffffff))
            .hover(|s| s.bg(theme::success_press()))
            .child(assets::icon(Icon::Download, 12., theme::hex(0xffffff)))
            .child(crate::i18n::t("下载最新版"))
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.open_recommend_url(download_url);
                cx.notify();
            }));

        div()
            .id(SharedString::from(format!("recommend-card-{}", rec.key)))
            .w_full()
            .flex()
            .items_start()
            .gap(theme::space_xl())
            .py(px(22.))
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .w(px(42.))
                    .flex_shrink_0()
                    .pt(theme::space_xs())
                    .font_family(theme::FONT_MONO)
                    .text_size(theme::text_meta())
                    .text_color(muted.opacity(0.7))
                    .child(format!("{:02}", index + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(title_row)
                    .child(
                        div()
                            .mt(px(6.))
                            .text_size(theme::text_label())
                            .line_height(relative(1.65))
                            .text_color(ink.opacity(0.78))
                            .child(crate::i18n::s(rec.tagline)),
                    )
                    .child(
                        div()
                            .mt(px(9.))
                            .flex()
                            .flex_col()
                            .gap(theme::space_xs())
                            .children(bullets),
                    )
                    .child(div().mt(theme::space_md()).child(meta))
                    .child(
                        div()
                            .mt(px(13.))
                            .flex()
                            .items_center()
                            .gap(theme::space_sm())
                            .child(repo_btn)
                            .child(dl_btn),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .text_size(theme::text_caption())
                            .text_color(muted)
                            .child(crate::i18n::s(rec.download_label)),
                    ),
            )
            .child(mark)
            .into_any_element()
    }

    pub fn render_recommend(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest = &self.manifests.recommend;
        let style = cx
            .global::<Prefs>()
            .style_for("recommend", manifest.style());
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let notice = self.recommend.notice.clone();

        let header = div()
            .w_full()
            .flex()
            .items_end()
            .justify_between()
            .gap(px(20.))
            .pb(px(18.))
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(theme::text_micro())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted.opacity(0.8))
                            .child("SELECTED NATIVE SOFTWARE"),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .text_size(px(25.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(crate::i18n::t("软件推荐")),
                    )
                    .child(
                        div()
                            .mt(px(7.))
                            .max_w(px(560.))
                            .text_size(theme::text_ui())
                            .line_height(relative(1.65))
                            .text_color(muted)
                            .child(crate::i18n::t(
                                "精选近期值得关注的轻量原生 Windows 软件，以及它们在 omall 中的关联能力。所有项目均为开源或可公开获取。",
                            )),
                    ),
            )
            .child(
                div()
                    .px(theme::space_sm())
                    .py(px(3.))
                    .rounded(theme::radius_xs())
                    .border_1()
                    .border_color(line)
                    .bg(paper)
                    .text_size(theme::text_caption())
                    .text_color(muted)
                    .child(format!(
                        "{} {} · {}",
                        recommend::SOFTWARE.len(),
                        crate::i18n::t("个项目"),
                        recommend::SNAPSHOT_DATE
                    )),
            );

        let mut cards: Vec<AnyElement> = Vec::with_capacity(recommend::SOFTWARE.len());
        for (i, rec) in recommend::SOFTWARE.iter().enumerate() {
            cards.push(Self::recommend_card(
                rec, i, paper, line, ink, muted, accent, cx,
            ));
        }
        let list = div().w_full().flex().flex_col().children(cards);

        let mut inner: Vec<AnyElement> = vec![header.into_any_element()];
        if let Some(msg) = notice {
            inner.push(
                div()
                    .mt(theme::space_md())
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(theme::radius_xs())
                    .border_1()
                    .border_color(line)
                    .bg(theme::card())
                    .text_size(theme::text_meta())
                    .text_color(ink)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(msg)
                    .into_any_element(),
            );
        }
        inner.push(list.into_any_element());
        inner.push(
            div()
                .py(px(18.))
                .text_size(theme::text_caption())
                .text_color(muted)
                .child(crate::i18n::t(
                    "推荐信息与版本号来自各项目 GitHub Releases（2026-12-22 快照）；点击「下载最新版」将打开对应发布文件，细节以项目发布页为准。",
                ))
                .into_any_element(),
        );

        let scroll = div()
            .id("recommend-list")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(980.))
                    .flex_shrink_0()
                    .px(px(32.))
                    .pt(px(26.))
                    .flex()
                    .flex_col()
                    .children(inner),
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
            .child(scroll)
            .into_any_element()
    }
}
