use super::*;

fn format_monitor_rate(bps: f64) -> String {
    if bps >= 1024.0 * 1024.0 {
        format!("{:.2} MB/s", bps / 1048576.0)
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        format!("{bps:.0} B/s")
    }
}

fn format_monitor_time(ms: u64) -> String {
    let fmt = time::format_description::parse_borrowed::<2>("[hour]:[minute]:[second]")
        .expect("valid time format");
    let Ok(utc) = time::OffsetDateTime::from_unix_timestamp((ms / 1000) as i64) else {
        return "--:--:--".into();
    };
    let offset = crate::history::cached_local_now()
        .map(|now| now.offset())
        .unwrap_or(time::UtcOffset::UTC);
    utc.to_offset(offset).format(&fmt).unwrap_or_default()
}

impl SettingsView {
    pub(super) fn general_action(id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
        let danger = !primary && (label.contains("删除") || label.contains("恢复默认"));
        let (bg, hover_bg, fg, border) = if primary {
            (
                theme::hex(0x1f883d),
                theme::hex(0x1a7f37),
                theme::hex(0xffffff),
                theme::hex(0x1f883d),
            )
        } else if danger {
            (
                theme::panel_bg(),
                theme::danger().opacity(0.07),
                theme::danger(),
                theme::danger().opacity(0.35),
            )
        } else {
            (
                theme::panel_bg(),
                theme::card(),
                theme::ink(),
                theme::stroke(),
            )
        };
        div()
            .id(id)
            .h(px(30.))
            .px(px(11.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(5.))
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .cursor_pointer()
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg)
            .bg(bg)
            .hover(move |s| s.bg(hover_bg))
            .child(crate::i18n::t(label))
    }

