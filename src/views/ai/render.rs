use super::*;

pub(super) fn copy_chip(id: String, text: String, label: &'static str) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .h(px(22.))
        .px(px(7.))
        .flex()
        .items_center()
        .gap(theme::space_xs())
        .rounded(theme::radius_xs())
        .cursor_pointer()
        .bg(theme::layer())
        .border_1()
        .border_color(theme::stroke().opacity(0.7))
        .text_size(theme::text_caption())
        .text_color(theme::ink2())
        .hover(|s| s.bg(theme::hover_strong()))
        .child(assets::icon(Icon::Copy, 10., theme::ink2()))
        .child(crate::i18n::t(label))
        .on_click(
            move |_ev: &ClickEvent, _window: &mut Window, _cx: &mut App| {
                let _ = crate::files::set_clipboard_text(&text);
            },
        )
}

pub(super) fn render_tool_file_rows(
    data: &Value,
    idp: &str,
    actions: &AiActionHandler,
    scale: f32,
) -> Vec<AnyElement> {
    let items: Vec<&Value> = data
        .get("entries")
        .or_else(|| data.get("items"))
        .or_else(|| data.get("tasks"))
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .or_else(|| data.as_array().map(|a| a.iter().collect()))
        .unwrap_or_default();
    let mut rows = Vec::new();
    for (idx, item) in items.iter().take(80).enumerate() {
        let path = item
            .get("path")
            .or_else(|| item.get("output_path"))
            .or_else(|| item.get("save_dir"))
            .or_else(|| item.get("original_path"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                FsPath::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path)
            });
        let is_dir = item.get("is_dir").and_then(Value::as_bool).unwrap_or(false);
        let size = item
            .get("size")
            .or_else(|| item.get("total"))
            .and_then(Value::as_u64);
        let extra = item
            .get("status")
            .or_else(|| item.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let handler = actions.clone();
        let path_owned = path.to_string();
        let can_open = !path.is_empty();
        let mut row = div()
            .id(SharedString::from(format!("{idp}-tf-{idx}")))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8. * scale))
            .px(px(8. * scale))
            .py(px(6. * scale))
            .rounded(px(7. * scale))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke().opacity(0.6))
            .when(can_open, |d| {
                d.cursor_pointer().hover(|s| s.bg(theme::hover_strong()))
            });
        if can_open {
            let path_for_click = path_owned.clone();
            row = row.on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                handler(AiPanelAction::OpenLink(path_for_click.clone()), window, cx);
            });
        }
        row = row
            .child(assets::icon(
                icon_for_path(name, is_dir),
                14. * scale,
                if is_dir {
                    theme::accent()
                } else {
                    theme::ink2()
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(theme::TEXT_META * scale))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(name.to_string()),
                    )
                    .when(!path.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(theme::TEXT_MICRO * scale))
                                .text_color(theme::ink2())
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(path.to_string()),
                        )
                    }),
            );
        if let Some(size) = size {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::TEXT_CAPTION * scale))
                    .text_color(theme::ink2())
                    .child(crate::views::format_size(
                        size.min(usize::MAX as u64) as usize
                    )),
            );
        }
        if !extra.is_empty() {
            row = row.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(theme::TEXT_MICRO * scale))
                    .text_color(theme::accent())
                    .child(extra.to_string()),
            );
        }
        if can_open {
            row = row.child(copy_chip(
                format!("{idp}-tfc-{idx}"),
                path_owned,
                "复制路径",
            ));
        }
        rows.push(row.into_any_element());
    }
    if items.len() > 80 {
        rows.push(
            div()
                .text_size(px(theme::TEXT_CAPTION * scale))
                .text_color(theme::ink2())
                .child(format!("…… 其余 {} 项未显示", items.len() - 80))
                .into_any_element(),
        );
    }
    rows
}

