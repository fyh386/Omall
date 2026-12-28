use std::sync::mpsc::TryRecvError;

use super::*;
use crate::file_locks::{self, FileHolder, LockReport};

pub(super) enum LockMsg {
    Report(Result<LockReport, String>),
    Unlocked(Result<usize, String>),
}

pub(super) struct LockDialogState {
    pub paths: Vec<PathBuf>,
    pub title: String,
    pub intent_unlock: bool,
    pub loading: bool,
    pub report: Option<LockReport>,
    pub error: Option<String>,
    pub unlocking: bool,
    pub confirm: bool,
    pub result: Option<String>,
}

impl FilesState {
    pub fn begin_view_lockers(&mut self) {
        self.open_lock_dialog(false);
    }

    pub fn begin_unlock_lockers(&mut self) {
        self.open_lock_dialog(true);
    }

    fn open_lock_dialog(&mut self, intent_unlock: bool) {
        let entries = self.selected_entries();
        let paths: Vec<PathBuf> = entries
            .iter()
            .filter(|e| !e.is_drive)
            .map(|e| e.path.clone())
            .collect();
        if paths.is_empty() {
            self.notice = Some("请选择一个文件或文件夹".into());
            return;
        }
        let title = if entries.len() == 1 {
            entries[0].name.clone()
        } else {
            crate::i18n::lock_selection_title(entries.len())
        };
        self.context_menu = None;
        self.lock_dialog = Some(LockDialogState {
            paths: paths.clone(),
            title,
            intent_unlock,
            loading: true,
            report: None,
            error: None,
            unlocking: false,
            confirm: false,
            result: None,
        });
        if !self.spawn_lock_query(paths)
            && let Some(d) = &mut self.lock_dialog
        {
            d.loading = false;
            d.error = Some("无法启动占用检查线程".into());
        }
    }

    fn spawn_lock_query(&mut self, paths: Vec<PathBuf>) -> bool {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("omall-file-locks".into())
            .spawn(move || {
                let _ = tx.send(LockMsg::Report(file_locks::find_holders(&paths)));
            });
        if spawned.is_err() {
            return false;
        }
        self.lock_pending = Some(rx);
        true
    }

    pub fn refresh_lockers(&mut self) {
        let Some(paths) = self.lock_dialog.as_ref().map(|d| d.paths.clone()) else {
            return;
        };
        if let Some(d) = &mut self.lock_dialog {
            d.loading = true;
            d.error = None;
            d.result = None;
            d.confirm = false;
        }
        if !self.spawn_lock_query(paths)
            && let Some(d) = &mut self.lock_dialog
        {
            d.loading = false;
            d.error = Some("无法启动占用检查线程".into());
        }
    }

    pub fn confirm_unlock_lockers(&mut self) {
        let Some(paths) = self.lock_dialog.as_ref().map(|d| d.paths.clone()) else {
            return;
        };
        if self.lock_dialog.as_ref().is_some_and(|d| d.unlocking) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("omall-file-unlock".into())
            .spawn(move || {
                let _ = tx.send(LockMsg::Unlocked(file_locks::unlock_holders(&paths)));
            });
        if spawned.is_err() {
            if let Some(d) = &mut self.lock_dialog {
                d.error = Some("无法启动解除占用线程".into());
                d.confirm = false;
            }
            return;
        }
        self.lock_pending = Some(rx);
        if let Some(d) = &mut self.lock_dialog {
            d.unlocking = true;
            d.confirm = false;
            d.error = None;
            d.result = None;
        }
    }

    pub fn close_lock_dialog(&mut self) {
        self.lock_dialog = None;
        self.lock_pending = None;
    }

    pub(super) fn handle_lock_key(&mut self, ev: &KeyDownEvent) -> bool {
        if self.lock_dialog.is_none() {
            return false;
        }
        if ev.keystroke.key == "escape" && !self.lock_dialog.as_ref().is_some_and(|d| d.unlocking) {
            self.close_lock_dialog();
        }
        true
    }

