use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::archive::{self, ArchiveDoc, ArchiveItem, PreviewKind};
use crate::assets::{self, Icon};
use crate::prefs::Prefs;
use crate::theme;
use crate::views;

/// 压缩包内图片预览的缩放上限（长边像素）。
const PREVIEW_IMAGE_MAX_SIDE: u32 = 1400;
const CONTEXT_MENU_W: f32 = 224.0;
const CONTEXT_MENU_EST_H: f32 = 80.0;

pub enum Preview {
    Empty,
    Loading {
        name: SharedString,
    },
    Text {
        name: SharedString,
        text: SharedString,
        truncated: bool,
    },
    Image {
        name: SharedString,
        image: Arc<Image>,
        w: u32,
        h: u32,
    },
    Info {
        name: SharedString,
        text: SharedString,
    },
}

enum LoadMsg {
    Loaded {
        token: u64,
        result: Result<ArchiveDoc, String>,
    },
}

enum PreviewLoaded {
    Text {
        name: String,
        text: String,
        truncated: bool,
    },
    Image {
        name: String,
        png: Vec<u8>,
        w: u32,
        h: u32,
    },
    Info {
        name: String,
        text: String,
    },
}

enum PreviewMsg {
    Done {
        token: u64,
        data: Result<PreviewLoaded, String>,
    },
}

#[derive(Clone)]
pub enum PasswordFailure {
    Open {
        path: PathBuf,
        error: String,
    },
    Preview {
        entry: archive::EntryInfo,
        kind: PreviewKind,
        error: String,
    },
}

pub struct ArchiveState {
    pub path: Option<PathBuf>,
    pub file_name: String,
    pub doc: Option<Rc<ArchiveDoc>>,
    pub loading: bool,
    pub error: Option<String>,
    /// 当前浏览的归档内目录（根目录为空串，其余带尾部 `/`）。
    pub current_dir: String,
    /// 当前目录直接子项缓存（随打开/切换目录刷新）。
    dir_items: Rc<Vec<ArchiveItem>>,
    /// 当前选中的归档内路径（不含尾部 `/`）。
    pub selected: Option<String>,
    pub preview: Preview,
    pending_image_release: Vec<Arc<Image>>,
    pub notice: Option<String>,
    pub context_menu: Option<(f32, f32)>,
    generation: u64,
    pending: Option<Receiver<LoadMsg>>,
    preview_generation: u64,
    preview_pending: Option<Receiver<PreviewMsg>>,
    op_pending: Option<Receiver<Result<String, String>>>,
    op_cancel: Arc<AtomicBool>,
    /// 当前压缩包的会话密码（仅内存保存，不落盘）。
    pub password: Option<String>,
    password_failure: Option<PasswordFailure>,
    op_password_error: Option<String>,
    last_preview_request: Option<(archive::EntryInfo, PreviewKind)>,
}

impl ArchiveState {
    pub fn new() -> Self {
        Self {
            path: None,
            file_name: "未打开压缩包".into(),
            doc: None,
            loading: false,
            error: None,
            current_dir: String::new(),
            dir_items: Rc::new(Vec::new()),
            selected: None,
            preview: Preview::Empty,
            pending_image_release: Vec::new(),
            notice: None,
            context_menu: None,
            generation: 0,
            pending: None,
            preview_generation: 0,
            preview_pending: None,
            op_pending: None,
            op_cancel: Arc::new(AtomicBool::new(false)),
            password: None,
            password_failure: None,
            op_password_error: None,
            last_preview_request: None,
        }
    }

    pub fn open(&mut self, path: PathBuf) {
        self.open_with_password(path, None);
    }

