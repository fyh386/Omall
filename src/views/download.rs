use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::download::{DownloadManager, TaskInfo, TaskKind, TaskStatus};
use crate::large_text;
use crate::prefs::Prefs;
use crate::theme;

const SPEED_PRESETS: &[(Option<u64>, &str)] = &[
    (None, "不限速"),
    (Some(512 * 1024), "512 KB/s"),
    (Some(1024 * 1024), "1 MB/s"),
    (Some(2 * 1024 * 1024), "2 MB/s"),
    (Some(5 * 1024 * 1024), "5 MB/s"),
    (Some(10 * 1024 * 1024), "10 MB/s"),
];

const POLL_INTERVAL: Duration = Duration::from_millis(120);

#[derive(Clone)]
pub struct DownloadTaskUi {
    pub info: TaskInfo,
    pub speed: f64,
}

pub struct DownloadState {
    pub manager: DownloadManager,
    pub input: Entity<InputState>,
    pub save_dir: PathBuf,
    pub tasks: Rc<Vec<DownloadTaskUi>>,
    pub notice: Option<String>,
    pub file_name: String,
    speed_samples: HashMap<u64, (u64, Instant)>,
    last_poll: Instant,
    last_version: u64,
    network_proxy: Option<String>,
    network_headers: Vec<String>,
    engine_connections: u16,
    engine_max_concurrent: u16,
    engine_trackers: Vec<String>,
    engine_bt_port: Option<u16>,
    engine_peer_limit: Option<usize>,
}

fn default_download_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(profile).join("Downloads");
        if p.parent().is_some() {
            return p;
        }
    }
    Prefs::dir().join("downloads")
}

fn format_speed(bps: f64) -> String {
    if bps >= 1024.0 * 1024.0 {
        format!("{:.2} MB/s", bps / 1048576.0)
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        format!("{bps:.0} B/s")
    }
}

fn format_eta(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "--:--".into();
    }
    let s = secs.floor() as u64;
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let ss = s % 60;
    if h > 0 {
        format!("{h}:{m:02}:{ss:02}")
    } else {
        format!("{m:02}:{ss:02}")
    }
}

fn task_meta_text(info: &TaskInfo, speed: f64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if info.total > 0 {
        let pct = (info.done as f64 / info.total as f64 * 100.0).min(100.0);
        parts.push(format!(
            "{} / {} · {:.0}%",
            large_text::format_size(info.done),
            large_text::format_size(info.total),
            pct
        ));
    } else if info.total_units > 0 {
        parts.push(crate::i18n::chunk_progress(
            info.done_units.min(info.total_units),
            info.total_units,
            &large_text::format_size(info.done),
        ));
    } else {
        parts.push(crate::i18n::downloaded(&large_text::format_size(info.done)));
    }
    if info.status == TaskStatus::Downloading && speed > 1.0 {
        parts.push(format_speed(speed));
        if info.total > info.done {
            let eta = (info.total - info.done) as f64 / speed;
            if eta.is_finite() && eta < 86400.0 * 7.0 {
                parts.push(crate::i18n::remaining(&format_eta(eta)));
            }
        }
    }
    if info.status == TaskStatus::Downloading && info.connections > 0 {
        parts.push(crate::i18n::connections(info.connections as usize));
    }
    parts.join(" · ")
}

