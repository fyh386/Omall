use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use image::{Frame, RgbaImage};

use crate::app::OneSoft;
use crate::assets::{self, Icon};
use crate::manifest::Manifest;
use crate::media::{HwMode, MediaEngine, MediaSnapshot};
use crate::theme;

const MEDIA_OPEN_TIMEOUT: Duration = Duration::from_secs(10);

pub struct MediaState {
    pub path: Option<PathBuf>,
    pub file_name: String,
    pub engine: Option<MediaEngine>,
    /// 首次打开时在后台线程加载 libmpv 并初始化引擎，避免阻塞 UI 线程。
    pending: Option<Receiver<Result<MediaEngine, String>>>,
    open_started: Instant,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub frame_image: Option<Arc<RenderImage>>,
    pub last_snapshot: MediaSnapshot,
    pub default_software: bool,
    last_seq: u64,
    progress_bounds: Rc<Cell<Option<(f32, f32)>>>,
}

impl MediaState {
    pub fn new() -> Self {
        Self {
            path: None,
            file_name: "未打开媒体".into(),
            engine: None,
            pending: None,
            open_started: Instant::now(),
            error: None,
            notice: None,
            frame_image: None,
            last_snapshot: MediaSnapshot::default(),
            default_software: false,
            last_seq: 0,
            progress_bounds: Rc::new(Cell::new(None)),
        }
    }

    pub fn open(&mut self, path: PathBuf, window: &mut Window) {
        self.path = Some(path.clone());
        self.file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "媒体文件".into());
        self.error = None;
        self.notice = None;
        self.last_snapshot = MediaSnapshot::default();
        self.last_seq = 0;
        if let Some(old) = self.frame_image.take() {
            let _ = window.drop_image(old);
        }
        self.pending = None;
        if let Some(engine) = &self.engine {
            let desired = if self.default_software {
                HwMode::Software
            } else {
                HwMode::Auto
            };
            if engine.snapshot().hw_mode != desired {
                let _ = engine.set_hw_mode(desired);
            }
            if let Err(e) = engine.load(&path) {
                self.error = Some(format!("打开媒体失败：{e}"));
            }
            return;
        }
        let (tx, rx) = mpsc::channel();
        let load_path = path.clone();
        let software = self.default_software;
        match std::thread::Builder::new()
            .name("onesoft-media-open".into())
            .spawn(move || {
                let result = match MediaEngine::new() {
                    Ok(engine) => {
                        if software {
                            let _ = engine.set_hw_mode(HwMode::Software);
                        }
                        match engine.load(&load_path) {
                            Ok(()) => Ok(engine),
                            Err(e) => Err(format!("打开媒体失败：{e}")),
                        }
                    }
                    Err(e) => Err(format!("无法启动播放引擎：{e}")),
                };
                let _ = tx.send(result);
            }) {
            Ok(_) => {
                self.pending = Some(rx);
                self.open_started = Instant::now();
            }
            Err(e) => {
                self.error = Some(format!("启动媒体打开线程失败：{e}"));
            }
        }
    }

    pub fn snapshot(&mut self) -> MediaSnapshot {
        if let Some(engine) = &self.engine {
            self.last_snapshot = engine.snapshot();
        }
        self.last_snapshot.clone()
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        match self.pending.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(Ok(engine))) => {
                self.pending = None;
                self.engine = Some(engine);
                changed = true;
            }
            Some(Ok(Err(e))) => {
                self.pending = None;
                self.error = Some(e);
                changed = true;
            }
            Some(Err(TryRecvError::Empty)) => {
                if self.open_started.elapsed() >= MEDIA_OPEN_TIMEOUT {
                    self.pending = None;
                    self.error = Some("打开媒体超时：播放引擎初始化未完成".into());
                    changed = true;
                }
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.pending = None;
                self.error = Some("打开媒体失败：播放引擎线程意外退出".into());
                changed = true;
            }
            None => {}
        }
        let Some(engine) = &self.engine else {
            return changed;
        };
        let snap = engine.snapshot();
        let mut state_changed = snap != self.last_snapshot;
        if state_changed {
            self.last_snapshot = snap;
        }
        if engine.frame_generation() != self.last_seq {
            state_changed = true;
        }
        changed || state_changed
    }

    pub fn stop_if_playing(&self) {
        if let Some(engine) = &self.engine {
            let snap = engine.snapshot();
            if snap.loaded && !snap.pause && !snap.eof {
                engine.stop();
            }
        }
    }

    pub fn sync_frame(&mut self, window: &mut Window) {
        let Some(engine) = &self.engine else {
            return;
        };
        if engine.frame_generation() == self.last_seq {
            return;
        }
        let Some(frame) = engine.latest_frame(self.last_seq) else {
            return;
        };
        self.last_seq = frame.seq;
        if let Some(old) = self.frame_image.take() {
            let _ = window.drop_image(old);
        }
        let expected = frame.width as usize * frame.height as usize * 4;
        if frame.width > 0 && frame.height > 0 && frame.bgra.len() == expected
            && let Some(image) = RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
        {
            self.frame_image = Some(Arc::new(RenderImage::new(vec![Frame::new(image)])));
        }
    }

    pub fn toggle_play(&mut self) {
        if let Some(engine) = &self.engine {
            engine.toggle_pause();
        }
    }

    pub fn stop(&mut self) {
        if let Some(engine) = &self.engine {
            engine.stop();
        }
    }

    pub fn toggle_mute(&mut self) {
        if let Some(engine) = &self.engine {
            engine.toggle_mute();
        }
    }

    pub fn volume_step(&mut self, delta: f64) {
        if let Some(engine) = &self.engine {
            let volume = engine.snapshot().volume + delta;
            engine.set_volume(volume);
        }
    }

    pub fn seek_ratio(&mut self, ratio: f32) {
        if let Some(engine) = &self.engine {
            let snap = engine.snapshot();
            if snap.duration > 0.0 {
                engine.seek((ratio.clamp(0.0, 1.0) as f64) * snap.duration);
            }
        }
    }

    pub fn toggle_hw(&mut self) {
        let Some(engine) = &self.engine else {
            return;
        };
        match engine.toggle_hw_mode() {
            Ok(HwMode::Software) => self.notice = Some("已切换为软件解码".into()),
            Ok(HwMode::Auto) => {
                self.notice = Some("已切换为硬件解码优先（不可用时自动回退软件解码）".into())
            }
            Err(e) => self.notice = Some(format!("切换解码模式失败：{e}")),
        }
    }
}