    pub fn open_with_password(&mut self, path: PathBuf, password: Option<String>) {
        self.password = password.clone();
        self.password_failure = None;
        self.op_password_error = None;
        self.path = Some(path.clone());
        self.file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "压缩包".into());
        self.doc = None;
        self.loading = true;
        self.error = None;
        self.current_dir = String::new();
        self.dir_items = Rc::new(Vec::new());
        self.selected = None;
        self.set_preview(Preview::Empty);
        self.notice = None;
        self.context_menu = None;
        self.generation += 1;
        let token = self.generation;
        self.preview_generation += 1;
        self.preview_pending = None;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-archive-open".into())
            .spawn(move || {
                let result = archive::list(&path, password.as_deref());
                let _ = tx.send(LoadMsg::Loaded { token, result });
            });
    }

    pub fn current_items(&self) -> Rc<Vec<ArchiveItem>> {
        self.dir_items.clone()
    }

    fn refresh_dir_items(&mut self) {
        self.dir_items = Rc::new(match &self.doc {
            Some(doc) => archive::list_children(doc, &self.current_dir),
            None => Vec::new(),
        });
    }

    fn cancel_preview(&mut self) {
        self.preview_generation += 1;
        self.preview_pending = None;
    }

    fn set_preview(&mut self, preview: Preview) {
        let old = std::mem::replace(&mut self.preview, Preview::Empty);
        if let Preview::Image { image, .. } = old {
            self.pending_image_release.push(image);
        }
        self.preview = preview;
    }

    fn drain_image_releases(&mut self, cx: &mut App) {
        for image in self.pending_image_release.drain(..) {
            image.release_asset(cx);
        }
    }

    pub fn select_item(&mut self, item: &ArchiveItem) {
        self.selected = Some(item.path.clone());
        self.cancel_preview();
        let name: SharedString = item.name.clone().into();
        if item.is_dir {
            self.set_preview(Preview::Info {
                name: format!("{}/", item.name).into(),
                text: "文件夹".into(),
            });
            return;
        }
        let Some(index) = item.index else {
            self.set_preview(Preview::Empty);
            return;
        };
        let Some(path) = self.path.clone() else {
            self.set_preview(Preview::Empty);
            return;
        };
        let entry = archive::EntryInfo {
            index,
            name: item.name.clone(),
            size: item.size,
            compressed: item.compressed,
            is_dir: false,
        };
        let kind = archive::preview_kind(&entry.name);
        if kind == PreviewKind::Image && entry.size > archive::PREVIEW_IMAGE_BYTES {
            self.set_preview(Preview::Info {
                name,
                text: format!(
                    "图片较大（{}），解压后查看",
                    views::format_size(entry.size.min(usize::MAX as u64) as usize)
                )
                .into(),
            });
            return;
        }
        self.start_preview(path, entry, kind, name);
    }

    fn start_preview(
        &mut self,
        path: PathBuf,
        entry: archive::EntryInfo,
        kind: PreviewKind,
        name: SharedString,
    ) {
        self.last_preview_request = Some((entry.clone(), kind));
        let token = self.preview_generation;
        self.set_preview(Preview::Loading { name });
        let (tx, rx) = mpsc::channel();
        self.preview_pending = Some(rx);
        let password = self.password.clone();
        let _ = std::thread::Builder::new()
            .name("omall-archive-preview".into())
            .spawn(move || {
                let data = load_preview(&path, &entry, kind, password.as_deref());
                let _ = tx.send(PreviewMsg::Done { token, data });
            });
    }

    /// 输入密码后重试当前加密条目的预览。
    pub fn retry_preview_with_password(
        &mut self,
        entry: archive::EntryInfo,
        kind: PreviewKind,
        password: Option<String>,
    ) -> bool {
        let Some(path) = self.path.clone() else {
            return false;
        };
        self.password = password;
        self.password_failure = None;
        self.cancel_preview();
        let name: SharedString = entry.name.clone().into();
        self.start_preview(path, entry, kind, name);
        true
    }

    pub fn take_password_failure(&mut self) -> Option<PasswordFailure> {
        self.password_failure.take()
    }

    pub fn take_op_password_error(&mut self) -> Option<String> {
        self.op_password_error.take()
    }

    pub fn has_pending_password(&self) -> bool {
        self.password_failure.is_some() || self.op_password_error.is_some()
    }

    pub fn enter_dir(&mut self, path: &str) {
        self.jump_dir(path);
    }

    pub fn jump_dir(&mut self, path: &str) {
        self.current_dir = archive::normalize_dir(path);
        self.selected = None;
        self.cancel_preview();
        self.set_preview(Preview::Empty);
        self.notice = None;
        self.context_menu = None;
        self.refresh_dir_items();
    }

    pub fn go_up(&mut self) -> bool {
        let mut segs = archive::normalize_segments(&self.current_dir);
        if segs.is_empty() {
            return false;
        }
        segs.pop();
        let parent = segs.join("/");
        self.jump_dir(&parent);
        true
    }

    /// 后台执行解压等耗时操作，完成后更新 notice；取消标记置位或发起新操作会中止上一次解压。
    pub fn spawn_op(
        &mut self,
        f: impl FnOnce(Arc<AtomicBool>) -> Result<String, String> + Send + 'static,
    ) {
        self.op_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.op_cancel = cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.op_pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-archive-op".into())
            .spawn(move || {
                let _ = tx.send(f(cancel));
            });
    }

    /// 取消在途解压/预览/读取并释放归档状态（功能关闭或最后一个压缩包标签关闭时调用）。
    pub fn release_background(&mut self, cx: &mut App) {
        self.op_cancel.store(true, Ordering::Relaxed);
        self.cancel_preview();
        self.generation += 1;
        self.pending = None;
        self.op_pending = None;
        self.loading = false;
        self.doc = None;
        self.path = None;
        self.file_name = "未打开压缩包".into();
        self.current_dir = String::new();
        self.dir_items = Rc::new(Vec::new());
        self.selected = None;
        self.set_preview(Preview::Empty);
        self.drain_image_releases(cx);
        self.notice = None;
        self.context_menu = None;
        self.error = None;
        self.password = None;
        self.password_failure = None;
        self.op_password_error = None;
        self.last_preview_request = None;
    }

    pub fn is_busy(&self) -> bool {
        self.loading || self.preview_pending.is_some() || self.op_pending.is_some()
    }

    /// 轮询后台打开/预览/解压结果；有状态变化返回 true。
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let load = self.pending.as_ref().map(|rx| rx.try_recv());
        match load {
            Some(Ok(LoadMsg::Loaded { token, result })) => {
                if token == self.generation {
                    self.pending = None;
                    self.loading = false;
                    match result {
                        Ok(doc) => {
                            if doc.encrypted {
                                self.notice = Some("压缩包包含加密条目，预览或解压需要密码".into());
                            }
                            self.doc = Some(Rc::new(doc));
                            self.refresh_dir_items();
                        }
                        Err(e) => {
                            if archive::is_password_error(&e) {
                                let path = self.path.clone().unwrap_or_default();
                                self.password_failure =
                                    Some(PasswordFailure::Open { path, error: e });
                                self.error = Some("该压缩包已加密，需要输入密码".into());
                            } else {
                                self.error = Some(e);
                            }
                        }
                    }
                    changed = true;
                }
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) if self.loading => {
                self.pending = None;
                self.loading = false;
                self.error = Some("压缩包读取线程意外退出".into());
                changed = true;
            }
            Some(Err(TryRecvError::Disconnected)) | None => {}
        }
        let preview = self.preview_pending.as_ref().map(|rx| rx.try_recv());
        match preview {
            Some(Ok(PreviewMsg::Done { token, data })) => {
                if token == self.preview_generation {
                    self.preview_pending = None;
                    let next_preview = match data {
                        Ok(PreviewLoaded::Text {
                            name,
                            text,
                            truncated,
                        }) => Preview::Text {
                            name: name.into(),
                            text: text.into(),
                            truncated,
                        },
                        Ok(PreviewLoaded::Image { name, png, w, h }) => Preview::Image {
                            name: name.into(),
                            image: Arc::new(Image::from_bytes(ImageFormat::Png, png)),
                            w,
                            h,
                        },
                        Ok(PreviewLoaded::Info { name, text }) => Preview::Info {
                            name: name.into(),
                            text: text.into(),
                        },
                        Err(e) => {
                            if archive::is_password_error(&e) {
                                if let Some((entry, kind)) = self.last_preview_request.clone() {
                                    self.password_failure = Some(PasswordFailure::Preview {
                                        entry,
                                        kind,
                                        error: e,
                                    });
                                }
                                Preview::Info {
                                    name: "加密条目".into(),
                                    text: "需要输入密码后预览".into(),
                                }
                            } else {
                                Preview::Info {
                                    name: "预览".into(),
                                    text: e.into(),
                                }
                            }
                        }
                    };
                    self.set_preview(next_preview);
                    changed = true;
                }
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                if matches!(self.preview, Preview::Loading { .. }) {
                    self.preview_pending = None;
                    self.set_preview(Preview::Info {
                        name: "预览".into(),
                        text: "预览线程意外退出".into(),
                    });
                    changed = true;
                }
            }
            None => {}
        }
        let op = self.op_pending.as_ref().map(|rx| rx.try_recv());
        match op {
            Some(Ok(result)) => {
                self.op_pending = None;
                match result {
                    Ok(msg) => self.notice = Some(msg),
                    Err(e) if archive::is_password_error(&e) => {
                        self.op_password_error = Some(e);
                        self.notice = Some("解压需要密码".into());
                    }
                    Err(e) => self.notice = Some(format!("解压失败：{e}")),
                }
                changed = true;
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                self.op_pending = None;
                self.notice = Some("解压线程意外退出".into());
                changed = true;
            }
            None => {}
        }
        changed
    }
}