    pub(super) fn poll_lock(&mut self) -> bool {
        let result = match self.lock_pending.as_ref() {
            Some(rx) => rx.try_recv(),
            None => return false,
        };
        match result {
            Ok(LockMsg::Report(res)) => {
                self.lock_pending = None;
                if let Some(d) = &mut self.lock_dialog {
                    d.loading = false;
                    match res {
                        Ok(report) => {
                            if d.intent_unlock && !report.is_empty() {
                                d.confirm = true;
                            }
                            d.report = Some(report);
                            d.error = None;
                        }
                        Err(err) => {
                            d.report = None;
                            d.error = Some(err);
                        }
                    }
                }
                true
            }
            Ok(LockMsg::Unlocked(res)) => {
                self.lock_pending = None;
                if let Some(d) = &mut self.lock_dialog {
                    d.unlocking = false;
                    d.confirm = false;
                    match res {
                        Ok(count) => {
                            d.error = None;
                            d.result = Some(if count > 0 {
                                crate::i18n::lock_released(count)
                            } else {
                                crate::i18n::t("未发现占用进程").into()
                            });
                            d.report = Some(LockReport::default());
                        }
                        Err(err) => d.error = Some(err),
                    }
                }
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.lock_pending = None;
                if let Some(d) = &mut self.lock_dialog {
                    d.loading = false;
                    d.unlocking = false;
                    d.error = Some("占用检查线程异常退出".into());
                }
                true
            }
        }
    }
}

impl Omall {
    pub(super) fn render_lock_dialog(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.files.lock_dialog.as_ref()?;
        let title = d.title.clone();
        let intent_unlock = d.intent_unlock;
        let loading = d.loading;
        let unlocking = d.unlocking;
        let confirm = d.confirm;
        let report = d.report.clone();
        let error = d.error.clone();
        let result = d.result.clone();

        let panel = theme::panel_bg();
        let ink = theme::ink();
        let muted = theme::ink2();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let accent = theme::accent();
        let danger = theme::danger();

        let mut body_rows: Vec<AnyElement> = Vec::new();
        if loading {
            body_rows.push(
                div()
                    .text_size(theme::text_meta())
                    .text_color(muted)
                    .child(crate::i18n::t("正在检查占用…"))
                    .into_any_element(),
            );
        }
        if let Some(err) = error.clone() {
            body_rows.push(
                div()
                    .text_size(theme::text_meta())
                    .text_color(danger)
                    .child(err)
                    .into_any_element(),
            );
        }
        if let Some(msg) = result.clone() {
            body_rows.push(
                div()
                    .text_size(theme::text_meta())
                    .text_color(accent)
                    .child(msg)
                    .into_any_element(),
            );
        }
        let holders: Vec<FileHolder> = report
            .as_ref()
            .map(|r| r.holders.clone())
            .unwrap_or_default();
        if let Some(rep) = &report {
            if !loading && holders.is_empty() && error.is_none() && result.is_none() {
                body_rows.push(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(muted)
                        .child(crate::i18n::t("未发现占用进程"))
                        .into_any_element(),
                );
            }
            if rep.truncated {
                body_rows.push(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(muted)
                        .child(crate::i18n::t("目录内文件较多，仅检查了部分文件"))
                        .into_any_element(),
                );
            }
            if rep.unchecked > 0 {
                body_rows.push(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(muted)
                        .child(crate::i18n::t("部分文件无法检查（可能为系统或受保护文件）"))
                        .into_any_element(),
                );
            }
        }
        if !holders.is_empty() {
            let mut list: Vec<AnyElement> = Vec::new();
            for holder in &holders {
                let name = holder.display_name();
                let kind = holder.kind_label();
                let mut meta = format!("PID {} · {kind}", holder.pid);
                if !holder.service.trim().is_empty() && !holder.service.eq_ignore_ascii_case(&name)
                {
                    meta.push_str(&format!(" · {}", holder.service));
                }
                list.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .min_h(px(30.))
                        .px(theme::space_sm())
                        .rounded(theme::radius_xs())
                        .hover(|s| s.bg(soft))
                        .child(assets::icon(Icon::Chip, 14., muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .text_size(theme::text_meta())
                                        .text_color(ink)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .text_size(theme::text_caption())
                                        .text_color(muted)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(meta),
                                ),
                        )
                        .into_any_element(),
                );
            }
            body_rows.push(
                div()
                    .id("lock-holder-list")
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .border_t_1()
                    .border_b_1()
                    .border_color(line)
                    .py(theme::space_xs())
                    .children(list)
                    .into_any_element(),
            );
        }

