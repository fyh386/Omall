use super::*;

impl SettingsView {
    fn general_card(title: &'static str, desc: &'static str, children: Vec<AnyElement>) -> AnyElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .rounded(px(12.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(crate::i18n::t(title)),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(relative(1.6))
                            .text_color(theme::ink2())
                            .child(crate::i18n::t(desc)),
                    ),
            )
            .children(children)
            .into_any_element()
    }

    fn general_action(id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
        div()
            .id(id)
            .h(px(30.))
            .px(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if primary { theme::accent() } else { theme::ink() })
            .bg(if primary {
                theme::accent().opacity(0.14)
            } else {
                theme::hover_strong()
            })
            .hover(move |s| {
                if primary {
                    s.bg(theme::accent().opacity(0.22))
                } else {
                    s.bg(theme::stroke())
                }
            })
            .child(crate::i18n::t(label))
    }

    pub(super) fn render_general(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let auto_start = crate::autostart::is_enabled();
        let auto_start_btn = if auto_start {
            Self::general_action("general-autostart-off", "已开启，点击关闭", false)
        } else {
            Self::general_action("general-autostart-on", "开启开机自启", true)
        };

        let startup = Self::general_card(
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
                Self::setting_row(
                    "开机自启",
                    vec![
                        div()
                            .text_size(px(11.))
                            .text_color(theme::ink2())
                            .child(if auto_start {
                                crate::i18n::t("已写入当前用户启动项")
                            } else {
                                crate::i18n::t("未开启")
                            })
                            .into_any_element(),
                        auto_start_btn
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
            Self::setting_row(
                "操作",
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
            Self::setting_row(
                "日志",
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
        let data = Self::general_card(
            "数据与缓存",
            "打开配置目录，清空文件历史或预览/缩略图缓存，查看或删除运行日志；不会删除个人文件。",
            data_children,
        );

        let backup = Self::general_card(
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
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(startup)
            .child(data)
            .child(backup)
            .into_any_element()
    }
}
