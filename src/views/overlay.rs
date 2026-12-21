//! 截图与录屏选区覆盖层：每个显示器一个全屏置顶窗口，共享选区、工具与标注状态；
//! 截图模式下选区确认后直接进入标注（矩形 / 箭头 / 文字 / 不可逆马赛克），回车或“完成”写剪贴板并保存。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::screenshot::{self, Annotation, OverlayMode, PRect};
use crate::theme;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Selecting,
    Annotating,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Rect,
    Arrow,
    Text,
    Mosaic,
    Redact,
}

struct Session {
    mode: OverlayMode,
    full: Arc<image::RgbaImage>,
    origin: (i32, i32),
    version: u64,
    phase: Phase,
    owner: Option<usize>,
    drag_anchor: Option<(i32, i32)>,
    drag_cur: Option<(i32, i32)>,
    selection: Option<PRect>,
    scale: f32,
    annotations: Vec<Annotation>,
    tool: Tool,
    draft: Option<Annotation>,
    draft_anchor: Option<(f32, f32)>,
    text_anchor: Option<(f32, f32)>,
    preview_rev: u64,
    preview_png: Option<Vec<u8>>,
    save_dir: PathBuf,
    closed: bool,
    notice: Option<String>,
}

impl Session {
    fn touch(&mut self) {
        self.version += 1;
    }

    fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            self.version += 1;
            screenshot::set_overlay_active(false);
        }
    }

    fn refresh_preview(&mut self) {
        if let Some(selection) = self.selection {
            let img = screenshot::render_selection(
                &self.full,
                self.origin,
                selection,
                &self.annotations,
                self.scale,
            );
            self.preview_png = Some(screenshot::encode_png(&img));
            self.preview_rev += 1;
        }
    }
}

#[derive(Clone)]
struct Snapshot {
    phase: Phase,
    mode: OverlayMode,
    owner: Option<usize>,
    selection: Option<PRect>,
    tool: Tool,
    draft: Option<Annotation>,
    drag_anchor: Option<(i32, i32)>,
    drag_cur: Option<(i32, i32)>,
    text_anchor: Option<(f32, f32)>,
    preview_rev: u64,
    notice: Option<String>,
}

/// 由主窗口轮询调用：抓取整屏并为每个显示器打开覆盖层窗口。
pub(crate) fn open_overlay(mode: OverlayMode, save_dir: PathBuf, cx: &mut Context<Omall>) {
    if screenshot::overlay_active() {
        return;
    }
    let (full, origin) = match screenshot::capture_virtual_screen() {
        Ok(value) => value,
        Err(err) => {
            crate::logging::info(format!("启动截图失败：{err}"));
            return;
        }
    };
    let displays = cx.displays();
    if displays.is_empty() {
        crate::logging::info("启动截图失败：没有可用显示器");
        return;
    }
    screenshot::set_overlay_active(true);
    let session = Arc::new(Mutex::new(Session {
        mode,
        full: Arc::new(full),
        origin,
        version: 1,
        phase: Phase::Selecting,
        owner: None,
        drag_anchor: None,
        drag_cur: None,
        selection: None,
        scale: 1.0,
        annotations: Vec::new(),
        tool: Tool::Rect,
        draft: None,
        draft_anchor: None,
        text_anchor: None,
        preview_rev: 0,
        preview_png: None,
        save_dir,
        closed: false,
        notice: None,
    }));
    for (index, display) in displays.iter().enumerate() {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(display.bounds())),
            titlebar: None,
            focus: true,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let session = session.clone();
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| OverlayView::new(window, cx, session, index))
        })
        .detach_and_log_err(cx);
    }
}

#[cfg(windows)]
fn style_overlay_window(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, HWND_TOPMOST, SW_SHOW, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, WS_BORDER, WS_CAPTION, WS_CLIPSIBLINGS, WS_DLGFRAME,
        WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_WINDOWEDGE, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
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
        ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h);
    }
}

#[cfg(not(windows))]
fn style_overlay_window(hwnd: isize) {
    let _ = hwnd;
}

struct TickOutcome {
    notify: bool,
    close: bool,
}

struct OverlayView {
    session: Arc<Mutex<Session>>,
    index: usize,
    screen_rect: PRect,
    scale: f32,
    bg_image: Option<Arc<Image>>,
    preview: Option<(u64, Arc<Image>)>,
    focus: FocusHandle,
    text_input: Entity<InputState>,
    _text_sub: Subscription,
    last_version: u64,
    _task: Task<()>,
}