fn format_time(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "00:00".into();
    }
    let total = secs.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn codec_status(snap: &MediaSnapshot) -> String {
    let video = snap.video_codec.trim();
    let audio = snap.audio_codec.trim();
    match (video.is_empty(), audio.is_empty()) {
        (false, false) => format!("{video} · {audio}"),
        (false, true) => video.to_string(),
        (true, false) => audio.to_string(),
        (true, true) => "—".into(),
    }
}

fn decoder_status(snap: &MediaSnapshot) -> String {
    if snap.width <= 0 || snap.height <= 0 {
        if snap.loaded {
            "音频解码".into()
        } else {
            "—".into()
        }
    } else if snap.hwdec_current.is_empty() || snap.hwdec_current == "no" {
        if snap.hw_mode == HwMode::Software {
            "软件解码".into()
        } else if snap.loaded {
            "软件解码（回退）".into()
        } else {
            "—".into()
        }
    } else {
        format!("硬件解码 · {}", snap.hwdec_current)
    }
}

impl OneSoft {
    pub fn render_media(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.media.sync_frame(window);
        let manifest: &Manifest = &self.manifests.media;
        let style = manifest.style().clone();
        let fields = manifest.status_fields();

        let (canvas_bg, panel_bg, ink, muted, accent, line, hover_bg) = if theme::is_dark() {
            (
                theme::parse_hex(&style.canvas, theme::hex(0x08090c)),
                theme::parse_hex(&style.panel, theme::hex(0x14171e)),
                theme::parse_hex(&style.ink, theme::ink()),
                theme::parse_hex(&style.muted, theme::ink2()),
                theme::parse_hex(&style.accent, theme::accent()),
                theme::parse_hex(&style.line, theme::hex(0x252a35)),
                theme::white(1.0).opacity(0.10),
            )
        } else {
            (
                theme::card(),
                theme::window_bg(),
                theme::ink(),
                theme::ink2(),
                theme::accent(),
                theme::stroke(),
                theme::black(0.06),
            )
        };

        let snap = self.media.snapshot();
        let error = self.media.error.clone().or_else(|| snap.error.clone());
        let notice = self.media.notice.clone();
        let file_name = self.media.file_name.clone();
        let has_media = self.media.path.is_some();
        let frame_image = self.media.frame_image.clone();
        let progress_bounds = self.media.progress_bounds.clone();

        let duration = snap.duration.max(0.0);
        let position = snap.time_pos.clamp(0.0, duration.max(0.0));
        let ratio = if duration > 0.0 {
            (position / duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let playing = snap.loaded && !snap.pause && !snap.eof;
        let play_icon = if playing { Icon::Pause } else { Icon::Play };

        let card = div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(canvas_bg)
            .overflow_hidden();

        let field_value = |field: &str| -> Option<String> {
            match field {
                "resolution" => Some(if snap.width > 0 && snap.height > 0 {
                    format!("{} × {}", snap.width, snap.height)
                } else if snap.loaded {
                    "纯音频".into()
                } else {
                    "—".into()
                }),
                "codec" => Some(codec_status(&snap)),
                "hwdec" => Some(decoder_status(&snap)),
                "duration" => Some(format_time(duration)),
                _ => None,
            }
        };
        let status_fields: Vec<AnyElement> = fields
            .iter()
            .filter_map(|f| field_value(f))
            .map(|v| {
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(v)
                    .into_any_element()
            })
            .collect();
        let status_bar = div()
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(14.))
            .bg(panel_bg)
            .border_t_1()
            .border_color(line)
            .children(status_fields)
            .when_some(notice, |d, n| {
                d.child(div().text_size(px(11.5)).text_color(accent).child(n))
            })
            .child(div().flex_1());

        if let Some(err) = error {
            let open_btn = div()
                .id("media-error-open")
                .mt(px(4.))
                .h(px(32.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .bg(accent.opacity(0.14))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(accent)
                .hover(move |s| s.bg(accent.opacity(0.22)))
                .child("打开媒体")
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.handle_command("media.open", window, cx);
                }));
            let inner = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .px(px(24.))
                .bg(canvas_bg)
                .child(assets::icon(Icon::Media, 34., muted))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child("无法播放媒体"),
                )
                .child(
                    div()
                        .max_w(px(640.))
                        .text_size(px(12.))
                        .line_height(relative(1.6))
                        .text_color(muted)
                        .child(err),
                )
                .child(open_btn);
            return card.child(inner).child(status_bar).into_any_element();
        }

