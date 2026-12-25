//! 剪贴板下载确认弹窗：单文件 / 多文件种子列表参考 Xunlei「新建任务」布局，
//! 确认下载内容、保存目录与勾选文件后再创建下载任务。

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::clipboard::DownloadCandidate;
use crate::download::TaskKind;
use crate::large_text;
use crate::theme;

const PROBE_CONNECT_SECS: u64 = 5;
const PROBE_TOTAL_SECS: u64 = 8;
const MULTI_LIST_RENDER_LIMIT: usize = 200;

#[derive(Clone)]
pub struct PromptFile {
    pub index: usize,
    pub path: String,
    pub size: u64,
    pub selected: bool,
}

struct ProbeMsg {
    key: String,
    name: Option<String>,
    size: Option<u64>,
    ext: Option<String>,
}

pub struct DownloadPromptState {
    pub candidate: DownloadCandidate,
    pub name: String,
    pub ext: String,
    pub size: Option<u64>,
    pub save_dir: PathBuf,
    pub files: Vec<PromptFile>,
    pub probing: bool,
    probe_rx: Option<Receiver<ProbeMsg>>,
    pub notice: Option<String>,
}

fn url_basename(raw: &str) -> Option<String> {
    let u = url::Url::parse(raw).ok()?;
    let seg = u.path_segments()?.rfind(|s| !s.is_empty())?;
    let name = percent_encoding::percent_decode_str(seg)
        .decode_utf8_lossy()
        .to_string();
    if name.trim().is_empty() {
        None
    } else {
        Some(name)
    }
}

fn ext_of(name: &str) -> String {
    std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default()
}

fn parse_disposition_filename(value: &str) -> Option<String> {
    for part in value.split(';') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix("filename*=") {
            let encoded = rest.split('\'').nth(2).unwrap_or(rest);
            let name = percent_encoding::percent_decode_str(encoded)
                .decode_utf8_lossy()
                .trim()
                .to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    for part in value.split(';') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix("filename=") {
            let name = rest.trim().trim_matches('"').trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn probe_source(key: String, source: String) -> Option<ProbeMsg> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    rt.block_on(async move {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(PROBE_CONNECT_SECS))
            .timeout(Duration::from_secs(PROBE_TOTAL_SECS))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .ok()?;
        let resp = client.head(&source).send().await.ok()?;
        if !resp.status().is_success() {
            return Some(ProbeMsg {
                key,
                name: None,
                size: None,
                ext: None,
            });
        }
        let size = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        let name = resp
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_disposition_filename)
            .or_else(|| url_basename(resp.url().as_str()));
        let ext = name.as_deref().map(ext_of).filter(|e| !e.is_empty());
        Some(ProbeMsg {
            key,
            name,
            size,
            ext,
        })
    })
}

fn start_probe(key: String, source: String) -> Receiver<ProbeMsg> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("omall-clipboard-probe".into())
        .spawn(move || {
            let msg = probe_source(key.clone(), source).unwrap_or(ProbeMsg {
                key,
                name: None,
                size: None,
                ext: None,
            });
            let _ = tx.send(msg);
        });
    rx
}

impl Omall {
    pub fn open_download_prompt(&mut self, candidate: DownloadCandidate, cx: &mut Context<Self>) {
        if self.download_prompt.is_some() {
            return;
        }
        let save_dir = if self.download.save_dir.as_os_str().is_empty() {
            fallback_download_dir()
        } else {
            self.download.save_dir.clone()
        };
        let files: Vec<PromptFile> =
            if candidate.kind == TaskKind::Torrent && candidate.files.len() > 1 {
                candidate
                    .files
                    .iter()
                    .map(|f| PromptFile {
                        index: f.index,
                        path: f.path.clone(),
                        size: f.size,
                        selected: true,
                    })
                    .collect()
            } else {
                Vec::new()
            };
        let mut name = candidate.name.clone();
        let mut ext = candidate.ext.clone();
        let mut size = candidate.size;
        if candidate.kind == TaskKind::Torrent && candidate.files.len() == 1 {
            let f = &candidate.files[0];
            name = f.path.clone();
            size = Some(f.size);
            ext = ext_of(&name);
        }
        let source_is_http =
            candidate.source.starts_with("http://") || candidate.source.starts_with("https://");
        let probe = if (matches!(candidate.kind, TaskKind::Http | TaskKind::M3u8)
            || (candidate.kind == TaskKind::Torrent && files.is_empty()))
            && source_is_http
        {
            Some(start_probe(candidate.key.clone(), candidate.source.clone()))
        } else {
            None
        };
        if ext.is_empty() {
            ext = ext_of(&name);
        }
        let probing = probe.is_some();
        self.download_prompt = Some(DownloadPromptState {
            candidate,
            name,
            ext,
            size,
            save_dir,
            files,
            probing,
            probe_rx: probe,
            notice: None,
        });
        self.close_prompt_reset_keys();
        cx.notify();
    }

