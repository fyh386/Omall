//! 文件管理各视图的图片缩略图缓存：后台线程按需解码，结果回到 FilesState 轮询。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool as CacheClearFlag, Ordering as CacheOrdering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

static CLEAR_REQUEST: CacheClearFlag = CacheClearFlag::new(false);

pub fn request_clear_all() {
    CLEAR_REQUEST.store(true, CacheOrdering::Relaxed);
}

pub(super) fn take_clear_request() -> bool {
    CLEAR_REQUEST.swap(false, CacheOrdering::Relaxed)
}

use super::*;
use crate::views::files::preview::PreviewData;

enum ThumbMsg {
    Ready(PathBuf, Vec<u8>),
    Failed(PathBuf),
}

enum ThumbState {
    Loading,
    Ready(Arc<Image>),
    Failed,
}

#[derive(Clone, Copy)]
pub(super) enum CacheKind {
    ImageThumb,
    VideoThumb,
    ShellIcon,
}

/// 单个缩略图缓存容量上限（三类缓存各自独立计数）。
const THUMB_CACHE_LIMIT: usize = 512;

pub(super) struct ThumbCache {
    kind: CacheKind,
    states: HashMap<PathBuf, ThumbState>,
    order: VecDeque<PathBuf>,
    pending_release: Vec<Arc<Image>>,
    tx: Option<Sender<PathBuf>>,
    rx: Option<Receiver<ThumbMsg>>,
}

impl ThumbCache {
    pub fn new(kind: CacheKind) -> Self {
        Self {
            kind,
            states: HashMap::new(),
            order: VecDeque::new(),
            pending_release: Vec::new(),
            tx: None,
            rx: None,
        }
    }

    pub fn clear(&mut self) {
        for (_, state) in self.states.drain() {
            if let ThumbState::Ready(img) = state {
                self.pending_release.push(img);
            }
        }
        self.order.clear();
    }

    pub(super) fn drain_pending(&mut self, out: &mut Vec<Arc<Image>>) {
        out.append(&mut self.pending_release);
    }

    /// 超出容量上限时按插入顺序淘汰最旧的非加载中项（加载中保留，避免重复请求）。
    fn evict_overflow(&mut self) {
        while self.states.len() > THUMB_CACHE_LIMIT {
            let Some(pos) = self.order.iter().position(|p| {
                self.states
                    .get(p)
                    .is_some_and(|s| !matches!(s, ThumbState::Loading))
            }) else {
                break;
            };
            if let Some(path) = self.order.remove(pos)
                && let Some(ThumbState::Ready(img)) = self.states.remove(&path)
            {
                self.pending_release.push(img);
            }
        }
    }

    /// 清空缓存并停止后台缩略图线程（下次使用时按需重建）。
    pub fn shutdown(&mut self) {
        self.clear();
        self.tx = None;
        self.rx = None;
    }

    pub fn is_pending(&self) -> bool {
        self.states
            .values()
            .any(|s| matches!(s, ThumbState::Loading))
    }

    /// 取图片缩略图；未缓存时排队后台生成，返回 None 表示仍在加载或失败。
    pub fn get_or_request(&mut self, path: &Path) -> Option<Arc<Image>> {
        match self.states.get(path) {
            Some(ThumbState::Ready(img)) => return Some(img.clone()),
            Some(_) => return None,
            None => {}
        }
        if self.tx.is_none() && self.ensure_worker().is_none() {
            return None;
        }
        self.states.insert(path.to_path_buf(), ThumbState::Loading);
        self.order.push_back(path.to_path_buf());
        self.evict_overflow();
        if let Some(tx) = &self.tx {
            let _ = tx.send(path.to_path_buf());
        }
        None
    }

