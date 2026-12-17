//! 文件管理各视图的图片缩略图缓存：后台线程按需解码，结果回到 FilesState 轮询。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use super::*;

enum ThumbMsg {
    Ready(PathBuf, Vec<u8>),
    Failed(PathBuf),
}

enum ThumbState {
    Loading,
    Ready(Arc<Image>),
    Failed,
}

pub(super) struct ThumbCache {
    states: HashMap<PathBuf, ThumbState>,
    tx: Option<Sender<PathBuf>>,
    rx: Option<Receiver<ThumbMsg>>,
}

impl ThumbCache {
    pub fn new() -> Self {
        Self {
            states: HashMap::new(),
            tx: None,
            rx: None,
        }
    }

    pub fn clear(&mut self) {
        self.states.clear();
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
        if let Some(tx) = &self.tx {
            let _ = tx.send(path.to_path_buf());
        }
        None
    }

    fn ensure_worker(&mut self) -> Option<()> {
        let (path_tx, path_rx) = mpsc::channel::<PathBuf>();
        let (msg_tx, msg_rx) = mpsc::channel::<ThumbMsg>();
        std::thread::Builder::new()
            .name("omall-files-thumbs".into())
            .spawn(move || {
                while let Ok(path) = path_rx.recv() {
                    let msg = match crate::views::image::make_thumbnail(&path) {
                        Some(png) => ThumbMsg::Ready(path, png),
                        None => ThumbMsg::Failed(path),
                    };
                    if msg_tx.send(msg).is_err() {
                        break;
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
        changed
    }
}

impl FilesState {
    pub(super) fn image_thumb(&mut self, path: &Path) -> Option<Arc<Image>> {
        self.image_thumbs.get_or_request(path)
    }

    /// 释放缩略图缓存并停止后台线程（文件管理功能关闭或关闭最后一个文件管理标签时调用）。
    pub fn release_background(&mut self) {
        self.image_thumbs.shutdown();
        self.auto_pending = None;
        self.op_password_error = None;
    }

    pub fn take_op_password_error(&mut self) -> Option<String> {
        self.op_password_error.take()
    }

    pub fn has_pending_password(&self) -> bool {
        self.op_password_error.is_some()
    }
}
