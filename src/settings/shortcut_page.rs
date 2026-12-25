use super::*;

impl SettingsView {
    fn hotkey_field(
        &mut self,
        cx: &mut Context<Self>,
        target: ShortcutCaptureTarget,
        current: &str,
    ) -> AnyElement {
        let capturing = self.shortcut_capture == Some(target);
        let mut children: Vec<AnyElement> = Vec::new();
        if capturing {
            children.push(
                div()
                    .px(px(6.))
                    .text_size(theme::text_meta())
                    .text_color(theme::accent())
                    .child(crate::i18n::t("请按下组合键（Esc 取消）"))
                    .into_any_element(),
            );
        } else {
            let display = crate::hotkey::display_shortcut(current);
            for (i, part) in display.split('+').enumerate() {
                if i > 0 {
                    children.push(
                        div()
                            .text_size(theme::text_micro())
                            .text_color(theme::ink2().opacity(0.55))
                            .child("+")
                            .into_any_element(),
                    );
                }
                children.push(
                    div()
                        .h(px(22.))
                        .min_w(px(22.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(theme::stroke())
                        .bg(theme::card())
                        .font_family(theme::FONT_MONO)
                        .text_size(theme::text_caption())
                        .text_color(theme::ink())
                        .child(part.trim().to_string())
                        .into_any_element(),
                );
            }
        }
        div()
            .id(SharedString::from(format!(
                "shortcut-field-{}",
                target.key()
            )))
            .h(px(34.))
            .min_w(px(186.))
            .px(px(6.))
            .flex()
            .items_center()
            .justify_center()
            .gap(theme::space_xs())
            .rounded(theme::radius_sm())
            .cursor_pointer()
            .border_1()
            .border_color(if capturing {
                theme::accent()
            } else {
                theme::stroke()
            })
            .bg(if capturing {
                theme::accent().opacity(0.06)
            } else {
                theme::panel_bg()
            })
            .hover(|s| s.border_color(theme::accent()))
            .children(children)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.shortcut_capture = if this.shortcut_capture == Some(target) {
                    None
                } else {
                    Some(target)
                };
                this.shortcut_focus.focus(window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    fn hotkey_row(&mut self, cx: &mut Context<Self>, target: ShortcutCaptureTarget) -> AnyElement {
        let (label, current, default_value, reset_id) = match target {
            ShortcutCaptureTarget::Screenshot => (
                "截图快捷键",
                self.prefs.shortcuts.screenshot_hotkey.clone(),
                crate::prefs::ShortcutPrefs::default().screenshot_hotkey,
                "shortcut-reset-screenshot",
            ),
            ShortcutCaptureTarget::Recording => (
                "录屏快捷键",
                self.prefs.shortcuts.recording_hotkey.clone(),
                crate::prefs::ShortcutPrefs::default().recording_hotkey,
                "shortcut-reset-recording",
            ),
        };
        let field = self.hotkey_field(cx, target, &current);
        let reset = Self::general_action(reset_id, "恢复默认", false).on_click(cx.listener(
            move |this, _: &ClickEvent, _window, cx| {
                let value = default_value.clone();
                this.apply_prefs_change(cx, move |p| match target {
                    ShortcutCaptureTarget::Screenshot => {
                        p.shortcuts.screenshot_hotkey = value.clone()
                    }
                    ShortcutCaptureTarget::Recording => {
                        p.shortcuts.recording_hotkey = value.clone()
                    }
                });
                this.shortcut_capture = None;
                this.message = Some(crate::i18n::t("已恢复默认快捷键").to_string());
                cx.notify();
            },
        ));
        Self::setting_row(label, vec![field, reset.into_any_element()])
    }

    pub(super) fn render_shortcuts(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let prefs = self.prefs.clone();
        let shot_row = self.hotkey_row(cx, ShortcutCaptureTarget::Screenshot);
        let rec_row = self.hotkey_row(cx, ShortcutCaptureTarget::Recording);
        let hotkey_card = Self::settings_card(
            "全局快捷键",
            "截图与录屏使用系统级全局快捷键，在任意窗口下均可触发；点击按键框后按下新的组合键即可修改，修改后立即生效。",
            vec![
                Self::setting_row_with_hint(
                    "启用截图快捷键",
                    Some("框选区域后进入标注，回车保存 PNG 并复制到剪贴板。"),
                    vec![
                        Self::toggle_switch(
                            SharedString::from("shortcut-shot-enabled"),
                            prefs.shortcuts.screenshot_enabled,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.apply_prefs_change(cx, |p| {
                                p.shortcuts.screenshot_enabled = !p.shortcuts.screenshot_enabled
                            });
                        }))
                        .into_any_element(),
                    ],
                ),
                shot_row,
                Self::setting_row_with_hint(
                    "启用录屏快捷键",
                    Some("框选区域开始录制 H.264 + MP4，并在选区旁显示计时浮条。"),
                    vec![
                        Self::toggle_switch(
                            SharedString::from("shortcut-rec-enabled"),
                            prefs.shortcuts.recording_enabled,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.apply_prefs_change(cx, |p| {
                                p.shortcuts.recording_enabled = !p.shortcuts.recording_enabled
                            });
                        }))
                        .into_any_element(),
                    ],
                ),
                rec_row,
                Self::setting_row_with_hint(
                    "注册状态",
                    Some("显示实际生效的全局快捷键；被占用时自动使用备选组合。"),
                    vec![
                        div()
                            .text_size(theme::text_meta())
                            .text_color(theme::ink2())
                            .child(crate::hotkey::status())
                            .into_any_element(),
                    ],
                ),
            ],
        );

        let dir_state = self.shortcut_save_dir.clone();
        let effective_dir = prefs.shortcuts.save_dir_path();
        let save_btn = Self::general_action("shortcut-dir-save", "保存目录", true).on_click(
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                let raw = this.shortcut_save_dir.read(cx).value().trim().to_string();
                let stored = if raw.is_empty() { None } else { Some(raw) };
                this.apply_prefs_change(cx, move |p| p.shortcuts.save_dir = stored);
                this.message = Some(crate::i18n::t("保存目录已更新").to_string());
                cx.notify();
            }),
        );
        let open_btn = Self::general_action("shortcut-dir-open", "打开目录", false).on_click(
            cx.listener(|_this, _: &ClickEvent, _window, cx| {
                let dir = cx.global::<Prefs>().shortcuts.save_dir_path();
                let _ = std::fs::create_dir_all(&dir);
                let _ = crate::files::shell_execute_async("open", dir.as_os_str());
            }),
        );
        let dir_input = div()
            .w(px(360.))
            .h(px(32.))
            .px(px(9.))
            .flex()
            .items_center()
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(theme::stroke())
            .bg(theme::panel_bg())
            .child(
                Input::new(&dir_state)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .text_size(theme::text_meta()),
            );
        let save_card = Self::settings_card(
            "保存与录制",
            "截图与录屏文件保存到指定目录；留空时使用用户图片目录下的 omall 文件夹。",
            vec![
                Self::setting_row_with_hint(
                    "保存目录",
                    Some("留空时使用 图片\\omall 目录；修改后对后续截图与录制生效。"),
                    vec![
                        dir_input.into_any_element(),
                        save_btn.into_any_element(),
                        open_btn.into_any_element(),
                    ],
                ),
                Self::setting_row_with_hint(
                    "当前目录",
                    None,
                    vec![
                        div()
                            .min_w_0()
                            .text_size(theme::text_caption())
                            .text_color(theme::ink2())
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(effective_dir.display().to_string())
                            .into_any_element(),
                    ],
                ),
                Self::choice_row(
                    cx,
                    "录制帧率",
                    "shortcut-fps",
                    prefs.shortcuts.record_fps(),
                    &[
                        (15u32, "15 fps"),
                        (24, "24 fps"),
                        (30, "30 fps"),
                        (60, "60 fps"),
                    ],
                    |p, v| p.shortcuts.record_fps = v,
                ),
                Self::choice_row(
                    cx,
                    "录制码率",
                    "shortcut-bitrate",
                    prefs.shortcuts.record_bitrate_kbps(),
                    &[
                        (2000u32, "2 Mbps"),
                        (4000, "4 Mbps"),
                        (8000, "8 Mbps"),
                        (16000, "16 Mbps"),
                    ],
                    |p, v| p.shortcuts.record_bitrate_kbps = v,
                ),
                Self::setting_row_with_hint(
                    "输出格式",
                    Some(
                        "系统 Media Foundation 编码，不依赖外部 FFmpeg；再次按下录屏快捷键停止并保存。",
                    ),
                    vec![
                        div()
                            .h(px(21.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_xs())
                            .border_1()
                            .border_color(theme::stroke())
                            .bg(theme::card())
                            .font_family(theme::FONT_MONO)
                            .text_size(theme::text_micro())
                            .text_color(theme::ink2())
                            .child("H.264 · MP4")
                            .into_any_element(),
                    ],
                ),
            ],
        );

        let tips = Self::settings_card(
            "使用说明",
            "截图：拖动框选区域后进入标注，支持矩形、箭头、文字、打码与涂黑（直接改写像素，原始细节不保留）；回车或“完成”保存 PNG 并复制到剪贴板，Esc 取消，Ctrl+Z 撤销。录屏：拖动框选区域后开始录制并显示录制计时浮条，可点浮条“停止”或再次按下录屏快捷键停止。",
            vec![],
        );

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(hotkey_card)
            .child(save_card)
            .child(tips)
            .into_any_element()
    }
}