    fn ensure_worker(&mut self) -> Option<()> {
        let kind = self.kind;
        let (path_tx, path_rx) = mpsc::channel::<PathBuf>();
        let (msg_tx, msg_rx) = mpsc::channel::<ThumbMsg>();
        let worker_name = match kind {
            CacheKind::ImageThumb => "omall-files-thumbs",
            CacheKind::VideoThumb => "omall-files-video-thumbs",
            CacheKind::ShellIcon => "omall-files-shell-icons",
        };
        std::thread::Builder::new()
            .name(worker_name.into())
            .spawn(move || {
                let needs_com = matches!(kind, CacheKind::ShellIcon | CacheKind::VideoThumb);
                if needs_com {
                    let _ = unsafe {
                        windows_sys::Win32::System::Com::CoInitializeEx(
                            std::ptr::null(),
                            (windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED
                                | windows_sys::Win32::System::Com::COINIT_DISABLE_OLE1DDE)
                                as u32,
                        )
                    };
                }
                let load: fn(&Path) -> Option<Vec<u8>> = match kind {
                    CacheKind::ImageThumb => crate::views::image::make_thumbnail,
                    CacheKind::VideoThumb => crate::files::shell_thumbnail_png,
                    CacheKind::ShellIcon => crate::files::shell_icon_png,
                };
                while let Ok(path) = path_rx.recv() {
                    let msg = match load(&path) {
                        Some(png) => ThumbMsg::Ready(path, png),
                        None => ThumbMsg::Failed(path),
                    };
                    if msg_tx.send(msg).is_err() {
                        break;
                    }
                }
                if needs_com {
                    unsafe {
                        windows_sys::Win32::System::Com::CoUninitialize();
                    }
                }
            })
            .ok()?;
        self.tx = Some(path_tx);
        self.rx = Some(msg_rx);
        Some(())
    }

    pub fn poll(&mut self) -> bool {
        let mut msgs = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &self.rx {
            loop {
                match rx.try_recv() {
                    Ok(msg) => msgs.push(msg),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        let mut changed = false;
        for msg in msgs {
            match msg {
                ThumbMsg::Ready(path, png) => {
                    if let Some(state) = self.states.get_mut(&path) {
                        *state =
                            ThumbState::Ready(Arc::new(Image::from_bytes(ImageFormat::Png, png)));
                        changed = true;
                    }
                }
                ThumbMsg::Failed(path) => {
                    if let Some(state) = self.states.get_mut(&path) {
                        *state = ThumbState::Failed;
                        changed = true;
                    }
                }
            }
        }
        if disconnected {
            self.rx = None;
            self.tx = None;
            for state in self.states.values_mut() {
                if matches!(state, ThumbState::Loading) {
                    *state = ThumbState::Failed;
                    changed = true;
                }
            }
        }
        self.evict_overflow();
        changed
    }
}

impl FilesState {
    pub(super) fn image_thumb(&mut self, path: &Path) -> Option<Arc<Image>> {
        self.image_thumbs.get_or_request(path)
    }

    pub(super) fn shell_icon(&mut self, path: &Path) -> Option<Arc<Image>> {
        self.file_icons.get_or_request(path)
    }

    pub(super) fn video_thumb(&mut self, path: &Path) -> Option<Arc<Image>> {
        self.video_thumbs.get_or_request(path)
    }

    /// 释放缩略图与 Shell 图标缓存并停止后台线程（文件管理功能关闭或关闭最后一个文件管理标签时调用）。
    pub fn release_background(&mut self, cx: &mut App) {
        self.image_thumbs.shutdown();
        self.video_thumbs.shutdown();
        self.file_icons.shutdown();
        self.replace_preview(PreviewData::None);
        if let Some((_, img)) = self.bg_image_cache.take() {
            self.pending_image_release.push(img);
        }
        self.drain_image_releases(cx);
        self.auto_pending = None;
        self.drives_pending = None;
        self.pending = None;
        self.op_pending = None;
        self.op_label = None;
        self.transfer_scan_pending = None;
        self.conflict_dialog = None;
        self.pending_after_op = None;
        self.pending_rename = None;
        self.drop_ask = None;
        self.external_drop_paths = None;
        self.delete_targets.clear();
        self.undo_entries.clear();
        self.redo_entries.clear();
        self.search_cancel.store(true, Ordering::Relaxed);
        self.search_pending = None;
        self.search_results.clear();
        self.search_running = false;
        self.search_parsed = None;
        self.search_selected = 0;
        self.search_debounce_due = None;
        self.column_cache.clear();
        self.column_pending.clear();
        self.column_loading.clear();
        self.tree_children.clear();
        self.tree_loading.clear();
        self.tree_pending.clear();
        self.recycle_lookup.clear();
        self.op_password_error = None;
    }

    /// 把文件预览/缩略图/图标/背景图中已弃用的 GPUI 图片资源交回资源缓存释放。
    pub fn drain_image_releases(&mut self, cx: &mut App) {
        self.image_thumbs
            .drain_pending(&mut self.pending_image_release);
        self.video_thumbs
            .drain_pending(&mut self.pending_image_release);
        self.file_icons
            .drain_pending(&mut self.pending_image_release);
        for img in self.pending_image_release.drain(..) {
            img.release_asset(cx);
        }
    }

    pub fn take_op_password_error(&mut self) -> Option<String> {
        self.op_password_error.take()
    }

    pub fn has_pending_password(&self) -> bool {
        self.op_password_error.is_some()
    }
}