    fn close_prompt_reset_keys(&mut self) {
        self.more_menu_open = false;
        self.view_context_menu = None;
        self.app_tab_menu = None;
    }

    pub fn cancel_download_prompt(&mut self, cx: &mut Context<Self>) {
        self.download_prompt = None;
        cx.notify();
    }

    pub fn confirm_download_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut prompt) = self.download_prompt.take() else {
            return;
        };
        let selected: Vec<usize> = prompt
            .files
            .iter()
            .filter(|f| f.selected)
            .map(|f| f.index)
            .collect();
        if !prompt.files.is_empty() && selected.is_empty() {
            prompt.notice = Some(crate::i18n::t("请至少选择一个文件").to_string());
            self.download_prompt = Some(prompt);
            cx.notify();
            return;
        }
        let result = if prompt.files.is_empty() {
            self.download
                .manager
                .add(&prompt.candidate.source, &prompt.save_dir)
        } else {
            self.download.manager.add_with_selection(
                &prompt.candidate.source,
                &prompt.save_dir,
                Some(&selected),
            )
        };
        match result {
            Ok(_) => {
                let name = prompt.name.clone();
                self.show_download_tab(window, cx);
                self.download.activate();
                self.download.refresh();
                self.download.notice = Some(format!(
                    "{}：{}",
                    crate::i18n::t("已从剪贴板添加下载任务"),
                    name
                ));
                cx.notify();
            }
            Err(e) => {
                prompt.notice = Some(format!("{}：{e}", crate::i18n::t("添加下载失败")));
                self.download_prompt = Some(prompt);
                cx.notify();
            }
        }
    }

    pub fn poll_download_prompt(&mut self) -> bool {
        let Some(prompt) = self.download_prompt.as_ref() else {
            return false;
        };
        let Some(rx) = prompt.probe_rx.as_ref() else {
            return false;
        };
        let msg = match rx.try_recv() {
            Ok(msg) => Some(msg),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                if let Some(p) = self.download_prompt.as_mut() {
                    p.probing = false;
                    p.probe_rx = None;
                }
                return true;
            }
        };
        let Some(msg) = msg else {
            return false;
        };
        if let Some(p) = self.download_prompt.as_mut() {
            if p.candidate.key == msg.key {
                if let Some(name) = msg.name
                    && !name.trim().is_empty()
                {
                    p.name = name;
                    if let Some(ext) = msg.ext {
                        p.ext = ext;
                    }
                }
                if let Some(size) = msg.size {
                    p.size = Some(size);
                }
            }
            p.probing = false;
            p.probe_rx = None;
        }
        true
    }

    pub fn render_download_prompt_modal(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(prompt) = self.download_prompt.as_ref() else {
            return div().into_any_element();
        };
        let card_bg = theme::card();
        let panel = theme::panel_bg();
        let line = theme::stroke();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let soft = theme::hover_strong();
        let muted = theme::ink2();

        let multi = !prompt.files.is_empty();
        let card_width = if multi { 660.0 } else { 560.0 };

        let close_btn = div()
            .id("dlprompt-close")
            .w(px(26.))
            .h(px(26.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::radius_sm())
            .cursor_pointer()
            .text_size(px(17.))
            .text_color(ink2)
            .hover(|s| s.bg(soft).text_color(ink))
            .child("×")
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.cancel_download_prompt(cx);
            }));

        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .w(px(34.))
                    .h(px(34.))
                    .rounded(theme::radius_md())
                    .bg(accent.opacity(0.14))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(assets::icon(Icon::Download, 18., accent)),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(15.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink)
                    .child(crate::i18n::t("新建下载任务")),
            )
            .child(close_btn);

        let content: AnyElement = if multi {
            let total = prompt.files.len();
            let selected_count = prompt.files.iter().filter(|f| f.selected).count();
            let selected_size: u64 = prompt
                .files
                .iter()
                .filter(|f| f.selected)
                .map(|f| f.size)
                .sum();
            let all_selected = selected_count == total;
            let toggle_all = div()
                .id("dlprompt-select-all")
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    if let Some(p) = this.download_prompt.as_mut() {
                        let next = !p.files.iter().all(|f| f.selected);
                        for f in &mut p.files {
                            f.selected = next;
                        }
                    }
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(14.))
                        .h(px(14.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(if all_selected { accent } else { line })
                        .bg(if all_selected { accent } else { panel })
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(theme::text_micro())
                        .text_color(theme::white(1.0))
                        .child(if all_selected { "✓" } else { "" }),
                )
                .child(
                    div()
                        .text_size(theme::text_ui())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .child(crate::i18n::t("全选")),
                );
            let mut file_rows: Vec<AnyElement> = Vec::new();
            for (pos, f) in prompt
                .files
                .iter()
                .take(MULTI_LIST_RENDER_LIMIT)
                .enumerate()
            {
                let on = f.selected;
                let size_text = large_text::format_size(f.size);
                let path = f.path.clone();
                file_rows.push(
                    div()
                        .id(SharedString::from(format!("dlprompt-file-{pos}")))
                        .h(px(26.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .gap(theme::space_sm())
                        .rounded(theme::radius_xs())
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
                                .bg(if on { accent } else { panel })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(theme::text_micro())
                                .text_color(theme::white(1.0))
                                .child(if on { "✓" } else { "" }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(theme::text_ui())
                                .text_color(ink)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(path),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(theme::text_meta())
                                .text_color(muted)
                                .child(size_text),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            if let Some(p) = this.download_prompt.as_mut()
                                && let Some(file) = p.files.get_mut(pos)
                            {
                                file.selected = !file.selected;
                            }
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            let summary = crate::i18n::prompt_selected_summary(
                selected_count,
                total,
                &large_text::format_size(selected_size),
            );
            let hint = if total > MULTI_LIST_RENDER_LIMIT {
                crate::i18n::prompt_file_limit(total, MULTI_LIST_RENDER_LIMIT)
            } else if prompt.candidate.kind == TaskKind::Magnet {
                String::new()
            } else {
                crate::i18n::t("取消勾选的文件不会下载").to_string()
            };
            div()
                .flex()
                .flex_col()
                .gap(theme::space_sm())
                .p(theme::space_md())
                .rounded(theme::radius_md())
                .bg(card_bg)
                .border_1()
                .border_color(line)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(toggle_all)
                        .child(
                            div()
                                .text_size(theme::text_ui())
                                .text_color(ink2)
                                .child(summary),
                        ),
                )
                .when(!hint.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(theme::text_caption())
                            .text_color(muted)
                            .child(hint),
                    )
                })
                .child(
                    div()
                        .id("dlprompt-file-list")
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .children(file_rows),
                )
                .into_any_element()
        } else {
            let ext_label: String = prompt
                .ext
                .to_uppercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(4)
                .collect();
            let tile_child: AnyElement = if prompt.candidate.kind == TaskKind::Magnet {
                assets::icon(Icon::Magnet, 24., accent).into_any_element()
            } else if ext_label.is_empty() {
                assets::icon(Icon::Download, 24., accent).into_any_element()
            } else {
                div()
                    .text_size(theme::text_ui())
                    .font_weight(FontWeight::BOLD)
                    .text_color(accent)
                    .child(ext_label.clone())
                    .into_any_element()
            };
            let meta_text = match prompt.candidate.kind {
                TaskKind::Magnet => crate::i18n::t("磁力链接 · 获取元数据后可选择文件").to_string(),
                TaskKind::M3u8 => {
                    let size = prompt.size.map(large_text::format_size).unwrap_or_default();
                    if size.is_empty() {
                        crate::i18n::t("m3u8 视频链接").to_string()
                    } else {
                        format!("{} · {size}", crate::i18n::t("m3u8 视频链接"))
                    }
                }
                TaskKind::Torrent
                    if prompt.files.is_empty() && prompt.candidate.files.is_empty() =>
                {
                    let size = prompt
                        .size
                        .map(large_text::format_size)
                        .unwrap_or_else(|| crate::i18n::t("大小未知").to_string());
                    format!("{} · {size}", crate::i18n::t("种子文件"))
                }
                _ => {
                    if let Some(size) = prompt.size {
                        large_text::format_size(size)
                    } else if prompt.probing {
                        crate::i18n::t("大小检测中…").to_string()
                    } else {
                        crate::i18n::t("大小未知").to_string()
                    }
                }
            };
            let type_badge = if ext_label.is_empty() {
                crate::i18n::t("文件").to_string()
            } else {
                ext_label
            };
            div()
                .p(px(14.))
                .rounded(theme::radius_md())
                .bg(card_bg)
                .border_1()
                .border_color(line)
                .flex()
                .items_center()
                .gap(px(14.))
                .child(
                    div()
                        .w(px(52.))
                        .h(px(52.))
                        .flex_shrink_0()
                        .rounded(theme::radius_lg())
                        .bg(theme::accent_soft())
                        .border_1()
                        .border_color(line)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(tile_child),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(
                            div()
                                .text_size(theme::text_body())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(prompt.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .text_color(ink2)
                                .child(meta_text),
                        ),
                )
                .child(
                    div()
                        .px(px(7.))
                        .py(px(3.))
                        .rounded(theme::radius_xs())
                        .bg(soft)
                        .text_size(theme::text_caption())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink2)
                        .child(type_badge),
                )
                .into_any_element()
        };

        let dir_text = prompt.save_dir.display().to_string();
        let start_dir = prompt.save_dir.clone();
        let change_dir = div()
            .id("dlprompt-change-dir")
            .h(px(26.))
            .px(px(9.))
            .flex()
            .items_center()
            .rounded(theme::radius_xs())
            .cursor_pointer()
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(accent)
            .bg(accent.opacity(0.14))
            .hover(|s| s.bg(accent.opacity(0.22)))
            .child(crate::i18n::t("更改目录"))
            .on_click(cx.listener(move |_this, _: &ClickEvent, window, cx| {
                let start = start_dir.clone();
                crate::dialog::pick_folder(
                    window,
                    cx,
                    move |dialog| {
                        let mut dialog = dialog.set_title(crate::i18n::t("选择下载保存目录"));
                        if start.is_dir() {
                            dialog = dialog.set_directory(&start);
                        }
                        dialog
                    },
                    |picked, this, _window, cx| {
                        if let Some(dir) = picked
                            && let Some(p) = this.download_prompt.as_mut()
                        {
                            p.save_dir = dir;
                            p.notice = None;
                        }
                        cx.notify();
                    },
                );
            }));
        let dir_section = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(ink2)
                    .child(crate::i18n::t("下载到")),
            )
            .child(
                div()
                    .h(px(40.))
                    .px(theme::space_md())
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .rounded(theme::radius_md())
                    .bg(card_bg)
                    .border_1()
                    .border_color(line)
                    .child(assets::icon(Icon::Drive, 15., ink2))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_ui())
                            .text_color(ink)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(dir_text),
                    )
                    .child(change_dir),
            );

        let notice = prompt.notice.as_ref().map(|msg| {
            div()
                .text_size(theme::text_meta())
                .text_color(theme::danger())
                .child(msg.clone())
                .into_any_element()
        });

        let cancel_btn = div()
            .id("dlprompt-later")
            .h(px(36.))
            .px(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::radius_md())
            .cursor_pointer()
            .bg(soft)
            .text_size(theme::text_label())
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .hover(|s| s.bg(theme::stroke()))
            .child(crate::i18n::t("稍后查看"))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.cancel_download_prompt(cx);
            }));
        let confirm_btn = div()
            .id("dlprompt-download")
            .h(px(36.))
            .px(px(22.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::radius_md())
            .cursor_pointer()
            .bg(accent)
            .text_size(theme::text_label())
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::white(1.0))
            .hover(|s| s.opacity(0.88))
            .child(crate::i18n::t("立即下载"))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.confirm_download_prompt(window, cx);
            }));

        let card = div()
            .id("download-prompt-card")
            .w(px(card_width))
            .max_h(px(640.))
            .p(px(20.))
            .rounded(theme::radius_xl())
            .bg(panel)
            .border_1()
            .border_color(theme::stroke_strong())
            .flex()
            .flex_col()
            .gap(px(14.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(content)
            .child(dir_section)
            .children(notice)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(cancel_btn)
                    .child(confirm_btn),
            );

        div()
            .id("download-prompt-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::hex(0x000000).opacity(0.28))
            .track_focus(&self.download_prompt_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let key = ev.keystroke.key.as_str();
                if key.eq_ignore_ascii_case("escape") {
                    this.cancel_download_prompt(cx);
                    cx.stop_propagation();
                } else if key.eq_ignore_ascii_case("enter") {
                    this.confirm_download_prompt(window, cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.cancel_download_prompt(cx);
                }),
            )
            .child(card)
            .into_any_element()
    }
}

fn fallback_download_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(profile).join("Downloads");
        if p.parent().is_some() {
            return p;
        }
    }
    crate::prefs::Prefs::dir().join("downloads")
}