pub(super) fn render_tool_card(
    call: &ToolCall,
    result: Option<&ChatMessage>,
    expanded: bool,
    actions: &AiActionHandler,
    idp: &str,
    idx: usize,
    scale: f32,
) -> AnyElement {
    let ink = theme::ink();
    let muted = theme::ink2();
    let accent = theme::accent();
    let line = theme::stroke();
    let surface = theme::card();
    let canvas = theme::window_bg();
    let (summary, ok, err, data) = tool_result_summary(&call.name, result);
    let display_summary: String = summary.chars().take(80).collect();
    let status_color = if result.is_none() {
        accent
    } else if ok {
        theme::success_press()
    } else {
        theme::danger()
    };
    let status_text = if result.is_none() {
        crate::i18n::t("执行中")
    } else if ok {
        crate::i18n::t("成功")
    } else {
        crate::i18n::t("失败")
    };
    let toggle_handler = actions.clone();
    let call_id = call.id.clone();
    let toggle_btn = div()
        .id(SharedString::from(format!("{idp}-tt-{idx}")))
        .h(px(24. * scale))
        .px(px(7. * scale))
        .flex()
        .items_center()
        .gap(px(4. * scale))
        .rounded(px(5. * scale))
        .cursor_pointer()
        .text_size(px(theme::TEXT_CAPTION * scale))
        .text_color(muted)
        .hover(|s| s.bg(theme::hover_strong()))
        .child(assets::icon(
            if expanded {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            },
            10.,
            muted,
        ))
        .child(crate::i18n::t(if expanded { "收起" } else { "展开" }))
        .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
            toggle_handler(AiPanelAction::ToggleTool(call_id.clone()), window, cx);
        });

    let args_text: String = call.arguments.chars().take(180).collect();
    let mut card = div()
        .w_full()
        .rounded(px(9. * scale))
        .border_1()
        .border_color(line.opacity(0.75))
        .bg(surface)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6. * scale))
                .px(px(9. * scale))
                .py(px(6. * scale))
                .bg(theme::panel_bg())
                .child(assets::icon(Icon::Chip, 12., muted))
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(theme::TEXT_META * scale))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child(call.name.clone()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .px(px(5. * scale))
                        .h(px(17. * scale))
                        .flex()
                        .items_center()
                        .rounded(px(4. * scale))
                        .bg(status_color.opacity(0.12))
                        .text_size(theme::text_micro())
                        .text_color(status_color)
                        .child(status_text),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(theme::TEXT_CAPTION * scale))
                        .text_color(muted)
                        .child(if display_summary.is_empty() {
                            args_text.clone()
                        } else {
                            format!("{display_summary} · {args_text}")
                        }),
                )
                .child(toggle_btn),
        );
    if expanded {
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6. * scale))
            .p(px(8. * scale))
            .bg(canvas);
        if let Some(err) = &err {
            body = body.child(
                div()
                    .text_size(px(theme::TEXT_META * scale))
                    .text_color(theme::danger())
                    .child(err.clone()),
            );
        }
        if let Some(data) = &data {
            let rows = if matches!(call.name.as_str(), "archive.diff" | "archive.hash") {
                Vec::new()
            } else {
                render_tool_file_rows(data, idp, actions, scale)
            };
            if !rows.is_empty() {
                body = body.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(4. * scale))
                        .children(rows),
                );
            } else if let Some(hits) = data.get("hits").and_then(Value::as_array) {
                for (hi, hit) in hits.iter().take(80).enumerate() {
                    let name = hit.get("name").and_then(Value::as_str).unwrap_or_default();
                    let line_no = hit
                        .get("line")
                        .and_then(Value::as_u64)
                        .map(|n| format!(":{n}"))
                        .unwrap_or_default();
                    let text = hit.get("text").and_then(Value::as_str).unwrap_or_default();
                    body = body.child(
                        div()
                            .id(SharedString::from(format!("{idp}-hit-{hi}")))
                            .w_full()
                            .flex()
                            .items_start()
                            .gap(px(6. * scale))
                            .px(px(7. * scale))
                            .py(px(5. * scale))
                            .rounded(px(6. * scale))
                            .bg(surface)
                            .border_1()
                            .border_color(theme::stroke().opacity(0.6))
                            .text_size(px(theme::TEXT_META * scale))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(theme::FONT_MONO)
                                    .text_color(accent)
                                    .child(format!("{name}{line_no}")),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(ink)
                                    .child(text.to_string()),
                            ),
                    );
                }
                if hits.len() > 80 {
                    body = body.child(
                        div()
                            .text_size(px(theme::TEXT_CAPTION * scale))
                            .text_color(muted)
                            .child(format!("…… 其余 {} 条命中未显示", hits.len() - 80)),
                    );
                }
            } else if call.name == "archive.hash" {
                if let Some(rows_arr) = data.get("rows").and_then(Value::as_array) {
                    for (ri, r) in rows_arr.iter().take(60).enumerate() {
                        let name = r.get("name").and_then(Value::as_str).unwrap_or_default();
                        let digest = r.get("digest").and_then(Value::as_str).unwrap_or_default();
                        body = body.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6. * scale))
                                .text_size(px(theme::TEXT_CAPTION * scale))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(ink)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(name.to_string()),
                                )
                                .child(copy_chip(
                                    format!("{idp}-th-{ri}"),
                                    digest.to_string(),
                                    "复制",
                                )),
                        );
                    }
                }
            } else if call.name == "archive.diff" {
                if let Some(entries) = data.get("entries").and_then(Value::as_array) {
                    for (di, ent) in entries.iter().enumerate() {
                        let name = ent.get("name").and_then(Value::as_str).unwrap_or_default();
                        let status = ent.get("status").and_then(Value::as_str).unwrap_or("");
                        let status_color = match status {
                            "added" => theme::success_press(),
                            "removed" => theme::danger(),
                            _ => theme::warning(),
                        };
                        body = body.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6. * scale))
                                .text_size(px(theme::TEXT_META * scale))
                                .child(
                                    div()
                                        .px(px(5.))
                                        .rounded(px(4.))
                                        .bg(status_color.opacity(0.12))
                                        .text_color(status_color)
                                        .child(status.to_string()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(ink)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(name.to_string()),
                                ),
                        );
                        if let Some(patch) = ent.get("patch").and_then(Value::as_str) {
                            let mut lines = Vec::new();
                            for line in patch.lines().take(120) {
                                let color = if line.starts_with('+') {
                                    theme::success_press()
                                } else if line.starts_with('-') {
                                    theme::danger()
                                } else if line.starts_with('@') {
                                    accent
                                } else {
                                    muted
                                };
                                lines.push(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(theme::TEXT_MICRO * scale))
                                        .text_color(color)
                                        .whitespace_nowrap()
                                        .child(line.to_string())
                                        .into_any_element(),
                                );
                            }
                            body = body.child(
                                div()
                                    .id(SharedString::from(format!("{idp}-diff-{di}")))
                                    .w_full()
                                    .max_h(px(220. * scale))
                                    .overflow_y_scroll()
                                    .p(px(6. * scale))
                                    .rounded(px(6. * scale))
                                    .bg(theme::layer())
                                    .flex()
                                    .flex_col()
                                    .children(lines),
                            );
                        }
                    }
                }
            } else if let Some(obj) = data.as_object() {
                for (k, v) in obj.iter().take(40) {
                    let val = match v {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        Value::Bool(b) => b.to_string(),
                        other => json_preview_text(other, 160),
                    };
                    let val: String = val.chars().take(240).collect();
                    body = body.child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8. * scale))
                            .text_size(px(theme::TEXT_META * scale))
                            .child(
                                div()
                                    .w(px(110. * scale))
                                    .flex_shrink_0()
                                    .text_color(muted)
                                    .child(k.clone()),
                            )
                            .child(div().flex_1().min_w_0().text_color(ink).child(val)),
                    );
                }
            } else {
                body = body.child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(theme::TEXT_CAPTION * scale))
                        .text_color(ink)
                        .child(
                            serde_json::to_string_pretty(data).unwrap_or_else(|_| data.to_string()),
                        ),
                );
            }
            let copy_text = serde_json::to_string_pretty(data).unwrap_or_else(|_| data.to_string());
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6. * scale))
                    .child(copy_chip(
                        format!("{idp}-tjson-{idx}"),
                        copy_text,
                        "复制结果",
                    )),
            );
        }
        card = card.child(body);
    }
    card.into_any_element()
}