impl DownloadState {
    pub fn new(window: &mut Window, cx: &mut Context<Omall>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t(
                "粘贴 http(s) 链接 / m3u8 视频链接 / magnet 磁力链接，或选择 .torrent 种子",
            ))
        });
        let prefs = cx.global::<Prefs>();
        let save_dir = prefs
            .download_dir
            .as_ref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_download_dir);
        let network_proxy = prefs.download_proxy.clone();
        let network_headers = prefs.download_headers.clone();
        let manager = DownloadManager::new();
        manager.configure_network(network_proxy.clone(), network_headers.clone());
        manager.configure_engine(
            prefs.download_connections as usize,
            prefs.download_max_concurrent as usize,
        );
        manager.configure_bt(
            prefs.download_trackers.clone(),
            prefs.download_bt_port,
            prefs.download_bt_peer_limit,
        );
        let last_version = manager.version();
        Self {
            manager,
            input,
            save_dir,
            tasks: Rc::new(Vec::new()),
            notice: None,
            file_name: "下载管理".into(),
            speed_samples: HashMap::new(),
            last_poll: Instant::now() - Duration::from_secs(1),
            last_version,
            network_proxy,
            network_headers,
            engine_connections: prefs.download_connections,
            engine_max_concurrent: prefs.download_max_concurrent,
            engine_trackers: prefs.download_trackers.clone(),
            engine_bt_port: prefs.download_bt_port,
            engine_peer_limit: prefs.download_bt_peer_limit,
        }
    }

    /// 进入下载视图时调用：首次载入 downloads.json（启动期不读盘），再刷新任务快照。
    pub fn activate(&mut self) {
        self.manager.ensure_loaded();
        self.refresh();
    }

    pub fn refresh(&mut self) -> bool {
        let snap = self.manager.snapshot();
        let now = Instant::now();
        let mut samples = HashMap::new();
        let mut out = Vec::with_capacity(snap.len());
        for info in snap {
            let prev_speed = self
                .tasks
                .iter()
                .find(|t| t.info.id == info.id)
                .map(|t| t.speed)
                .unwrap_or(0.0);
            let mut speed = 0.0;
            if info.status == TaskStatus::Downloading {
                if let Some((prev_done, prev_t)) = self.speed_samples.get(&info.id) {
                    let dt = now.duration_since(*prev_t).as_secs_f64();
                    if dt >= 0.02 {
                        let inst =
                            info.done.saturating_sub(*prev_done) as f64 / dt;
                        speed = if prev_speed > 0.0 {
                            prev_speed * 0.45 + inst * 0.55
                        } else {
                            inst
                        };
                    } else {
                        speed = prev_speed;
                    }
                }
            }
            samples.insert(info.id, (info.done, now));
            out.push(DownloadTaskUi { info, speed });
        }
        let changed = out.len() != self.tasks.len()
            || out
                .iter()
                .zip(self.tasks.iter())
                .any(|(a, b)| a.info != b.info || (a.speed - b.speed).abs() > 0.5);
        self.speed_samples = samples;
        self.tasks = Rc::new(out);
        self.last_version = self.manager.version();
        changed
    }

    pub fn is_active(&self) -> bool {
        self.tasks.iter().any(|t| t.info.status.is_active())
    }

    /// UI 定时轮询：写入持久化状态并按 120ms 节流刷新任务快照。
    pub fn poll(&mut self) -> bool {
        self.manager.poll();
        if self.last_poll.elapsed() < POLL_INTERVAL {
            return false;
        }
        self.last_poll = Instant::now();
        let active = self.tasks.iter().any(|t| t.info.status.is_active());
        if !active && self.manager.version() == self.last_version {
            return false;
        }
        let changed = self.refresh();
        let active = self.tasks.iter().any(|t| t.info.status.is_active());
        changed || active
    }

    /// 暂停所有进行中的下载任务并持久化状态（功能关闭或关闭下载标签时调用）。
    pub fn stop_all(&mut self) {
        self.manager.pause_all();
        self.manager.poll();
        self.refresh();
    }

    pub fn add_from_input(&mut self, window: &mut Window, cx: &mut App) {
        let raw = self.input.read(cx).value().to_string();
        match self.manager.add(&raw, &self.save_dir) {
            Ok(_) => {
                self.notice = Some("已添加下载任务".into());
                self.input
                    .update(cx, |state, cx| state.set_value("", window, cx));
            }
            Err(e) => self.notice = Some(e),
        }
        self.refresh();
    }

    pub fn add_torrent_file(&mut self, path: &Path) {
        match self.manager.add_torrent_file(path, &self.save_dir) {
            Ok(_) => self.notice = Some("已添加种子任务".into()),
            Err(e) => self.notice = Some(e),
        }
        self.refresh();
    }

    pub fn open_torrent(&mut self, path: &Path) {
        if let Some(name) = path.file_name() {
            self.file_name = name.to_string_lossy().to_string();
        }
        self.add_torrent_file(path);
    }

    pub fn set_save_dir(&mut self, dir: std::path::PathBuf, cx: &mut App) {
        self.save_dir = dir.clone();
        let mut prefs = cx.global::<Prefs>().clone();
        prefs.download_dir = Some(dir.to_string_lossy().to_string());
        crate::settings::commit_prefs(cx, &prefs);
        self.notice = Some(format!("保存目录已改为：{}", dir.display()));
    }

    /// 设置页修改默认保存目录 / 下载网络配置后同步到下载视图（返回是否有变化）。
    pub fn sync_defaults(&mut self, prefs: &Prefs) -> bool {
        let mut changed = false;
        if self.network_proxy != prefs.download_proxy
            || self.network_headers != prefs.download_headers
        {
            self.network_proxy = prefs.download_proxy.clone();
            self.network_headers = prefs.download_headers.clone();
            self.manager
                .configure_network(self.network_proxy.clone(), self.network_headers.clone());
            self.notice = Some("下载代理 / 请求头配置已更新（对新任务与继续任务生效）".into());
            changed = true;
        }
        if self.engine_connections != prefs.download_connections
            || self.engine_max_concurrent != prefs.download_max_concurrent
        {
            self.engine_connections = prefs.download_connections;
            self.engine_max_concurrent = prefs.download_max_concurrent;
            self.manager.configure_engine(
                self.engine_connections as usize,
                self.engine_max_concurrent as usize,
            );
            self.notice = Some("下载并发连接数 / 同时任务数已更新".into());
            changed = true;
        }
        if self.engine_trackers != prefs.download_trackers
            || self.engine_bt_port != prefs.download_bt_port
            || self.engine_peer_limit != prefs.download_bt_peer_limit
        {
            self.engine_trackers = prefs.download_trackers.clone();
            self.engine_bt_port = prefs.download_bt_port;
            self.engine_peer_limit = prefs.download_bt_peer_limit;
            self.manager.configure_bt(
                self.engine_trackers.clone(),
                self.engine_bt_port,
                self.engine_peer_limit,
            );
            self.notice = Some("BT Tracker / 端口 / 对端上限设置已更新".into());
            changed = true;
        }
        let Some(dir) = prefs
            .download_dir
            .as_ref()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
        else {
            return changed;
        };
        if self.save_dir != dir {
            self.save_dir = dir;
            self.notice = Some(format!(
                "默认保存目录已更新：{}",
                self.save_dir.display()
            ));
            changed = true;
        }
        changed
    }

    pub fn speed_limit_label(&self) -> String {
        let cur = self.manager.speed_limit();
        SPEED_PRESETS
            .iter()
            .find(|(v, _)| *v == cur)
            .map(|(_, label)| (*label).to_string())
            .unwrap_or_else(|| cur.map(|v| format_speed(v as f64)).unwrap_or_else(|| "不限速".into()))
    }

    pub fn cycle_speed_limit(&mut self) {
        let cur = self.manager.speed_limit();
        let idx = SPEED_PRESETS
            .iter()
            .position(|(v, _)| *v == cur)
            .unwrap_or(0);
        let next = (idx + 1) % SPEED_PRESETS.len();
        self.manager.set_speed_limit(SPEED_PRESETS[next].0);
        self.notice = Some(format!("下载限速：{}", SPEED_PRESETS[next].1));
    }
}

