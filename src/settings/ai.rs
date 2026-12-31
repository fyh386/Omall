use super::*;

impl SettingsView {
    pub(super) fn render_ai(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let format = self.prefs.ai.format;
        let mut format_controls: Vec<AnyElement> = Vec::new();
        for fmt in [
            crate::prefs::AiFormat::OpenAi,
            crate::prefs::AiFormat::Anthropic,
            crate::prefs::AiFormat::Gemini,
        ] {
            format_controls.push(
                Self::seg_btn(
                    format!("ai-format-{}", fmt.label()),
                    fmt.label(),
                    format == fmt,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    let old = this.prefs.ai.format;
                    let cur_base = this.ai_inputs.base.read(cx).value().trim().to_string();
                    let cur_model = this.ai_inputs.model.read(cx).value().trim().to_string();
                    let base = if cur_base.is_empty() || cur_base == old.default_base_url() {
                        fmt.default_base_url().to_string()
                    } else {
                        cur_base
                    };
                    let model = if cur_model.is_empty() || cur_model == old.default_model() {
                        fmt.default_model().to_string()
                    } else {
                        cur_model
                    };
                    this.ai_inputs
                        .base
                        .update(cx, |state, cx| state.set_value(&base, window, cx));
                    this.ai_inputs
                        .model
                        .update(cx, |state, cx| state.set_value(&model, window, cx));
                    this.apply_prefs_change(cx, |p| {
                        p.ai.format = fmt;
                        p.ai.base_url = base.clone();
                        p.ai.model = model.clone();
                    });
                    this.message = Some(format!("已切换到 {}", fmt.label()));
                }))
                .into_any_element(),
            );
        }

        let input_row = |label: &'static str, state: &Entity<InputState>, hint: &'static str| {
            let input = div()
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
                    Input::new(state)
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .text_size(theme::text_meta()),
                );
            Self::setting_row_with_hint(label, Some(hint), vec![input.into_any_element()])
        };

        let test_label = if self.ai_testing {
            "测试中…"
        } else {
            "测试连接"
        };
        let test_btn = Self::general_action("ai-test", test_label, false)
            .when(self.ai_testing, |d| d.opacity(0.6))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                if this.ai_testing {
                    return;
                }
                let base = this.ai_inputs.base.read(cx).value().trim().to_string();
                let model = this.ai_inputs.model.read(cx).value().trim().to_string();
                let key = this.ai_inputs.key.read(cx).value().trim().to_string();
                let format = cx.global::<Prefs>().ai.format;
                let config = crate::ai::AiConfig {
                    format,
                    base_url: base,
                    model,
                    api_key: key,
                };
                this.ai_testing = true;
                this.ai_test_result = None;
                this.message = None;
                let (tx, rx) = std::sync::mpsc::channel();
                let _ = std::thread::Builder::new()
                    .name("omall-ai-test".into())
                    .spawn(move || {
                        let _ = tx.send(crate::ai::test_connection(config));
                    });
                let weak = cx.entity().downgrade();
                cx.spawn(async move |_this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(150))
                            .await;
                        match rx.try_recv() {
                            Ok(result) => {
                                let _ = weak.update(cx, |view: &mut SettingsView, cx| {
                                    view.ai_testing = false;
                                    match result {
                                        Ok(msg) => {
                                            view.message = Some(format!("连接测试：{msg}"));
                                            view.ai_test_result = Some(Ok(msg));
                                        }
                                        Err(err) => {
                                            view.message = Some(format!("连接测试失败：{err}"));
                                            view.ai_test_result = Some(Err(err));
                                        }
                                    }
                                    cx.notify();
                                });
                                break;
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => continue,
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                let _ = weak.update(cx, |view: &mut SettingsView, cx| {
                                    view.ai_testing = false;
                                    view.message = Some("连接测试线程意外退出".into());
                                    cx.notify();
                                });
                                break;
                            }
                        }
                    }
                })
                .detach();
                cx.notify();
            }));

        let save = Self::general_action("ai-save", "保存配置", true).on_click(cx.listener(
            |this, _: &ClickEvent, _window, cx| {
                let base = this.ai_inputs.base.read(cx).value().trim().to_string();
                let model = this.ai_inputs.model.read(cx).value().trim().to_string();
                let key = this.ai_inputs.key.read(cx).value().trim().to_string();
                let mut prefs = cx.global::<Prefs>().clone();
                prefs.ai.base_url = base;
                prefs.ai.model = model;
                super::commit_prefs(cx, &prefs);
                this.prefs = prefs;
                match crate::ai::save_api_key(&key) {
                    Ok(()) => {
                        this.message = Some(if key.is_empty() {
                            "AI 配置已保存（未设置 API Key）".into()
                        } else {
                            "AI 配置已保存，API Key 已用 Windows DPAPI 加密".into()
                        });
                    }
                    Err(e) => this.message = Some(format!("配置已保存，但 Key 保存失败：{e}")),
                }
                cx.refresh_windows();
                cx.notify();
            },
        ));

        let mut children: Vec<AnyElement> = vec![
            Self::setting_row_with_hint(
                "接口格式",
                Some(format.hint()),
                vec![Self::seg_group(format_controls)],
            ),
            input_row(
                "服务地址",
                &self.ai_inputs.base,
                "OpenAI 兼容填到 /v1；Anthropic 填域名；Gemini 填到 /v1beta",
            ),
            input_row(
                "模型",
                &self.ai_inputs.model,
                "例如 gpt-4o-mini / deepseek-chat / claude-3-5-sonnet-latest / gemini-2.0-flash",
            ),
            input_row(
                "API Key",
                &self.ai_inputs.key,
                "仅保存在本机，使用 Windows DPAPI 加密；本地 Ollama 可留空",
            ),
            Self::setting_row_with_hint(
                "连接测试",
                None,
                vec![test_btn.into_any_element(), save.into_any_element()],
            ),
        ];
        if let Some(msg) = &self.message {
            children.push(
                div()
                    .pt(theme::space_xs())
                    .text_size(theme::text_meta())
                    .line_height(relative(1.55))
                    .text_color(theme::accent())
                    .child(msg.clone())
                    .into_any_element(),
            );
        }
        let card = Self::settings_card(
            "服务配置",
            "配置服务地址、模型与 API Key；支持 OpenAI 兼容、Anthropic 与 Gemini 三种主流格式。",
            children,
        );
        let tool_cfg = crate::ai_tools::load_config();
        let max_rounds = tool_cfg.max_rounds.clamp(1, 32);
        let rounds_row = Self::setting_row_with_hint(
            "工具调用轮次上限",
            Some("单条消息内最多自动执行多少轮工具调用（1–32，默认 8）；达到上限后停止继续调用工具，由模型基于已有结果作答。"),
            vec![
                Self::general_action("ai-rounds-dec", "−", false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let cur = crate::ai_tools::load_config().max_rounds.clamp(1, 32);
                        let next = cur.saturating_sub(1).max(1);
                        crate::ai_tools::set_max_rounds(next);
                        this.message = Some(format!("工具调用轮次上限已设为 {next} 轮"));
                        cx.notify();
                    }))
                    .into_any_element(),
                div()
                    .min_w(px(30.))
                    .flex()
                    .justify_center()
                    .text_size(theme::text_label())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::ink())
                    .child(format!("{max_rounds}"))
                    .into_any_element(),
                Self::general_action("ai-rounds-inc", "+", false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let cur = crate::ai_tools::load_config().max_rounds.clamp(1, 32);
                        let next = (cur + 1).min(32);
                        crate::ai_tools::set_max_rounds(next);
                        this.message = Some(format!("工具调用轮次上限已设为 {next} 轮"));
                        cx.notify();
                    }))
                    .into_any_element(),
            ],
        );
        let read_all_on = tool_cfg.auto_allow_readonly;
        let read_all_row = Self::setting_row_with_hint(
            "只读工具自动允许",
            Some("开启后只读工具（列目录、搜索文件、读取文本等）不再逐条弹授权弹窗；写入、外部与破坏性操作仍需逐次确认。"),
            vec![Self::toggle_switch("ai-auto-allow-readonly".into(), read_all_on)
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let next = !crate::ai_tools::load_config().auto_allow_readonly;
                    crate::ai_tools::set_auto_allow_readonly(next);
                    this.message = Some(if next {
                        "已开启：只读工具不再逐条确认".into()
                    } else {
                        "已关闭：每次使用只读工具都会询问".into()
                    });
                    cx.notify();
                }))
                .into_any_element()],
        );
        let tools_card = Self::settings_card(
            "工具与授权",
            "控制 AI 单条消息内可自动执行的工具轮次，以及只读工具是否免逐条授权；写入、外部与破坏性操作不受只读自动允许影响。",
            vec![rounds_row, read_all_row],
        );
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::page_header(
                "AI 对话",
                "配置服务地址、模型与 API Key；支持 OpenAI 兼容、Anthropic 与 Gemini 三种主流格式。",
            ))
            .child(card)
            .child(tools_card)
            .child(Self::settings_card(
                "隐私与说明",
                "对话仅保存在当前会话内，不落盘；API Key 不会写入 settings.json，单独使用 Windows DPAPI 加密保存在 %APPDATA%\\omall\\ai_key.dat。",
                vec![],
            ))
            .into_any_element()
    }
}
