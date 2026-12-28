use super::*;

impl SettingsView {
    pub(super) fn maybe_auto_update(&mut self, cx: &mut Context<Self>) {
        let (auto_check, auto_update, interval, last_check) = (
            self.prefs.auto_check_update,
            self.prefs.auto_update,
            self.prefs.update_interval_hours,
            self.prefs.last_update_check_unix,
        );
        let _ = crate::update::drive_background(auto_check, auto_update, interval, last_check);
        let phase = crate::update::phase();
        if phase != self.update_state {
            self.update_state = phase;
        }
        let _ = cx;
    }

    fn start_update_check(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.update_state,
            UpdateUiState::Checking | UpdateUiState::Downloading { .. }
        ) {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut prefs = cx.global::<Prefs>().clone();
        prefs.last_update_check_unix = now;
        super::commit_prefs(cx, &prefs);
        self.prefs = prefs;
        let auto_update = self.prefs.auto_update;
        crate::update::request_check(auto_update);
        self.update_state = crate::update::phase();
        cx.notify();
    }

    pub(super) fn render_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = crate::update::current_version();
        let ignored = self.prefs.ignored_update_version.clone();
        let status = match &self.update_state {
            UpdateUiState::Idle => crate::i18n::t("尚未检查更新").to_string(),
            UpdateUiState::Checking => crate::i18n::t("正在检查更新…").to_string(),
            UpdateUiState::Latest(info) => {
                format!("{} · {}", crate::i18n::t("已是最新版本"), info.version)
            }
            UpdateUiState::Available(info) if ignored.as_deref() == Some(info.version.as_str()) => {
                format!(
                    "{} {} · {}",
                    crate::i18n::t("发现新版本"),
                    info.version,
                    crate::i18n::t("已忽略此版本")
                )
            }
            UpdateUiState::Available(info) => {
                format!("{} {}", crate::i18n::t("发现新版本"), info.version)
            }
            UpdateUiState::Downloading { info, done, total } => {
                let pct = if *total > 0 {
                    (*done as f64 * 100.0 / *total as f64).clamp(0.0, 100.0)
                } else {
                    0.0
                };
                format!(
                    "{} {} · {:.0}%（{} / {}）",
                    crate::i18n::t("正在下载更新"),
                    info.version,
                    pct,
                    crate::large_text::format_size(*done),
                    crate::large_text::format_size(*total)
                )
            }
            UpdateUiState::Ready { info, .. } => {
                format!(
                    "{} {} · {}",
                    crate::i18n::t("更新已就绪"),
                    info.version,
                    crate::i18n::t("等待安装")
                )
            }
            UpdateUiState::Error(err) => format!("{}：{err}", crate::i18n::t("检查失败")),
        };
        let checking = matches!(
            self.update_state,
            UpdateUiState::Checking | UpdateUiState::Downloading { .. }
        );
        let check_label = if checking {
            "正在检查…"
        } else {
            "立即检查"
        };
        let check_btn = Self::general_action("about-check-update", check_label, true)
            .when(checking, |d| d.opacity(0.6))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.start_update_check(cx);
            }));

        let release_info = match &self.update_state {
            UpdateUiState::Latest(info) => Some((info.clone(), false)),
            UpdateUiState::Available(info) if ignored.as_deref() != Some(info.version.as_str()) => {
                Some((info.clone(), true))
            }
            UpdateUiState::Downloading { info, .. } | UpdateUiState::Ready { info, .. } => {
                Some((info.clone(), true))
            }
            _ => None,
        };
        let mut update_children: Vec<AnyElement> = vec![
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .text_size(theme::text_body())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::ink())
                                .child(format!("omall v{current}")),
                        )
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .text_color(
                                    if matches!(self.update_state, UpdateUiState::Error(_)) {
                                        theme::danger()
                                    } else {
                                        theme::ink2()
                                    },
                                )
                                .child(status.clone()),
                        ),
                )
                .child(check_btn)
                .into_any_element(),
        ];
        if let Some((info, is_newer)) = release_info {
            let url = info.html_url.clone();
            let ignore_version = info.version.clone();
            let release_version = info.version.clone();
            let published = info.published_at.clone();
            let title = if is_newer {
                format!("{} {}", crate::i18n::t("新版本"), info.version)
            } else {
                format!("{} · v{}", crate::i18n::t("本次更新内容"), info.version)
            };
            let mut header = div()
                .flex()
                .items_center()
                .gap(theme::space_sm())
                .child(
                    div()
                        .flex_1()
                        .text_size(theme::text_label())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink())
                        .child(title),
                )
                .child(
                    div()
                        .id("about-open-release")
                        .h(px(26.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .border_1()
                        .border_color(theme::stroke())
                        .bg(theme::panel_bg())
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink())
                        .hover(|s| s.bg(theme::card()))
                        .child(crate::i18n::t("打开发布页"))
                        .on_click(cx.listener(move |_this, _: &ClickEvent, _window, _cx| {
                            let _ = crate::files::shell_execute_async(
                                "open",
                                std::ffi::OsStr::new(&url),
                            );
                        })),
                );
            let can_download = is_newer
                && matches!(
                    &self.update_state,
                    UpdateUiState::Available(info) if info.asset.is_some()
                )
                && ignored.as_deref() != Some(release_version.as_str());
            let can_install = is_newer
                && matches!(&self.update_state, UpdateUiState::Ready { .. })
                && ignored.as_deref() != Some(release_version.as_str());
            if can_download {
                header = header.child(
                    div()
                        .id("about-download-update")
                        .h(px(26.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .bg(theme::accent())
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::white(1.))
                        .hover(|s| s.opacity(0.88))
                        .child(crate::i18n::t("下载更新"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            crate::update::request_download();
                            this.update_state = crate::update::phase();
                            cx.notify();
                        })),
                );
            }
            if can_install {
                header = header.child(
                    div()
                        .id("about-install-update")
                        .h(px(26.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .bg(theme::accent())
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::white(1.))
                        .hover(|s| s.opacity(0.88))
                        .child(crate::i18n::t("重启并更新"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            match crate::update::install_ready() {
                                Ok(()) => cx.quit(),
                                Err(e) => {
                                    this.message = Some(format!("安装更新失败：{e}"));
                                    cx.notify();
                                }
                            }
                        })),
                );
            }
            if is_newer {
                header = header.child(
                    div()
                        .id("about-ignore-version")
                        .h(px(28.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(theme::radius_sm())
                        .cursor_pointer()
                        .border_1()
                        .border_color(theme::stroke())
                        .text_size(theme::text_meta())
                        .text_color(theme::ink2())
                        .hover(|s| s.bg(theme::hover_strong()))
                        .child(crate::i18n::t("忽略此版本"))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let version = ignore_version.clone();
                            this.apply_prefs_change(cx, move |p| {
                                p.ignored_update_version = Some(version.clone());
                            });
                        })),
                );
            }
            let body_text = info.body.trim().to_string();
            update_children.push(
                div()
                    .p(theme::space_md())
                    .rounded(theme::radius_md())
                    .bg(theme::accent_soft())
                    .border_1()
                    .border_color(theme::accent().opacity(0.22))
                    .flex()
                    .flex_col()
                    .gap(theme::space_sm())
                    .child(header)
                    .when(!published.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(theme::text_caption())
                                .text_color(theme::ink2().opacity(0.8))
                                .child(format!("发布时间：{published}")),
                        )
                    })
                    .when(!body_text.is_empty(), |d| {
                        d.child(
                            div()
                                .id("about-update-body")
                                .max_h(px(220.))
                                .overflow_y_scroll()
                                .p(px(9.))
                                .rounded(theme::radius_sm())
                                .bg(theme::window_bg())
                                .text_size(theme::text_meta())
                                .line_height(relative(1.6))
                                .text_color(theme::ink2())
                                .child(body_text.chars().take(4000).collect::<String>()),
                        )
                    })
                    .when(body_text.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(theme::text_meta())
                                .text_color(theme::ink2())
                                .child(crate::i18n::t("暂无更新说明")),
                        )
                    })
                    .into_any_element(),
            );
        }
        let mut interval_controls: Vec<AnyElement> = Vec::new();
        for hours in [6u32, 24, 72] {
            let active = self.prefs.update_interval_hours == hours;
            interval_controls.push(
                Self::seg_btn(
                    format!("update-interval-{hours}"),
                    &format!("{hours} h"),
                    active,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.apply_prefs_change(cx, |p| p.update_interval_hours = hours);
                }))
                .into_any_element(),
            );
        }
        let auto_switch = Self::toggle_switch(
            SharedString::from("update-auto-toggle"),
            self.prefs.auto_check_update,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            this.apply_prefs_change(cx, |p| p.auto_check_update = !p.auto_check_update);
        }));
        update_children.push(Self::setting_row_with_hint(
            "自动检查更新",
            Some("打开设置窗口且到达检查间隔时触发。"),
            vec![auto_switch.into_any_element()],
        ));
        update_children.push(Self::setting_row(
            "检查频率",
            vec![Self::seg_group(interval_controls)],
        ));
        let auto_update_switch = Self::toggle_switch(
            SharedString::from("update-auto-install"),
            self.prefs.auto_update,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            this.apply_prefs_change(cx, |p| p.auto_update = !p.auto_update);
        }));
        update_children.push(Self::setting_row_with_hint(
            "自动更新",
            Some("后台下载并校验 SHA-256，退出程序时替换并在下次启动生效；程序目录不可写时回退为手动更新。"),
            vec![auto_update_switch.into_any_element()],
        ));
        if let Some(version) = ignored {
            update_children.push(
                div()
                    .text_size(theme::text_meta())
                    .text_color(theme::ink2())
                    .child(format!("已忽略版本：{version}"))
                    .into_any_element(),
            );
        }

        let update_card = Self::settings_card(
            "软件更新",
            "从 GitHub Releases 检查并下载更新；校验 SHA-256 后可自动在退出时替换执行文件。",
            update_children,
        );

        let bullets = [
            "Rust + GPUI 原生绘制，不使用 WebView2",
            "主程序单文件绿色运行（媒体播放可用 OMALL_MPV_DLL 指定 libmpv-2.dll）",
            "插件以 manifest 声明命令、文件绑定、界面配置与风格 token",
            "本地优先：文件默认留在本机",
            "视觉基准参考 Argus / Arke 的开源实现思路",
        ];
        let about_bullets = bullets
            .iter()
            .map(|b| {
                div()
                    .flex()
                    .items_start()
                    .gap(theme::space_sm())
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
                            .text_size(theme::text_label())
                            .line_height(relative(1.7))
                            .text_color(theme::ink2())
                            .child(crate::i18n::t(b)),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::space_lg())
            .child(update_card)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::space_md())
                    .p(px(20.))
                    .rounded(theme::radius_md())
                    .bg(theme::panel_bg())
                    .border_1()
                    .border_color(theme::stroke())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::space_md())
                            .child(
                                div()
                                    .w(px(46.))
                                    .h(px(46.))
                                    .rounded(px(11.))
                                    .bg(theme::card())
                                    .border_1()
                                    .border_color(theme::stroke())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(img(assets::brand_image()).w(px(32.)).h(px(32.))),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme::ink())
                                            .child("omall"),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::text_ui())
                                            .text_color(theme::ink2())
                                            .child(format!(
                                                "v{}{}",
                                                current,
                                                crate::i18n::t(" · 一个入口，装下所有小工具")
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::text_ui())
                                            .text_color(theme::ink2())
                                            .child(crate::i18n::t(
                                                "作者 @fangyihang · 全程使用 deepseek-flash 制作",
                                            )),
                                    ),
                            ),
                    )
                    .child(div().flex().flex_col().gap(px(6.)).children(about_bullets)),
            )
            .into_any_element()
    }
}