const HEX_PREVIEW_COLS: usize = 16;

fn format_hex_dump(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (row, chunk) in bytes.chunks(HEX_PREVIEW_COLS).enumerate() {
        let offset = row * HEX_PREVIEW_COLS;
        out.push_str(&format!("{offset:08x}  "));
        for i in 0..HEX_PREVIEW_COLS {
            if let Some(b) = chunk.get(i) {
                out.push_str(&format!("{b:02x} "));
            } else {
                out.push_str("   ");
            }
            if i == 7 {
                out.push(' ');
            }
        }
        out.push_str(" |");
        for b in chunk {
            let c = *b as char;
            out.push(if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '.'
            });
        }
        out.push_str(
            "|
",
        );
    }
    out
}

fn find_first_file(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(found) = find_first_file(&p) {
                return Some(found);
            }
        } else {
            return Some(p);
        }
    }
    None
}

fn load_nested_preview(path: &Path, entry: &archive::EntryInfo, password: Option<&str>) -> String {
    let temp = std::env::temp_dir().join(format!(
        "omall_nested_preview_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let result = (|| -> Result<String, String> {
        std::fs::create_dir_all(&temp).map_err(|e| format!("创建临时目录失败：{e}"))?;
        archive::extract_entry_with_password(path, &temp, &entry.name, password)?;
        let Some(inner) = find_first_file(&temp) else {
            return Err("嵌套压缩包为空".into());
        };
        let doc = archive::list(&inner, None)?;
        let mut lines = vec![format!(
            "嵌套压缩包（{}）：{} 项，解压后 {}",
            doc.format.label(),
            doc.entries.len(),
            views::format_size(doc.total_size.min(usize::MAX as u64) as usize)
        )];
        for e in doc.entries.iter().take(200) {
            lines.push(format!(
                "{}  {}",
                if e.is_dir { "DIR " } else { "FILE" },
                e.name
            ));
        }
        if doc.entries.len() > 200 {
            lines.push(format!("…… 其余 {} 项未显示", doc.entries.len() - 200));
        }
        Ok(lines.join(
            "
",
        ))
    })();
    let _ = std::fs::remove_dir_all(&temp);
    result.unwrap_or_else(|e| format!("嵌套压缩包预览失败：{e}"))
}

