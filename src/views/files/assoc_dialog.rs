use super::*;
use crate::assoc;

pub(super) struct AssocDialogState {
    pub path: PathBuf,
    pub name: String,
    pub ext: String,
    pub error: Option<String>,
}

impl FilesState {
    pub fn begin_add_assoc(&mut self) {
        let entries = self.selected_entries();
        let Some(entry) = entries.first().filter(|e| !e.is_dir && !e.is_drive) else {
            self.notice = Some("请选择一个文件".into());
            return;
        };
        let Some(ext) = entry
            .path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .filter(|e| !e.is_empty())
        else {
            self.notice = Some("该文件没有扩展名，无法加入关联".into());
            return;
        };
        self.context_menu = None;
        self.assoc_dialog = Some(AssocDialogState {
            path: entry.path.clone(),
            name: entry.name.clone(),
            ext,
            error: None,
        });
    }

    pub(super) fn handle_assoc_key(&mut self, ev: &KeyDownEvent) -> bool {
        if self.assoc_dialog.is_none() {
            return false;
        }
        if ev.keystroke.key == "escape" {
            self.assoc_dialog = None;
        }
        true
    }
}

impl Omall {
    pub(super) fn apply_assoc_feature(
        &mut self,
        feature_key: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.files.assoc_dialog.as_ref() else {
            return;
        };
        let ext_raw = dialog.ext.clone();
        let mut prefs = cx.global::<Prefs>().clone();
        let existing = prefs
            .assoc_rules
            .iter()
            .find(|r| r.ext == ext_raw)
            .map(|r| r.feature.clone());
        let ext = if existing.as_deref() == Some(feature_key) {
            ext_raw
        } else {
            match prefs.add_assoc_rule(&ext_raw, feature_key) {
                Ok(ext) => ext,
                Err(e) => {
                    if let Some(d) = self.files.assoc_dialog.as_mut() {
                        d.error = Some(e);
                    }
                    cx.notify();
                    return;
                }
            }
        };
        let mut prevs = prefs.previous_defaults.clone();
        let res =
            assoc::feature(feature_key).map(|feat| assoc::associate_ext(feat, &ext, &mut prevs));
        prefs.previous_defaults = prevs;
        let caps = assoc::refresh_capabilities(&prefs.assoc_rules);
        crate::settings::commit_prefs(cx, &prefs);
        self.files.assoc_dialog = None;
        let mut msg = match res {
            Some(Ok(true)) => crate::i18n::assoc_added(&ext),
            Some(Ok(false)) => crate::i18n::assoc_added_manual(&ext),
            Some(Err(e)) => crate::i18n::assoc_add_failed(&ext, &e),
            None => crate::i18n::assoc_added(&ext),
        };
        if let Err(e) = caps {
            msg.push_str(&format!("；{}：{e}", crate::i18n::t("刷新系统注册失败")));
        }
        self.files.notice = Some(msg);
        cx.refresh_windows();
        cx.notify();
    }

