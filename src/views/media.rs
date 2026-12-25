use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use image::{Frame, RgbaImage};

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::manifest::Manifest;
use crate::media::{HwMode, MediaEngine, MediaSnapshot};
use crate::prefs::Prefs;
use crate::theme;

const MEDIA_OPEN_TIMEOUT: Duration = Duration::from_secs(10);

enum DriverEvent {
    Progress(u64, u64),
    Done(Result<PathBuf, String>),
}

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
    /// 无窗口时待释放的帧纹理（shutdown 时入队，下次渲染/打开拿到窗口后调用 drop_image）。
    pending_drop_images: Vec<Arc<RenderImage>>,
    pub last_snapshot: MediaSnapshot,
    pub default_software: bool,
    pub volume: f64,
    pub speed: f64,
    last_seq: u64,
    progress_bounds: Rc<Cell<Option<(f32, f32)>>>,
    /// 驱动缺失标记：驱动下载期间/失败后仍保留在错误页。
    needs_driver: bool,
    driver_download: Option<Receiver<DriverEvent>>,
    driver_progress: Option<(u64, u64)>,
    driver_retry: bool,
}

impl MediaState {
    pub fn new(initial_volume: f64) -> Self {
        Self {
            path: None,
            file_name: "未打开媒体".into(),
            engine: None,
            pending: None,
            open_started: Instant::now(),
            error: None,
            notice: None,
            frame_image: None,
            pending_drop_images: Vec::new(),
            last_snapshot: MediaSnapshot::default(),
            default_software: false,
            volume: initial_volume.clamp(0.0, 100.0),
            speed: 1.0,
            last_seq: 0,
            progress_bounds: Rc::new(Cell::new(None)),
            needs_driver: false,
            driver_download: None,
            driver_progress: None,
            driver_retry: false,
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
        self.needs_driver = false;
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
            } else {
                engine.set_volume(self.volume);
                engine.set_speed(self.speed);
            }
            return;
        }
        let (tx, rx) = mpsc::channel();
        let load_path = path.clone();
        let software = self.default_software;
        match std::thread::Builder::new()
            .name("omall-media-open".into())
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
                engine.set_volume(self.volume);
                engine.set_speed(self.speed);
                self.engine = Some(engine);
                self.needs_driver = false;
                changed = true;
            }
            Some(Ok(Err(e))) => {
                self.pending = None;
                self.needs_driver = e.contains("libmpv-2.dll");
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
        let mut driver_progress = None;
        let mut driver_done: Option<Result<PathBuf, String>> = None;
        let mut driver_disconnected = false;
        if let Some(rx) = &self.driver_download {
            loop {
                match rx.try_recv() {
                    Ok(DriverEvent::Progress(done, total)) => driver_progress = Some((done, total)),
                    Ok(DriverEvent::Done(result)) => {
                        driver_done = Some(result);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        driver_disconnected = true;
                        break;
                    }
                }
            }
        }
        if let Some(p) = driver_progress
            && self.driver_progress != Some(p)
        {
            self.driver_progress = Some(p);
            changed = true;
        }
        if let Some(result) = driver_done {
            self.driver_download = None;
            self.driver_progress = None;
            changed = true;
            match result {
                Ok(_) => {
                    self.error = None;
                    self.needs_driver = false;
                    self.driver_retry = true;
                }
                Err(e) => {
                    self.error = Some(format!("下载驱动失败：{e}"));
                }
            }
        } else if driver_disconnected {
            self.driver_download = None;
            self.driver_progress = None;
            self.error = Some("下载驱动失败：后台线程意外退出".into());
            changed = true;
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

    pub fn is_playing(&self) -> bool {
        let snap = &self.last_snapshot;
        self.engine.is_some() && snap.loaded && !snap.pause && !snap.eof
    }

    pub fn is_active(&self) -> bool {
        self.pending.is_some() || self.engine.is_some() || self.driver_download.is_some()
    }

    pub fn needs_driver(&self) -> bool {
        self.needs_driver
    }

    pub fn is_downloading_driver(&self) -> bool {
        self.driver_download.is_some()
    }

    pub fn driver_button_label(&self) -> String {
        if self.driver_download.is_some() {
            match self.driver_progress {
                Some((done, total)) if total > 0 => {
                    return format!("正在下载驱动 {}%", (done.min(total) * 100 / total));
                }
                Some((done, _)) if done > 0 => {
                    return format!("正在下载驱动 {:.1} MB", done as f64 / (1024.0 * 1024.0));
                }
                _ => return crate::i18n::t("正在下载驱动…").into(),
            }
        }
        crate::i18n::t("下载驱动").into()
    }

    pub fn take_driver_retry(&mut self) -> bool {
        std::mem::take(&mut self.driver_retry)
    }

    pub fn start_driver_download(&mut self) {
        if self.driver_download.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("omall-media-driver".into())
            .spawn(move || {
                let result = crate::media::download_driver(&mut |done, total| {
                    let _ = tx.send(DriverEvent::Progress(done, total));
                });
                let _ = tx.send(DriverEvent::Done(result));
            });
        match spawned {
            Ok(_) => {
                self.driver_download = Some(rx);
                self.driver_progress = Some((0, 0));
                self.error =
                    Some("未找到 libmpv-2.dll，正在从公网开源渠道下载播放引擎驱动…".into());
            }
            Err(e) => {
                self.error = Some(format!("启动驱动下载线程失败：{e}"));
            }
        }
    }

    /// 停止并释放播放引擎（mpv 实例与渲染/事件线程），清空当前媒体状态；下次打开重新创建。
    pub fn shutdown(&mut self, window: &mut Window) {
        self.pending = None;
        self.engine = None;
        self.path = None;
        self.file_name = "未打开媒体".into();
        self.error = None;
        self.notice = None;
        self.needs_driver = false;
        self.driver_download = None;
        self.driver_progress = None;
        self.driver_retry = false;
        if let Some(old) = self.frame_image.take() {
            self.pending_drop_images.push(old);
        }
        for old in self.pending_drop_images.drain(..) {
            let _ = window.drop_image(old);
        }
        self.last_snapshot = MediaSnapshot::default();
        self.last_seq = 0;
    }

    pub fn sync_frame(&mut self, window: &mut Window) {
        if !self.pending_drop_images.is_empty() {
            for old in self.pending_drop_images.drain(..) {
                let _ = window.drop_image(old);
            }
        }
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
        if frame.width > 0
            && frame.height > 0
            && frame.bgra.len() == expected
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

    pub fn volume_step(&mut self, delta: f64, cx: &mut App) {
        self.volume = (self.volume + delta).clamp(0.0, 100.0);
        if let Some(engine) = &self.engine {
            engine.set_volume(self.volume);
        }
        let mut prefs = cx.global::<Prefs>().clone();
        if (prefs.media_volume - self.volume).abs() > 0.01 {
            prefs.media_volume = self.volume;
            crate::settings::commit_prefs(cx, &prefs);
        }
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed.clamp(0.25, 4.0);
        if let Some(engine) = &self.engine {
            engine.set_speed(self.speed);
        }
    }

    pub fn cycle_speed(&mut self) {
        const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
        let next = SPEEDS
            .iter()
            .copied()
            .find(|v| *v > self.speed + 0.001)
            .unwrap_or(SPEEDS[0]);
        self.set_speed(next);
        self.notice = Some(format!("播放速度：{next:.2}x"));
    }

    pub fn open_subtitle(&mut self, path: &Path) {
        let Some(engine) = &self.engine else {
            self.notice = Some("请先打开媒体再加载字幕".into());
            return;
        };
        match engine.add_subtitle(path) {
            Ok(()) => {
                self.notice = Some(format!(
                    "已加载字幕：{}",
                    path.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                ))
            }
            Err(e) => self.notice = Some(format!("加载字幕失败：{e}")),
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
            crate::i18n::t("音频解码").into()
        } else {
            "—".into()
        }
    } else if snap.hwdec_current.is_empty() || snap.hwdec_current == "no" {
        if snap.hw_mode == HwMode::Software {
            "软件解码".into()
        } else if snap.loaded {
            crate::i18n::t("软件解码（回退）").into()
        } else {
            "—".into()
        }
    } else {
        format!("{} · {}", crate::i18n::t("硬件解码"), snap.hwdec_current)
    }
}

impl Omall {
    pub fn render_media(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.media.sync_frame(window);
        if self.media.take_driver_retry()
            && let Some(path) = self.media.path.clone()
        {
            self.media.open(path, window);
            self.media.notice = Some("驱动已下载，正在重新加载媒体".into());
        }
        let manifest: &Manifest = &self.manifests.media;
        let style = cx.global::<Prefs>().style_for("media", manifest.style());
        let fields = manifest.status_fields();

        let palette = theme::view_colors(&style, 0x08090c, 0x14171e, 0x252a35);
        let canvas_bg = palette.canvas;
        let panel_bg = palette.panel;
        let ink = palette.ink;
        let muted = palette.muted;
        let accent = palette.accent;
        let line = palette.line;
        let hover_bg = if theme::is_dark() {
            theme::white(0.10)
        } else {
            theme::black(0.06)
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
                    crate::i18n::t("纯音频").into()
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
                    .text_size(theme::text_meta())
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
            .gap(theme::space_lg())
            .px(px(14.))
            .bg(panel_bg)
            .border_t_1()
            .border_color(line)
            .children(status_fields)
            .when_some(notice, |d, n| {
                d.child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(accent)
                        .child(n),
                )
            })
            .child(div().flex_1());

        if let Some(err) = error {
            let needs_driver = self.media.needs_driver();
            let downloading = self.media.is_downloading_driver();
            let button_label: String = if needs_driver {
                self.media.driver_button_label()
            } else {
                "打开媒体".to_string()
            };
            let open_btn = div()
                .id("media-error-open")
                .mt(theme::space_xs())
                .h(px(32.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(theme::radius_xs())
                .cursor_pointer()
                .bg(theme::success())
                .text_size(theme::text_meta())
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::hex(0xffffff))
                .when(downloading, |s| s.opacity(0.55))
                .when(!downloading, move |s| {
                    s.hover(move |s| s.bg(theme::success_press()))
                })
                .child(button_label)
                .when(!downloading, |d| {
                    d.on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        if this.media.needs_driver() {
                            this.media.start_driver_download();
                        } else {
                            this.handle_command("media.open", window, cx);
                        }
                        cx.notify();
                    }))
                });
            let inner = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .px(theme::space_xl())
                .bg(canvas_bg)
                .child(assets::icon(Icon::Media, 34., muted))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("无法播放媒体")),
                )
                .child(
                    div()
                        .max_w(px(640.))
                        .text_size(theme::text_ui())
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
                .gap(theme::space_sm())
                .bg(canvas_bg)
                .child(assets::icon(Icon::Media, 36., muted))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("打开音视频文件")),
                )
                .child(
                    div()
                        .text_size(theme::text_ui())
                        .text_color(muted)
                        .child(crate::i18n::t("支持 MP4 / MKV / MOV / AVI / WebM 与 MP3 / FLAC / WAV / AAC 等常见格式")),
                )
                .child(
                    div()
                        .id("media-open-btn")
                        .mt(px(6.))
                        .h(px(32.))
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .rounded(theme::radius_sm())
                        .cursor_pointer()
                        .bg(accent.opacity(0.14))
                        .text_size(theme::text_label())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(accent)
                        .hover(move |s| s.bg(accent.opacity(0.22)))
                        .child(crate::i18n::t("打开媒体"))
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
                (crate::i18n::t("正在加载媒体…").to_string(), String::new())
            } else if snap.width <= 0 || snap.height <= 0 {
                let codec = snap.audio_codec.trim();
                let state = crate::i18n::t(if snap.pause { "已暂停" } else { "播放中" });
                (
                    "音频播放".to_string(),
                    if codec.is_empty() {
                        format!("{file_name} · {state}")
                    } else {
                        format!("{file_name} · {codec} · {state}")
                    },
                )
            } else {
                (crate::i18n::t("正在准备画面…").to_string(), String::new())
            };
            div()
                .size_full()
                .bg(canvas_bg)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(theme::space_md())
                .child(
                    div()
                        .w(px(88.))
                        .h(px(88.))
                        .rounded(px(24.))
                        .bg(theme::accent_soft())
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
                        .text_size(theme::text_label())
                        .text_color(muted)
                        .child(headline),
                )
                .when(!detail.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(theme::text_meta())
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
                .rounded(theme::radius_sm())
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
            .rounded(theme::radius_sm())
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .text_size(theme::text_body())
            .text_color(muted)
            .child("−")
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.media.volume_step(-5.0, cx);
                cx.notify();
            }));
        let vol_up = div()
            .id("media-btn-vol-up")
            .w(px(26.))
            .h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::radius_sm())
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .text_size(theme::text_body())
            .text_color(muted)
            .child("+")
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.media.volume_step(5.0, cx);
                cx.notify();
            }));

        let bounds_probe = {
            let pb = progress_bounds.clone();
            canvas(
                |_, _, _| (),
                move |bounds, _, _, _| {
                    pb.set(Some((bounds.origin.x.as_f32(), bounds.size.width.as_f32())));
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
            (crate::i18n::t("软解").to_string(), false)
        } else if !snap.hwdec_current.is_empty() && snap.hwdec_current != "no" {
            (format!("硬解 · {}", snap.hwdec_current), true)
        } else {
            (crate::i18n::t("硬解优先").to_string(), false)
        };
        let speed_pill = div()
            .id("media-speed-toggle")
            .h(px(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .rounded(theme::radius_sm())
            .cursor_pointer()
            .border_1()
            .border_color(line)
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(if (self.media.speed - 1.0).abs() > 0.01 {
                accent
            } else {
                muted
            })
            .hover(move |s| s.bg(hover_bg))
            .child(format!("{:.2}x", self.media.speed))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.media.cycle_speed();
                cx.notify();
            }));
        let hw_pill = div()
            .id("media-hw-toggle")
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(theme::radius_sm())
            .cursor_pointer()
            .border_1()
            .border_color(if hw_active {
                accent.opacity(0.45)
            } else {
                line
            })
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(if hw_active { accent } else { muted })
            .when(hw_active, |d| d.bg(theme::accent_soft()))
            .hover(move |s| s.bg(hover_bg))
            .child(hw_label)
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.media.toggle_hw();
                cx.notify();
            }));
        let fullscreen_btn = ctrl_btn("media-btn-fullscreen", Icon::Fullscreen, ink).on_click(
            cx.listener(|_this, _: &ClickEvent, window, cx| {
                crate::fullscreen::toggle(window);
                cx.notify();
            }),
        );

        let time_text = |v: String| {
            div()
                .flex_shrink_0()
                .text_size(theme::text_meta())
                .text_color(muted)
                .child(v)
        };
        let controls = div()
            .h(px(54.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(theme::space_md())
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
            .child(speed_pill)
            .child(hw_pill)
            .child(fullscreen_btn);

        card.child(div().flex_1().min_h_0().child(viewport))
            .child(controls)
            .child(status_bar)
            .into_any_element()
    }
}
