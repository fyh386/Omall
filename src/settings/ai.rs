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
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme::ink2())
                        .child(crate::i18n::t(label)),
                )
                .child(
                    div()
                        .h(px(34.))
                        .flex()
                        .items_center()
                        .child(
                            Input::new(state)
                                .appearance(false)
                                .bordered(true)
                                .w_full()
                                .h(px(34.))
                                .px(px(10.))
                                .text_size(px(12.)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(theme::ink2())
                        .child(crate::i18n::t(hint)),
                )
        };

        let test_btn = div()
            .id("ai-test")
            .h(px(32.))
            .px(px(14.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .cursor_pointer()
            .border_1()
            .border_color(theme::stroke())
            .bg(theme::card())
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::ink())
            .hover(|s| s.bg(theme::hover_strong()))
            .when(self.ai_testing, |d| d.opacity(0.6))
            .child(crate::i18n::t(if self.ai_testing {
                "测试中…"
            } else {
                "测试连接"
            }))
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

        let save = div()
            .id("ai-save")
            .h(px(32.))
            .px(px(14.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .cursor_pointer()
            .bg(theme::accent().opacity(0.16))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::accent())
            .hover(|s| s.bg(theme::accent().opacity(0.24)))
            .child(crate::i18n::t("保存配置"))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                let base = this.ai_inputs.base.read(cx).value().trim().to_string();
                let model = this.ai_inputs.model.read(cx).value().trim().to_string();
                let key = this.ai_inputs.key.read(cx).value().trim().to_string();
                let mut prefs = cx.global::<Prefs>().clone();
                prefs.ai.base_url = base;
                prefs.ai.model = model;
                prefs.save();
                cx.set_global(prefs.clone());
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
            }));

        let mut card = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(16.))
            .rounded(px(10.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .child(Self::setting_row("请求格式", format_controls))
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(relative(1.6))
                    .text_color(theme::ink2())
                    .child(format.hint()),
            )
            .child(input_row(
                "服务地址",
                &self.ai_inputs.base,
                "OpenAI 兼容填到 /v1；Anthropic 填域名；Gemini 填到 /v1beta",
            ))
            .child(input_row(
                "模型",
                &self.ai_inputs.model,
                "例如 gpt-4o-mini / deepseek-chat / claude-3-5-sonnet-latest / gemini-2.0-flash",
            ))
            .child(input_row(
                "API Key",
                &self.ai_inputs.key,
                "仅保存在本机，使用 Windows DPAPI 加密；本地 Ollama 可留空",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(test_btn)
                    .child(save),
            );
        if let Some(msg) = &self.message {
            card = card.child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::accent())
                    .child(msg.clone()),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::page_header(
                "AI 对话",
                "配置服务地址、模型与 API Key；支持 OpenAI 兼容、Anthropic 与 Gemini 三种主流格式。",
            ))
            .child(card)
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(relative(1.7))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("对话入口：标题栏菜单 → AI 对话。API Key 不会写入 settings.json，单独加密保存在 %APPDATA%\\omall\\ai_key.dat。")),
            )
            .into_any_element()
    }
}