impl OverlayView {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        session: Arc<Mutex<Session>>,
        index: usize,
    ) -> Self {
        let hwnd = crate::tray::window_hwnd(window);
        if hwnd != 0 {
            style_overlay_window(hwnd);
        }
        let logical = window.bounds();
        let logical_w = logical.size.width.as_f32().max(1.0);
        let logical_h = logical.size.height.as_f32().max(1.0);
        let (screen_rect, scale) = match (hwnd != 0)
            .then(|| crate::desktop::win::window_rect(hwnd))
            .flatten()
        {
            Some((left, top, right, bottom)) if right > left && bottom > top => (
                PRect {
                    x: left,
                    y: top,
                    w: right - left,
                    h: bottom - top,
                },
                (right - left) as f32 / logical_w,
            ),
            _ => {
                let factor = window.scale_factor();
                (
                    PRect {
                        x: (logical.origin.x.as_f32() * factor).round() as i32,
                        y: (logical.origin.y.as_f32() * factor).round() as i32,
                        w: (logical_w * factor).round().max(1.0) as i32,
                        h: (logical_h * factor).round().max(1.0) as i32,
                    },
                    factor,
                )
            }
        };
        let bg_image = {
            let sess = lock(&session);
            let crop = screenshot::crop_region(&sess.full, sess.origin, screen_rect);
            Some(Arc::new(Image::from_bytes(
                ImageFormat::Png,
                screenshot::encode_png(&crop),
            )))
        };
        let focus = cx.focus_handle();
        let text_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("输入文字后回车")));
        let text_sub = cx.subscribe_in(
            &text_input,
            window,
            |this: &mut OverlayView, _input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.commit_pending_text(window, cx);
                    this.focus.focus(window, cx);
                    cx.notify();
                }
            },
        );
        let task = cx.spawn_in(window, async move |this, cx| {
            let mut first = true;
            loop {
                if first {
                    let _ = cx.update(|window, _| {
                        window.activate_window();
                    });
                    first = false;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let outcome = match this.update(cx, |view, cx| view.tick(cx)) {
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
        focus.focus(window, cx);
        Self {
            session,
            index,
            screen_rect,
            scale: scale.max(0.1),
            bg_image,
            preview: None,
            focus,
            text_input,
            _text_sub: text_sub,
            last_version: 0,
            _task: task,
        }
    }

    fn tick(&mut self, _cx: &mut Context<Self>) -> TickOutcome {
        let (version, closed) = {
            let sess = lock(&self.session);
            (sess.version, sess.closed)
        };
        if closed {
            return TickOutcome {
                notify: false,
                close: true,
            };
        }
        let notify = version != self.last_version;
        if notify {
            self.last_version = version;
        }
        TickOutcome {
            notify,
            close: false,
        }
    }

    fn phys_local(&self, pos: Point<Pixels>) -> (f32, f32) {
        (pos.x.as_f32() * self.scale, pos.y.as_f32() * self.scale)
    }

    fn global_phys(&self, pos: Point<Pixels>) -> (i32, i32) {
        let (lx, ly) = self.phys_local(pos);
        (
            (self.screen_rect.x as f32 + lx).round() as i32,
            (self.screen_rect.y as f32 + ly).round() as i32,
        )
    }

    fn commit_pending_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.text_input.read(cx).value().trim().to_string();
        let mut sess = lock(&self.session);
        if sess.owner != Some(self.index) || sess.phase != Phase::Annotating {
            return;
        }
        let Some(anchor) = sess.text_anchor.take() else {
            return;
        };
        if !value.is_empty() {
            let size = (22.0 * sess.scale).max(12.0);
            sess.annotations.push(Annotation::Text {
                pos: anchor,
                text: value,
                size,
            });
            sess.refresh_preview();
        }
        sess.touch();
        drop(sess);
        self.text_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    fn on_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.button != MouseButton::Left {
            return;
        }
        let pending_text = {
            let sess = lock(&self.session);
            sess.phase == Phase::Annotating && sess.tool == Tool::Text && sess.text_anchor.is_some()
        };
        if pending_text {
            self.commit_pending_text(window, cx);
        }
        let gpos = self.global_phys(ev.position);
        let (lx, ly) = self.phys_local(ev.position);
        let mut focus_input = false;
        {
            let mut sess = lock(&self.session);
            if sess.closed {
                return;
            }
            match sess.phase {
                Phase::Selecting => {
                    if sess.owner.is_none() {
                        sess.owner = Some(self.index);
                        sess.drag_anchor = Some(gpos);
                        sess.drag_cur = Some(gpos);
                        sess.touch();
                    }
                }
                Phase::Annotating => {
                    if sess.owner != Some(self.index) {
                        return;
                    }
                    let Some(sel) = sess.selection else {
                        return;
                    };
                    let rx = lx + self.screen_rect.x as f32 - sel.x as f32;
                    let ry = ly + self.screen_rect.y as f32 - sel.y as f32;
                    if rx < 0.0 || ry < 0.0 || rx > sel.w as f32 || ry > sel.h as f32 {
                        return;
                    }
                    if sess.tool == Tool::Text {
                        sess.text_anchor = Some((rx, ry));
                        sess.draft = None;
                        sess.draft_anchor = None;
                        sess.touch();
                        focus_input = true;
                    } else {
                        sess.draft_anchor = Some((rx, ry));
                        sess.draft = None;
                        sess.touch();
                    }
                }
            }
        }
        if focus_input {
            self.text_input
                .update(cx, |state, cx| state.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn on_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let gpos = self.global_phys(ev.position);
        let (lx, ly) = self.phys_local(ev.position);
        let mut changed = false;
        {
            let mut sess = lock(&self.session);
            if sess.closed {
                return;
            }
            match sess.phase {
                Phase::Selecting => {
                    if sess.owner == Some(self.index) && sess.drag_anchor.is_some() {
                        let x = gpos
                            .0
                            .clamp(self.screen_rect.x, self.screen_rect.x + self.screen_rect.w);
                        let y = gpos
                            .1
                            .clamp(self.screen_rect.y, self.screen_rect.y + self.screen_rect.h);
                        if sess.drag_cur != Some((x, y)) {
                            sess.drag_cur = Some((x, y));
                            sess.touch();
                            changed = true;
                        }
                    }
                }
                Phase::Annotating => {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        return;
                    }
                    if sess.owner != Some(self.index) {
                        return;
                    }
                    let Some(sel) = sess.selection else {
                        return;
                    };
                    let Some((ax, ay)) = sess.draft_anchor else {
                        return;
                    };
                    let rx =
                        (lx + self.screen_rect.x as f32 - sel.x as f32).clamp(0.0, sel.w as f32);
                    let ry =
                        (ly + self.screen_rect.y as f32 - sel.y as f32).clamp(0.0, sel.h as f32);
                    let draft = match sess.tool {
                        Tool::Rect => Some(Annotation::Rect {
                            rect: PRect::from_points(
                                ax.round() as i32,
                                ay.round() as i32,
                                rx.round() as i32,
                                ry.round() as i32,
                            ),
                        }),
                        Tool::Arrow => Some(Annotation::Arrow {
                            from: (ax, ay),
                            to: (rx, ry),
                        }),
                        Tool::Mosaic => Some(Annotation::Mosaic {
                            rect: PRect::from_points(
                                ax.round() as i32,
                                ay.round() as i32,
                                rx.round() as i32,
                                ry.round() as i32,
                            ),
                            block: 8,
                        }),
                        Tool::Redact => Some(Annotation::Redact {
                            rect: PRect::from_points(
                                ax.round() as i32,
                                ay.round() as i32,
                                rx.round() as i32,
                                ry.round() as i32,
                            ),
                        }),
                        Tool::Text => None,
                    };
                    sess.draft = draft;
                    sess.touch();
                    changed = true;
                }
            }
        }
        if changed {
            cx.notify();
        }
    }

    fn on_up(&mut self, ev: &MouseUpEvent, cx: &mut Context<Self>) {
        if ev.button != MouseButton::Left {
            return;
        }
        let gpos = self.global_phys(ev.position);
        let (lx, ly) = self.phys_local(ev.position);
        let mut sess = lock(&self.session);
        if sess.closed {
            return;
        }
        match sess.phase {
            Phase::Selecting => {
                if sess.owner != Some(self.index) {
                    return;
                }
                let Some((ax, ay)) = sess.drag_anchor.take() else {
                    return;
                };
                sess.drag_cur = None;
                let rect = PRect::from_points(ax, ay, gpos.0, gpos.1);
                if rect.w < 4 || rect.h < 4 {
                    sess.owner = None;
                    sess.touch();
                    drop(sess);
                    cx.notify();
                    return;
                }
                match sess.mode {
                    OverlayMode::RecordRegion => {
                        screenshot::push_outcome(screenshot::OverlayOutcome {
                            mode: OverlayMode::RecordRegion,
                            selection: Some(rect),
                        });
                        sess.close();
                    }
                    OverlayMode::Screenshot => {
                        sess.selection = Some(rect);
                        sess.scale = self.scale.max(0.5);
                        sess.phase = Phase::Annotating;
                        sess.tool = Tool::Rect;
                        sess.annotations.clear();
                        sess.draft = None;
                        sess.draft_anchor = None;
                        sess.text_anchor = None;
                        sess.refresh_preview();
                        sess.touch();
                    }
                }
            }
            Phase::Annotating => {
                if sess.owner != Some(self.index) {
                    return;
                }
                let Some(sel) = sess.selection else {
                    return;
                };
                let Some((ax, ay)) = sess.draft_anchor.take() else {
                    return;
                };
                let rx = (lx + self.screen_rect.x as f32 - sel.x as f32).clamp(0.0, sel.w as f32);
                let ry = (ly + self.screen_rect.y as f32 - sel.y as f32).clamp(0.0, sel.h as f32);
                let finished = match sess.tool {
                    Tool::Rect | Tool::Mosaic | Tool::Redact => {
                        let rect = PRect::from_points(
                            ax.round() as i32,
                            ay.round() as i32,
                            rx.round() as i32,
                            ry.round() as i32,
                        );
                        if rect.w >= 3 && rect.h >= 3 {
                            Some(match sess.tool {
                                Tool::Mosaic => Annotation::Mosaic { rect, block: 8 },
                                Tool::Redact => Annotation::Redact { rect },
                                _ => Annotation::Rect { rect },
                            })
                        } else {
                            None
                        }
                    }
                    Tool::Arrow => {
                        let dx = rx - ax;
                        let dy = ry - ay;
                        if dx * dx + dy * dy >= 16.0 {
                            Some(Annotation::Arrow {
                                from: (ax, ay),
                                to: (rx, ry),
                            })
                        } else {
                            None
                        }
                    }
                    Tool::Text => None,
                };
                sess.draft = None;
                if let Some(annotation) = finished {
                    sess.annotations.push(annotation);
                    sess.refresh_preview();
                }
                sess.touch();
            }
        }
        drop(sess);
        cx.notify();
    }

    fn select_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_pending_text(window, cx);
        let mut sess = lock(&self.session);
        sess.tool = tool;
        sess.draft = None;
        sess.draft_anchor = None;
        sess.touch();
        drop(sess);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn undo(&mut self, cx: &mut Context<Self>) {
        let mut sess = lock(&self.session);
        if sess.annotations.pop().is_some() {
            sess.refresh_preview();
            sess.touch();
        }
        drop(sess);
        cx.notify();
    }

    fn finish_screenshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_pending_text(window, cx);
        let png = {
            let mut sess = lock(&self.session);
            if sess.closed || sess.phase != Phase::Annotating || sess.owner != Some(self.index) {
                return;
            }
            let bytes = match sess.preview_png.clone() {
                Some(bytes) => bytes,
                None => {
                    let Some(sel) = sess.selection else {
                        return;
                    };
                    let img = screenshot::render_selection(
                        &sess.full,
                        sess.origin,
                        sel,
                        &sess.annotations,
                        sess.scale,
                    );
                    screenshot::encode_png(&img)
                }
            };
            sess.close();
            (bytes, sess.save_dir.clone())
        };
        let (bytes, dir) = png;
        let saved = screenshot::save_png_bytes(&dir, &bytes);
        let copied = crate::files::set_clipboard_image_png(&bytes);
        match (saved, copied) {
            (Ok(path), Ok(())) => {
                crate::logging::info(format!("截图已保存并复制到剪贴板：{}", path.display()))
            }
            (Ok(path), Err(err)) => crate::logging::info(format!(
                "截图已保存：{}；写入剪贴板失败：{err}",
                path.display()
            )),
            (Err(err), Ok(())) => {
                crate::logging::info(format!("截图已复制到剪贴板；保存失败：{err}"))
            }
            (Err(save_err), Err(copy_err)) => crate::logging::info(format!(
                "截图保存失败：{save_err}；写入剪贴板失败：{copy_err}"
            )),
        }
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        lock(&self.session).close();
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.to_ascii_lowercase();
        let mods = &ev.keystroke.modifiers;
        if key == "escape" {
            let mut sess = lock(&self.session);
            if sess.phase == Phase::Annotating && sess.text_anchor.is_some() {
                sess.text_anchor = None;
                sess.draft = None;
                sess.touch();
                drop(sess);
                self.text_input
                    .update(cx, |state, cx| state.set_value("", window, cx));
                self.focus.focus(window, cx);
                cx.notify();
                cx.stop_propagation();
                return;
            }
            sess.close();
            drop(sess);
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if mods.control && key == "z" {
            self.undo(cx);
            cx.stop_propagation();
            return;
        }
        if key == "enter" || (mods.control && (key == "c" || key == "s")) {
            let editing = lock(&self.session).text_anchor.is_some();
            if !editing {
                self.finish_screenshot(window, cx);
                cx.stop_propagation();
            }
        }
    }

    fn toolbar_button(id: &'static str, label: &'static str, active: bool) -> Stateful<Div> {
        div()
            .id(id)
            .h(px(26.))
            .px(px(9.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(11.5))
            .text_color(if active {
                theme::white(0.98)
            } else {
                theme::white(0.82)
            })
            .bg(if active {
                theme::accent()
            } else {
                theme::white(0.10)
            })
            .hover(|s| s.bg(theme::white(0.20)))
            .child(crate::i18n::t(label))
    }
}

impl Render for OverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.clone();
        let snapshot = {
            let sess = lock(&session);
            Snapshot {
                phase: sess.phase,
                mode: sess.mode,
                owner: sess.owner,
                selection: sess.selection,
                tool: sess.tool,
                draft: sess.draft.clone(),
                drag_anchor: sess.drag_anchor,
                drag_cur: sess.drag_cur,
                text_anchor: sess.text_anchor,
                preview_rev: sess.preview_rev,
                notice: sess.notice.clone(),
            }
        };
        if snapshot.phase == Phase::Annotating && snapshot.owner == Some(self.index) {
            if self.preview.as_ref().map(|(rev, _)| *rev) != Some(snapshot.preview_rev) {
                let png = lock(&session).preview_png.clone();
                self.preview = png.map(|bytes| {
                    (
                        snapshot.preview_rev,
                        Arc::new(Image::from_bytes(ImageFormat::Png, bytes)),
                    )
                });
            }
        }
        let window_bounds = window.bounds();
        let win_w = window_bounds.size.width.as_f32().max(1.0);
        let win_h = window_bounds.size.height.as_f32().max(1.0);
        // 以当前渲染尺寸为准同步物理/逻辑比例，避免窗口创建后尺寸变化导致标注框缩放偏移。
        self.scale = (self.screen_rect.w as f32 / win_w).max(0.1);
        let bg_render = self
            .bg_image
            .clone()
            .and_then(|img| img.use_render_image(window, cx));
        let preview_render = self
            .preview
            .as_ref()
            .map(|(_, img)| img.clone())
            .and_then(|img| img.use_render_image(window, cx));
        let screen_rect = self.screen_rect;
        let index = self.index;
        let paint_snap = snapshot.clone();
        let canvas_el = canvas(
            |_, _, _| (),
            move |bounds, _, window, _cx| {
                if let Some(render) = bg_render.clone() {
                    let _ =
                        window.paint_image(bounds, bounds, Corners::all(px(0.)), render, 0, false);
                }
                let bw = bounds.size.width.as_f32().max(1.0);
                let bh = bounds.size.height.as_f32().max(1.0);
                let sx = screen_rect.w as f32 / bw;
                let sy = screen_rect.h as f32 / bh;
                let loc = move |gx: f32, gy: f32| -> (f32, f32) {
                    (
                        (gx - screen_rect.x as f32) / sx,
                        (gy - screen_rect.y as f32) / sy,
                    )
                };
                let quad_bounds = move |x0: f32, y0: f32, x1: f32, y1: f32| -> Bounds<Pixels> {
                    let x0 = x0.clamp(0.0, bw);
                    let x1 = x1.clamp(0.0, bw);
                    let y0 = y0.clamp(0.0, bh);
                    let y1 = y1.clamp(0.0, bh);
                    Bounds::new(
                        point(bounds.origin.x + px(x0), bounds.origin.y + px(y0)),
                        size(px((x1 - x0).max(0.0)), px((y1 - y0).max(0.0))),
                    )
                };
                let active_rect: Option<PRect> = match paint_snap.phase {
                    Phase::Selecting => {
                        if paint_snap.owner == Some(index) {
                            match (paint_snap.drag_anchor, paint_snap.drag_cur) {
                                (Some(a), Some(b)) => {
                                    let r = PRect::from_points(a.0, a.1, b.0, b.1);
                                    (r.w > 0 && r.h > 0).then_some(r)
                                }
                                _ => None,
                            }
                        } else {
                            None
                        }
                    }
                    Phase::Annotating => {
                        if paint_snap.owner == Some(index) {
                            paint_snap.selection
                        } else {
                            None
                        }
                    }
                };
                let accent = theme::accent();
                if let Some(sel) = active_rect {
                    let (x0, y0) = loc(sel.x as f32, sel.y as f32);
                    let (x1, y1) = loc((sel.x + sel.w) as f32, (sel.y + sel.h) as f32);
                    let x0 = x0.clamp(0.0, bw);
                    let x1 = x1.clamp(0.0, bw);
                    let y0 = y0.clamp(0.0, bh);
                    let y1 = y1.clamp(0.0, bh);
                    if y0 > 0.0 {
                        window.paint_quad(fill(quad_bounds(0.0, 0.0, bw, y0), theme::black(0.55)));
                    }
                    if y1 < bh {
                        window.paint_quad(fill(quad_bounds(0.0, y1, bw, bh), theme::black(0.55)));
                    }
                    if x0 > 0.0 {
                        window.paint_quad(fill(quad_bounds(0.0, y0, x0, y1), theme::black(0.55)));
                    }
                    if x1 < bw {
                        window.paint_quad(fill(quad_bounds(x1, y0, bw, y1), theme::black(0.55)));
                    }
                    if paint_snap.phase == Phase::Annotating {
                        if let Some(render) = preview_render.clone() {
                            let target = Bounds::new(
                                point(bounds.origin.x + px(x0), bounds.origin.y + px(y0)),
                                size(px((x1 - x0).max(0.0)), px((y1 - y0).max(0.0))),
                            );
                            let _ = window.paint_image(
                                target,
                                target,
                                Corners::all(px(0.)),
                                render,
                                0,
                                false,
                            );
                        }
                        let t = 2.0;
                        window.paint_quad(fill(quad_bounds(x0, y0, x1, y0 + t), accent));
                        window.paint_quad(fill(quad_bounds(x0, y1 - t, x1, y1), accent));
                        window.paint_quad(fill(quad_bounds(x0, y0, x0 + t, y1), accent));
                        window.paint_quad(fill(quad_bounds(x1 - t, y0, x1, y1), accent));
                        if let Some(draft) = &paint_snap.draft {
                            let sel = paint_snap.selection.unwrap_or(sel);
                            let to_log = move |rx: f32, ry: f32| -> (f32, f32) {
                                loc(sel.x as f32 + rx, sel.y as f32 + ry)
                            };
                            match draft {
                                Annotation::Rect { rect }
                                | Annotation::Mosaic { rect, .. }
                                | Annotation::Redact { rect } => {
                                    let (ax0, ay0) = to_log(rect.x as f32, rect.y as f32);
                                    let (ax1, ay1) =
                                        to_log((rect.x + rect.w) as f32, (rect.y + rect.h) as f32);
                                    let ax0 = ax0.clamp(x0, x1);
                                    let ax1 = ax1.clamp(x0, x1);
                                    let ay0 = ay0.clamp(y0, y1);
                                    let ay1 = ay1.clamp(y0, y1);
                                    match draft {
                                        Annotation::Mosaic { .. } => {
                                            window.paint_quad(fill(
                                                quad_bounds(ax0, ay0, ax1, ay1),
                                                accent.opacity(0.25),
                                            ));
                                        }
                                        Annotation::Redact { .. } => {
                                            window.paint_quad(fill(
                                                quad_bounds(ax0, ay0, ax1, ay1),
                                                theme::black(0.9),
                                            ));
                                        }
                                        _ => {}
                                    }
                                    let t = 1.5;
                                    window.paint_quad(fill(
                                        quad_bounds(ax0, ay0, ax1, ay0 + t),
                                        accent,
                                    ));
                                    window.paint_quad(fill(
                                        quad_bounds(ax0, ay1 - t, ax1, ay1),
                                        accent,
                                    ));
                                    window.paint_quad(fill(
                                        quad_bounds(ax0, ay0, ax0 + t, ay1),
                                        accent,
                                    ));
                                    window.paint_quad(fill(
                                        quad_bounds(ax1 - t, ay0, ax1, ay1),
                                        accent,
                                    ));
                                }
                                Annotation::Arrow { from, to } => {
                                    let (fx, fy) = to_log(from.0, from.1);
                                    let (tx, ty) = to_log(to.0, to.1);
                                    let ox = bounds.origin.x.as_f32();
                                    let oy = bounds.origin.y.as_f32();
                                    let mut builder = PathBuilder::stroke(px(2.5));
                                    builder.move_to(point(px(ox + fx), px(oy + fy)));
                                    builder.line_to(point(px(ox + tx), px(oy + ty)));
                                    if let Ok(path) = builder.build() {
                                        window.paint_path(path, accent);
                                    }
                                    let dx = tx - fx;
                                    let dy = ty - fy;
                                    let len = (dx * dx + dy * dy).sqrt();
                                    if len > 1.0 {
                                        let angle = dy.atan2(dx);
                                        let head = (len * 0.2).clamp(8.0, 20.0);
                                        for sign in [-1.0f32, 1.0f32] {
                                            let a = angle + std::f32::consts::PI + sign * 0.5;
                                            let wx = tx + a.cos() * head;
                                            let wy = ty + a.sin() * head;
                                            let mut wing = PathBuilder::stroke(px(2.5));
                                            wing.move_to(point(px(ox + tx), px(oy + ty)));
                                            wing.line_to(point(px(ox + wx), px(oy + wy)));
                                            if let Ok(path) = wing.build() {
                                                window.paint_path(path, accent);
                                            }
                                        }
                                    }
                                }
                                Annotation::Text { .. } => {}
                            }
                        }
                    } else {
                        let t = 1.5;
                        window.paint_quad(fill(quad_bounds(x0, y0, x1, y0 + t), accent));
                        window.paint_quad(fill(quad_bounds(x0, y1 - t, x1, y1), accent));
                        window.paint_quad(fill(quad_bounds(x0, y0, x0 + t, y1), accent));
                        window.paint_quad(fill(quad_bounds(x1 - t, y0, x1, y1), accent));
                    }
                } else {
                    window.paint_quad(fill(quad_bounds(0.0, 0.0, bw, bh), theme::black(0.45)));
                }
                let _ = paint_snap.mode;
            },
        )
        .size_full();

        let mut root = div()
            .id(SharedString::from(format!("capture-overlay-{}", index)))
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, ev: &MouseDownEvent, window, cx| {
                    view.on_down(ev, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|view, ev: &MouseMoveEvent, _window, cx| {
                view.on_move(ev, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, ev: &MouseUpEvent, _window, cx| {
                    view.on_up(ev, cx);
                }),
            )
            .on_key_down(cx.listener(|view, ev: &KeyDownEvent, window, cx| {
                view.on_key(ev, window, cx);
            }))
            .child(canvas_el);

        if snapshot.phase == Phase::Selecting && snapshot.owner == Some(index) {
            if let (Some(a), Some(b)) = (snapshot.drag_anchor, snapshot.drag_cur) {
                let r = PRect::from_points(a.0, a.1, b.0, b.1);
                if r.w > 0 && r.h > 0 {
                    let lx = (r.x - screen_rect.x) as f32 / self.scale;
                    let ly = (r.y - screen_rect.y) as f32 / self.scale;
                    let lh = r.h as f32 / self.scale;
                    let label_x = (lx + 4.0).clamp(4.0, (win_w - 96.0).max(4.0));
                    let label_y = if ly > 24.0 {
                        ly - 22.0
                    } else {
                        (ly + lh + 4.0).min(win_h - 22.0)
                    };
                    root = root.child(
                        div()
                            .absolute()
                            .left(px(label_x))
                            .top(px(label_y))
                            .px(px(6.))
                            .h(px(18.))
                            .flex()
                            .items_center()
                            .rounded(px(4.))
                            .bg(theme::black(0.65))
                            .text_size(px(11.))
                            .text_color(theme::white(0.95))
                            .child(format!("{} × {}", r.w, r.h)),
                    );
                }
            }
        }

        if snapshot.phase == Phase::Annotating && snapshot.owner == Some(index) {
            if let Some(sel) = snapshot.selection {
                let sel_lx = (sel.x - screen_rect.x) as f32 / self.scale;
                let sel_ly = (sel.y - screen_rect.y) as f32 / self.scale;
                let sel_lw = sel.w as f32 / self.scale;
                let sel_lh = sel.h as f32 / self.scale;
                if let Some((ax, ay)) = snapshot.text_anchor {
                    let tx = (sel_lx + ax / self.scale).clamp(0.0, (win_w - 200.0).max(0.0));
                    let ty = (sel_ly + ay / self.scale).clamp(0.0, (win_h - 30.0).max(0.0));
                    root = root.child(
                        div()
                            .absolute()
                            .left(px(tx))
                            .top(px(ty))
                            .w(px(200.))
                            .h(px(28.))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(
                                Input::new(&self.text_input)
                                    .appearance(false)
                                    .bordered(true)
                                    .w_full()
                                    .h(px(28.))
                                    .px(px(6.))
                                    .text_size(px(12.)),
                            ),
                    );
                }
                let bar_w = 452.0;
                let bar_h = 38.0;
                let bx = (sel_lx + sel_lw - bar_w).clamp(8.0, (win_w - bar_w - 8.0).max(8.0));
                let by = if sel_ly + sel_lh + bar_h + 8.0 <= win_h {
                    sel_ly + sel_lh + 8.0
                } else {
                    (sel_ly - bar_h - 8.0).max(8.0)
                };
                let tool = snapshot.tool;
                let toolbar =
                    div()
                        .id("capture-toolbar")
                        .absolute()
                        .left(px(bx))
                        .top(px(by))
                        .h(px(bar_h))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(10.))
                        .bg(theme::black(0.82))
                        .border_1()
                        .border_color(theme::white(0.16))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            Self::toolbar_button("cap-tool-rect", "矩形", tool == Tool::Rect)
                                .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                    view.select_tool(Tool::Rect, window, cx);
                                })),
                        )
                        .child(
                            Self::toolbar_button("cap-tool-arrow", "箭头", tool == Tool::Arrow)
                                .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                    view.select_tool(Tool::Arrow, window, cx);
                                })),
                        )
                        .child(
                            Self::toolbar_button("cap-tool-text", "文字", tool == Tool::Text)
                                .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                    view.select_tool(Tool::Text, window, cx);
                                })),
                        )
                        .child(
                            Self::toolbar_button("cap-tool-mosaic", "打码", tool == Tool::Mosaic)
                                .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                    view.select_tool(Tool::Mosaic, window, cx);
                                })),
                        )
                        .child(
                            Self::toolbar_button("cap-tool-redact", "涂黑", tool == Tool::Redact)
                                .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                    view.select_tool(Tool::Redact, window, cx);
                                })),
                        )
                        .child(Self::toolbar_button("cap-undo", "撤销", false).on_click(
                            cx.listener(|view, _: &ClickEvent, _window, cx| {
                                view.undo(cx);
                            }),
                        ))
                        .child(Self::toolbar_button("cap-finish", "完成", true).on_click(
                            cx.listener(|view, _: &ClickEvent, window, cx| {
                                view.finish_screenshot(window, cx);
                            }),
                        ))
                        .child(Self::toolbar_button("cap-cancel", "取消", false).on_click(
                            cx.listener(|view, _: &ClickEvent, _window, cx| {
                                view.cancel(cx);
                            }),
                        ));
                root = root.child(toolbar);
            }
        }

        if let Some(notice) = snapshot.notice {
            root = root.child(
                div()
                    .absolute()
                    .left(px(16.))
                    .bottom(px(16.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(theme::black(0.75))
                    .text_size(px(12.))
                    .text_color(theme::white(0.95))
                    .child(notice),
            );
        }

        root
    }
}