        let action_btn = |id: &'static str, label: &'static str, primary: bool| {
            let mut b = div()
                .id(id)
                .h(px(30.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(theme::radius_sm())
                .text_size(theme::text_meta())
                .font_weight(FontWeight::MEDIUM);
            if primary {
                b = b
                    .cursor_pointer()
                    .bg(accent.opacity(0.16))
                    .text_color(accent)
                    .hover(|s| s.bg(accent.opacity(0.24)));
            } else {
                b = b
                    .cursor_pointer()
                    .bg(soft)
                    .text_color(ink)
                    .hover(|s| s.bg(line));
            }
            b.child(crate::i18n::t(label))
        };

        let mut footer_left: Vec<AnyElement> = Vec::new();
        if confirm {
            footer_left.push(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(theme::text_caption())
                    .line_height(relative(1.5))
                    .text_color(danger)
                    .child(crate::i18n::t(
                        "解除占用将结束以下占用进程，未保存的内容可能丢失；系统或受保护进程可能无法关闭。",
                    ))
                    .into_any_element(),
            );
            footer_left.push(
                action_btn("lock-cancel-confirm", "取消", false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        if let Some(d) = &mut this.files.lock_dialog {
                            d.confirm = false;
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            footer_left.push(
                action_btn("lock-confirm-unlock", "确认解除占用", true)
                    .text_color(danger)
                    .bg(danger.opacity(0.12))
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.confirm_unlock_lockers();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else if unlocking {
            footer_left.push(
                div()
                    .flex_1()
                    .text_size(theme::text_meta())
                    .text_color(muted)
                    .child(crate::i18n::t("正在解除占用…"))
                    .into_any_element(),
            );
        } else {
            if !loading {
                footer_left.push(
                    action_btn("lock-refresh", "重新检查", false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.refresh_lockers();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            if !holders.is_empty() {
                footer_left.push(
                    action_btn("lock-begin-unlock", "解除占用", true)
                        .text_color(danger)
                        .bg(danger.opacity(0.12))
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            if let Some(d) = &mut this.files.lock_dialog {
                                d.confirm = true;
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            footer_left.push(
                action_btn("lock-close", "关闭", false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.close_lock_dialog();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let heading = if intent_unlock {
            "解除占用"
        } else {
            "查看占用"
        };
        Some(
            div()
                .id("lock-backdrop")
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
                    cx.listener(|_, _, _, cx| {
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .id("lock-dialog")
                        .w(px(560.))
                        .max_w(relative(0.94))
                        .max_h(relative(0.86))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .p(theme::space_lg())
                        .rounded(theme::radius_lg())
                        .bg(panel)
                        .border_1()
                        .border_color(line)
                        .text_size(theme::text_ui())
                        .text_color(ink)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::BOLD)
                                .child(crate::i18n::t(heading)),
                        )
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .text_color(muted)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(format!(
                                    "{}：{}",
                                    crate::i18n::t("对象"),
                                    crate::i18n::s(&title)
                                )),
                        )
                        .children(body_rows)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(theme::space_sm())
                                .justify_end()
                                .children(footer_left),
                        ),
                )
                .into_any_element(),
        )
    }
}