pub(super) fn render_ai_panel<S: AiPanelSource + ?Sized>(
    source: &S,
    input: &Entity<TextareaState>,
    scroll: &ScrollHandle,
    opts: &AiPanelOptions,
    actions: &AiActionHandler,
) -> AnyElement {
    let scale = theme::ui_scale();
    let ui = theme::ui_font_size();
    let ui_small = (ui * 0.84).max(10.5);
    let is_dark = theme::is_dark();
    let ink = theme::ink();
    let muted = theme::ink2();
    let accent = theme::accent();
    let line = theme::stroke();
    let soft = theme::layer();
    let canvas = theme::window_bg();
    let surface = theme::card();
    let panel_bg = theme::panel_bg();
    let docked = opts.mode == AiPanelMode::Docked;
    let idp = if docked { "aid" } else { "ai" };
    let content_pad = if docked { 12. } else { 24. };
    let max_content = if docked { f32::INFINITY } else { 780. };
    let has_max_content = max_content.is_finite();

    let streaming = source.streaming();
    let configured = opts.configured;

    let actions_btn = {
        let actions = actions.clone();
        move |id: String, icon: Icon, label: &'static str, action: AiPanelAction, primary: bool| {
            let handler = actions.clone();
            div()
                .id(SharedString::from(id))
                .h(px(28. * scale))
                .px(px(if label.is_empty() { 7. } else { 9. } * scale))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5. * scale))
                .rounded(px(7. * scale))
                .cursor_pointer()
                .border_1()
                .border_color(if primary {
                    accent.opacity(0.22)
                } else {
                    line.opacity(0.8)
                })
                .bg(if primary {
                    theme::accent_soft()
                } else {
                    surface
                })
                .text_size(px(ui_small))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if primary { accent } else { ink })
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(
                    icon,
                    if label.is_empty() { 13. } else { 12. },
                    if primary { accent } else { muted },
                ))
                .when(!label.is_empty(), |d| d.child(crate::i18n::t(label)))
                .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                    handler(action.clone(), window, cx);
                })
        }
    };

    let status_label = if streaming {
        crate::i18n::t("生成中")
    } else if configured {
        crate::i18n::t("就绪")
    } else {
        crate::i18n::t("未配置")
    };
    let subtitle = if opts.model.trim().is_empty() {
        format!("{} · {}", opts.format, status_label)
    } else {
        format!("{} · {}", opts.model, status_label)
    };

    let mut header_actions: Vec<AnyElement> = Vec::new();
    header_actions.push(
        actions_btn(
            format!("{idp}-new-chat"),
            Icon::Plus,
            "新对话",
            AiPanelAction::NewChat,
            false,
        )
        .into_any_element(),
    );
    header_actions.push(
        actions_btn(
            format!("{idp}-export"),
            Icon::Save,
            "",
            AiPanelAction::ExportChat,
            false,
        )
        .into_any_element(),
    );
    header_actions.push(
        actions_btn(
            format!("{idp}-settings"),
            Icon::Settings,
            "",
            AiPanelAction::OpenSettings,
            false,
        )
        .into_any_element(),
    );
    if !docked {
        header_actions.push(
            actions_btn(
                format!("{idp}-detach"),
                Icon::Layout,
                "停靠右侧",
                AiPanelAction::Detach,
                true,
            )
            .into_any_element(),
        );
    }

    let header = div()
        .h(px(52. * scale))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(10. * scale))
        .px(px(if docked { 12. } else { 16. } * scale))
        .bg(panel_bg)
        .border_b_1()
        .border_color(line.opacity(0.75))
        .child(
            div()
                .w(px(30. * scale))
                .h(px(30. * scale))
                .flex_shrink_0()
                .rounded(px(9. * scale))
                .bg(theme::accent_soft())
                .border_1()
                .border_color(accent.opacity(0.16))
                .flex()
                .items_center()
                .justify_center()
                .child(assets::icon(Icon::Ai, 15., accent)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1. * scale))
                .child(
                    div()
                        .text_size(px(theme::TEXT_BODY * scale))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("AI 对话")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5. * scale))
                        .min_w_0()
                        .child(
                            div()
                                .w(px(5. * scale))
                                .h(px(5. * scale))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(if streaming {
                                    accent
                                } else if configured {
                                    theme::success_press()
                                } else {
                                    muted.opacity(0.55)
                                }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(ui_small * 0.95))
                                .text_color(muted)
                                .child(subtitle),
                        ),
                ),
        )
        .children(header_actions);

    let streaming_hint = |label: &str| -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(7. * scale))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(3. * scale))
                    .children((0..3).map(|_| {
                        div()
                            .w(px(4. * scale))
                            .h(px(4. * scale))
                            .rounded_full()
                            .bg(accent.opacity(0.45))
                            .into_any_element()
                    })),
            )
            .child(
                div()
                    .text_size(px(ui_small))
                    .text_color(muted)
                    .child(crate::i18n::s(label)),
            )
            .into_any_element()
    };

    let mut message_els: Vec<AnyElement> = Vec::new();
    let mut text_style = TextViewStyle::default();
    text_style.is_dark = is_dark;
    text_style.heading_base_font_size = px(ui + 1.);
    let messages = source.messages();
    let last_index = messages.len().saturating_sub(1);
    // 工具结果按 tool_call_id 建索引，避免每条消息的每个工具调用线性扫描全部消息。
    let tool_results: HashMap<&str, &ChatMessage> = messages
        .iter()
        .filter(|m| m.role == Role::Tool)
        .filter_map(|m| m.tool_call_id.as_deref().map(|id| (id, m)))
        .collect();
    for (i, msg) in messages.iter().enumerate() {
        if matches!(msg.role, Role::System | Role::Tool) {
            continue;
        }
        let user = msg.role == Role::User;
        if user {
            message_els.push(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .max_w(px(if docked { 300. * scale } else { 600. * scale }))
                            .px(px(13. * scale))
                            .py(px(9. * scale))
                            .rounded(px(13. * scale))
                            .bg(accent.opacity(if is_dark { 0.22 } else { 0.09 }))
                            .border_1()
                            .border_color(accent.opacity(if is_dark { 0.26 } else { 0.12 }))
                            .text_size(px(ui))
                            .line_height(relative(1.65))
                            .text_color(ink)
                            .child(msg.content.clone()),
                    )
                    .into_any_element(),
            );
            continue;
        }
        let mut tool_cards: Vec<AnyElement> = Vec::new();
        for (j, call) in msg.tool_calls.iter().enumerate() {
            let result_msg = tool_results.get(call.id.as_str()).copied();
            let expanded = source.expanded_tools().contains(&call.id);
            tool_cards.push(render_tool_card(
                call,
                result_msg,
                expanded,
                actions,
                idp,
                i * 100 + j,
                scale,
            ));
        }
        let content_body: AnyElement = if msg.content.is_empty() && !msg.tool_calls.is_empty() {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6. * scale))
                .children(tool_cards)
                .into_any_element()
        } else if msg.content.is_empty() {
            streaming_hint(if streaming { "正在生成" } else { "" })
        } else {
            let display_content = linkify_local_paths(&msg.content);
            let actions_regenerate = actions.clone();
            let msg_id = i;
            let raw_content = msg.content.clone();
            let is_last = i == last_index;
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(7. * scale))
                .child(
                    TextView::markdown(
                        SharedString::from(format!("{idp}-msg-{i}")),
                        SharedString::from(display_content),
                    )
                    .selectable(true)
                    .style(text_style.clone())
                    .text_size(px(ui))
                    .line_height(relative(1.72))
                    .text_color(ink)
                    .w_full()
                    .on_link_click(move |url, _event, _window, _cx| {
                        let _ = open_ai_link(url);
                    })
                    .image_source(|uri| {
                        let text = uri.to_string();
                        let maybe_path = if text.starts_with("file://") {
                            Url::parse(&text).ok().and_then(|u| u.to_file_path().ok())
                        } else {
                            let p = PathBuf::from(&text);
                            p.exists().then_some(p)
                        };
                        match maybe_path {
                            Some(path) if path.is_file() => ImageSource::from(path),
                            _ => ImageSource::from(uri.clone()),
                        }
                    })
                    .code_block_actions(|code_block, _window, _cx| {
                        let text = code_block.code().to_string();
                        let lang = code_block.lang().map(|s| s.to_string());
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(theme::text_micro())
                                    .text_color(theme::ink2())
                                    .child(lang.unwrap_or_default()),
                            )
                            .child(
                                div()
                                    .id("ai-code-copy")
                                    .h(px(22.))
                                    .px(px(7.))
                                    .flex()
                                    .items_center()
                                    .gap(theme::space_xs())
                                    .rounded(theme::radius_xs())
                                    .cursor_pointer()
                                    .bg(theme::layer())
                                    .border_1()
                                    .border_color(theme::stroke().opacity(0.7))
                                    .text_size(theme::text_caption())
                                    .text_color(theme::ink2())
                                    .hover(|s| s.bg(theme::hover_strong()))
                                    .child(assets::icon(Icon::Copy, 10., theme::ink2()))
                                    .child(crate::i18n::t("复制"))
                                    .on_click(move |_ev: &ClickEvent, _window: &mut Window, _cx: &mut App| {
                                        let _ = crate::files::set_clipboard_text(&text);
                                    }),
                            )
                    })
                    .table_actions(|table, _window, _cx| {
                        let markdown = table.markdown.clone();
                        div()
                            .id("ai-table-copy")
                            .h(px(22.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .gap(theme::space_xs())
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .bg(theme::layer())
                            .border_1()
                            .border_color(theme::stroke().opacity(0.7))
                            .text_size(theme::text_caption())
                            .text_color(theme::ink2())
                            .hover(|s| s.bg(theme::hover_strong()))
                            .child(assets::icon(Icon::Copy, 10., theme::ink2()))
                            .child(crate::i18n::t("复制表格"))
                            .on_click(move |_ev: &ClickEvent, _window: &mut Window, _cx: &mut App| {
                                let _ = crate::files::set_clipboard_text(&markdown);
                            })
                    }),
                )
                .when(streaming && is_last, |d| d.child(streaming_hint("生成中")))
                .when(!tool_cards.is_empty(), |d| {
                    d.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(6. * scale))
                            .children(tool_cards),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6. * scale))
                        .child(
                            div()
                                .id(SharedString::from(format!("{idp}-mc-{msg_id}")))
                                .h(px(24. * scale))
                                .px(px(7. * scale))
                                .flex()
                                .items_center()
                                .gap(px(4. * scale))
                                .rounded(px(5. * scale))
                                .cursor_pointer()
                                .text_size(px(theme::TEXT_CAPTION * scale))
                                .text_color(muted)
                                .hover(|s| s.bg(theme::hover_strong()))
                                .child(assets::icon(Icon::Copy, 10., muted))
                                .child(crate::i18n::t("复制"))
                                .on_click(move |_ev: &ClickEvent, _window: &mut Window, _cx: &mut App| {
                                    let _ = crate::files::set_clipboard_text(&raw_content);
                                }),
                        )
                        .when(is_last && !streaming, |d| {
                            d.child(
                                div()
                                    .id(SharedString::from(format!("{idp}-regen-{msg_id}")))
                                    .h(px(24. * scale))
                                    .px(px(7. * scale))
                                    .flex()
                                    .items_center()
                                    .gap(px(4. * scale))
                                    .rounded(px(5. * scale))
                                    .cursor_pointer()
                                    .text_size(px(theme::TEXT_CAPTION * scale))
                                    .text_color(muted)
                                    .hover(|s| s.bg(theme::hover_strong()))
                                    .child(assets::icon(Icon::Refresh, 10., muted))
                                    .child(crate::i18n::t("重新生成"))
                                    .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                                        actions_regenerate(AiPanelAction::Regenerate, window, cx);
                                    }),
                            )
                        }),
                )
                .into_any_element()
        };
        let content = content_body;
        message_els.push(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(if docked { 8. } else { 10. } * scale))
                .child(
                    div()
                        .w(px(26. * scale))
                        .h(px(26. * scale))
                        .flex_shrink_0()
                        .rounded(px(8. * scale))
                        .bg(theme::accent_soft())
                        .border_1()
                        .border_color(accent.opacity(0.14))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(Icon::Ai, 14., accent)),
                )
                .child(div().flex_1().min_w_0().pt(px(2. * scale)).child(content))
                .into_any_element(),
        );
    }

    let body: AnyElement = if messages.is_empty() {
        let mut suggestion_row = div()
            .mt(px(6. * scale))
            .w_full()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(8. * scale));
        if configured {
            for (label, prompt) in AI_SUGGESTIONS {
                let handler = actions.clone();
                suggestion_row = suggestion_row.child(
                    div()
                        .id(SharedString::from(format!("{idp}-sugg-{label}")))
                        .h(px(30. * scale))
                        .px(px(11. * scale))
                        .flex()
                        .items_center()
                        .gap(px(6. * scale))
                        .rounded(px(16. * scale))
                        .cursor_pointer()
                        .bg(surface)
                        .border_1()
                        .border_color(line)
                        .text_size(px(ui_small))
                        .text_color(ink)
                        .hover(|s| s.bg(theme::hover_strong()))
                        .child(crate::i18n::t(label))
                        .child(assets::icon(Icon::ArrowRight, 11., muted))
                        .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                            handler(AiPanelAction::SendSuggestion(prompt), window, cx);
                        }),
                );
            }
        }
        let settings_btn = {
            let handler = actions.clone();
            div()
                .id(SharedString::from(format!("{idp}-open-settings")))
                .mt(px(4. * scale))
                .h(px(32. * scale))
                .px(px(13. * scale))
                .flex()
                .items_center()
                .gap(px(6. * scale))
                .rounded(px(8. * scale))
                .cursor_pointer()
                .bg(theme::accent_soft())
                .border_1()
                .border_color(accent.opacity(0.16))
                .text_size(px(ui_small))
                .font_weight(FontWeight::MEDIUM)
                .text_color(accent)
                .hover(|s| s.bg(accent.opacity(0.16)))
                .child(crate::i18n::t("配置 AI 服务"))
                .child(assets::icon(Icon::ArrowRight, 12., accent))
                .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                    handler(AiPanelAction::OpenSettings, window, cx);
                })
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .px(px(if docked { 18. } else { 32. } * scale))
            .py(px(20. * scale))
            .child(
                div()
                    .max_w(px(if docked { 360. } else { 460. } * scale))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10. * scale))
                    .child(
                        div()
                            .w(px(58. * scale))
                            .h(px(58. * scale))
                            .rounded(px(17. * scale))
                            .bg(theme::accent_soft())
                            .border_1()
                            .border_color(accent.opacity(0.16))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(assets::icon(Icon::Ai, 26., accent)),
                    )
                    .child(
                        div()
                            .pt(px(4. * scale))
                            .text_size(px(if docked { ui * 1.28 } else { ui * 1.5 }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(crate::i18n::t("有什么可以帮你？")),
                    )
                    .child(
                        div()
                            .max_w(px(380. * scale))
                            .text_center()
                            .text_size(px(ui))
                            .line_height(relative(1.7))
                            .text_color(muted)
                            .child(if configured {
                                crate::i18n::t(
                                    "支持 OpenAI 兼容 / Anthropic / Gemini，回复实时流式呈现",
                                )
                            } else {
                                crate::i18n::t(
                                    "还没有配置服务。设置地址、模型与 API Key 后即可开始。",
                                )
                            }),
                    )
                    .when(!configured, |d| d.child(settings_btn))
                    .when(configured, |d| d.child(suggestion_row))
                    .into_any_element(),
            )
            .into_any_element()
    } else {
        div()
            .id(SharedString::from(format!("{idp}-scroll")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .child(
                div()
                    .w_full()
                    .when(has_max_content, |d| {
                        d.max_w(px(max_content * scale)).mx_auto()
                    })
                    .px(px(content_pad * scale))
                    .py(px(if docked { 16. } else { 24. } * scale))
                    .flex()
                    .flex_col()
                    .gap(px(if docked { 18. } else { 24. } * scale))
                    .children(message_els),
            )
            .into_any_element()
    };

    let input_empty = opts.input_empty;
    let input_el = div().flex_1().min_w_0().child(
        Textarea::new(input)
            .appearance(false)
            .bordered(false)
            .w_full()
            .min_h(px(36. * scale))
            .max_h(px(168. * scale))
            .px(px(10. * scale))
            .py(px(8. * scale))
            .text_size(px(ui))
            .text_color(ink),
    );
    let send_btn = if streaming {
        let handler = actions.clone();
        div()
            .id(SharedString::from(format!("{idp}-stop")))
            .w(px(32. * scale))
            .h(px(32. * scale))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(9. * scale))
            .cursor_pointer()
            .bg(soft)
            .border_1()
            .border_color(line)
            .hover(|s| s.bg(theme::hover_strong()))
            .child(assets::icon(Icon::Stop, 13., ink))
            .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                handler(AiPanelAction::Stop, window, cx);
            })
    } else {
        let handler = actions.clone();
        let send_bg = if input_empty {
            theme::accent_soft()
        } else {
            accent
        };
        div()
            .id(SharedString::from(format!("{idp}-send")))
            .w(px(32. * scale))
            .h(px(32. * scale))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(9. * scale))
            .cursor_pointer()
            .bg(send_bg)
            .when(input_empty, |d| d.opacity(0.55))
            .when(!input_empty, |d| d.hover(|s| s.opacity(0.88)))
            .child(assets::icon(
                Icon::Up,
                14.,
                if input_empty {
                    accent
                } else {
                    theme::hex(0xffffff)
                },
            ))
            .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                handler(AiPanelAction::Send, window, cx);
            })
    };

    let permission_card: Option<AnyElement> = source.pending_tool().map(|pending| {
        let risk_color = match pending.risk {
            Risk::Read => theme::success_press(),
            Risk::Write | Risk::External => theme::warning(),
            Risk::Destructive => theme::danger(),
        };
        let btn = |actions: &AiActionHandler,
                   id: &'static str,
                   label: &'static str,
                   decision: AiToolDecision,
                   primary: bool| {
            let handler = actions.clone();
            div()
                .id(SharedString::from(format!("{idp}-{id}")))
                .h(px(28. * scale))
                .px(px(11. * scale))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7. * scale))
                .cursor_pointer()
                .text_size(px(ui_small))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if primary { accent } else { ink })
                .bg(if primary { accent.opacity(0.14) } else { soft })
                .border_1()
                .border_color(if primary { accent.opacity(0.24) } else { line })
                .hover(|s| s.bg(theme::hover_strong()))
                .child(crate::i18n::t(label))
                .on_click(move |_ev: &ClickEvent, window: &mut Window, cx: &mut App| {
                    handler(AiPanelAction::Decide(decision), window, cx);
                })
        };
        div()
            .w_full()
            .when(has_max_content, |d| {
                d.max_w(px(max_content * scale)).mx_auto()
            })
            .p(px(12. * scale))
            .rounded(px(10. * scale))
            .bg(surface)
            .border_1()
            .border_color(risk_color.opacity(0.45))
            .flex()
            .flex_col()
            .gap(px(8. * scale))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8. * scale))
                    .child(
                        div()
                            .text_size(px(ui_small))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(format!("{}：{}", crate::i18n::t("需要授权"), pending.title)),
                    )
                    .child(
                        div()
                            .px(px(6. * scale))
                            .h(px(18. * scale))
                            .flex()
                            .items_center()
                            .rounded(px(4. * scale))
                            .bg(risk_color.opacity(0.12))
                            .text_size(theme::text_caption())
                            .text_color(risk_color)
                            .child(crate::i18n::t(pending.risk.label())),
                    ),
            )
            .child(
                div()
                    .text_size(px(ui_small))
                    .text_color(muted)
                    .child(crate::i18n::s(pending.description)),
            )
            .child(
                div()
                    .p(px(8. * scale))
                    .rounded(px(7. * scale))
                    .bg(canvas)
                    .border_1()
                    .border_color(line.opacity(0.7))
                    .font_family(theme::FONT_MONO)
                    .text_size(px(ui_small * 0.95))
                    .text_color(ink)
                    .child(pending.summary.clone()),
            )
            .when(pending.risk != Risk::Read, |d| {
                let hint = match pending.risk {
                    Risk::Destructive => "破坏性操作每次都需要手动确认",
                    Risk::Write => "写入操作每次都需要手动确认",
                    _ => "外部操作每次都需要手动确认",
                };
                let color = if pending.risk == Risk::Destructive {
                    theme::danger()
                } else {
                    theme::ink2()
                };
                d.child(
                    div()
                        .text_size(px(ui_small))
                        .text_color(color)
                        .child(crate::i18n::t(hint)),
                )
            })
            .when(pending.risk == Risk::Read, |d| {
                d.child(
                    div()
                        .text_size(px(ui_small))
                        .text_color(muted)
                        .child(crate::i18n::t(
                            "只读工具：选择「本会话允许」或「始终允许」后，所有只读工具不再逐条确认",
                        )),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6. * scale))
                    .flex_wrap()
                    .child(btn(
                        actions,
                        "tool-allow-once",
                        "允许一次",
                        AiToolDecision::AllowOnce,
                        true,
                    ))
                    .when(pending.risk == Risk::Read, |d| {
                        d.child(btn(
                            actions,
                            "tool-allow-session",
                            "本会话允许",
                            AiToolDecision::AllowSession,
                            false,
                        ))
                        .child(btn(
                            actions,
                            "tool-allow-always",
                            "始终允许",
                            AiToolDecision::AllowAlways,
                            false,
                        ))
                    })
                    .child(btn(
                        actions,
                        "tool-deny",
                        "拒绝",
                        AiToolDecision::Deny,
                        false,
                    )),
            )
            .into_any_element()
    });

    let composer = div()
        .w_full()
        .when(has_max_content, |d| {
            d.max_w(px(max_content * scale)).mx_auto()
        })
        .flex()
        .flex_col()
        .rounded(px(12. * scale))
        .border_1()
        .border_color(line)
        .bg(surface)
        .child(
            div()
                .flex()
                .items_end()
                .gap(px(6. * scale))
                .p(px(7. * scale))
                .child(input_el)
                .child(send_btn),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8. * scale))
                .px(px(13. * scale))
                .pb(px(7. * scale))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(ui_small * 0.92))
                        .text_color(muted.opacity(0.75))
                        .child(crate::i18n::t("Enter 发送 · Shift+Enter 换行")),
                )
                .when(streaming, |d| {
                    d.child(
                        div()
                            .text_size(px(ui_small * 0.92))
                            .text_color(accent)
                            .child(crate::i18n::t("正在生成…")),
                    )
                }),
        );

    let mut footer = div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(8. * scale))
        .px(px(if docked { 12. } else { 20. } * scale))
        .pt(px(8. * scale))
        .pb(px(if docked { 10. } else { 14. } * scale))
        .when_some(permission_card, |d, card| d.child(card))
        .child(composer);
    if let Some(err) = source.error() {
        footer = footer.child(
            div()
                .w_full()
                .when(has_max_content, |d| {
                    d.max_w(px(max_content * scale)).mx_auto()
                })
                .p(px(9. * scale))
                .rounded(px(8. * scale))
                .bg(theme::danger().opacity(0.08))
                .border_1()
                .border_color(theme::danger().opacity(0.20))
                .text_size(px(ui_small))
                .text_color(theme::danger())
                .child(err.to_string()),
        );
    }
    if let Some(notice) = source.notice() {
        footer = footer.child(
            div()
                .w_full()
                .when(has_max_content, |d| {
                    d.max_w(px(max_content * scale)).mx_auto()
                })
                .px(px(9. * scale))
                .text_size(px(ui_small * 0.95))
                .text_color(accent)
                .child(notice.to_string()),
        );
    }

    div()
        .size_full()
        .flex()
        .flex_col()
        .rounded(if docked { px(0.) } else { theme::radius_card() })
        .border_1()
        .border_color(line)
        .bg(canvas)
        .overflow_hidden()
        .child(header)
        .child(body)
        .child(footer)
        .into_any_element()
}
