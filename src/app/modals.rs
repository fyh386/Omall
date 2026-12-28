use super::*;

impl Omall {
    pub(super) fn render_close_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let box_el: AnyElement = if self.close_remember {
            div()
                .w(px(16.))
                .h(px(16.))
                .rounded(px(4.))
                .bg(theme::accent())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(theme::text_micro())
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme::hex(0xffffff))
                        .child("✓"),
                )
                .into_any_element()
        } else {
            div()
                .w(px(16.))
                .h(px(16.))
                .rounded(px(4.))
                .border_1()
                .border_color(theme::stroke_strong())
                .into_any_element()
        };
        let checkbox = div()
            .id("close-remember-toggle")
            .flex()
            .items_center()
            .gap(theme::space_sm())
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.close_remember = !this.close_remember;
                cx.notify();
            }))
            .child(box_el)
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("下次不再提醒")),
            );

        let min_btn = div()
            .id("close-minimize-tray")
            .flex_1()
            .flex()
            .flex_col()
            .gap(theme::space_xs())
            .p(theme::space_md())
            .rounded(theme::radius_md())
            .bg(theme::accent().opacity(0.12))
            .border_1()
            .border_color(theme::accent().opacity(0.35))
            .cursor_pointer()
            .hover(|s| s.bg(theme::accent().opacity(0.2)))
            .child(
                div()
                    .text_size(theme::text_label())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::accent())
                    .child(crate::i18n::t("最小化到任务栏")),
            )
            .child(
                div()
                    .text_size(theme::text_caption())
                    .line_height(relative(1.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("隐藏到任务栏通知区域，点击托盘图标可恢复")),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.close_prompt_choose(CloseAction::MinimizeToTray, window, cx);
            }));
        let exit_btn = div()
            .id("close-exit-direct")
            .flex_1()
            .flex()
            .flex_col()
            .gap(theme::space_xs())
            .p(theme::space_md())
            .rounded(theme::radius_md())
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .cursor_pointer()
            .hover(|s| s.bg(theme::hover_strong()))
            .child(
                div()
                    .text_size(theme::text_label())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::ink())
                    .child(crate::i18n::t("直接退出")),
            )
            .child(
                div()
                    .text_size(theme::text_caption())
                    .line_height(relative(1.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("关闭窗口并结束 omall 进程")),
            )
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.close_prompt_choose(CloseAction::Exit, window, cx);
            }));
        let cancel_btn = div()
            .id("close-prompt-cancel")
            .h(px(28.))
            .px(theme::space_md())
            .flex()
            .items_center()
            .rounded(theme::radius_sm())
            .cursor_pointer()
            .text_size(theme::text_meta())
            .text_color(theme::ink2())
            .bg(theme::hover_strong())
            .hover(|s| s.bg(theme::stroke()))
            .child(crate::i18n::t("取消"))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.cancel_close_prompt(cx);
            }));

        let card = div()
            .id("close-modal-card")
            .w(px(460.))
            .p(px(18.))
            .rounded(theme::radius_lg())
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::stroke_strong())
            .flex()
            .flex_col()
            .gap(theme::space_md())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::ink())
                    .child(crate::i18n::t("关闭 omall")),
            )
            .child(
                div()
                    .text_size(theme::text_meta())
                    .line_height(relative(1.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t(
                        "点击关闭按钮时希望如何处理？可在 设置 → 功能开关 → 窗口行为 中修改。",
                    )),
            )
            .child(div().flex().gap(px(10.)).child(min_btn).child(exit_btn))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .child(checkbox)
                    .child(div().flex_1())
                    .child(cancel_btn),
            );
        div()
            .id("close-modal-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::hex(0x000000).opacity(0.35))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(card)
            .into_any_element()
    }

    pub(super) fn render_password_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(prompt) = &self.password_prompt else {
            return div().into_any_element();
        };
        let input_el = Input::new(&prompt.input)
            .appearance(false)
            .bordered(true)
            .w_full()
            .h(px(32.))
            .px(px(9.))
            .text_size(theme::text_ui());
        let mut card = div()
            .id("password-modal-card")
            .w(px(380.))
            .p(px(18.))
            .rounded(theme::radius_lg())
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::stroke_strong())
            .flex()
            .flex_col()
            .gap(px(10.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::ink())
                    .child(crate::i18n::s(&prompt.title)),
            )
            .child(
                div()
                    .text_size(theme::text_meta())
                    .line_height(relative(1.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::s(&prompt.hint)),
            )
            .child(input_el);
        if let Some(err) = &prompt.error {
            card = card.child(
                div()
                    .text_size(theme::text_caption())
                    .text_color(theme::danger())
                    .child(err.clone()),
            );
        }
        card = card.child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(theme::space_sm())
                .child(
                    div()
                        .id("password-cancel")
                        .h(px(28.))
                        .px(theme::space_md())
                        .flex()
                        .items_center()
                        .rounded(theme::radius_sm())
                        .cursor_pointer()
                        .text_size(theme::text_meta())
                        .text_color(theme::ink2())
                        .bg(theme::hover_strong())
                        .hover(|s| s.bg(theme::stroke()))
                        .child(crate::i18n::t("取消"))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.cancel_password_prompt(cx);
                        })),
                )
                .child(
                    div()
                        .id("password-confirm")
                        .h(px(28.))
                        .px(theme::space_md())
                        .flex()
                        .items_center()
                        .rounded(theme::radius_sm())
                        .cursor_pointer()
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::accent())
                        .bg(theme::accent().opacity(0.14))
                        .hover(|s| s.bg(theme::accent().opacity(0.22)))
                        .child(crate::i18n::t(prompt.confirm_label))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.confirm_password_prompt(window, cx);
                        })),
                ),
        );
        div()
            .id("password-modal-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::hex(0x000000).opacity(0.35))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(card)
            .into_any_element()
    }

    pub(super) fn render_more_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let tile = |id: &'static str,
                    icon: Icon,
                    color: Hsla,
                    label: &'static str,
                    target: &'static str,
                    cx: &mut Context<Self>| {
            let target = target.to_string();
            div()
                .id(id)
                .w_full()
                .h(px(118.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .rounded(theme::radius_xl())
                .cursor_pointer()
                .hover(|s| s.bg(theme::hover_strong()))
                .child(
                    div()
                        .w(px(62.))
                        .h(px(62.))
                        .rounded(theme::radius_xl())
                        .bg(color.opacity(0.13))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(icon, 31., color)),
                )
                .child(
                    div()
                        .text_size(theme::text_body())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink())
                        .child(crate::i18n::t(label)),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.more_menu_open = false;
                    match target.as_str() {
                        "notes" => this.show_notes_tab(window, cx),
                        "ai" => this.show_ai_tab(window, cx),
                        "clean" => this.show_clean_tab(window, cx),
                        "monitor" => this.show_monitor_tab(window, cx),
                        "download" => this.show_download_tab(window, cx),
                        "clipboard" => this.show_clipboard_tab(window, cx),
                        "desktop" => this.show_desktop_tab(window, cx),
                        "recommend" => this.show_recommend_tab(window, cx),
                        "browser" => this.open_browser_window(window, cx),
                        "miniapp" => this.open_miniapp_home(window, cx),
                        _ => {}
                    }
                    cx.notify();
                }))
        };

        let card = div()
            .id("more-functions-popup")
            .w(px(840.))
            .h(px(540.))
            .p(px(28.))
            .rounded(px(22.))
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::stroke_strong())
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div().flex().items_center().justify_end().child(
                    div()
                        .id("more-functions-close")
                        .w(px(26.))
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius_sm())
                        .cursor_pointer()
                        .text_size(px(17.))
                        .text_color(theme::ink2())
                        .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                        .child("×")
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.more_menu_open = false;
                            cx.notify();
                        })),
                ),
            )
            .child(
                div().flex_1().min_h_0().flex().items_center().child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(5)
                        .gap(px(14.))
                        .child(tile(
                            "more-download",
                            Icon::Download,
                            theme::hex(0x0ea5e9),
                            "下载",
                            "download",
                            cx,
                        ))
                        .child(tile(
                            "more-browser",
                            Icon::Browser,
                            theme::hex(0x2563eb),
                            "浏览器",
                            "browser",
                            cx,
                        ))
                        .child(tile(
                            "more-miniapp",
                            Icon::Miniapp,
                            theme::hex(0x0891b2),
                            "小程序",
                            "miniapp",
                            cx,
                        ))
                        .child(tile(
                            "more-clipboard",
                            Icon::Clipboard,
                            theme::hex(0x0d9488),
                            "剪贴板",
                            "clipboard",
                            cx,
                        ))
                        .child(tile(
                            "more-desktop",
                            Icon::Desktop,
                            theme::hex(0x6366f1),
                            "桌面整理",
                            "desktop",
                            cx,
                        ))
                        .child(tile(
                            "more-recommend",
                            Icon::Recommend,
                            theme::hex(0xf59e0b),
                            "软件推荐",
                            "recommend",
                            cx,
                        ))
                        .child(tile(
                            "more-notes",
                            Icon::Markdown,
                            theme::accent(),
                            "记事本",
                            "notes",
                            cx,
                        ))
                        .child(tile(
                            "more-ai",
                            Icon::Ai,
                            theme::hex(0x8b5cf6),
                            "AI 对话",
                            "ai",
                            cx,
                        ))
                        .child(tile(
                            "more-clean",
                            Icon::Clean,
                            theme::hex(0x10b981),
                            "系统清理",
                            "clean",
                            cx,
                        ))
                        .child(tile(
                            "more-monitor",
                            Icon::Chip,
                            theme::hex(0x0ea5e9),
                            "系统监控",
                            "monitor",
                            cx,
                        )),
                ),
            )
            .child(
                div()
                    .text_center()
                    .text_size(theme::text_meta())
                    .text_color(theme::ink2().opacity(0.8))
                    .child(crate::i18n::t("后续更多功能将陆续加入")),
            );

        div()
            .id("more-functions-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::hex(0x000000).opacity(0.28))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.more_menu_open = false;
                    cx.notify();
                }),
            )
            .child(card)
            .into_any_element()
    }

    pub(super) fn wrap_password_modal(
        &self,
        mut base: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.password_prompt.is_some() {
            base = div()
                .size_full()
                .relative()
                .child(base)
                .child(self.render_password_modal(cx))
                .into_any_element();
        }
        if self.close_prompt {
            base = div()
                .size_full()
                .relative()
                .child(base)
                .child(self.render_close_modal(cx))
                .into_any_element();
        }
        if self.more_menu_open {
            base = div()
                .size_full()
                .relative()
                .child(base)
                .child(self.render_more_menu(cx))
                .into_any_element();
        }
        if self.download_prompt.is_some() {
            base = div()
                .size_full()
                .relative()
                .child(base)
                .child(self.render_download_prompt_modal(cx))
                .into_any_element();
        }
        base
    }

    /// 模态弹窗打开时拦截底层视图快捷键（含下载确认、密码、关闭确认、更多功能）。
    pub(crate) fn modal_blocks_pane_keys(&self) -> bool {
        self.download_prompt.is_some()
            || self.password_prompt.is_some()
            || self.close_prompt
            || self.more_menu_open
    }
}