    pub(super) fn render_assoc_dialog(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.files.assoc_dialog.as_ref()?;
        let name = d.name.clone();
        let ext = d.ext.clone();
        let error = d.error.clone();
        let _ = &d.path;
        let prefs = cx.global::<Prefs>().clone();
        let current = prefs
            .assoc_rules
            .iter()
            .find(|r| r.ext.eq_ignore_ascii_case(&ext))
            .map(|r| r.feature.clone());

        let panel = theme::panel_bg();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let line = theme::stroke();
        let accent = theme::accent();
        let danger = theme::danger();
        let soft = theme::hover_strong();

        let mut rows: Vec<AnyElement> = Vec::new();
        for feat in assoc::FEATURES {
            let is_current = current.as_deref() == Some(feat.key);
            let icon = match feat.key {
                "image" => Icon::Image,
                "text" => Icon::Text,
                "markdown" => Icon::Markdown,
                "office" => Icon::Office,
                "archive" => Icon::Archive,
                "media" => Icon::Media,
                "download" => Icon::Download,
                _ => Icon::File,
            };
            let key = feat.key;
            let mut row = div()
                .id(SharedString::from(format!("assoc-pick-{key}")))
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(46.))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .border_1()
                .border_color(if is_current {
                    accent.opacity(0.35)
                } else {
                    line.opacity(0.7)
                })
                .bg(if is_current {
                    theme::accent_soft().opacity(0.7)
                } else {
                    theme::card()
                })
                .cursor_pointer()
                .hover(move |s| {
                    if is_current {
                        s.bg(theme::accent_soft())
                    } else {
                        s.bg(soft)
                    }
                })
                .child(
                    div()
                        .w(px(30.))
                        .h(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(theme::radius_xs())
                        .bg(accent.opacity(0.12))
                        .child(assets::icon(icon, 16., accent)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(theme::text_label())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(crate::i18n::t(feat.title)),
                        )
                        .child(
                            div()
                                .text_size(theme::text_caption())
                                .text_color(ink2)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(feat.label),
                        ),
                );
            if is_current {
                row = row.child(
                    div()
                        .px(px(7.))
                        .py(px(2.))
                        .rounded(px(5.))
                        .bg(accent.opacity(0.12))
                        .text_size(theme::text_caption())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(accent)
                        .child(crate::i18n::t("当前关联")),
                );
            }
            rows.push(
                row.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.apply_assoc_feature(key, cx);
                    cx.notify();
                }))
                .into_any_element(),
            );
        }

        let mut body = div().flex().flex_col().gap(px(8.)).children(rows);
        if let Some(err) = error {
            body = body.child(
                div()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(theme::radius_xs())
                    .border_1()
                    .border_color(danger.opacity(0.35))
                    .bg(danger.opacity(0.06))
                    .text_size(theme::text_meta())
                    .text_color(danger)
                    .child(err),
            );
        }

        Some(
            div()
                .id("assoc-dialog-backdrop")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme::hex(0x0b0d12).opacity(0.42))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.files.assoc_dialog = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("assoc-dialog")
                        .w(px(440.))
                        .max_w(relative(0.94))
                        .max_h(relative(0.88))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .p(px(18.))
                        .rounded(theme::radius_lg())
                        .bg(panel)
                        .border_1()
                        .border_color(line)
                        .text_size(theme::text_ui())
                        .text_color(ink)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_size(px(15.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(crate::i18n::t("加入关联")),
                                )
                                .child(
                                    div()
                                        .px(px(7.))
                                        .py(px(1.))
                                        .rounded(px(5.))
                                        .bg(theme::layer())
                                        .font_family(theme::FONT_MONO)
                                        .text_size(theme::text_caption())
                                        .text_color(accent)
                                        .child(format!(".{ext}")),
                                ),
                        )
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .line_height(relative(1.5))
                                .text_color(ink2)
                                .child(format!("{}：{}", crate::i18n::t("文件名"), name)),
                        )
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .line_height(relative(1.5))
                                .text_color(ink2)
                                .child(crate::i18n::assoc_pick_hint(&ext)),
                        )
                        .child(
                            div()
                                .id("assoc-dialog-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(body),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(theme::text_caption())
                                        .text_color(ink2)
                                        .child(crate::i18n::t(
                                            "扩展名与生效状态可在「设置 → 关联」中管理",
                                        )),
                                )
                                .child(
                                    div()
                                        .id("assoc-dialog-close")
                                        .h(px(28.))
                                        .px(px(12.))
                                        .flex()
                                        .items_center()
                                        .rounded(theme::radius_xs())
                                        .border_1()
                                        .border_color(line)
                                        .cursor_pointer()
                                        .bg(theme::card())
                                        .text_size(theme::text_meta())
                                        .text_color(ink)
                                        .hover(move |s| s.bg(soft))
                                        .child(crate::i18n::t("关闭"))
                                        .on_click(cx.listener(
                                            |this, _: &ClickEvent, _window, cx| {
                                                this.files.assoc_dialog = None;
                                                cx.notify();
                                            },
                                        )),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