fn load_preview(
    path: &Path,
    entry: &archive::EntryInfo,
    kind: PreviewKind,
    password: Option<&str>,
) -> Result<PreviewLoaded, String> {
    let name = entry.name.clone();
    match kind {
        PreviewKind::Text => match archive::read_entry_capped(
            path,
            entry.index,
            archive::PREVIEW_TEXT_BYTES,
            password,
        ) {
            Ok(bytes) => {
                let truncated = entry.size > bytes.len() as u64
                    || (entry.size == 0 && bytes.len() as u64 >= archive::PREVIEW_TEXT_BYTES);
                Ok(PreviewLoaded::Text {
                    name,
                    text: crate::encoding::decode_text(&bytes),
                    truncated,
                })
            }
            Err(e) if archive::is_password_error(&e) => Err(e),
            Err(e) => Ok(PreviewLoaded::Info {
                name,
                text: format!("预览失败：{e}"),
            }),
        },
        PreviewKind::Image => {
            if entry.size > archive::PREVIEW_IMAGE_BYTES {
                return Ok(PreviewLoaded::Info {
                    name,
                    text: format!(
                        "图片较大（{}），解压后查看",
                        views::format_size(entry.size.min(usize::MAX as u64) as usize)
                    ),
                });
            }
            match archive::read_entry_capped(
                path,
                entry.index,
                archive::PREVIEW_IMAGE_BYTES,
                password,
            ) {
                Ok(bytes) => match views::decode_image_thumbnail(&bytes, PREVIEW_IMAGE_MAX_SIDE) {
                    Some((png, w, h, _dw, _dh)) => Ok(PreviewLoaded::Image { name, png, w, h }),
                    None => Ok(PreviewLoaded::Info {
                        name,
                        text: "图片解码失败".into(),
                    }),
                },
                Err(e) if archive::is_password_error(&e) => Err(e),
                Err(e) => Ok(PreviewLoaded::Info {
                    name,
                    text: format!("预览失败：{e}"),
                }),
            }
        }
        PreviewKind::Hex => {
            let limit = archive::ArchiveLimits::load().hex_preview_bytes;
            match archive::read_entry_capped(path, entry.index, limit, password) {
                Ok(bytes) => {
                    let truncated = entry.size > bytes.len() as u64;
                    Ok(PreviewLoaded::Text {
                        name,
                        text: format_hex_dump(&bytes),
                        truncated,
                    })
                }
                Err(e) if archive::is_password_error(&e) => Err(e),
                Err(e) => Ok(PreviewLoaded::Info {
                    name,
                    text: format!("预览失败：{e}"),
                }),
            }
        }
        PreviewKind::Archive => Ok(PreviewLoaded::Info {
            name: name.clone(),
            text: load_nested_preview(path, entry, password),
        }),
        PreviewKind::Other => Ok(PreviewLoaded::Info {
            name,
            text: format!(
                "{} · 二进制文件，解压后查看",
                views::format_size(entry.size.min(usize::MAX as u64) as usize)
            ),
        }),
    }
}

