use super::*;

impl SettingsView {
    pub(super) fn render_associations(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut cards: Vec<AnyElement> = Vec::new();
        for f in assoc::FEATURES {
            let fkey = f.key;
            let exts = self.prefs.rules_for(fkey);
            let total = exts.len();
            let linked = exts
                .iter()
                .filter(|e| assoc::is_ext_associated(f, e))
                .count();

            let mut chips: Vec<AnyElement> = Vec::new();
            for ext in &exts {
                let ext_rm = ext.clone();
                let is_linked = assoc::is_ext_associated(f, ext);
                chips.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .h(px(22.))
                        .pl(px(7.))
                        .pr(px(3.))
                        .rounded(theme::radius_xs())
                        .border_1()
                        .border_color(if is_linked {
                            theme::accent().opacity(0.28)
                        } else {
                            theme::stroke()
                        })
                        .bg(if is_linked {
                            theme::accent().opacity(0.06)
                        } else {
                            theme::card()
                        })
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(theme::text_caption())
                                .text_color(if is_linked {
                                    theme::accent()
                                } else {
                                    theme::ink2()
                                })
                                .child(format!(".{ext}")),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("assoc-rm-{fkey}-{ext}")))
                                .w(px(16.))
                                .h(px(16.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(theme::text_ui())
                                .text_color(theme::ink2().opacity(0.7))
                                .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                                .child("×")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    let mut prefs = cx.global::<Prefs>().clone();
                                    let mut prevs = prefs.previous_defaults.clone();
                                    prefs.remove_assoc_rule(fkey, &ext_rm);
                                    let restore = assoc::feature(fkey)
                                        .map(|feat| assoc::restore_ext(feat, &ext_rm, &mut prevs));
                                    prefs.previous_defaults = prevs;
                                    let caps = assoc::refresh_capabilities(&prefs.assoc_rules);
                                    super::commit_prefs(cx, &prefs);
                                    this.prefs = prefs;
                                    let mut msg = match restore {
                                        Some(Ok(())) => format!("已移除 .{ext_rm} 并恢复原关联"),
                                        Some(Err(e)) => {
                                            format!("已移除 .{ext_rm}，但恢复原关联失败：{e}")
                                        }
                                        None => format!("已移除 .{ext_rm}"),
                                    };
                                    if let Err(e) = caps {
                                        msg.push_str(&format!("；刷新系统注册失败：{e}"));
                                    }
                                    this.message = Some(msg);
                                    cx.refresh_windows();
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
            }

            let input_entity = self
                .assoc_inputs
                .iter()
                .find(|(k, _)| *k == fkey)
                .map(|(_, e)| e.clone());
            let mut input_area: Vec<AnyElement> = Vec::new();
            if let Some(state) = input_entity {
                let state_for_add = state.clone();
                input_area.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .w(px(140.))
                                .h(px(30.))
                                .px(theme::space_sm())
                                .flex()
                                .items_center()
                                .rounded(theme::radius_xs())
                                .border_1()
                                .border_color(theme::stroke())
                                .bg(theme::panel_bg())
                                .child(
                                    Input::new(&state)
                                        .appearance(false)
                                        .bordered(false)
                                        .w_full()
                                        .text_size(theme::text_meta()),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("assoc-add-{fkey}")))
                                .h(px(28.))
                                .px(px(10.))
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
                                .child(crate::i18n::t("添加"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    let raw = state_for_add.read(cx).value().to_string();
                                    let mut prefs = cx.global::<Prefs>().clone();
                                    match prefs.add_assoc_rule(&raw, fkey) {
                                        Err(e) => {
                                            this.message = Some(e);
                                        }
                                        Ok(ext) => {
                                            let mut prevs = prefs.previous_defaults.clone();
                                            let res = assoc::feature(fkey).map(|feat| {
                                                assoc::associate_ext(feat, &ext, &mut prevs)
                                            });
                                            prefs.previous_defaults = prevs;
                                            let caps =
                                                assoc::refresh_capabilities(&prefs.assoc_rules);
                                            super::commit_prefs(cx, &prefs);
                                            this.prefs = prefs;
                                            state_for_add.update(cx, |s, cx| {
                                                s.set_value("", window, cx)
                                            });
                                            let mut msg = match res {
                                                Some(Ok(true)) => {
                                                    format!("已添加 .{ext} 并设为默认打开方式")
                                                }
                                                Some(Ok(false)) => format!(
                                                    "已添加 .{ext}，但该格式正由 Windows 系统应用（如照片）占用，系统不允许程序静默替换；请打开系统「默认应用」设置选择 omall，或在双击弹窗中勾选「始终使用此应用」"
                                                ),
                                                Some(Err(e)) => {
                                                    format!("已添加 .{ext}，但写入默认关联失败：{e}")
                                                }
                                                None => format!("已添加 .{ext}"),
                                            };
                                            if let Err(e) = caps {
                                                msg.push_str(&format!("；刷新系统注册失败：{e}"));
                                            }
                                            this.message = Some(msg);
                                        }
                                    }
                                    cx.refresh_windows();
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
            }

            let badge_text = if total == 0 {
                "未配置格式".to_string()
            } else {
                format!("已生效 {linked}/{total}")
            };
            let apply_btn = div()
                .id(SharedString::from(format!("assoc-apply-{fkey}")))
                .h(px(26.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(theme::radius_xs())
                .cursor_pointer()
                .flex_shrink_0()
                .border_1()
                .border_color(theme::stroke())
                .bg(theme::panel_bg())
                .text_size(theme::text_meta())
                .font_weight(FontWeight::MEDIUM)
                .text_color(if total > 0 {
                    theme::ink()
                } else {
                    theme::ink2()
                })
                .hover(|s| s.bg(theme::card()))
                .child(crate::i18n::t("全部设为默认"))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let Some(feat) = assoc::feature(fkey) else {
                        return;
                    };
                    let mut prefs = cx.global::<Prefs>().clone();
                    let exts_now = prefs.rules_for(fkey);
                    if exts_now.is_empty() {
                        this.message = Some(format!("「{}」尚未配置任何扩展名", feat.title));
                        cx.notify();
                        return;
                    }
                    let mut prevs = prefs.previous_defaults.clone();
                    let res = assoc::associate_exts(feat, &exts_now, &mut prevs);
                    prefs.previous_defaults = prevs;
                    let caps = assoc::refresh_capabilities(&prefs.assoc_rules);
                    super::commit_prefs(cx, &prefs);
                    this.prefs = prefs;
                    let mut msg = match res {
                        Ok((n, 0)) => {
                            format!("已把「{}」的 {n} 个格式设为默认打开方式", feat.title)
                        }
                        Ok((n, w)) => {
                            let ok = n.saturating_sub(w);
                            assoc::open_default_apps_settings();
                            format!(
                                "已把 {ok} 个格式设为默认；另有 {w} 个格式正由系统应用（如照片）占用，Windows 不允许程序静默替换。已打开系统「默认应用」设置，请选择 omall 并设为默认（Windows 10：底部「按应用设置默认值」→ omall；Windows 11：在 omall 页面点击「设置默认值」）"
                            )
                        }
                        Err(e) => format!("设置默认失败：{e}"),
                    };
                    if let Err(e) = caps {
                        msg.push_str(&format!("；刷新系统注册失败：{e}"));
                    }
                    this.message = Some(msg);
                    cx.refresh_windows();
                    cx.notify();
                }));

            cards.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .p(px(14.))
                    .rounded(theme::radius_md())
                    .bg(theme::panel_bg())
                    .border_1()
                    .border_color(theme::stroke())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::space_sm())
                            .child(
                                div()
                                    .text_size(theme::text_label())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::ink())
                                    .child(crate::i18n::t(f.title)),
                            )
                            .child(
                                div()
                                    .h(px(21.))
                                    .px(px(7.))
                                    .flex()
                                    .items_center()
                                    .rounded(theme::radius_xs())
                                    .border_1()
                                    .border_color(if linked > 0 {
                                        theme::accent().opacity(0.28)
                                    } else {
                                        theme::stroke()
                                    })
                                    .bg(if linked > 0 {
                                        theme::accent().opacity(0.06)
                                    } else {
                                        theme::card()
                                    })
                                    .text_size(theme::text_micro())
                                    .text_color(if linked > 0 {
                                        theme::accent()
                                    } else {
                                        theme::ink2()
                                    })
                                    .child(badge_text),
                            )
                            .child(div().flex_1())
                            .child(apply_btn),
                    )
                    .child(div().flex().flex_wrap().gap(px(6.)).children(chips))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(theme::space_sm())
                            .flex_wrap()
                            .children(input_area)
                            .child(
                                div()
                                    .text_size(theme::text_meta())
                                    .text_color(theme::ink2())
                                    .child(crate::i18n::t("输入扩展名（如 webp），添加后立即设为默认；点击 × 移除并恢复原关联")),
                            ),
                    )
                    .into_any_element(),
            );
        }

        let folder_status = crate::folder_handler::status();
        let folder_enabled = folder_status.enabled;
        let win_e_enabled = folder_status.win_e;
        let folder_toggle = Self::general_action(
            "folder-handler-toggle",
            if folder_enabled {
                "关闭接管并还原资源管理器"
            } else {
                "用 omall 打开文件夹"
            },
            !folder_enabled,
        )
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            let current = crate::folder_handler::status();
            let result = if current.enabled {
                crate::folder_handler::restore()
            } else {
                crate::folder_handler::apply(false)
            };
            this.message = Some(match result {
                Ok(()) if current.enabled => {
                    "已关闭文件夹接管并恢复开启前的注册表设置".into()
                }
                Ok(()) => "已启用文件夹接管：从其他程序、浏览器「在文件夹中显示」等打开的文件夹将由 omall 接管".into(),
                Err(e) => format!("文件夹接管失败：{e}"),
            });
            cx.refresh_windows();
            cx.notify();
        }));
        let win_e_toggle = Self::general_action(
            "folder-handler-win-e",
            if win_e_enabled {
                "Win+E 恢复打开资源管理器"
            } else {
                "Win+E 也打开 omall"
            },
            win_e_enabled,
        )
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            let current = crate::folder_handler::status();
            let result = if !current.enabled || !current.win_e {
                crate::folder_handler::apply(true).map(|_| {
                    if current.enabled {
                        "已启用 Win+E 接管（任务栏资源管理器图标请取消固定后改固定 omall）"
                    } else {
                        "已启用文件夹接管与 Win+E 接管（任务栏资源管理器图标请取消固定后改固定 omall）"
                    }
                })
            } else {
                crate::folder_handler::apply(false)
                    .map(|_| "Win+E 已恢复为打开资源管理器；文件夹接管保持开启")
            };
            this.message = Some(match result {
                Ok(msg) => msg.into(),
                Err(e) => format!("Win+E 接管失败：{e}"),
            });
            cx.refresh_windows();
            cx.notify();
        }));
        let folder_card = Self::settings_card(
            "接管系统文件管理",
            "参考 Arke 的当前用户文件夹接管：写入 HKCU\\Software\\Classes 的 Folder 动词，开启前备份原值，关闭时精确还原；不写 HKLM、不需要管理员权限。",
            vec![
                Self::setting_row_with_hint(
                    "用 omall 打开文件夹",
                    Some("接管 open / explore / opennewwindow；浏览器「在文件夹中显示」等标准文件夹调用会交由 omall。"),
                    vec![
                        div()
                            .text_size(theme::text_meta())
                            .text_color(if folder_enabled { theme::accent() } else { theme::ink2() })
                            .child(if folder_enabled { "已接管" } else { "未接管" })
                            .into_any_element(),
                        folder_toggle.into_any_element(),
                    ],
                ),
                Self::setting_row_with_hint(
                    "Win+E 也打开 omall",
                    Some("默认保持 Windows 资源管理器；部分新版 Windows 的任务栏资源管理器图标需自行取消固定并改固定 omall。"),
                    vec![win_e_toggle.into_any_element()],
                ),
                div()
                    .text_size(theme::text_meta())
                    .line_height(relative(1.65))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("控制面板、回收站等虚拟位置会自动转交资源管理器；需要管理员权限的程序（如任务管理器「打开文件位置」）仍可能由资源管理器处理。命令行 omall.exe --restore-explorer 可随时还原接管。"))
                    .into_any_element(),
            ],
        );
        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::page_header(
                "文件关联",
                "为每个功能自定义关联的扩展名；同一扩展名只能属于一个功能，冲突会被拒绝。",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .flex_wrap()
                    .child(
                        Self::general_action(
                            "assoc-open-system",
                            "打开系统「默认应用」设置",
                            false,
                        )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let caps = assoc::refresh_capabilities(&this.prefs.assoc_rules);
                                assoc::open_default_apps_settings();
                                let mut msg = "已打开系统「默认应用」设置：Windows 10 在底部「按应用设置默认值」选择 omall；Windows 11 在 omall 页面点击「设置默认值」".to_string();
                                if let Err(e) = caps {
                                    msg.push_str(&format!("；刷新系统注册失败：{e}"));
                                }
                                this.message = Some(msg);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(theme::text_meta())
                            .text_color(theme::ink2())
                            .child(crate::i18n::t("系统照片等受保护的默认应用需由你在系统设置中确认，程序无法静默替换")),
                    ),
            );
        page = page.child(folder_card);
        if let Some(msg) = &self.message {
            let is_err = msg.contains("失败")
                || msg.contains("冲突")
                || msg.contains("拒绝")
                || msg.contains("长度")
                || msg.contains("只能包含");
            let color = if is_err {
                theme::danger()
            } else {
                theme::accent()
            };
            page = page.child(
                div()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(theme::radius_sm())
                    .bg(color.opacity(0.12))
                    .text_size(theme::text_ui())
                    .text_color(color)
                    .child(msg.clone()),
            );
        }
        page = page
            .children(cards)
            .child(
                div()
                    .text_size(theme::text_meta())
                    .line_height(relative(1.7))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("关联写入当前用户注册表（HKCU\\Software\\Classes + Windows 默认应用能力注册 + 通知资源管理器刷新）；未被系统应用占用的格式会直接生效，系统照片等受保护的默认应用需在系统「默认应用」中确认，或在双击弹窗中选择 omall 并勾选「始终使用此应用」。")),
            );
        page.into_any_element()
    }
}