#[derive(Clone, Copy)]
enum TaskAction {
    Toggle,
    Stop,
    Remove,
    DeleteFiles,
}

fn completed_target(info: &TaskInfo) -> PathBuf {
    if !info.output_path.is_empty() {
        PathBuf::from(&info.output_path)
    } else {
        PathBuf::from(&info.save_dir).join(&info.name)
    }
}

fn action_button(
    task_id: u64,
    key: &'static str,
    label: &'static str,
    fg: Hsla,
    bg: Hsla,
    action: TaskAction,
    cx: &mut Context<Omall>,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("dl-{task_id}-{key}")))
        .h(px(24.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .cursor_pointer()
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .bg(bg)
        .hover(|s| s.opacity(0.8))
        .child(crate::i18n::t(label))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            match action {
                TaskAction::Toggle => {
                    let Some(task) = this
                        .download
                        .tasks
                        .iter()
                        .find(|t| t.info.id == task_id)
                    else {
                        return;
                    };
                    match task.info.status {
                        TaskStatus::Downloading | TaskStatus::Queued => {
                            this.download.manager.pause(task_id);
                        }
                        TaskStatus::Completed => {}
                        _ => this.download.manager.resume(task_id),
                    }
                }
                TaskAction::Stop => this.download.manager.stop(task_id),
                TaskAction::Remove => {
                    this.download.notice = Some(
                        match this.download.manager.delete_task(task_id, false) {
                            Ok(()) => "已从列表移除任务（保留文件）".into(),
                            Err(e) => format!("移除失败：{e}"),
                        },
                    );
                }
                TaskAction::DeleteFiles => {
                    this.download.notice = Some(
                        match this.download.manager.delete_task(task_id, true) {
                            Ok(()) => "已删除任务并清理下载文件".into(),
                            Err(e) => format!("删除失败：{e}"),
                        },
                    );
                }
            }
            this.download.refresh();
            cx.notify();
        }))
}

