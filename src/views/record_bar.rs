//! 录屏状态浮条：录制中始终置顶显示计时与停止按钮，停止后短暂展示保存结果或失败原因。

use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::screenshot::PRect;
use crate::theme;

const BAR_W: f32 = 250.0;
const BAR_H: f32 = 42.0;
const FINISHED_SHOW: Duration = Duration::from_secs(2);
const ERROR_SHOW: Duration = Duration::from_secs(5);

enum BarMode {
    Recording { started: Instant },
    Error(String),
}

struct BarTick {
    close: bool,
    notify: bool,
}

struct RecordBarView {
    mode: BarMode,
    created: Instant,
    finished_at: Option<Instant>,
    status: Option<String>,
    stop_requested: bool,
    _task: Task<()>,
}

/// 在选区外附近打开录屏状态浮条；`error` 非空时显示启动失败提示。
pub(crate) fn open_record_bar(selection: PRect, error: Option<String>, cx: &mut Context<Omall>) {
    let (x, y) = bar_position(selection, cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(x), px(y)),
            size(px(BAR_W), px(BAR_H)),
        ))),
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: true,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Opaque,
        ..Default::default()
    };
    let mode = match error {
        Some(message) => BarMode::Error(message),
        None => BarMode::Recording {
            started: Instant::now(),
        },
    };
    cx.open_window(options, move |window, cx| {
        cx.new(|cx| RecordBarView::new(window, cx, mode))
    })
    .detach_and_log_err(cx);
}

fn bar_position(selection: PRect, cx: &App) -> (f32, f32) {
    let display = cx.primary_display();
    let (origin_x, origin_y, disp_w, disp_h) = display
        .as_ref()
        .map(|display| {
            let bounds = display.bounds();
            (
                bounds.origin.x.as_f32(),
                bounds.origin.y.as_f32(),
                bounds.size.width.as_f32(),
                bounds.size.height.as_f32(),
            )
        })
        .unwrap_or((0.0, 0.0, 1920.0, 1080.0));
    let phys_w = crate::desktop::win::monitors()
        .iter()
        .find(|monitor| monitor.primary)
        .map(|monitor| monitor.bounds.w)
        .unwrap_or(disp_w);
    let scale = if disp_w > 1.0 && phys_w > 1.0 {
        (phys_w / disp_w).max(0.5)
    } else {
        1.0
    };
    let sel_x = selection.x as f32 / scale;
    let sel_y = selection.y as f32 / scale;
    let sel_w = selection.w as f32 / scale;
    let sel_h = selection.h as f32 / scale;
    let gap = 8.0;
    let mut x = sel_x + sel_w - BAR_W;
    let mut y = sel_y - BAR_H - gap;
    if y < origin_y + gap {
        let below = sel_y + sel_h + gap;
        if below + BAR_H <= origin_y + disp_h - gap {
            y = below;
        } else {
            y = origin_y + gap;
            x = origin_x + disp_w - BAR_W - 16.0;
        }
    }
    x = x.clamp(
        origin_x + gap,
        (origin_x + disp_w - BAR_W - gap).max(origin_x + gap),
    );
    y = y.clamp(
        origin_y + gap,
        (origin_y + disp_h - BAR_H - gap).max(origin_y + gap),
    );
    (x, y)
}

