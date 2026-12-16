use super::*;

impl ImageView {
    pub(super) fn load_gallery_for(&mut self, path: &Path) {
        self.thumb_generation += 1;
        let generation = self.thumb_generation;
        self.thumb_pending = None;
        let Some(dir) = path.parent() else {
            self.gallery.clear();
            self.gallery_active = None;
            return;
        };
        let mut paths: Vec<PathBuf> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if !ent.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    continue;
                }
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if supported_image_ext(&ext) {
                    paths.push(p);
                }
            }
        }
        paths.sort_by(|a, b| gallery_name_cmp(a, b));
        let active = paths
            .iter()
            .position(|p| p.to_string_lossy().eq_ignore_ascii_case(&path.to_string_lossy()));
        self.gallery = paths
            .iter()
            .map(|p| GalleryItem {
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                path: p.clone(),
                thumb: ThumbState::Loading,
            })
            .collect();
        self.gallery_active = active;
        if paths.len() <= 1 {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.thumb_pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("onesoft-image-thumbs".into())
            .spawn(move || {
                for p in paths {
                    match make_thumbnail(&p) {
                        Some(png) => {
                            if tx
                                .send(ThumbMsg::Ready {
                                    generation,
                                    path: p,
                                    png,
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                        None => {
                            if tx
                                .send(ThumbMsg::Failed {
                                    generation,
                                    path: p,
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                }
            });
    }
}

#[derive(Clone)]
pub struct GalleryItem {
    pub path: PathBuf,
    pub name: String,
    pub thumb: ThumbState,
}

#[derive(Clone)]
pub enum ThumbState {
    Loading,
    Ready(Arc<Image>),
    Failed,
}

pub(super) enum ThumbMsg {
    Ready {
        generation: u64,
        path: PathBuf,
        png: Vec<u8>,
    },
    Failed {
        generation: u64,
        path: PathBuf,
    },
}

pub(super) fn supported_image_ext(ext: &str) -> bool {
    GALLERY_IMAGE_EXTS.contains(&ext)
}

pub(super) fn gallery_name_cmp(a: &Path, b: &Path) -> std::cmp::Ordering {
    let an = a.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let bn = b.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    an.cmp(&bn)
}

pub(super) fn make_thumbnail(path: &Path) -> Option<Vec<u8>> {
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let (w, h) = reader.into_dimensions().ok()?;
    if w == 0
        || h == 0
        || w.max(h) > THUMB_MAX_SOURCE_SIDE
        || (w as u64).saturating_mul(h as u64) > THUMB_MAX_SOURCE_PIXELS
    {
        return None;
    }
    let img = image::ImageReader::open(path).ok()?.decode().ok()?;
    let thumb = img.thumbnail(THUMB_MAX_W, THUMB_MAX_H);
    Some(samples::encode_png(&thumb))
}

impl ImageView {
    /// 缩略图内存上限：超出时淘汰距离当前选中项最远的已生成缩略图，激活时按需重建。
    pub(super) fn enforce_thumb_cache_limit(&mut self) {
        let active = self.gallery_active.unwrap_or(0);
        loop {
            let ready: Vec<usize> = self
                .gallery
                .iter()
                .enumerate()
                .filter(|(_, g)| matches!(g.thumb, ThumbState::Ready(_)))
                .map(|(i, _)| i)
                .collect();
            if ready.len() <= THUMB_CACHE_LIMIT {
                break;
            }
            let Some((far, _)) = ready
                .iter()
                .map(|&i| (i, i.abs_diff(active)))
                .max_by_key(|&(_, dist)| dist)
            else {
                break;
            };
            self.gallery[far].thumb = ThumbState::Loading;
        }
    }

    pub(super) fn request_thumbnail(&mut self, index: usize) {
        let Some(item) = self.gallery.get(index) else {
            return;
        };
        if matches!(item.thumb, ThumbState::Ready(_)) {
            return;
        }
        if self.thumb_pending.is_some() {
            return;
        }
        let path = item.path.clone();
        let generation = self.thumb_generation;
        let (tx, rx) = mpsc::channel();
        self.thumb_pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("onesoft-image-thumb-one".into())
            .spawn(move || {
                let msg = match make_thumbnail(&path) {
                    Some(png) => ThumbMsg::Ready {
                        generation,
                        path,
                        png,
                    },
                    None => ThumbMsg::Failed { generation, path },
                };
                let _ = tx.send(msg);
            });
    }
}