impl Omall {
    pub fn render_download(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest = &self.manifests.download;
        let style = cx.global::<Prefs>().style_for("download", manifest.style());
        let fields = manifest.status_fields();
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let soft = colors.soft;
        let danger = theme::danger();

        let tasks = self.download.tasks.clone();
        let save_dir_text = self.download.save_dir.to_string_lossy().to_string();
        let notice = self.download.notice.clone();
        let limit_label = self.download.speed_limit_label();
        let total_speed: f64 = tasks.iter().map(|t| t.speed).sum();
        let active_count = tasks.iter().filter(|t| t.info.status.is_active()).count();

        let make_btn = |id: &'static str, label: &'static str, primary: bool| {
            let (bg, hover_bg, fg, border) = if primary {
                (
                    theme::hex(0x1f883d),
                    theme::hex(0x1a7f37),
                    theme::hex(0xffffff),
                    theme::hex(0x1f883d),
                )
            } else {
                (theme::panel_bg(), theme::card(), ink, line)
            };
            div()
                .id(id)
                .h(px(30.))
                .px(px(10.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .rounded(px(6.))
                .border_1()
                .border_color(border)
                .cursor_pointer()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .bg(bg)
                .hover(move |s| s.bg(hover_bg))
                .child(crate::i18n::t(label))
        };

        // ---- 新建下载栏 ----
        let input_el = div().flex_1().min_w_0().child(
            Input::new(&self.download.input)
                .appearance(false)
                .bordered(true)
                .w_full()
                .h(px(32.))
                .px(px(9.))
                .text_size(px(11.5)),
        );
        let add_btn = make_btn("download-add", "下载", true).on_click(
            cx.listener(|this, _: &ClickEvent, window, cx| {
                this.download.add_from_input(window, cx);
                cx.notify();
            }),
        );
        let pick_torrent = make_btn("download-pick-torrent", "选择种子", false).on_click(
            cx.listener(|_this, _: &ClickEvent, window, cx| {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(crate::i18n::t("BitTorrent 种子"), &["torrent"])
                    },
                    |picked, this, _window, cx| {
                        if let Some(path) = picked {
                            this.download.add_torrent_file(&path);
                            cx.notify();
                        }
                    },
                );
            }),
        );
        let new_bar = div()
            .h(px(44.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .bg(toolbar_bg)
            .border_b_1()
            .border_color(line)
            .child(input_el)
            .child(add_btn)
            .child(pick_torrent);

        let choose_dir_btn = make_btn("download-choose-dir", "更改目录", false)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                let start = this.download.save_dir.clone();
                crate::dialog::pick_folder(
                    window,
                    cx,
                    move |dialog| {
                        dialog
                            .set_title(crate::i18n::t("选择下载保存目录"))
                            .set_directory(start)
                    },
                    |picked, this, _window, cx| {
                        if let Some(dir) = picked {
                            this.download.set_save_dir(dir, cx);
                            cx.notify();
                        }
                    },
                );
            }));
        let speed_pill = div()
            .id("download-speed-limit")
            .h(px(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .cursor_pointer()
            .border_1()
            .border_color(line)
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .bg(theme::panel_bg())
            .hover(|s| s.bg(theme::card()))
            .child(crate::i18n::speed_limit(&crate::i18n::s(&limit_label)))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.download.cycle_speed_limit();
                cx.notify();
            }));
        let dir_bar = div()
            .h(px(36.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .bg(toolbar_bg)
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(crate::i18n::t("保存到")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.5))
                    .text_color(ink)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(save_dir_text),
            )
            .child(choose_dir_btn)
            .child(speed_pill);

        // ---- 任务列表 ----
        let mut rows: Vec<AnyElement> = Vec::new();
        for ui in tasks.iter() {
            let info = &ui.info;
            let id = info.id;
            let status = info.status;
            let speed = ui.speed;
            let ratio = if status == TaskStatus::Completed {
                1.0
            } else if info.total > 0 {
                (info.done as f32 / info.total as f32).clamp(0.0, 1.0)
            } else if info.total_units > 0 {
                (info.done_units as f32 / info.total_units as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let bar_ratio = if status.is_active() && info.total == 0 && info.total_units == 0 {
                0.25
            } else {
                ratio
            };
            let (status_fg, status_bg) = match status {
                TaskStatus::Downloading | TaskStatus::Queued => (accent, accent.opacity(0.14)),
                TaskStatus::Completed => (accent, accent.opacity(0.14)),
                TaskStatus::Failed => (danger, danger.opacity(0.12)),
                _ => (muted, soft),
            };
            let meta = task_meta_text(info, speed);
            let mut actions: Vec<AnyElement> = Vec::new();
            if !info.selecting {
                match status {
                    TaskStatus::Downloading | TaskStatus::Queued => {
                        actions.push(action_button(
                            id,
                            "toggle",
                            "暂停",
                            ink,
                            soft,
                            TaskAction::Toggle,
                            cx,
                        )
                        .into_any_element());
                        actions.push(action_button(
                            id,
                            "stop",
                            "停止",
                            ink,
                            soft,
                            TaskAction::Stop,
                            cx,
                        )
                        .into_any_element());
                    }
                    TaskStatus::Paused | TaskStatus::Stopped | TaskStatus::Failed => {
                        actions.push(action_button(
                            id,
                            "toggle",
                            "开始",
                            accent,
                            accent.opacity(0.14),
                            TaskAction::Toggle,
                            cx,
                        )
                        .into_any_element());
                        if status == TaskStatus::Paused {
                            actions.push(action_button(
                                id,
                                "stop",
                                "停止",
                                ink,
                                soft,
                                TaskAction::Stop,
                                cx,
                            )
                            .into_any_element());
                        }
                    }
                    TaskStatus::Completed => {}
                }
            }
            actions.push(
                action_button(id, "remove", "移除", muted, soft, TaskAction::Remove, cx)
                    .into_any_element(),
            );
            if !info.output_path.is_empty() || matches!(info.kind, TaskKind::Torrent | TaskKind::Magnet)
            {
                actions.push(
                    action_button(
                        id,
                        "delete",
                        "删文件",
                        danger,
                        danger.opacity(0.10),
                        TaskAction::DeleteFiles,
                        cx,
                    )
                    .into_any_element(),
                );
            }
            let mut path_text = if info.output_path.is_empty() {
                crate::i18n::save_to(&info.save_dir)
            } else {
                crate::i18n::save_to(&info.output_path)
            };
            if status == TaskStatus::Completed {
                path_text.push_str(&format!(" · {}", crate::i18n::t("双击在文件管理中定位")));
            }
            let target_click = completed_target(info);
            let can_reveal = status == TaskStatus::Completed;
            let selection_panel = if info.selecting {
                let files = info.torrent_files.clone();
                let total = files.len();
                let selected_count = files.iter().filter(|f| f.selected).count();
                let mut file_rows: Vec<AnyElement> = Vec::new();
                for f in files.iter().take(200) {
                    let fid = f.index;
                    let on = f.selected;
                    let name = f.path.clone();
                    let size = large_text::format_size(f.size);
                    file_rows.push(
                        div()
                            .id(SharedString::from(format!("dl-file-{id}-{fid}")))
                            .h(px(24.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .hover(|s| s.bg(soft))
                            .child(
                                div()
                                    .w(px(14.))
                                    .h(px(14.))
                                    .flex_shrink_0()
                                    .rounded(px(3.))
                                    .border_1()
                                    .border_color(if on { accent } else { line })
                                    .bg(if on { accent } else { paper })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(10.))
                                    .text_color(theme::white(1.0))
                                    .child(if on { "✓" } else { "" }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .text_color(ink)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.5))
                                    .text_color(muted)
                                    .child(size),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.download
                                    .manager
                                    .set_torrent_file_selected(id, fid, !on);
                                this.download.refresh();
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                let hint = if total > 200 {
                    format!("共 {total} 个文件，仅展示前 200 个")
                } else {
                    format!("共 {total} 个文件")
                };
                let small_btn = |key: &'static str, label: &'static str, fg: Hsla, bg: Hsla| {
                    div()
                        .id(SharedString::from(format!("dl-sel-{key}-{id}")))
                        .h(px(24.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .bg(bg)
                        .hover(|s| s.opacity(0.8))
                        .child(crate::i18n::t(label))
                };
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .p(px(8.))
                        .rounded(px(8.))
                        .bg(toolbar_bg)
                        .border_1()
                        .border_color(line)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(ink)
                                        .child(format!(
                                            "选择要下载的文件：已选 {selected_count}/{total}"
                                        )),
                                )
                                .child(div().flex_1())
                                .child(small_btn("all", "全选", ink, soft).on_click(
                                    cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                        this.download.manager.set_all_torrent_files(id, true);
                                        this.download.refresh();
                                        cx.notify();
                                    }),
                                ))
                                .child(small_btn("none", "全不选", ink, soft).on_click(
                                    cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                        this.download.manager.set_all_torrent_files(id, false);
                                        this.download.refresh();
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    small_btn("start", "开始下载", accent, accent.opacity(0.16))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _window, cx| {
                                                match this
                                                    .download
                                                    .manager
                                                    .start_torrent_selection(id)
                                                {
                                                    Ok(()) => {
                                                        this.download.notice =
                                                            Some("已按所选文件开始下载".into())
                                                    }
                                                    Err(e) => this.download.notice = Some(e),
                                                }
                                                this.download.refresh();
                                                cx.notify();
                                            },
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(muted)
                                .child(format!("{hint}，取消勾选的文件不会下载")),
                        )
                        .child(
                            div()
                                .max_h(px(180.))
                                .overflow_y_scrollbar()
                                .flex()
                                .flex_col()
                                .children(file_rows),
                        ),
                )
            } else {
                None
            };
            rows.push(
                div()
                    .id(SharedString::from(format!("dl-task-{id}")))
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .p(px(12.))
                    .rounded(px(10.))
                    .bg(soft)
                    .border_1()
                    .border_color(line)
                    .when(can_reveal, |d| d.cursor_pointer())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            if ev.click_count >= 2 && can_reveal {
                                let enabled = cx.global::<Prefs>().layout.files.enabled;
                                if !enabled {
                                    this.download.notice = Some(
                                        "文件管理功能已关闭，请在 设置 → 界面布局 中开启".into(),
                                    );
                                } else {
                                    this.menu_open = false;
                                    this.files.ensure_started();
                                    if this.files.reveal_path(&target_click, window, cx) {
                                        this.show_files_tab(window, cx);
                                        this.download.notice = Some(format!(
                                            "已在文件管理中定位：{}",
                                            target_click.display()
                                        ));
                                    }
                                }
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .bg(accent.opacity(0.13))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(accent)
                                    .child(info.kind.label()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ink)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(info.name.clone()),
                            )
                            .child(
                                div()
                                    .px(px(7.))
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .bg(status_bg)
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(status_fg)
                                    .child(if info.selecting {
                                        "选择文件"
                                    } else {
                                        status.label()
                                    }),
                            )
                            .children(actions),
                    )
                    .child(
                        div()
                            .h(px(6.))
                            .w_full()
                            .rounded_full()
                            .bg(line.opacity(0.65))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(if status == TaskStatus::Failed {
                                        danger
                                    } else {
                                        accent
                                    })
                                    .w(relative(if status == TaskStatus::Completed {
                                        1.0
                                    } else {
                                        bar_ratio.max(0.002)
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(meta)
                            .when_some(info.error.clone(), |d, err| {
                                d.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(danger)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(err),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(muted.opacity(0.85))
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(path_text),
                    )
                    .when_some(selection_panel, |d, panel| d.child(panel))
                    .into_any_element(),
            );
        }
        let list_body: AnyElement = if rows.is_empty() {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(assets::icon(Icon::Download, 36., muted))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("暂无下载任务")),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(crate::i18n::t("支持 HTTP/HTTPS 链接、m3u8 视频链接、magnet 磁力链接与 .torrent 种子文件")),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(rows)
                .into_any_element()
        };
        let list = div()
            .id("download-list")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .p(px(12.))
            .child(list_body);

        // ---- 状态栏 ----
        let dt = self.download.manager.speed_limit();
        let limit_text = SPEED_PRESETS
            .iter()
            .find(|(v, _)| *v == dt)
            .map(|(_, l)| crate::i18n::s(l))
            .unwrap_or_else(|| "不限速".into());
        let field_text = |field: &str| -> Option<String> {
            match field {
                "tasks" => Some(crate::i18n::task_count(tasks.len())),
                "active" => Some(crate::i18n::active_tasks(active_count)),
                "speed" => Some(crate::i18n::total_speed(&format_speed(total_speed))),
                "connections" => Some(crate::i18n::connections(
                    tasks
                        .iter()
                        .filter(|t| t.info.status == TaskStatus::Downloading)
                        .map(|t| t.info.connections as usize)
                        .sum(),
                )),
                "limit" => Some(crate::i18n::speed_limit(&limit_text)),
                _ => None,
            }
        };
        let status_items: Vec<AnyElement> = fields
            .iter()
            .filter_map(|f| field_text(f))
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
            .bg(toolbar_bg)
            .border_t_1()
            .border_color(line)
            .children(status_items)
            .when_some(notice, |d, n| {
                d.child(div().flex_1()).child(
                    div()
                        .text_size(px(11.5))
                        .text_color(accent)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(n),
                )
            });

        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden()
            .child(new_bar)
            .child(dir_bar)
            .child(list)
            .child(status_bar)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::completed_target;
    use crate::download::{TaskInfo, TaskKind, TaskStatus};
    use std::path::PathBuf;

    #[test]
    fn completed_target_prefers_output_path_and_falls_back_to_save_dir() {
        let mut info = TaskInfo {
            id: 1,
            kind: TaskKind::Http,
            name: "a.txt".into(),
            source: "http://x/a.txt".into(),
            save_dir: r"C:\Users\demo\Downloads".into(),
            output_path: String::new(),
            status: TaskStatus::Completed,
            error: None,
            created_at: 0,
            done: 1,
            total: 1,
            done_units: 0,
            total_units: 0,
            connections: 0,
            selecting: false,
            torrent_files: Vec::new(),
        };
        assert_eq!(
            completed_target(&info),
            PathBuf::from(r"C:\Users\demo\Downloads\a.txt")
        );
        info.output_path = r"D:\out\b.bin".into();
        assert_eq!(completed_target(&info), PathBuf::from(r"D:\out\b.bin"));
    }
}