    pub(super) fn render_general(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let auto_start = crate::autostart::is_enabled();

        let startup = Self::settings_card(
            "启动与关闭",
            "控制窗口关闭行为与当前用户的登录启动项。",
            vec![
                Self::choice_row(
                    cx,
                    "点击关闭按钮时",
                    "general-close-action",
                    self.prefs.close_action,
                    &[
                        (CloseAction::Ask, "每次询问"),
                        (CloseAction::MinimizeToTray, "最小化到任务栏"),
                        (CloseAction::Exit, "直接退出"),
                    ],
                    |p, v| p.close_action = v,
                ),
                Self::setting_row_with_hint(
                    "开机自启",
                    Some("写入当前用户启动项，无需管理员权限。"),
                    vec![
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(10.8))
                            .text_color(theme::ink2())
                            .child(
                                div()
                                    .w(px(5.))
                                    .h(px(5.))
                                    .rounded_full()
                                    .bg(if auto_start {
                                        theme::hex(0x1a7f37)
                                    } else {
                                        theme::ink2().opacity(0.5)
                                    }),
                            )
                            .child(if auto_start {
                                crate::i18n::t("已写入当前用户启动项")
                            } else {
                                crate::i18n::t("未开启")
                            })
                            .into_any_element(),
                        Self::toggle_switch(
                            SharedString::from("general-autostart-toggle"),
                            auto_start,
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let next = !crate::autostart::is_enabled();
                            match crate::autostart::set_enabled(next) {
                                Ok(()) => {
                                    this.message = Some(if next {
                                        crate::i18n::t("已开启开机自启").to_string()
                                    } else {
                                        crate::i18n::t("已关闭开机自启").to_string()
                                    });
                                }
                                Err(err) => this.message = Some(err),
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                    ],
                ),
            ],
        );

        let config_dir = Prefs::dir();
        let log_file = crate::logging::file();
        let log_len = std::fs::metadata(&log_file).map(|m| m.len()).unwrap_or(0);
        let log_status = if log_len > 0 {
            format!(
                "{} · {}",
                log_file.display(),
                crate::large_text::format_size(log_len)
            )
        } else {
            crate::i18n::t("暂无日志").to_string()
        };
        let log_open = self.log_view_open;
        let mut data_children = vec![
            Self::setting_row_with_hint(
                "配置与缓存",
                Some("打开配置目录，清空文件历史或预览/缩略图缓存；不会删除个人文件。"),
                vec![
                    Self::general_action("general-open-data-dir", "打开配置目录", false)
                        .on_click(cx.listener(|_this, _: &ClickEvent, _window, _cx| {
                            let _ = std::fs::create_dir_all(Prefs::dir());
                            let _ = crate::files::shell_execute_async(
                                "open",
                                std::ffi::OsStr::new(&Prefs::dir()),
                            );
                        }))
                        .into_any_element(),
                    Self::general_action("general-clear-history", "清空文件历史", false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            crate::history::request_clear_all();
                            this.message = Some(crate::i18n::t("已清空文件历史").to_string());
                            cx.notify();
                        }))
                        .into_any_element(),
                    Self::general_action("general-clear-thumbs", "清空预览/缩略图缓存", false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            crate::views::files::clear_thumbnail_caches();
                            this.message =
                                Some(crate::i18n::t("已清空预览/缩略图缓存").to_string());
                            cx.notify();
                        }))
                        .into_any_element(),
                ],
            ),
            Self::setting_row_with_hint(
                "运行日志",
                Some("omall.log 保存在配置目录，超过 2 MB 自动保留最近内容。"),
                vec![
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .text_color(theme::ink2())
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(log_status)
                        .into_any_element(),
                    Self::general_action(
                        "general-view-log",
                        if log_open { "收起日志" } else { "查看日志" },
                        false,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.log_view_open = !this.log_view_open;
                        cx.notify();
                    }))
                    .into_any_element(),
                    Self::general_action("general-delete-log", "删除日志", false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            match crate::logging::clear() {
                                Ok(true) => {
                                    this.log_view_open = false;
                                    this.message =
                                        Some(crate::i18n::t("已删除日志").to_string());
                                }
                                Ok(false) => {
                                    this.log_view_open = false;
                                    this.message =
                                        Some(crate::i18n::t("暂无日志可删除").to_string());
                                }
                                Err(err) => this.message = Some(err),
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                ],
            ),
        ];
        if log_open {
            let text = crate::logging::tail();
            let shown = if text.is_empty() {
                crate::i18n::t("暂无日志").to_string()
            } else {
                text
            };
            data_children.push(
                div()
                    .id("general-log-view")
                    .w_full()
                    .max_h(px(280.))
                    .overflow_y_scroll()
                    .p(px(10.))
                    .rounded(px(8.))
                    .bg(theme::layer())
                    .border_1()
                    .border_color(theme::stroke())
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .line_height(relative(1.55))
                    .text_color(theme::ink())
                    .child(shown)
                    .into_any_element(),
            );
        }
        let data = Self::settings_card(
            "数据与缓存",
            "打开配置目录，清空文件历史或预览/缩略图缓存，查看或删除运行日志；不会删除个人文件。",
            data_children,
        );

        let backup = Self::settings_card(
            "配置备份与恢复",
            "导出或导入 settings.json，也可以把全部设置恢复为默认值。",
            vec![Self::setting_row(
                "配置文件",
                vec![
                    Self::general_action("general-export", "导出设置", false)
                        .on_click(cx.listener(|_this, _: &ClickEvent, window, cx| {
                            crate::dialog::save_file(
                                window,
                                cx,
                                |dialog| {
                                    dialog
                                        .set_title(crate::i18n::t("导出设置"))
                                        .set_file_name("omall-settings.json")
                                },
                                |picked, this, _window, cx| {
                                    let Some(path) = picked else {
                                        return;
                                    };
                                    let prefs = cx.global::<Prefs>().clone();
                                    match serde_json::to_string_pretty(&prefs)
                                        .map_err(|e| e.to_string())
                                        .and_then(|text| {
                                            std::fs::write(&path, text)
                                                .map_err(|e| e.to_string())
                                        }) {
                                        Ok(()) => {
                                            this.message = Some(format!(
                                                "设置已导出：{}",
                                                path.display()
                                            ));
                                        }
                                        Err(err) => {
                                            this.message = Some(format!("导出失败：{err}"));
                                        }
                                    }
                                    cx.notify();
                                },
                            );
                        }))
                        .into_any_element(),
                    Self::general_action("general-import", "导入设置", false)
                        .on_click(cx.listener(|_this, _: &ClickEvent, window, cx| {
                            crate::dialog::pick_file(
                                window,
                                cx,
                                |dialog| {
                                    dialog
                                        .set_title(crate::i18n::t("导入设置"))
                                        .add_filter("JSON", &["json"])
                                },
                                |picked, this, window, cx| {
                                    let Some(path) = picked else {
                                        return;
                                    };
                                    let result = std::fs::read_to_string(&path)
                                        .map_err(|e| format!("读取失败：{e}"))
                                        .and_then(|text| {
                                            serde_json::from_str::<Prefs>(&text)
                                                .map_err(|e| format!("配置格式无效：{e}"))
                                        });
                                    match result {
                                        Ok(prefs) => {
                                            this.apply_full_prefs(
                                                prefs,
                                                window,
                                                cx,
                                                "设置已导入并应用",
                                            );
                                        }
                                        Err(err) => {
                                            this.message = Some(err);
                                            cx.notify();
                                        }
                                    }
                                },
                            );
                        }))
                        .into_any_element(),
                    Self::general_action("general-reset-all", "全部恢复默认", false)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            let _ = crate::autostart::set_enabled(false);
                            let prefs = Prefs::default();
                            this.style_font_picker = None;
                            this.font_search_text.clear();
                            this.accent_input.update(cx, |st, cx| {
                                st.set_value("", window, cx)
                            });
                            this.apply_full_prefs(prefs, window, cx, "已将全部设置恢复默认");
                        }))
                        .into_any_element(),
                ],
            )]);

        let _ = config_dir;
        let monitor_path = crate::self_monitor::file_path();
        let monitor_size = std::fs::metadata(&monitor_path).map(|m| m.len()).unwrap_or(0);
        let monitor_on = self.prefs.self_monitor_enabled;
        let monitor_view = self.monitor_view_open;
        let mut monitor_children: Vec<AnyElement> = vec![
            Self::choice_row(
                cx,
                "自身运行监控",
                "general-self-monitor-toggle",
                monitor_on,
                &[(false, "关闭"), (true, "开启")],
                |p, v| p.self_monitor_enabled = v,
            ),
            Self::setting_row(
                "采样方式",
                vec![
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .line_height(relative(1.6))
                        .text_color(theme::ink2())
                        .child(crate::i18n::t(
                            "每 5 秒记录一次 omall 自身进程的 CPU、内存（工作集/私有）与网络收发；仅使用标准用户权限，关闭后立即停止后台采样。",
                        ))
                        .into_any_element(),
                ],
            ),
            Self::setting_row(
                "记录文件",
                vec![
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(11.))
                        .text_color(theme::ink2())
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(format!(
                            "{} · {}",
                            monitor_path.display(),
                            crate::large_text::format_size(monitor_size)
                        ))
                        .into_any_element(),
                    Self::general_action(
                        "general-self-monitor-view",
                        if monitor_view { "收起记录" } else { "查看记录" },
                        false,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.monitor_view_open = !this.monitor_view_open;
                        if this.monitor_view_open {
                            this.monitor_samples = crate::self_monitor::load_recent(
                                crate::self_monitor::VIEW_RECENT_LIMIT,
                            );
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
                    Self::general_action("general-self-monitor-clear", "清空记录", false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            match crate::self_monitor::clear_records() {
                                Ok(true) => {
                                    this.monitor_samples.clear();
                                    this.message = Some(
                                        crate::i18n::t("已清空自身监控记录").to_string(),
                                    );
                                }
                                Ok(false) => {
                                    this.monitor_samples.clear();
                                    this.message =
                                        Some(crate::i18n::t("暂无监控记录").to_string());
                                }
                                Err(e) => this.message = Some(e),
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                ],
            ),
        ];
        if monitor_view {
            if self.monitor_samples.is_empty() {
                monitor_children.push(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme::ink2())
                        .child(crate::i18n::t(
                            "暂无监控记录：开启监控并等待采样后点击“查看记录”刷新。",
                        ))
                        .into_any_element(),
                );
            } else {
                let sum = crate::self_monitor::summarize(&self.monitor_samples);
                monitor_children.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(11.5))
                                .text_color(theme::ink())
                                .child(crate::i18n::monitor_summary(
                                    sum.count,
                                    &format!("{:.0}", sum.elapsed_secs / 60.0),
                                    &format!("{:.1}", sum.avg_cpu),
                                    &format!("{:.1}", sum.max_cpu),
                                    &crate::large_text::format_size(sum.peak_mem),
                                    &crate::large_text::format_size(sum.peak_private),
                                    &crate::large_text::format_size(sum.rx_bytes),
                                    &crate::large_text::format_size(sum.tx_bytes),
                                )),
                        )
                        .child(
                            Self::general_action(
                                "general-self-monitor-refresh",
                                "刷新记录",
                                false,
                            )
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.monitor_samples = crate::self_monitor::load_recent(
                                    crate::self_monitor::VIEW_RECENT_LIMIT,
                                );
                                cx.notify();
                            })),
                        )
                        .into_any_element(),
                );
                let headers = ["时间", "CPU", "内存", "私有", "下行", "上行"];
                let widths = [76f32, 64., 92., 92., 92., 92.];
                let mut table: Vec<AnyElement> = Vec::new();
                let mut header_row = div().flex().items_center().gap(px(8.)).h(px(20.));
                for (i, label) in headers.iter().enumerate() {
                    header_row = header_row.child(
                        div()
                            .w(px(widths[i]))
                            .flex_shrink_0()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink2())
                            .child(crate::i18n::t(label)),
                    );
                }
                table.push(header_row.into_any_element());
                for s in self.monitor_samples.iter().rev().take(60) {
                    let cells = [
                        format_monitor_time(s.t),
                        format!("{:.1}%", s.cpu),
                        crate::large_text::format_size(s.mem),
                        crate::large_text::format_size(s.private),
                        format_monitor_rate(s.rx_bps),
                        format_monitor_rate(s.tx_bps),
                    ];
                    let mut row = div().flex().items_center().gap(px(8.)).h(px(19.));
                    for (i, text) in cells.iter().enumerate() {
                        row = row.child(
                            div()
                                .w(px(widths[i]))
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(theme::ink())
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(text.clone()),
                        );
                    }
                    table.push(row.into_any_element());
                }
                if self.monitor_samples.len() > 60 {
                    monitor_children.push(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::ink2())
                            .child(crate::i18n::t(
                                "仅展示最近 60 条，较早记录已保存到记录文件。",
                            ))
                            .into_any_element(),
                    );
                }
                monitor_children.push(
                    div()
                        .id("general-self-monitor-log")
                        .w_full()
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .p(px(10.))
                        .rounded(px(8.))
                        .bg(theme::layer())
                        .border_1()
                        .border_color(theme::stroke())
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .children(table)
                        .into_any_element(),
                );
            }
        }
        let monitor = Self::settings_card(
            "自身运行监控",
            "参考 Argus 进程监控思路：记录 omall 自身进程的 CPU、内存与网络收发历史，可在设置中开启、关闭与查看。",
            monitor_children,
        );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(startup)
            .child(data)
            .child(monitor)
            .child(backup)
            .into_any_element()
    }
}