        if !has_media {
            let empty = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .bg(canvas_bg)
                .child(assets::icon(Icon::Media, 36., muted))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child("打开音视频文件"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child("支持 MP4 / MKV / MOV / AVI / WebM 与 MP3 / FLAC / WAV / AAC 等常见格式"),
                )
                .child(
                    div()
                        .id("media-open-btn")
                        .mt(px(6.))
                        .h(px(32.))
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .bg(accent.opacity(0.14))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(accent)
                        .hover(move |s| s.bg(accent.opacity(0.22)))
                        .child("打开媒体")
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.handle_command("media.open", window, cx);
                        })),
                );
            return card.child(empty).child(status_bar).into_any_element();
        }

        // ---- 画面区域 ----
        let viewport: AnyElement = if let Some(render_image) = frame_image {
            let frame_size = render_image.size(0);
            let img_w = frame_size.width.0 as f32;
            let img_h = frame_size.height.0 as f32;
            let paint_image = render_image.clone();
            let canvas_el = canvas(
                |_, _, _| (),
                move |bounds, _, window, _cx| {
                    let render = paint_image.clone();
                    if img_w <= 0. || img_h <= 0. {
                        return;
                    }
                    let bw = bounds.size.width.as_f32();
                    let bh = bounds.size.height.as_f32();
                    if bw <= 1. || bh <= 1. {
                        return;
                    }
                    let pad = 12.0;
                    let fit = ((bw - pad * 2.) / img_w)
                        .min((bh - pad * 2.) / img_h)
                        .max(0.01);
                    let dw = img_w * fit;
                    let dh = img_h * fit;
                    let ox = bounds.left() + px((bw - dw) / 2.);
                    let oy = bounds.top() + px((bh - dh) / 2.);
                    let img_bounds = Bounds::new(point(ox, oy), size(px(dw), px(dh)));
                    let _ = window.paint_image(
                        bounds,
                        img_bounds,
                        Corners::all(px(4.)),
                        render,
                        0,
                        false,
                    );
                },
            )
            .size_full();
            div()
                .size_full()
                .bg(canvas_bg)
                .child(canvas_el)
                .into_any_element()
        } else {
            let (headline, detail) = if !snap.loaded {
                ("正在加载媒体…".to_string(), String::new())
            } else if snap.width <= 0 || snap.height <= 0 {
                let codec = snap.audio_codec.trim();
                let state = if snap.pause { "已暂停" } else { "播放中" };
                (
                    "音频播放".to_string(),
                    if codec.is_empty() {
                        format!("{file_name} · {state}")
                    } else {
                        format!("{file_name} · {codec} · {state}")
                    },
                )
            } else {
                ("正在准备画面…".to_string(), String::new())
            };
            div()
                .size_full()
                .bg(canvas_bg)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .child(
                    div()
                        .w(px(88.))
                        .h(px(88.))
                        .rounded(px(24.))
                        .bg(accent.opacity(0.12))
                        .border_1()
                        .border_color(accent.opacity(0.28))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(Icon::Media, 42., accent)),
                )
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(file_name.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(muted)
                        .child(headline),
                )
                .when(!detail.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted.opacity(0.85))
                            .child(detail),
                    )
                })
                .into_any_element()
        };

        // ---- 播放控制栏 ----
        let ctrl_btn = |id: &'static str, icon: Icon, color: Hsla| {
            div()
                .id(id)
                .w(px(34.))
                .h(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .child(assets::icon(icon, 17., color))
        };
        let play_btn = ctrl_btn("media-btn-play", play_icon, accent).on_click(cx.listener(
            |this, _: &ClickEvent, _window, cx| {
                this.media.toggle_play();
                cx.notify();
            },
        ));
        let stop_btn = ctrl_btn("media-btn-stop", Icon::Stop, ink).on_click(cx.listener(
            |this, _: &ClickEvent, _window, cx| {
                this.media.stop();
                cx.notify();
            },
        ));
        let mute_icon = if snap.mute || snap.volume <= 0.1 {
            Icon::Mute
        } else {
            Icon::Volume
        };
        let mute_btn = ctrl_btn("media-btn-mute", mute_icon, ink).on_click(cx.listener(
            |this, _: &ClickEvent, _window, cx| {
                this.media.toggle_mute();
                cx.notify();
            },
        ));
        let vol_down = div()
            .id("media-btn-vol-down")
            .w(px(26.))
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .text_size(px(13.))
            .text_color(muted)
            .child("−")
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.media.volume_step(-5.0);
                cx.notify();
            }));
        let vol_up = div()
            .id("media-btn-vol-up")
            .w(px(26.))
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .text_size(px(13.))
            .text_color(muted)
            .child("+")
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.media.volume_step(5.0);
                cx.notify();
            }));

        let bounds_probe = {
            let pb = progress_bounds.clone();
            canvas(
                |_, _, _| (),
                move |bounds, _, _, _| {
                    pb.set(Some((
                        bounds.origin.x.as_f32(),
                        bounds.size.width.as_f32(),
                    )));
                },
            )
            .absolute()
            .left_0()
            .top_0()
            .size_full()
        };
        let progress = div()
            .id("media-progress")
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(22.))
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    if let Some((x, w)) = this.media.progress_bounds.get()
                        && w > 1.0
                    {
                        let frac = ((ev.position.x.as_f32() - x) / w).clamp(0., 1.);
                        this.media.seek_ratio(frac);
                        cx.notify();
                    }
                }),
            )
            .child(bounds_probe)
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(5.))
                    .rounded_full()
                    .bg(line)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .h_full()
                            .w(relative(ratio.max(0.001)))
                            .rounded_full()
                            .bg(accent),
                    ),
            );

        let (hw_label, hw_active) = if snap.hw_mode == HwMode::Software {
            ("软解".to_string(), false)
        } else if !snap.hwdec_current.is_empty() && snap.hwdec_current != "no" {
            (format!("硬解 · {}", snap.hwdec_current), true)
        } else {
            ("硬解优先".to_string(), false)
        };
        let hw_pill = div()
            .id("media-hw-toggle")
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .cursor_pointer()
            .border_1()
            .border_color(if hw_active {
                accent.opacity(0.45)
            } else {
                line
            })
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if hw_active { accent } else { muted })
            .when(hw_active, |d| d.bg(accent.opacity(0.14)))
            .hover(move |s| s.bg(hover_bg))
            .child(hw_label)
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.media.toggle_hw();
                cx.notify();
            }));
        let fullscreen_btn =
            ctrl_btn("media-btn-fullscreen", Icon::Fullscreen, ink).on_click(cx.listener(
                |_this, _: &ClickEvent, window, _cx| {
                    window.toggle_fullscreen();
                },
            ));

        let time_text = |v: String| {
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(muted)
                .child(v)
        };
        let controls = div()
            .h(px(54.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .bg(panel_bg)
            .border_t_1()
            .border_color(line)
            .child(play_btn)
            .child(stop_btn)
            .child(time_text(format_time(position)))
            .child(progress)
            .child(time_text(format_time(duration)))
            .child(mute_btn)
            .child(vol_down)
            .child(vol_up)
            .child(hw_pill)
            .child(fullscreen_btn);

        card.child(div().flex_1().min_h_0().child(viewport))
            .child(controls)
            .child(status_bar)
            .into_any_element()
    }
}