#[cfg(windows)]
fn style_bar_window(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos, WS_BORDER, WS_CAPTION,
        WS_CLIPSIBLINGS, WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };
    if hwnd == 0 {
        return;
    }
    let h = hwnd as *mut std::ffi::c_void;
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_STYLE);
        let drop = (WS_CAPTION
            | WS_THICKFRAME
            | WS_SYSMENU
            | WS_MINIMIZEBOX
            | WS_MAXIMIZEBOX
            | WS_BORDER
            | WS_DLGFRAME) as isize;
        SetWindowLongPtrW(
            h,
            GWL_STYLE,
            (style & !drop) | WS_POPUP as isize | WS_CLIPSIBLINGS as isize,
        );
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let ex = (ex | WS_EX_TOPMOST as isize | WS_EX_TOOLWINDOW as isize)
            & !(WS_EX_APPWINDOW as isize)
            & !(WS_EX_WINDOWEDGE as isize);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex);
        SetWindowPos(
            h,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

#[cfg(not(windows))]
fn style_bar_window(hwnd: isize) {
    let _ = hwnd;
}

impl RecordBarView {
    fn new(window: &mut Window, cx: &mut Context<Self>, mode: BarMode) -> Self {
        let hwnd = crate::tray::window_hwnd(window);
        if hwnd != 0 {
            style_bar_window(hwnd);
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let outcome = match this.update(cx, |view, _cx| view.tick()) {
                    Ok(outcome) => outcome,
                    Err(_) => break,
                };
                if outcome.notify {
                    let _ = this.update(cx, |_view, cx| cx.notify());
                }
                if outcome.close {
                    let _ = cx.update(|window, _| window.remove_window());
                    break;
                }
            }
        });
        Self {
            mode,
            created: Instant::now(),
            finished_at: None,
            status: None,
            stop_requested: false,
            _task: task,
        }
    }

    fn tick(&mut self) -> BarTick {
        match &self.mode {
            BarMode::Recording { .. } => {
                if crate::record::is_recording() {
                    return BarTick {
                        close: false,
                        notify: true,
                    };
                }
                if self.status.is_none() {
                    self.status = Some(
                        crate::record::last_result()
                            .unwrap_or_else(|| crate::i18n::t("录制已结束").to_string()),
                    );
                    self.finished_at = Some(Instant::now());
                }
                let close = self
                    .finished_at
                    .is_some_and(|time| time.elapsed() >= FINISHED_SHOW);
                BarTick {
                    close,
                    notify: true,
                }
            }
            BarMode::Error(_) => BarTick {
                close: self.created.elapsed() >= ERROR_SHOW,
                notify: false,
            },
        }
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.stop_requested {
            return;
        }
        self.stop_requested = true;
        crate::record::stop();
        cx.notify();
    }
}

impl Render for RecordBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let recording = matches!(self.mode, BarMode::Recording { .. })
            && crate::record::is_recording()
            && self.status.is_none();
        let message = match &self.mode {
            BarMode::Recording { started } => {
                if let Some(status) = &self.status {
                    status.clone()
                } else if self.stop_requested {
                    crate::i18n::t("正在保存…").to_string()
                } else {
                    let secs = started.elapsed().as_secs();
                    format!(
                        "{} {:02}:{:02}",
                        crate::i18n::t("录制中"),
                        secs / 60,
                        secs % 60
                    )
                }
            }
            BarMode::Error(err) => format!("{}：{err}", crate::i18n::t("录屏启动失败")),
        };
        let mut bar = div()
            .id("record-bar")
            .size_full()
            .flex()
            .items_center()
            .gap(theme::space_sm())
            .px(theme::space_md())
            .bg(theme::hex(0x1E242C))
            .font_family(theme::ui_font_family())
            .text_size(theme::text_meta())
            .text_color(theme::white(0.96));
        if recording {
            bar = bar.child(
                div()
                    .w(px(9.))
                    .h(px(9.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(theme::hex(0xEF4444)),
            );
        }
        bar = bar.child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(message),
        );
        if matches!(self.mode, BarMode::Recording { .. }) && self.status.is_none() {
            let label = if self.stop_requested {
                crate::i18n::t("保存中")
            } else {
                crate::i18n::t("停止")
            };
            bar = bar.child(
                div()
                    .id("record-bar-stop")
                    .h(px(26.))
                    .px(theme::space_md())
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .text_size(theme::text_caption())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::white(0.98))
                    .bg(if self.stop_requested {
                        theme::white(0.12)
                    } else {
                        theme::danger()
                    })
                    .hover(|style| style.opacity(0.85))
                    .child(label)
                    .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                        view.stop(cx);
                    })),
            );
        }
        bar
    }
}