impl Omall {
    pub fn render_archive(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.archive.drain_image_releases(cx);
        let manifest = &self.manifests.archive;
        let style = cx.global::<Prefs>().style_for("archive", manifest.style());
        let fields = manifest.status_fields();
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;
        let softer_bg = colors.softer;

        let notice = self.archive.notice.clone();
        let doc = self.archive.doc.clone();
        let error = self.archive.error.clone();
        let selected = self.archive.selected.clone();
        let items = self.archive.current_items();
        let current_dir = self.archive.current_dir.clone();

        let card = div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden();

        if let Some(e) = error {
            let inner = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .bg(paper)
                .child(assets::icon(Icon::Archive, 30., muted))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("无法打开压缩包")),
                )
                .child(
                    div()
                        .max_w(px(520.))
                        .text_size(theme::text_ui())
                        .line_height(relative(1.6))
                        .text_color(muted)
                        .child(e),
                );
            let status =
                fields_status(&fields, None, None, notice, line, toolbar_bg, muted, accent);
            return card.child(inner).child(status).into_any_element();
        }

        let Some(doc) = doc else {
            if self.archive.loading {
                let loading = div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(theme::space_sm())
                    .bg(paper)
                    .child(assets::icon(Icon::Archive, 30., muted))
                    .child(
                        div()
                            .text_size(theme::text_body())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(crate::i18n::t("正在读取压缩包…")),
                    );
                let status =
                    fields_status(&fields, None, None, notice, line, toolbar_bg, muted, accent);
                return card.child(loading).child(status).into_any_element();
            }
            let empty = div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(theme::space_sm())
                .bg(paper)
                .child(assets::icon(Icon::Archive, 34., muted))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("打开或新建压缩包")),
                )
                .child(
                    div()
                        .text_size(theme::text_ui())
                        .text_color(muted)
                        .child(crate::i18n::t("支持 zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / gz / xz / zst / bz2")),
                )
                .child(
                    div()
                        .id("archive-open-btn")
                        .mt(px(6.))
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
                        .hover(|s| s.bg(theme::success_press()))
                        .child(crate::i18n::t("打开压缩包"))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.handle_command("archive.open", window, cx);
                        })),
                );
            let status =
                fields_status(&fields, None, None, notice, line, toolbar_bg, muted, accent);
            return card.child(empty).child(status).into_any_element();
        };

        // ---- 左侧文件列表（仅展示当前目录的直接子项）----
        let mut rows: Vec<AnyElement> = Vec::new();
        for (pos, item) in items.iter().enumerate() {
            let is_sel = selected.as_deref() == Some(item.path.as_str());
            let icon = if item.is_dir {
                Icon::Files
            } else {
                match archive::preview_kind(&item.name) {
                    PreviewKind::Image => Icon::Image,
                    PreviewKind::Text | PreviewKind::Hex => Icon::Text,
                    PreviewKind::Archive => Icon::Archive,
                    PreviewKind::Other => Icon::Brand,
                }
            };
            let size_text = if item.is_dir {
                String::new()
            } else if item.size == 0 {
                item.compressed
                    .map(|c| views::format_size(c as usize))
                    .unwrap_or_default()
            } else {
                views::format_size(item.size.min(usize::MAX as u64) as usize)
            };
            let display_name = if item.is_dir {
                format!("{}/", item.name)
            } else {
                item.name.clone()
            };
            let item_click = item.clone();
            let item_right = item.clone();
            rows.push(
                div()
                    .id(SharedString::from(format!("arc-row-{pos}")))
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .h(px(30.))
                    .px(theme::space_md())
                    .cursor_pointer()
                    .text_size(theme::text_label())
                    .text_color(ink)
                    .when(is_sel, |d| d.bg(theme::accent_soft()))
                    .hover(move |s| s.bg(softer_bg))
                    .child(assets::icon(icon, 14., if is_sel { accent } else { muted }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(display_name),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::text_meta())
                            .text_color(muted)
                            .child(size_text),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            if ev.click_count >= 2 && item_click.is_dir {
                                this.archive.enter_dir(&item_click.path);
                            } else {
                                this.archive.select_item(&item_click);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            this.archive.select_item(&item_right);
                            this.archive.context_menu =
                                Some((ev.position.x.as_f32(), ev.position.y.as_f32()));
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            );
        }

        let list = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(line)
            .child({
                let segs = archive::normalize_segments(&current_dir);
                let at_root = segs.is_empty();
                let mut crumbs: Vec<AnyElement> = Vec::new();
                let root_active = at_root;
                crumbs.push(
                    div()
                        .id("arc-crumb-root")
                        .h(px(24.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .text_size(theme::text_meta())
                        .when(root_active, |d| d.font_weight(FontWeight::MEDIUM))
                        .text_color(if root_active { ink } else { muted })
                        .hover(move |s| s.bg(softer_bg))
                        .child(self.archive.file_name.clone())
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.archive.jump_dir("");
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                let mut acc: Vec<String> = Vec::new();
                let n = segs.len();
                for (i, seg) in segs.into_iter().enumerate() {
                    acc.push(seg.clone());
                    let target = acc.join("/");
                    let last = i + 1 == n;
                    crumbs.push(assets::icon(Icon::ChevronRight, 10., muted).into_any_element());
                    crumbs.push(
                        div()
                            .id(SharedString::from(format!("arc-crumb-{i}")))
                            .h(px(24.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .text_size(theme::text_meta())
                            .when(last, |d| d.font_weight(FontWeight::MEDIUM))
                            .text_color(if last { ink } else { muted })
                            .hover(move |s| s.bg(softer_bg))
                            .child(seg)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.archive.jump_dir(&target);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                }
                div()
                    .h(px(36.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .px(px(10.))
                    .bg(toolbar_bg)
                    .border_b_1()
                    .border_color(line)
                    .child(
                        div()
                            .id("arc-up")
                            .h(px(26.))
                            .px(theme::space_sm())
                            .flex()
                            .items_center()
                            .gap(theme::space_xs())
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .when(at_root, |d| d.opacity(0.35))
                            .hover(move |s| s.bg(softer_bg))
                            .child(assets::icon(
                                Icon::Up,
                                13.,
                                if at_root { muted } else { ink },
                            ))
                            .child(
                                div()
                                    .text_size(theme::text_meta())
                                    .text_color(if at_root { muted } else { ink })
                                    .child(crate::i18n::t("上一级")),
                            )
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.archive.go_up();
                                cx.notify();
                            })),
                    )
                    .child(div().w(px(1.)).h(px(16.)).bg(line))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(1.))
                            .overflow_hidden()
                            .children(crumbs),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(theme::text_meta())
                            .text_color(muted)
                            .child(crate::i18n::archive_items(items.len())),
                    )
                    .child(div().w(px(1.)).h(px(16.)).bg(line))
                    .child(
                        div()
                            .id("arc-test-btn")
                            .h(px(24.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .text_size(theme::text_meta())
                            .text_color(ink)
                            .hover(move |s| s.bg(softer_bg))
                            .child(crate::i18n::t("测试"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                let Some(path) = this.archive.path.clone() else {
                                    return;
                                };
                                let pwd = this.archive.password.clone();
                                this.archive.spawn_op(move |_| {
                                    let report = archive::test_archive(&path, pwd.as_deref())?;
                                    if report.ok {
                                        Ok(format!(
                                            "完整性校验通过：{} 个文件（{}）",
                                            report.files,
                                            views::format_size(
                                                report.bytes.min(usize::MAX as u64) as usize
                                            )
                                        ))
                                    } else {
                                        Ok(format!("完整性校验失败：{}", report.errors.join("；")))
                                    }
                                });
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("arc-hash-btn")
                            .h(px(24.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .text_size(theme::text_meta())
                            .text_color(ink)
                            .hover(move |s| s.bg(softer_bg))
                            .child(crate::i18n::t("哈希"))
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                let Some(path) = this.archive.path.clone() else {
                                    return;
                                };
                                let pwd = this.archive.password.clone();
                                this.archive.spawn_op(move |_| {
                                    let report =
                                        archive::hash_archive(&path, "sha256", pwd.as_deref())?;
                                    let first = report
                                        .rows
                                        .first()
                                        .map(|r| format!("{}  {}", r.digest, r.name))
                                        .unwrap_or_else(|| "空压缩包".into());
                                    Ok(format!(
                                        "SHA-256 计算完成：{} 个文件，{}",
                                        report.rows.len(),
                                        first
                                    ))
                                });
                                cx.notify();
                            })),
                    )
            })
            .child(
                div()
                    .id("arc-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(items.is_empty(), |d| {
                        d.child(
                            div()
                                .h(px(120.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(theme::text_ui())
                                .text_color(muted)
                                .child(crate::i18n::t("当前文件夹为空")),
                        )
                    })
                    .children(rows),
            );

        // ---- 右侧预览 ----
        let preview_body: AnyElement = match &self.archive.preview {
            Preview::Empty => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(theme::text_ui())
                .text_color(muted)
                .child(crate::i18n::t("选择左侧条目预览"))
                .into_any_element(),
            Preview::Loading { name } => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .px(theme::space_md())
                        .bg(toolbar_bg)
                        .border_b_1()
                        .border_color(line)
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(theme::text_meta())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(name.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(theme::text_ui())
                        .text_color(muted)
                        .child(crate::i18n::t("正在生成预览…")),
                )
                .into_any_element(),
            Preview::Text {
                name,
                text,
                truncated,
            } => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(theme::space_sm())
                        .px(theme::space_md())
                        .bg(toolbar_bg)
                        .border_b_1()
                        .border_color(line)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(theme::text_meta())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(name.clone()),
                        )
                        .when(*truncated, |d| {
                            d.child(
                                div()
                                    .text_size(theme::text_caption())
                                    .text_color(muted)
                                    .child(crate::i18n::t("已截断预览")),
                            )
                        }),
                )
                .child(
                    div()
                        .id("arc-preview-text")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(px(14.))
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(theme::text_ui())
                                .line_height(relative(1.65))
                                .text_color(ink)
                                .child(text.clone()),
                        ),
                )
                .into_any_element(),
            Preview::Image { name, image, w, h } => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(theme::space_sm())
                        .px(theme::space_md())
                        .bg(toolbar_bg)
                        .border_b_1()
                        .border_color(line)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(theme::text_meta())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .text_size(theme::text_caption())
                                .text_color(muted)
                                .child(format!("{w} × {h}")),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .bg(if theme::is_dark() {
                            theme::hex(0x0f1116)
                        } else {
                            theme::window_bg()
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(theme::space_md())
                        .child(
                            img(image.clone())
                                .max_w_full()
                                .max_h_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                )
                .into_any_element(),
            Preview::Info { name, text } => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .px(theme::space_md())
                        .bg(toolbar_bg)
                        .border_b_1()
                        .border_color(line)
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(theme::text_meta())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(name.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(theme::space_sm())
                        .p(theme::space_lg())
                        .child(assets::icon(Icon::Brand, 26., muted))
                        .child(
                            div()
                                .text_size(theme::text_ui())
                                .text_color(muted)
                                .child(text.clone()),
                        ),
                )
                .into_any_element(),
        };

        let preview = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(preview_body);

        let show_preview = cx.global::<Prefs>().archive_preview_enabled;
        let split = div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(list)
            .when(show_preview, |d| d.child(preview));

        let status = fields_status(
            &fields,
            Some(doc.as_ref()),
            selected,
            notice,
            line,
            toolbar_bg,
            muted,
            accent,
        );
        card.child(split).child(status).into_any_element()
    }
}

fn fields_status(
    fields: &[String],
    doc: Option<&ArchiveDoc>,
    selected: Option<String>,
    notice: Option<String>,
    line: Hsla,
    toolbar_bg: Hsla,
    muted: Hsla,
    accent: Hsla,
) -> AnyElement {
    let mut items: Vec<AnyElement> = Vec::new();
    for field in fields {
        let text = match field.as_str() {
            "format" => doc.map(|d| d.format.label().to_string()),
            "entries" => doc.map(|d| crate::i18n::archive_items(d.entries.len())),
            "size" => doc.map(|d| {
                if d.total_size > 0 {
                    views::format_size(d.total_size.min(usize::MAX as u64) as usize)
                } else {
                    "—".into()
                }
            }),
            "selected" => selected.clone(),
            _ => None,
        };
        if let Some(t) = text {
            items.push(
                div()
                    .text_size(theme::text_meta())
                    .text_color(muted)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(t)
                    .into_any_element(),
            );
        }
    }
    div()
        .h(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(theme::space_lg())
        .px(px(14.))
        .bg(toolbar_bg)
        .border_t_1()
        .border_color(line)
        .children(items)
        .child(div().flex_1())
        .when_some(notice, |d, n| {
            d.child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(accent)
                    .child(n),
            )
        })
        .into_any_element()
}

impl Omall {
    pub(crate) fn render_archive_context_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = theme::panel_bg();
        let ink = theme::ink();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let (mx, my) = self.archive.context_menu.unwrap_or((16.0, 16.0));
        let size = window.bounds().size;
        let left = mx.clamp(4.0, (size.width.as_f32() - CONTEXT_MENU_W).max(4.0));
        let top = my.clamp(4.0, (size.height.as_f32() - CONTEXT_MENU_EST_H).max(4.0));
        let selected = self.archive.selected.clone();
        let is_dir = selected.as_deref().is_some_and(|p| {
            self.archive
                .current_items()
                .iter()
                .any(|i| i.path == p && i.is_dir)
        });
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(entry) = selected {
            let label = crate::i18n::t(if is_dir {
                "解压此文件夹…"
            } else {
                "解压此文件…"
            });
            rows.push(
                div()
                    .id("arc-ctx-extract")
                    .flex()
                    .items_center()
                    .h(px(30.))
                    .px(px(9.))
                    .rounded(theme::radius_xs())
                    .cursor_pointer()
                    .text_size(theme::text_ui())
                    .text_color(ink)
                    .hover(move |s| s.bg(soft))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.archive.context_menu = None;
                        this.extract_archive_entry_dialog(entry.clone(), cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        div()
            .id("arc-ctx-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.archive.context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("arc-ctx-menu")
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(CONTEXT_MENU_W))
                    .p(px(5.))
                    .rounded(theme::radius_md())
                    .bg(card)
                    .border_1()
                    .border_color(line)
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(rows),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{ArchiveState, Preview};
    use crate::archive;

    fn wait_until(mut view: ArchiveState, done: impl Fn(&ArchiveState) -> bool) -> ArchiveState {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let _ = view.poll();
            if done(&view) {
                return view;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "压缩包后台任务未在超时内完成"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn async_open_and_preview_text_entry() {
        let dir = std::env::temp_dir().join(format!("omall_archive_view_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("hello.txt");
        std::fs::write(&src, b"hello oneSoft archive").unwrap();
        let zip_path = dir.join("sample.zip");
        archive::create_zip(&zip_path, &[src], None).unwrap();

        let mut view = ArchiveState::new();
        view.open(zip_path);
        assert!(view.loading);
        let mut view = wait_until(view, |v| !v.loading && v.doc.is_some());
        let items = view.current_items();
        let item = items
            .iter()
            .find(|i| i.name == "hello.txt")
            .cloned()
            .unwrap();
        view.select_item(&item);
        assert!(matches!(view.preview, Preview::Loading { .. }));
        let view = wait_until(view, |v| matches!(v.preview, Preview::Text { .. }));
        match &view.preview {
            Preview::Text { text, .. } => {
                assert!(text.contains("hello oneSoft archive"));
            }
            _ => unreachable!(),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn async_open_reports_invalid_archive_error() {
        let dir = std::env::temp_dir().join(format!("omall_archive_bad_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.zip");
        std::fs::write(&bad, b"not an archive").unwrap();

        let mut view = ArchiveState::new();
        view.open(bad);
        let view = wait_until(view, |v| !v.loading && v.error.is_some());
        assert!(view.error.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
