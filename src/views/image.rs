use std::cell::Cell;
use std::collections::VecDeque;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::*;
use image::{DynamicImage, Frame as ImageFrame, RgbaImage};

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::manifest::Manifest;
use crate::prefs::{ImageWheelMode, Prefs};
use crate::samples;
use crate::theme;

mod gallery;
use gallery::*;
pub use gallery::{GalleryItem, ThumbState};
pub(crate) use gallery::make_thumbnail;

const PDF_RENDER_MAX_SIDE: f32 = 1600.0;
const PDF_MAX_PAGES: usize = 2000;
const THUMB_MAX_W: u32 = 160;
const THUMB_MAX_H: u32 = 120;
const THUMB_CACHE_LIMIT: usize = 128;
/// 已打开图片/PDF 条目上限：超过时淘汰最旧的非当前条目，避免整图位图无限累积。
const IMAGE_ITEM_LIMIT: usize = 24;
const IMAGE_CANVAS_PAD: f32 = 26.0;
pub(crate) const GALLERY_PANEL_W: f32 = 236.0;
/// 图片源码尺寸预检上限：超大图不整图解码，避免内存暴涨。
pub(crate) const IMAGE_SOURCE_MAX_SIDE: u32 = 12000;
pub(crate) const IMAGE_SOURCE_MAX_PIXELS: u64 = 80_000_000;
/// PDF 文件读取上限，避免一次性载入超大文件占满内存。
const PDF_MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// 主图显示长边上限（与原先同步打开时一致）。
const IMAGE_MAX_DISPLAY_SIDE: u32 = 2400;
/// GIF 流式解码预取帧数上限：只保留少量待显示帧，内存与 GIF 长度无关。
const GIF_STREAM_BUFFER: usize = 4;

struct GifFrameMsg {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
    delay_ms: u64,
}

struct GifStream {
    path: PathBuf,
    rx: Receiver<GifFrameMsg>,
    cancel: Arc<AtomicBool>,
    frame_image: Option<Arc<RenderImage>>,
    delay_ms: u64,
    last_frame_at: Instant,
    finished: bool,
}

fn gif_msg_to_frame(msg: GifFrameMsg) -> Option<Arc<RenderImage>> {
    let expected = (msg.width as usize)
        .checked_mul(msg.height as usize)?
        .checked_mul(4)?;
    if msg.width == 0 || msg.height == 0 || msg.bgra.len() != expected {
        return None;
    }
    let image = RgbaImage::from_raw(msg.width, msg.height, msg.bgra)?;
    Some(Arc::new(RenderImage::new(vec![ImageFrame::new(image)])))
}

fn run_gif_decoder(
    path: PathBuf,
    tx: SyncSender<GifFrameMsg>,
    cancel: Arc<AtomicBool>,
) {
    use image::AnimationDecoder as _;
    while !cancel.load(Ordering::Relaxed) {
        let Ok(file) = std::fs::File::open(&path) else {
            break;
        };
        let Ok(decoder) =
            image::codecs::gif::GifDecoder::new(std::io::BufReader::new(file))
        else {
            break;
        };
        let mut frames = 0usize;
        for frame in decoder.into_frames() {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let Ok(frame) = frame else {
                continue;
            };
            frames += 1;
            let (numer, denom) = frame.delay().numer_denom_ms();
            let mut delay_ms = if denom == 0 {
                100
            } else {
                numer as u64 / denom as u64
            };
            if delay_ms < 20 {
                delay_ms = 100;
            } else {
                delay_ms = delay_ms.min(60_000);
            }
            let (width, height) = frame.buffer().dimensions();
            let mut bgra = frame.into_buffer().into_raw();
            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            if tx
                .send(GifFrameMsg {
                    width,
                    height,
                    bgra,
                    delay_ms,
                })
                .is_err()
            {
                return;
            }
        }
        if frames <= 1 {
            return;
        }
    }
}

fn spawn_gif_stream(path: PathBuf) -> GifStream {
    let (tx, rx) = mpsc::sync_channel::<GifFrameMsg>(GIF_STREAM_BUFFER);
    let cancel = Arc::new(AtomicBool::new(false));
    let path_for_thread = path.clone();
    let cancel_for_thread = cancel.clone();
    let _ = std::thread::Builder::new()
        .name("omall-gif-stream".into())
        .spawn(move || run_gif_decoder(path_for_thread, tx, cancel_for_thread));
    GifStream {
        path,
        rx,
        cancel,
        frame_image: None,
        delay_ms: 100,
        last_frame_at: Instant::now(),
        finished: false,
    }
}

struct LoadedImage {
    png: Vec<u8>,
    data: DynamicImage,
    width: u32,
    height: u32,
    size_label: String,
    /// 标记 GIF，由独立线程流式解码播放。
    is_gif: bool,
}

struct ImageLoadedMsg {
    index: usize,
    path: PathBuf,
    result: Result<LoadedImage, String>,
}

struct PdfProbeMsg {
    index: usize,
    path: PathBuf,
    result: Result<usize, String>,
}

struct PdfPageMsg {
    generation: u64,
    index: usize,
    result: Result<LoadedImage, String>,
}




/// 图片尺寸/像素数预检：超过上限返回错误，避免整图解码占用大量内存。
pub(crate) fn check_image_source_size(w: u32, h: u32) -> Result<(), String> {
    if w == 0 || h == 0 {
        return Err("图片尺寸无效".into());
    }
    if w.max(h) > IMAGE_SOURCE_MAX_SIDE
        || (w as u64).saturating_mul(h as u64) > IMAGE_SOURCE_MAX_PIXELS
    {
        return Err(format!("图片尺寸过大（{w}×{h}），已跳过解码"));
    }
    Ok(())
}

/// 图片统一解码入口：先预检尺寸再整图解码，供图片查看与文件预览复用。
pub(crate) fn open_image_checked(path: &Path) -> Result<DynamicImage, String> {
    let reader = image::ImageReader::open(path)
        .map_err(|e| format!("无法打开图片：{e}"))?
        .with_guessed_format()
        .map_err(|e| format!("无法识别图片格式：{e}"))?;
    let (w, h) = reader
        .into_dimensions()
        .map_err(|e| format!("无法读取图片尺寸：{e}"))?;
    check_image_source_size(w, h)?;
    image::open(path).map_err(|e| format!("无法解码该图片文件：{e}"))
}

fn is_gif_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
}

fn load_image_file(path: &Path) -> Result<LoadedImage, String> {
    let img = open_image_checked(path)?;
    let (w, h) = (img.width(), img.height());
    let data = if w.max(h) > IMAGE_MAX_DISPLAY_SIDE {
        img.thumbnail(IMAGE_MAX_DISPLAY_SIDE, IMAGE_MAX_DISPLAY_SIDE)
    } else {
        img
    };
    let png = samples::encode_png(&data);
    let size_label = std::fs::metadata(path)
        .map(|m| views_format_size(m.len() as usize))
        .unwrap_or_else(|_| views_format_size(png.len()));
    Ok(LoadedImage {
        png,
        data,
        width: w,
        height: h,
        size_label,
        is_gif: is_gif_path(path),
    })
}

fn load_pdf_page(path: &Path, page: usize) -> Result<LoadedImage, String> {
    let data = render_pdf_page(path, page)?;
    let (w, h) = (data.width(), data.height());
    let png = samples::encode_png(&data);
    let size_label = views_format_size(png.len());
    Ok(LoadedImage {
        png,
        data,
        width: w,
        height: h,
        size_label,
        is_gif: false,
    })
}

#[derive(Clone)]
pub struct PdfRef {
    pub path: PathBuf,
    pub page: usize,
}

pub struct ImageItem {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub size_label: String,
    pub handle: Arc<Image>,
    pub data: DynamicImage,
    pub pdf: Option<PdfRef>,
    pub is_gif: bool,
    pub rendered: bool,
    pub loading: bool,
    pub source_path: Option<PathBuf>,
}

pub struct ImageView {
    pub items: Vec<ImageItem>,
    pending_release: Vec<Arc<Image>>,
    gif_stream: Option<GifStream>,
    pending_drop_images: Vec<Arc<RenderImage>>,
    pub active: usize,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    drag_origin: Option<(f32, f32, f32, f32)>,
    pub path: Option<PathBuf>,
    pub notice: Option<String>,
    pub drag_hover: bool,
    pub drop_paths: Vec<PathBuf>,
    pub context_menu: Option<(f32, f32)>,
    pub wheel_accum: f32,
    pub canvas_bounds: Rc<Cell<Option<(f32, f32, f32, f32)>>>,
    pub gallery: Vec<GalleryItem>,
    pub gallery_active: Option<usize>,
    pub gallery_hovered: bool,
    pub pdf_find_open: bool,
    pub pdf_find_query: String,
    pub pdf_find_current: usize,
    pub pdf_text: Option<(PathBuf, Vec<String>)>,
    pub pdf_text_pending: Option<Receiver<(PathBuf, Result<Vec<String>, String>)>>,
    pdf_find_index: Option<(PathBuf, Vec<crate::views::FindTextIndex>)>,
    pdf_find_cache: Option<(PathBuf, String, Vec<(usize, usize)>)>,
    thumb_pending: Option<Receiver<ThumbMsg>>,
    thumb_generation: u64,
    samples_loaded: bool,
    image_queue: VecDeque<(usize, PathBuf)>,
    image_pending: Option<Receiver<ImageLoadedMsg>>,
    pdf_probe_pending: Option<Receiver<PdfProbeMsg>>,
    pdf_generation: u64,
    pdf_pending: Option<Receiver<PdfPageMsg>>,
}

impl ImageView {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            pending_release: Vec::new(),
            gif_stream: None,
            pending_drop_images: Vec::new(),
            active: 0,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            drag_origin: None,
            path: None,
            notice: None,
            drag_hover: false,
            drop_paths: Vec::new(),
            context_menu: None,
            wheel_accum: 0.0,
            canvas_bounds: Rc::new(Cell::new(None)),
            gallery: Vec::new(),
            gallery_active: None,
            gallery_hovered: false,
            pdf_find_open: false,
            pdf_find_query: String::new(),
            pdf_find_current: 0,
            pdf_text: None,
            pdf_text_pending: None,
            pdf_find_index: None,
            pdf_find_cache: None,
            thumb_pending: None,
            thumb_generation: 0,
            samples_loaded: false,
            image_queue: VecDeque::new(),
            image_pending: None,
            pdf_probe_pending: None,
            pdf_generation: 0,
            pdf_pending: None,
        }
    }

    /// 示例图延迟到首次进入图像视图且未打开文件时生成，避免启动期阻塞。
    pub fn ensure_samples(&mut self) {
        if self.samples_loaded {
            return;
        }
        self.samples_loaded = true;
        if self.items.is_empty() {
            self.items = samples::sample_images()
                .into_iter()
                .map(|(name, data)| build_item(name.to_string(), data, None))
                .collect();
            self.active = 0;
        }
    }

    pub fn current(&self) -> &ImageItem {
        &self.items[self.active]
    }

    pub fn is_animating(&self) -> bool {
        self.gif_stream.as_ref().is_some_and(|s| !s.finished)
    }

    pub fn stop_gif_stream(&mut self) {
        if let Some(mut stream) = self.gif_stream.take() {
            stream.cancel.store(true, Ordering::Relaxed);
            if let Some(frame) = stream.frame_image.take() {
                self.pending_drop_images.push(frame);
            }
        }
    }

    /// 当前图片是 GIF 时启动流式解码线程；切换图片或非 GIF 时停止旧流。
    pub fn ensure_gif_stream(&mut self) {
        let active_gif = self
            .items
            .get(self.active)
            .filter(|it| it.is_gif && !it.loading && it.pdf.is_none())
            .and_then(|it| it.source_path.clone());
        let same = match (&self.gif_stream, &active_gif) {
            (Some(stream), Some(path)) => stream.path == *path,
            _ => false,
        };
        if same {
            return;
        }
        self.stop_gif_stream();
        if let Some(path) = active_gif {
            self.gif_stream = Some(spawn_gif_stream(path));
        }
    }

    fn tick_gif(&mut self) -> bool {
        let now = Instant::now();
        let mut dropped: Option<Arc<RenderImage>> = None;
        let mut changed = false;
        {
            let Some(stream) = self.gif_stream.as_mut() else {
                return false;
            };
            if stream.finished {
                return false;
            }
            let due = stream.frame_image.is_none()
                || now.saturating_duration_since(stream.last_frame_at)
                    >= Duration::from_millis(stream.delay_ms.max(16));
            if !due {
                return false;
            }
            match stream.rx.try_recv() {
                Ok(msg) => {
                    let delay = msg.delay_ms;
                    if let Some(frame) = gif_msg_to_frame(msg) {
                        dropped = stream.frame_image.replace(frame);
                        stream.delay_ms = delay;
                        stream.last_frame_at = now;
                        changed = true;
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    stream.finished = true;
                    changed = true;
                }
            }
        }
        if let Some(old) = dropped.take() {
            self.pending_drop_images.push(old);
        }
        changed
    }

    pub fn is_busy(&self) -> bool {
        !self.image_queue.is_empty()
            || self.image_pending.is_some()
            || self.pdf_probe_pending.is_some()
            || self.pdf_pending.is_some()
            || self.pdf_text_pending.is_some()
            || self.thumb_pending.is_some()
    }

    fn start_next_image_load(&mut self) {
        if self.image_pending.is_some() {
            return;
        }
        let Some((index, path)) = self.image_queue.pop_front() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.image_pending = Some(rx);
        let load_path = path.clone();
        let _ = std::thread::Builder::new()
            .name("omall-image-open".into())
            .spawn(move || {
                let result = load_image_file(&load_path);
                let _ = tx.send(ImageLoadedMsg {
                    index,
                    path: load_path,
                    result,
                });
            });
    }

    /// 懒加载 PDF 页面：切到某一页时才在后台渲染，并释放其它 PDF 页的位图以节省内存。
    pub fn ensure_rendered(&mut self, index: usize) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        if item.rendered || item.loading {
            return;
        }
        let Some(pdf) = item.pdf.clone() else {
            self.items[index].rendered = true;
            return;
        };
        // 切页时取消上一页仍在加载的占位状态，避免旧页永远停在 loading。
        for (i, it) in self.items.iter_mut().enumerate() {
            if i != index && it.pdf.is_some() && it.loading {
                it.loading = false;
            }
        }
        self.items[index].loading = true;
        self.pdf_generation += 1;
        let generation = self.pdf_generation;
        let (tx, rx) = mpsc::channel();
        self.pdf_pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-image-pdf".into())
            .spawn(move || {
                let result = load_pdf_page(&pdf.path, pdf.page);
                let _ = tx.send(PdfPageMsg {
                    generation,
                    index,
                    result,
                });
            });
    }

    /// 当前 PDF 的页面区间（同路径的连续页面条目）。
    fn pdf_page_range(&self, index: usize) -> Option<(usize, usize)> {
        let path = self.items.get(index)?.pdf.as_ref()?.path.clone();
        let mut start = index;
        while start > 0
            && self.items[start - 1]
                .pdf
                .as_ref()
                .is_some_and(|p| p.path == path)
        {
            start -= 1;
        }
        let mut end = index + 1;
        while end < self.items.len()
            && self.items[end]
                .pdf
                .as_ref()
                .is_some_and(|p| p.path == path)
        {
            end += 1;
        }
        Some((start, end))
    }

    fn current_gallery_index(&self) -> Option<usize> {
        let current = self.items.get(self.active)?;
        if current.pdf.is_some() {
            return None;
        }
        let cur_path = current.source_path.as_deref()?;
        self.gallery
            .iter()
            .position(|g| g.path == cur_path)
            .or_else(|| {
                self.gallery.iter().position(|g| {
                    g.path
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&cur_path.to_string_lossy())
                })
            })
    }

    fn ensure_current_gallery(&mut self) {
        if self.items.get(self.active).is_some_and(|i| i.pdf.is_some()) {
            return;
        }
        if self.current_gallery_index().is_some() {
            return;
        }
        if let Some(path) = self.items.get(self.active).and_then(|i| i.source_path.clone()) {
            self.load_gallery_for(&path);
        }
    }

    pub fn prev(&mut self) {
        if self.items.get(self.active).is_some_and(|i| i.pdf.is_some()) {
            if let Some((start, end)) = self.pdf_page_range(self.active)
                && end - start > 1
            {
                let target = if self.active > start { self.active - 1 } else { end - 1 };
                self.active = target;
                self.reset_view();
            }
            return;
        }
        self.ensure_current_gallery();
        if self.gallery.len() > 1
            && let Some(idx) = self.current_gallery_index()
        {
            let n = self.gallery.len();
            let target = (idx + n - 1) % n;
            self.activate_gallery(target);
            return;
        }
        let n = self.items.len();
        if n <= 1 {
            return;
        }
        self.active = (self.active + n - 1) % n;
        self.reset_view();
    }

    pub fn next(&mut self) {
        if self.items.get(self.active).is_some_and(|i| i.pdf.is_some()) {
            if let Some((start, end)) = self.pdf_page_range(self.active)
                && end - start > 1
            {
                let target = if self.active + 1 < end { self.active + 1 } else { start };
                self.active = target;
                self.reset_view();
            }
            return;
        }
        self.ensure_current_gallery();
        if self.gallery.len() > 1
            && let Some(idx) = self.current_gallery_index()
        {
            let n = self.gallery.len();
            let target = (idx + 1) % n;
            self.activate_gallery(target);
            return;
        }
        let n = self.items.len();
        if n <= 1 {
            return;
        }
        self.active = (self.active + 1) % n;
        self.reset_view();
    }

    fn current_pdf_path(&self) -> Option<PathBuf> {
        self.items
            .get(self.active)?
            .pdf
            .as_ref()
            .map(|p| p.path.clone())
    }

    pub fn ensure_pdf_text(&mut self, path: &Path) {
        if self.pdf_text.as_ref().is_some_and(|(p, _)| p == path)
            || self.pdf_text_pending.is_some()
        {
            return;
        }
        let worker_path = path.to_path_buf();
        let (tx, rx) = mpsc::channel();
        self.pdf_text_pending = Some(rx);
        let _ = std::thread::Builder::new()
            .name("omall-pdf-text".into())
            .spawn(move || {
                let result = extract_pdf_text_pages(&worker_path);
                let _ = tx.send((worker_path, result));
            });
    }

    /// 按 PDF 文本与查询缓存匹配结果，查询或文本未变化时直接复用。
    pub fn pdf_find_matches(&mut self, query: &str) -> Vec<(usize, usize)> {
        let Some(pdf_path) = self.current_pdf_path() else {
            return Vec::new();
        };
        if self.pdf_text.as_ref().is_none_or(|(p, _)| p != &pdf_path) {
            return Vec::new();
        }
        let query = query.trim();
        if query.is_empty() {
            return Vec::new();
        }
        if self.pdf_find_index.as_ref().is_none_or(|(p, _)| p != &pdf_path) {
            let indexes = self
                .pdf_text
                .as_ref()
                .map(|(_, pages)| {
                    pages
                        .iter()
                        .map(|text| crate::views::FindTextIndex::new(text))
                        .collect()
                })
                .unwrap_or_default();
            self.pdf_find_index = Some((pdf_path.clone(), indexes));
        }
        if let Some((p, q, cached)) = &self.pdf_find_cache
            && p == &pdf_path
            && q == query
        {
            return cached.clone();
        }
        let matches: Vec<(usize, usize)> = self
            .pdf_find_index
            .as_ref()
            .map(|(_, indexes)| {
                indexes
                    .iter()
                    .enumerate()
                    .flat_map(|(pi, index)| {
                        index
                            .find(query)
                            .into_iter()
                            .map(move |(start, _)| (pi, start))
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.pdf_find_cache = Some((pdf_path, query.to_string(), matches.clone()));
        matches
    }

    pub fn pdf_find_goto(&mut self, query: &str, index: usize) -> (usize, usize) {
        let matches = self.pdf_find_matches(query);
        if matches.is_empty() {
            self.pdf_find_current = 0;
            return (0, 0);
        }
        let cur = index % matches.len();
        self.pdf_find_current = cur;
        let (page_idx, _) = matches[cur];
        if let Some(pdf_path) = self.current_pdf_path()
            && let Some(target) = self.items.iter().position(|it| {
                it.pdf
                    .as_ref()
                    .is_some_and(|p| p.path == pdf_path && p.page == page_idx)
            })
        {
            if target != self.active {
                self.active = target;
                self.reset_view();
            }
            self.ensure_rendered(target);
        }
        (cur, matches.len())
    }

    /// 点击同级目录缩略图或上一张/下一张时切换到目录中的图片。
    pub fn activate_gallery(&mut self, index: usize) {
        let Some(target) = self.gallery.get(index).map(|g| g.path.clone()) else {
            return;
        };
        self.gallery_active = Some(index);
        self.reset_view();
        self.request_thumbnail(index);
        if let Some(i) = self
            .items
            .iter()
            .position(|it| it.source_path.as_deref() == Some(target.as_path()))
        {
            self.active = i;
            self.path = Some(target);
            self.ensure_rendered(i);
            self.notice = None;
            return;
        }
        let _ = self.open_file_internal(target, false);
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        loop {
            let msg = match self.thumb_pending.as_ref().map(|rx| rx.try_recv()) {
                Some(Ok(m)) => Some(m),
                Some(Err(TryRecvError::Empty)) => None,
                Some(Err(TryRecvError::Disconnected)) => {
                    self.thumb_pending = None;
                    None
                }
                None => None,
            };
            let Some(msg) = msg else {
                break;
            };
            match msg {
                ThumbMsg::Ready {
                    generation,
                    path,
                    png,
                } => {
                    let mut updated = false;
                    if generation == self.thumb_generation
                        && let Some(item) = self.gallery.iter_mut().find(|g| g.path == path)
                    {
                        item.thumb =
                            ThumbState::Ready(Arc::new(Image::from_bytes(ImageFormat::Png, png)));
                        changed = true;
                        updated = true;
                    }
                    if updated {
                        self.enforce_thumb_cache_limit();
                    }
                }
                ThumbMsg::Failed { generation, path } => {
                    if generation == self.thumb_generation
                        && let Some(item) = self.gallery.iter_mut().find(|g| g.path == path)
                    {
                        item.thumb = ThumbState::Failed;
                        changed = true;
                    }
                }
            }
        }

        self.start_next_image_load();
        let img_msg = self.image_pending.as_ref().map(|rx| rx.try_recv());
        match img_msg {
            Some(Ok(msg)) => {
                self.image_pending = None;
                if let Some(item) = self.items.get_mut(msg.index)
                    && item.source_path.as_deref() == Some(msg.path.as_path())
                    && item.loading
                {
                    match msg.result {
                        Ok(loaded) => {
                            item.width = loaded.width;
                            item.height = loaded.height;
                            item.size_label = loaded.size_label;
                            item.handle =
                                Arc::new(Image::from_bytes(ImageFormat::Png, loaded.png));
                            item.data = loaded.data;
                            item.is_gif = loaded.is_gif;
                            item.loading = false;
                            item.rendered = true;
                        }
                        Err(e) => {
                            item.loading = false;
                            item.rendered = false;
                            self.notice = Some(e);
                        }
                    }
                    changed = true;
                }
                self.start_next_image_load();
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                self.image_pending = None;
                self.notice = Some("图片加载线程意外退出".into());
                changed = true;
                self.start_next_image_load();
            }
            None => {}
        }

        if self.tick_gif() {
            changed = true;
        }

        let probe_msg = self.pdf_probe_pending.as_ref().map(|rx| rx.try_recv());
        match probe_msg {
            Some(Ok(PdfProbeMsg {
                index,
                path,
                result,
            })) => {
                self.pdf_probe_pending = None;
                {
                    let start_idx = self
                        .items
                        .get(index)
                        .filter(|it| {
                            it.source_path.as_deref() == Some(path.as_path())
                                && it.loading
                                && it.pdf.is_none()
                        })
                        .map(|_| index);
                    if let Some(start_idx) = start_idx {
                        match result {
                            Ok(total) if total > 0 => {
                                let total = total.min(PDF_MAX_PAGES);
                                let file_name = path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_else(|| "file".into());
                                let mut pages = Vec::with_capacity(total);
                                for page in 0..total {
                                    let (handle, data) = dummy_image();
                                    pages.push(ImageItem {
                                        name: format!("{file_name} · {}", crate::i18n::page_label(page + 1, total)),
                                        width: 0,
                                        height: 0,
                                        size_label: crate::i18n::page_label(page + 1, total),
                                        handle,
                                        data,
                                        pdf: Some(PdfRef {
                                            path: path.clone(),
                                            page,
                                        }),
                                        is_gif: false,
                                        rendered: false,
                                        loading: false,
                                        source_path: Some(path.clone()),
                                    });
                                }
                                self.items.splice(start_idx..=start_idx, pages);
                                self.active = start_idx;
                                self.reset_view();
                                self.path = Some(path);
                                self.notice = Some(format!("已打开 PDF：共 {total} 页"));
                                self.ensure_rendered(start_idx);
                            }
                            Ok(_) => {
                                if let Some(removed) = self.items.get(start_idx).map(|it| it.handle.clone()) {
                                    self.pending_release.push(removed);
                                }
                                self.items.remove(start_idx);
                                if self.items.is_empty() {
                                    self.active = 0;
                                } else if self.active >= self.items.len() {
                                    self.active = self.items.len() - 1;
                                }
                                self.notice = Some("PDF 没有可显示的页面".into());
                            }
                            Err(e) => {
                                if let Some(removed) = self.items.get(start_idx).map(|it| it.handle.clone()) {
                                    self.pending_release.push(removed);
                                }
                                self.items.remove(start_idx);
                                if self.items.is_empty() {
                                    self.active = 0;
                                } else if self.active >= self.items.len() {
                                    self.active = self.items.len() - 1;
                                }
                                self.notice = Some(format!("PDF 打开失败：{e}"));
                            }
                        }
                        changed = true;
                    }
                }
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                self.pdf_probe_pending = None;
                changed = true;
            }
            None => {}
        }

        let pdf_text_msg = self.pdf_text_pending.as_ref().map(|rx| rx.try_recv());
        match pdf_text_msg {
            Some(Ok((path, result))) => {
                self.pdf_text_pending = None;
                match result {
                    Ok(pages) => {
                        self.pdf_text = Some((path.clone(), pages));
                        self.pdf_find_index = None;
                        self.pdf_find_cache = None;
                        if self.pdf_find_open {
                            if let Some(cur_path) = self.current_pdf_path() {
                                if cur_path == path {
                                    let q = self.pdf_find_query.clone();
                                    self.pdf_find_goto(&q, 0);
                                } else {
                                    self.ensure_pdf_text(&cur_path);
                                }
                            }
                        }
                        changed = true;
                    }
                    Err(e) => {
                        self.notice = Some(format!("PDF 文本提取失败：{e}"));
                        changed = true;
                    }
                }
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                self.pdf_text_pending = None;
                changed = true;
            }
            None => {}
        }

        let pdf_msg = self.pdf_pending.as_ref().map(|rx| rx.try_recv());
        match pdf_msg {
            Some(Ok(PdfPageMsg {
                generation,
                index,
                result,
            })) => {
                self.pdf_pending = None;
                if generation == self.pdf_generation {
                    let matches_page = self
                        .items
                        .get(index)
                        .is_some_and(|it| it.pdf.is_some() && it.loading);
                    if matches_page {
                        match result {
                            Ok(loaded) => {
                                let (handle, data) = (
                                    Arc::new(Image::from_bytes(ImageFormat::Png, loaded.png)),
                                    loaded.data,
                                );
                                let mut old_handles = Vec::new();
                                for (i, it) in self.items.iter_mut().enumerate() {
                                    if i != index && it.pdf.is_some() && it.rendered {
                                        let (dh, dd) = dummy_image();
                                        let old = std::mem::replace(&mut it.handle, dh);
                                        if it.width > 0 && it.height > 0 {
                                            old_handles.push(old);
                                        }
                                        it.data = dd;
                                        it.width = 0;
                                        it.height = 0;
                                        it.rendered = false;
                                        it.loading = false;
                                    }
                                }
                                if let Some(item) = self.items.get_mut(index) {
                                    item.width = loaded.width;
                                    item.height = loaded.height;
                                    item.size_label = loaded.size_label;
                                    let old = std::mem::replace(&mut item.handle, handle);
                                    if item.rendered {
                                        old_handles.push(old);
                                    }
                                    item.data = data;
                                    item.rendered = true;
                                    item.loading = false;
                                }
                                self.pending_release.extend(old_handles);
                            }
                            Err(e) => {
                                if let Some(item) = self.items.get_mut(index) {
                                    item.loading = false;
                                    item.rendered = true;
                                }
                                self.notice = Some(format!("PDF 页面渲染失败：{e}"));
                            }
                        }
                        changed = true;
                    }
                } else if let Some(item) = self.items.get_mut(index)
                    && item.loading
                {
                    item.loading = false;
                }
            }
            Some(Err(TryRecvError::Empty)) => {}
            Some(Err(TryRecvError::Disconnected)) => {
                self.pdf_pending = None;
                changed = true;
            }
            None => {}
        }
        self.enforce_item_limit();
        changed
    }


    /// 取消在途后台解码/缩略图线程并释放图片缓存与目录缩略图栏（功能关闭或关闭最后一个图片标签时调用）。
    pub fn release_background(&mut self, window: &mut Window, cx: &mut App) {
        self.image_queue.clear();
        self.image_pending = None;
        self.pdf_probe_pending = None;
        self.pdf_pending = None;
        self.pdf_text_pending = None;
        self.pdf_text = None;
        self.pdf_find_index = None;
        self.pdf_find_cache = None;
        self.pdf_find_open = false;
        self.pdf_find_query.clear();
        self.pdf_find_current = 0;
        self.thumb_pending = None;
        self.thumb_generation += 1;
        self.pdf_generation += 1;
        self.stop_gif_stream();
        for old in self.pending_drop_images.drain(..) {
            let _ = window.drop_image(old);
        }
        for item in self.items.drain(..) {
            self.pending_release.push(item.handle);
        }
        self.queue_gallery_releases();
        self.active = 0;
        self.reset_view();
        self.path = None;
        self.notice = None;
        self.gallery.clear();
        self.gallery_active = None;
        self.gallery_hovered = false;
        self.samples_loaded = false;
        self.drain_image_releases(cx);
    }

    /// 把已不再引用的图片句柄交给 GPUI 资源缓存释放，避免解码位图常驻内存。
    pub fn drain_image_releases(&mut self, cx: &mut App) {
        for handle in self.pending_release.drain(..) {
            handle.release_asset(cx);
        }
    }

    /// 清空目录缩略图栏并把已生成的缩略图图片句柄排入释放队列。
    pub(crate) fn queue_gallery_releases(&mut self) {
        for item in self.gallery.drain(..) {
            if let ThumbState::Ready(handle) = item.thumb {
                self.pending_release.push(handle);
            }
        }
    }

    pub fn zoom_in(&mut self) {
        self.zoom = (self.zoom * 1.25).min(4.0);
        self.reset_pan();
    }

    pub fn zoom_out(&mut self) {
        self.zoom = (self.zoom / 1.25).max(0.25);
        self.reset_pan();
    }

    pub fn fit(&mut self) {
        self.zoom = 1.0;
        self.reset_pan();
    }

    fn reset_view(&mut self) {
        self.zoom = 1.0;
        self.reset_pan();
    }

    fn reset_pan(&mut self) {
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag_origin = None;
    }

    pub fn is_panning(&self) -> bool {
        self.drag_origin.is_some()
    }

    pub fn begin_pan(&mut self, x: f32, y: f32) {
        self.drag_origin = Some((x, y, self.pan_x, self.pan_y));
    }

    pub fn end_pan(&mut self) {
        self.drag_origin = None;
    }

    /// 拖拽平移并限制在可移动范围内；返回平移量是否发生变化。
    pub fn drag_pan(&mut self, x: f32, y: f32) -> bool {
        let Some((sx, sy, base_x, base_y)) = self.drag_origin else {
            return false;
        };
        let (nx, ny) = self.clamp_pan(base_x + (x - sx), base_y + (y - sy));
        if (nx - self.pan_x).abs() < 0.01 && (ny - self.pan_y).abs() < 0.01 {
            return false;
        }
        self.pan_x = nx;
        self.pan_y = ny;
        true
    }

    fn pan_limits(&self) -> (f32, f32) {
        let Some((_, _, bw, bh)) = self.canvas_bounds.get() else {
            return (0.0, 0.0);
        };
        let item = self.current();
        let (img_w, img_h) = (item.width as f32, item.height as f32);
        if img_w <= 0.0 || img_h <= 0.0 || bw <= 1.0 || bh <= 1.0 {
            return (0.0, 0.0);
        }
        let fit = (((bw - IMAGE_CANVAS_PAD * 2.0) / img_w)
            .min((bh - IMAGE_CANVAS_PAD * 2.0) / img_h))
            .max(0.01);
        let scale = fit * self.zoom;
        let dw = img_w * scale;
        let dh = img_h * scale;
        (((dw - bw) / 2.0).max(0.0), ((dh - bh) / 2.0).max(0.0))
    }

    fn clamp_pan(&self, x: f32, y: f32) -> (f32, f32) {
        let (max_x, max_y) = self.pan_limits();
        (x.clamp(-max_x, max_x), y.clamp(-max_y, max_y))
    }

    pub fn clamp_pan_to_bounds(&mut self) {
        let (nx, ny) = self.clamp_pan(self.pan_x, self.pan_y);
        self.pan_x = nx;
        self.pan_y = ny;
    }

    pub fn rotate_right(&mut self) {
        self.ensure_rendered(self.active);
        self.stop_gif_stream();
        let item = &mut self.items[self.active];
        if item.width == 0 || item.height == 0 {
            return;
        }
        let rotated = item.data.rotate90();
        let name = item.name.clone();
        let size = item.size_label.clone();
        let source = item.source_path.clone();
        let mut rebuilt = build_item(name, rotated, Some(size));
        rebuilt.source_path = source;
        let zoom = self.zoom;
        let old_handle = item.handle.clone();
        *item = rebuilt;
        self.pending_release.push(old_handle);
        self.zoom = zoom;
        self.reset_pan();
    }

    pub fn open_path(&mut self, path: PathBuf) {
        self.open_file_internal(path, true);
    }

    /// 切换到该路径对应的已有条目；不存在时再打开。
    pub fn show_path(&mut self, path: PathBuf) {
        if let Some(index) = self
            .items
            .iter()
            .position(|it| it.source_path.as_deref() == Some(path.as_path()))
        {
            self.active = index;
            self.path = Some(path.clone());
            if self.items[index].pdf.is_none() {
                match self.gallery.iter().position(|g| {
                    g.path
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&path.to_string_lossy())
                }) {
                    Some(gi) => self.gallery_active = Some(gi),
                    None => self.load_gallery_for(&path),
                }
            }
            self.reset_view();
            self.notice = None;
            return;
        }
        self.open_path(path);
    }

    /// 条目超过上限时淘汰最旧的非当前条目（保留当前项、加载中项与当前 PDF 各页）。
    /// 有在途消息携带条目下标时暂不淘汰，避免下标错位，等空闲后再清理。
    fn enforce_item_limit(&mut self) {
        if self.items.len() <= IMAGE_ITEM_LIMIT {
            return;
        }
        if self.image_pending.is_some()
            || !self.image_queue.is_empty()
            || self.pdf_probe_pending.is_some()
            || self.pdf_pending.is_some()
        {
            return;
        }
        let current_pdf = self
            .items
            .get(self.active)
            .and_then(|it| it.pdf.as_ref())
            .map(|p| p.path.clone());
        let mut i = 0usize;
        while self.items.len() > IMAGE_ITEM_LIMIT && i < self.items.len() {
            let keep = i == self.active
                || self.items[i].loading
                || current_pdf.as_ref().is_some_and(|pdf| {
                    self.items[i]
                        .pdf
                        .as_ref()
                        .is_some_and(|p| &p.path == pdf)
                });
            if keep {
                i += 1;
                continue;
            }
            if let Some(removed) = self.items.get(i).map(|it| it.handle.clone()) {
                self.pending_release.push(removed);
            }
            self.items.remove(i);
            if self.active > i {
                self.active -= 1;
            }
            for (idx, _) in self.image_queue.iter_mut() {
                if *idx > i {
                    *idx -= 1;
                }
            }
        }
    }

    fn open_file_internal(&mut self, path: PathBuf, rescan_gallery: bool) -> bool {
        self.notice = None;
        self.enforce_item_limit();
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        let is_pdf = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("pdf"))
            .unwrap_or(false);
        let (handle, data) = dummy_image();
        if is_pdf {
            self.queue_gallery_releases();
            self.gallery_active = None;
            self.pdf_find_open = false;
            self.pdf_find_query.clear();
            self.pdf_find_current = 0;
            self.thumb_generation += 1;
            self.thumb_pending = None;
            let index = self.items.len();
            self.items.push(ImageItem {
                name: file_name,
                width: 0,
                height: 0,
                size_label: crate::i18n::t("正在读取 PDF…").into(),
                handle,
                data,
                pdf: None,
                is_gif: false,
                rendered: false,
                loading: true,
                source_path: Some(path.clone()),
            });
            self.active = index;
            self.enforce_item_limit();
            let index = self.active;
            self.reset_view();
            self.path = Some(path.clone());
            self.notice = Some("正在读取 PDF…".into());
            let (tx, rx) = mpsc::channel();
            self.pdf_probe_pending = Some(rx);
            let probe_path = path.clone();
            let _ = std::thread::Builder::new()
                .name("omall-image-pdf-probe".into())
                .spawn(move || {
                    let result = pdf_page_count(&probe_path);
                    let _ = tx.send(PdfProbeMsg {
                        index,
                        path: probe_path,
                        result,
                    });
                });
            return true;
        }
        let index = self.items.len();
        self.items.push(ImageItem {
            name: file_name,
            width: 0,
            height: 0,
            size_label: String::new(),
            handle,
            data,
            pdf: None,
            is_gif: false,
            rendered: false,
            loading: true,
            source_path: Some(path.clone()),
        });
        self.active = index;
        self.enforce_item_limit();
        let index = self.active;
        self.reset_view();
        self.path = Some(path.clone());
        self.image_queue.push_back((index, path.clone()));
        if rescan_gallery {
            self.load_gallery_for(&path);
        }
        self.start_next_image_load();
        true
    }

    pub fn drop_entered(&mut self, paths: Vec<PathBuf>) {
        self.drag_hover = true;
        self.drop_paths = paths;
        self.context_menu = None;
    }

    pub fn clear_drop(&mut self) {
        self.drag_hover = false;
        self.drop_paths.clear();
    }

    /// 拖入文件后打开：仅接受图片与 PDF，返回成功打开的路径列表。
    pub fn drop_submit(&mut self) -> Vec<PathBuf> {
        let paths = std::mem::take(&mut self.drop_paths);
        self.drag_hover = false;
        let mut opened = Vec::new();
        let mut skipped = 0usize;
        for p in paths {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let supported = p.is_file()
                && (crate::views::is_image_ext(&ext) || ext == "pdf");
            if !supported {
                skipped += 1;
                continue;
            }
            let before = self.items.len();
            self.open_path(p.clone());
            if self.items.len() > before {
                opened.push(p);
            } else {
                skipped += 1;
            }
        }
        if !opened.is_empty() {
            self.notice = Some(if skipped > 0 {
                format!(
                    "已通过拖拽打开 {} 个文件，忽略 {} 个不支持的文件",
                    opened.len(),
                    skipped
                )
            } else {
                format!("已通过拖拽打开 {} 个文件", opened.len())
            });
        } else if skipped > 0 {
            self.notice =
                Some("仅支持拖入图片（png / jpg / jpeg / gif / webp / bmp）或 PDF 文件".into());
        }
        opened
    }

    /// 将当前显示的图片（含 PDF 当前页）导出为 PNG 并设为 Windows 桌面壁纸。
    pub fn set_wallpaper(&mut self) -> Result<(), String> {
        self.ensure_rendered(self.active);
        let item = self
            .items
            .get(self.active)
            .ok_or_else(|| "没有可用的图片".to_string())?;
        if item.width == 0 || item.height == 0 {
            return Err("当前图片尚未加载完成".into());
        }
        let png = samples::encode_png(&item.data);
        let dir = Prefs::dir().join("wallpapers");
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建壁纸目录失败：{e}"))?;
        let file = dir.join("wallpaper.png");
        std::fs::write(&file, png).map_err(|e| format!("写入壁纸文件失败：{e}"))?;
        set_windows_wallpaper(&file)
    }
}

fn views_format_size(bytes: usize) -> String {
    crate::views::format_size(bytes)
}

fn dummy_image() -> (Arc<Image>, DynamicImage) {
    let data = DynamicImage::new_rgba8(1, 1);
    let png = samples::encode_png(&data);
    (Arc::new(Image::from_bytes(ImageFormat::Png, png)), data)
}

fn build_item(name: String, data: DynamicImage, size_label: Option<String>) -> ImageItem {
    let (w, h) = (data.width(), data.height());
    build_item_with_size(name, data, w, h, size_label)
}

fn build_item_with_size(
    name: String,
    data: DynamicImage,
    width: u32,
    height: u32,
    size_label: Option<String>,
) -> ImageItem {
    let png = samples::encode_png(&data);
    let size_label = size_label.unwrap_or_else(|| crate::views::format_size(png.len()));
    let handle = Arc::new(Image::from_bytes(ImageFormat::Png, png));
    ImageItem {
        name,
        width,
        height,
        size_label,
        handle,
        data,
        pdf: None,
        is_gif: false,
        rendered: true,
        loading: false,
        source_path: None,
    }
}

fn read_pdf_bytes(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path)
        .map_err(|e| format!("无法读取 PDF 信息：{e}"))?
        .len();
    if len > PDF_MAX_FILE_BYTES {
        return Err(format!(
            "PDF 文件过大（{} MB），无法打开",
            len / (1024 * 1024)
        ));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

fn pdf_page_count(path: &std::path::Path) -> Result<usize, String> {
    let bytes = read_pdf_bytes(path)?;
    let pdf = hayro::hayro_syntax::Pdf::new(bytes).map_err(|e| format!("{e:?}"))?;
    Ok(pdf.pages().len())
}

struct PdfTextCollector {
    runs: Vec<String>,
}

impl<'a> hayro::hayro_interpret::Device<'a> for PdfTextCollector {
    fn draw_path(&mut self, _: &hayro::kurbo::BezPath, _: hayro::hayro_interpret::DrawProps<'a>, _: &hayro::hayro_interpret::DrawMode) {}
    fn push_clip_path(&mut self, _: &hayro::hayro_interpret::ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<hayro::hayro_interpret::SoftMask<'a>>,
        _: hayro::hayro_interpret::BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_glyph_run(
        &mut self,
        glyph_run: &hayro::hayro_interpret::font::GlyphRun<'_, 'a>,
        _: hayro::hayro_interpret::DrawProps<'a>,
        _: &hayro::hayro_interpret::DrawMode,
    ) {
        use hayro::hayro_interpret::hayro_cmap::BfString;
        let mut text = String::new();
        for glyph in glyph_run.glyphs() {
            if let Some(unicode) = glyph.as_unicode() {
                match unicode {
                    BfString::Char(c) => text.push(c),
                    BfString::String(s) => text.push_str(&s),
                }
            }
        }
        if !text.is_empty() {
            self.runs.push(text);
        }
    }
    fn draw_image(&mut self, _: hayro::hayro_interpret::Image<'a, '_>, _: hayro::hayro_interpret::ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

fn extract_pdf_text_pages(path: &std::path::Path) -> Result<Vec<String>, String> {
    use hayro::hayro_interpret::hayro_syntax::Pdf;
    use hayro::hayro_interpret::{
        Context, InterpreterCache, InterpreterSettings, TransformExt, interpret_page,
    };
    use hayro::kurbo::Rect;

    let bytes = read_pdf_bytes(path)?;
    let pdf = Pdf::new(bytes).map_err(|e| format!("{e:?}"))?;
    let cache = InterpreterCache::new();
    let settings = InterpreterSettings::default();
    let pages = pdf.pages();
    let mut out = Vec::with_capacity(pages.len());
    for i in 0..pages.len() {
        let Some(page) = pages.get(i) else {
            out.push(String::new());
            continue;
        };
        let (pw, ph) = page.render_dimensions();
        let transform = page.initial_transform(true).to_kurbo();
        let bbox = Rect::new(0.0, 0.0, pw as f64, ph as f64);
        let mut ctx = Context::new(transform, bbox, &cache, page.xref(), settings.clone());
        let mut collector = PdfTextCollector { runs: Vec::new() };
        interpret_page(&page, &mut ctx, &mut collector);
        let mut page_text = String::new();
        for run in collector.runs {
            if !page_text.is_empty() {
                page_text.push(' ');
            }
            page_text.push_str(&run);
        }
        out.push(page_text);
    }
    Ok(out)
}

fn render_pdf_page(path: &std::path::Path, page_index: usize) -> Result<DynamicImage, String> {
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::hayro_syntax::Pdf;
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

    let bytes = read_pdf_bytes(path)?;
    let pdf = Pdf::new(bytes).map_err(|e| format!("{e:?}"))?;
    let pages = pdf.pages();
    let page = pages
        .get(page_index)
        .ok_or_else(|| "页码超出范围".to_string())?;
    let (pw, ph) = page.render_dimensions();
    let max_side = pw.max(ph).max(1.0);
    // 超大页面按比例缩小到长边上限，避免渲染出超大位图。
    let scale = (PDF_RENDER_MAX_SIDE / max_side).min(2.5);
    let cache = RenderCache::new();
    let interpreter_settings = InterpreterSettings::default();
    let render_settings = RenderSettings::default();
    let pixmap_settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    let pixmap = render(
        page,
        &cache,
        &interpreter_settings,
        &render_settings,
        &pixmap_settings,
    );
    let png = pixmap.into_png().map_err(|e| format!("{e:?}"))?;
    image::load_from_memory(&png).map_err(|e| format!("PDF 页面解码失败：{e}"))
}

fn set_windows_wallpaper(path: &std::path::Path) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SystemParametersInfoW,
    };
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            wide.as_ptr() as *mut core::ffi::c_void,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
    };
    if ok == 0 {
        Err("系统拒绝设置桌面壁纸".into())
    } else {
        Ok(())
    }
}

impl Omall {
    pub(crate) fn open_pdf_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pdf_path) = self.image.current_pdf_path() else {
            self.image.notice = Some(crate::i18n::t("仅 PDF 支持查找").into());
            cx.notify();
            return;
        };
        self.office.find_open = false;
        self.image.pdf_find_open = true;
        self.image.ensure_pdf_text(&pdf_path);
        let query = self.image.pdf_find_query.clone();
        self.find_input.update(cx, |state, cx| {
            state.set_value(query, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn close_pdf_find(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.image.pdf_find_open = false;
        cx.notify();
    }

    pub(crate) fn pdf_find_prev(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.pdf_find_step(-1, cx);
    }

    pub(crate) fn pdf_find_next(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.pdf_find_step(1, cx);
    }

    pub(crate) fn pdf_find_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let query = self.image.pdf_find_query.clone();
        let matches = self.image.pdf_find_matches(&query);
        if matches.is_empty() {
            self.image.pdf_find_current = 0;
            cx.notify();
            return;
        }
        let len = matches.len() as isize;
        let cur = (self.image.pdf_find_current as isize + delta).rem_euclid(len) as usize;
        let (cur, _) = self.image.pdf_find_goto(&query, cur);
        self.image.pdf_find_current = cur;
        cx.notify();
    }

    pub(crate) fn pdf_find_refresh(&mut self, cx: &mut Context<Self>) {
        self.image.pdf_find_current = 0;
        let query = self.image.pdf_find_query.clone();
        let matches = self.image.pdf_find_matches(&query);
        if !matches.is_empty() {
            let (cur, _) = self.image.pdf_find_goto(&query, 0);
            self.image.pdf_find_current = cur;
        }
        cx.notify();
    }

    fn set_image_wheel_mode(&mut self, mode: ImageWheelMode, cx: &mut Context<Self>) {
        let mut prefs = cx.global::<Prefs>().clone();
        prefs.image_wheel_mode = mode;
        crate::settings::commit_prefs(cx, &prefs);
        self.image.context_menu = None;
        self.image.notice = Some(format!("已设置：{}", mode.label()));
        cx.notify();
    }

    pub fn render_image(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.image.drain_image_releases(cx);
        self.image.ensure_gif_stream();
        for old in self.image.pending_drop_images.drain(..) {
            let _ = window.drop_image(old);
        }
        if !self.image_focus.is_focused(window) {
            self.image_focus.focus(window, cx);
        }
        self.image.ensure_samples();
        self.image.ensure_rendered(self.image.active);
        self.image.clamp_pan_to_bounds();
        let manifest: &Manifest = &self.manifests.image;
        let style = cx.global::<Prefs>().style_for("image", manifest.style());
        let fields = manifest.status_fields();

        // 暗黑主题保持沉浸深色；白天主题跟随全局浅色样式（不再固定黑底）。
        let palette = theme::view_colors(&style, 0x0b0d12, 0x14171e, 0x252a35);
        let canvas_bg = palette.canvas;
        let panel_bg = palette.panel;
        let ink = palette.ink;
        let muted = palette.muted;
        let accent = palette.accent;
        let line = palette.line;

        let notice = self.image.notice.clone();
        let stream_frame = self
            .image
            .gif_stream
            .as_ref()
            .and_then(|s| s.frame_image.clone());
        let item_handle = self.image.current().handle.clone();
        let render_image = if stream_frame.is_some() {
            stream_frame
        } else {
            item_handle.clone().use_render_image(window, cx)
        };
        let loading = self.image.current().loading;
        let show_loading = loading || render_image.is_none();
        let current = self.image.current();
        let img_w = current.width as f32;
        let img_h = current.height as f32;
        let size_label = current.size_label.clone();
        let frame_index = 0usize;
        let in_gallery = self.image.gallery.len() > 1
            && self.image.gallery_active.is_some()
            && current.pdf.is_none();
        let index_label = if in_gallery {
            let idx = self.image.gallery_active.unwrap_or(0);
            format!("{} / {}", idx + 1, self.image.gallery.len())
        } else {
            format!("{} / {}", self.image.active + 1, self.image.items.len())
        };
        let zoom = self.image.zoom;
        let pan_x = self.image.pan_x;
        let pan_y = self.image.pan_y;
        let panning = self.image.is_panning();
        let drag_hover = self.image.drag_hover;
        let context_menu = self.image.context_menu;
        let current_wheel = cx.global::<Prefs>().image_wheel_mode;
        let is_pdf = current.pdf.is_some();
        let pdf_find_bar = if self.image.pdf_find_open && is_pdf {
            let query = self.image.pdf_find_query.clone();
            let matches = self.image.pdf_find_matches(&query);
            let text_ready = self
                .image
                .current_pdf_path()
                .is_some_and(|p| self.image.pdf_text.as_ref().is_some_and(|(tp, _)| tp == &p));
            let status = if !text_ready && self.image.pdf_text_pending.is_some() {
                crate::i18n::t("正在提取文本…").to_string()
            } else {
                crate::views::find_status(self.image.pdf_find_current, matches.len())
            };
            Some(crate::views::render_find_bar(
                "pdf-find",
                &self.find_input,
                status,
                cx,
                Omall::pdf_find_prev,
                Omall::pdf_find_next,
                Omall::close_pdf_find,
            ))
        } else {
            None
        };

        let entity = cx.entity();
        let bounds_cell = self.image.canvas_bounds.clone();

        // ---- canvas ----
        let canvas_el = canvas(
            |_, _, _| (),
            move |bounds, _, window, _cx| {
                bounds_cell.set(Some((
                    bounds.origin.x.as_f32(),
                    bounds.origin.y.as_f32(),
                    bounds.size.width.as_f32(),
                    bounds.size.height.as_f32(),
                )));

                // 外部文件拖入：在绘制阶段注册窗口级 FileDropEvent 监听
                let entity = entity.clone();
                window.on_mouse_event(move |event: &FileDropEvent, phase, _window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    match event {
                        FileDropEvent::Entered { paths, .. } => {
                            let ps = paths.paths().to_vec();
                            let _ = entity.update(cx, |this, cx| {
                                this.image.drop_entered(ps);
                                cx.notify();
                            });
                        }
                        FileDropEvent::Submit { .. } => {
                            let _ = entity.update(cx, |this, cx| {
                                let opened = this.image.drop_submit();
                                if !opened.is_empty() {
                                    this.active = crate::app::Tab::Image;
                                    for p in &opened {
                                        this.history.record(p, "image");
                                    }
                                }
                                cx.notify();
                            });
                        }
                        FileDropEvent::Exited | FileDropEvent::Ended => {
                            let _ = entity.update(cx, |this, cx| {
                                if this.image.drag_hover || !this.image.drop_paths.is_empty() {
                                    this.image.clear_drop();
                                    cx.notify();
                                }
                            });
                        }
                        FileDropEvent::Pending { .. } => {}
                    }
                });

                let Some(render) = render_image.clone() else {
                    return;
                };
                crate::views::paint_fitted_image(
                    window,
                    bounds,
                    render,
                    frame_index,
                    img_w,
                    img_h,
                    IMAGE_CANVAS_PAD,
                    zoom,
                    pan_x,
                    pan_y,
                    6.0,
                );
            },
        )
        .size_full();

        let canvas_area = div()
            .id("image-canvas")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(canvas_bg)
            .overflow_hidden()
            .cursor(if panning {
                CursorStyle::ClosedHand
            } else if zoom > 1.0 {
                CursorStyle::OpenHand
            } else {
                CursorStyle::Arrow
            })
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _window, cx| {
                let delta_y = match ev.delta {
                    ScrollDelta::Lines(p) => p.y,
                    ScrollDelta::Pixels(p) => p.y.as_f32() / 48.0,
                    ScrollDelta::Pages(p) => p.y * 20.0,
                };
                this.image.wheel_accum += delta_y;
                if this.image.wheel_accum.abs() < 1.0 {
                    return;
                }
                let dir = this.image.wheel_accum.signum();
                this.image.wheel_accum = 0.0;
                let is_pdf = this.image.current().pdf.is_some();
                // PDF 默认滚轮翻页，Ctrl+滚轮缩放；普通图片保持全局滚轮设置。
                if is_pdf && ev.modifiers.control {
                    if dir > 0.0 {
                        this.image.zoom_in();
                    } else {
                        this.image.zoom_out();
                    }
                } else if is_pdf {
                    if dir > 0.0 {
                        this.image.prev();
                    } else {
                        this.image.next();
                    }
                } else {
                    match cx.global::<Prefs>().image_wheel_mode {
                        ImageWheelMode::Zoom => {
                            if dir > 0.0 {
                                this.image.zoom_in();
                            } else {
                                this.image.zoom_out();
                            }
                        }
                        ImageWheelMode::PrevNext => {
                            if dir > 0.0 {
                                this.image.prev();
                            } else {
                                this.image.next();
                            }
                        }
                    }
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    let pos = this
                        .image
                        .canvas_bounds
                        .get()
                        .map(|(ox, oy, w, h)| {
                            let x = (ev.position.x.as_f32() - ox).clamp(4.0, (w - 228.0).max(4.0));
                            let y = (ev.position.y.as_f32() - oy).clamp(4.0, (h - 150.0).max(4.0));
                            (x, y)
                        })
                        .unwrap_or((16.0, 16.0));
                    this.image.context_menu = Some(pos);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    if this.image.context_menu.is_some() {
                        this.image.context_menu = None;
                        cx.notify();
                    }
                    this.image
                        .begin_pan(ev.position.x.as_f32(), ev.position.y.as_f32());
                }),
            )
            .child(canvas_el)
            .when(show_loading, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.5))
                        .text_color(muted)
                        .child(crate::i18n::t("正在加载图片…")),
                )
            });

        // ---- status bar ----
        let field_value = |field: &str| -> Option<String> {
            match field {
                "dimensions" => Some(format!("{img_w:.0} × {img_h:.0}")),
                "size" => Some(size_label.clone()),
                "zoom" => Some(crate::i18n::zoom_percent((zoom * 100.).round() as i32)),
                "index" => Some(index_label.clone()),
                _ => None,
            }
        };
        let left_fields: Vec<AnyElement> = fields
            .iter()
            .filter(|f| f.as_str() != "index")
            .filter_map(|f| field_value(f))
            .map(|v| {
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(v)
                    .into_any_element()
            })
            .collect();
        let right_fields: Vec<AnyElement> = fields
            .iter()
            .filter(|f| f.as_str() == "index")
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
            .children(left_fields)
            .when_some(notice, |d, n| {
                d.child(div().text_size(px(11.5)).text_color(accent).child(n))
            })
            .child(div().flex_1())
            .children(right_fields);

        let soft = palette.soft;
        let gallery_pinned = cx.global::<Prefs>().image_gallery_pinned;
        let gallery_expanded = gallery_pinned || self.image.gallery_hovered;
        let gallery_panel: Option<AnyElement> = if self.image.gallery.len() > 1 {
            let mut rows: Vec<AnyElement> = Vec::new();
            let gallery_len = self.image.gallery.len();
            for (i, g) in self.image.gallery.iter().enumerate() {
                let is_sel = self.image.gallery_active == Some(i);
                let thumb: AnyElement = match &g.thumb {
                    ThumbState::Ready(handle) => img(handle.clone())
                        .w_full()
                        .h_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    ThumbState::Loading => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(Icon::Image, 18., muted))
                        .into_any_element(),
                    ThumbState::Failed => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(Icon::File, 18., muted))
                        .into_any_element(),
                };
                rows.push(
                    div()
                        .id(SharedString::from(format!("image-gallery-{i}")))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(56.))
                        .px(px(6.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .when(is_sel, |d| d.bg(accent.opacity(0.08)))
                        .hover(move |s| s.bg(soft))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.image.activate_gallery(i);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .w(px(68.))
                                .h(px(48.))
                                .flex_shrink_0()
                                .rounded(px(4.))
                                .overflow_hidden()
                                .bg(canvas_bg)
                                .border_1()
                                .border_color(if is_sel { accent } else { line })
                                .child(thumb),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(11.5))
                                .when(is_sel, |d| d.font_weight(FontWeight::MEDIUM))
                                .text_color(if is_sel { ink } else { muted })
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(g.name.clone()),
                        )
                        .into_any_element(),
                );
            }
            let panel = div()
                    .w(px(GALLERY_PANEL_W))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .bg(panel_bg)
                    .border_l_1()
                    .border_color(line)
                    .child(
                        div()
                            .h(px(30.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(10.))
                            .border_b_1()
                            .border_color(line)
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(muted)
                                    .child(crate::i18n::sibling_gallery(gallery_len)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .id("image-gallery-pin")
                                            .w(px(20.))
                                            .h(px(20.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(4.))
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(soft))
                                            .child(assets::icon(
                                                Icon::Pin,
                                                12.,
                                                if gallery_pinned {
                                                    accent
                                                } else {
                                                    muted
                                                },
                                            ))
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, _window, cx| {
                                                    let mut prefs =
                                                        cx.global::<Prefs>().clone();
                                                    prefs.image_gallery_pinned =
                                                        !prefs.image_gallery_pinned;
                                                    crate::settings::commit_prefs(cx, &prefs);
                                                    this.image.gallery_hovered = true;
                                                    cx.notify();
                                                },
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(muted)
                                            .child(format!(
                                                "{} / {}",
                                                self.image.gallery_active.unwrap_or(0) + 1,
                                                gallery_len
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("image-gallery-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(6.))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .children(rows),
                    )
                    .into_any_element();
            Some(crate::views::animated_side_panel(
                "image-gallery-side",
                if gallery_expanded { GALLERY_PANEL_W } else { 0.0 },
                true,
                GALLERY_PANEL_W,
                0.0,
                panel,
            ))
        } else {
            None
        };

        let menu_row = |id: &'static str, label: String, checked: bool, fg: Hsla| {
            let row = div()
                .id(id)
                .h(px(28.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(fg)
                .hover(move |s| s.bg(soft))
                .child(
                    div()
                        .w(px(12.))
                        .flex_shrink_0()
                        .text_size(px(11.5))
                        .text_color(accent)
                        .child(if checked { "✓" } else { "" }),
                )
                .child(crate::i18n::s(&label));
            row
        };
        let menu = context_menu.map(|(mx, my)| {
            div()
                .id("image-context-backdrop")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                        this.image.context_menu = None;
                        cx.notify();
                    }),
                )
                .child(
            div()
                .id("image-context-menu")
                .absolute()
                .left(px(mx))
                .top(px(my))
                .w(px(220.))
                .p(px(5.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .rounded(px(9.))
                .bg(panel_bg)
                .border_1()
                .border_color(line)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .px(px(8.))
                        .py(px(4.))
                        .text_size(px(10.5))
                        .text_color(muted)
                        .child(crate::i18n::t("滚轮操作")),
                )
                .child(
                    menu_row(
                        "image-wheel-zoom",
                        ImageWheelMode::Zoom.label().to_string(),
                        current_wheel == ImageWheelMode::Zoom,
                        ink,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.set_image_wheel_mode(ImageWheelMode::Zoom, cx);
                    })),
                )
                .child(
                    menu_row(
                        "image-wheel-nav",
                        ImageWheelMode::PrevNext.label().to_string(),
                        current_wheel == ImageWheelMode::PrevNext,
                        ink,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.set_image_wheel_mode(ImageWheelMode::PrevNext, cx);
                    })),
                )
                .child(div().h(px(1.)).bg(line).my(px(2.)))
                .child(
                    menu_row("image-menu-fit", "适应窗口".into(), false, ink).on_click(
                        cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.image.fit();
                            this.image.context_menu = None;
                            cx.notify();
                        }),
                    ),
                )
                .child(div().h(px(1.)).bg(line).my(px(2.)))
                .child(
                    menu_row("image-menu-print-preview", "打印预览".into(), false, ink)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.image.context_menu = None;
                            this.open_print_preview(cx);
                        })),
                )
                .child(
                    menu_row("image-menu-print", "打印".into(), false, ink).on_click(
                        cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.image.context_menu = None;
                            this.print_current(cx);
                        }),
                    ),
                )
                .when(is_pdf, |d| {
                    d.child(div().h(px(1.)).bg(line).my(px(2.))).child(
                        menu_row("image-menu-find", "查找".into(), false, ink).on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.image.context_menu = None;
                                this.open_pdf_find(window, cx);
                            }),
                        ),
                    )
                }),
                )
                .into_any_element()
        });

        let drop_overlay = if drag_hover {
            Some(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(canvas_bg.opacity(0.88))
                    .child(
                        div()
                            .px(px(26.))
                            .py(px(18.))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(accent)
                            .bg(panel_bg)
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.))
                            .child(assets::icon(Icon::Image, 30., accent))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ink)
                                    .child(crate::i18n::t("松开鼠标打开图片")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(crate::i18n::t("支持 png / jpg / jpeg / gif / webp / bmp / pdf")),
                            ),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .child(canvas_area)
            .when_some(gallery_panel, |d, p| d.child(p));

        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(canvas_bg)
            .overflow_hidden()
            .track_focus(&self.image_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                if ev.keystroke.modifiers.control || ev.keystroke.modifiers.alt {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "left" => {
                        this.image.prev();
                        cx.notify();
                    }
                    "right" => {
                        this.image.next();
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.image_focus.focus(window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                if ev.dragging() {
                    if this
                        .image
                        .drag_pan(ev.position.x.as_f32(), ev.position.y.as_f32())
                    {
                        cx.notify();
                    }
                } else if this.image.is_panning() {
                    this.image.end_pan();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    if this.image.is_panning() {
                        this.image.end_pan();
                        cx.notify();
                    }
                }),
            )
            .when_some(pdf_find_bar, |d, bar| d.child(bar))
            .child(body)
            .child(status_bar)
            .when_some(drop_overlay, |d, o| d.child(o))
            .when_some(menu, |d, m| d.child(m))
            .into_any_element()
    }
}


#[cfg(test)]
mod tests {
    use super::{
        ImageView, ThumbState, load_image_file, pdf_page_count, render_pdf_page, run_gif_decoder,
    };
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn minimal_pdf() -> Vec<u8> {
        minimal_pdf_size(200, 100)
    }

    fn minimal_pdf_size(media_w: u32, media_h: u32) -> Vec<u8> {
        let content = "BT /F1 24 Tf 20 40 Td (Hello) Tj ET";
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {media_w} {media_h}] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
            ),
            format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), content),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
        }
        let xref_pos = pdf.len();
        let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
        for off in offsets {
            xref.push_str(&format!("{:010} 00000 n \n", off));
        }
        pdf.extend_from_slice(xref.as_bytes());
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
                objs.len() + 1,
                xref_pos
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn pdf_page_renders_to_bitmap() {
        let dir = std::env::temp_dir().join("omall_test_pdf");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.pdf");
        std::fs::write(&path, minimal_pdf()).unwrap();
        assert_eq!(pdf_page_count(&path).unwrap(), 1);
        let img = render_pdf_page(&path, 0).unwrap();
        assert_eq!((img.width(), img.height()), (500, 250));

        // 超大页面按长边上限缩小，不按原始尺寸渲染
        let big = dir.join("big.pdf");
        std::fs::write(&big, minimal_pdf_size(4000, 2000)).unwrap();
        let img = render_pdf_page(&big, 0).unwrap();
        assert_eq!(img.width().max(img.height()), super::PDF_RENDER_MAX_SIDE as u32);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_source_size_limits_reject_oversized() {
        use super::{check_image_source_size, open_image_checked};
        assert!(check_image_source_size(4000, 3000).is_ok());
        assert!(check_image_source_size(12001, 1).is_err());
        assert!(check_image_source_size(12000, 7000).is_err());
        assert!(check_image_source_size(0, 10).is_err());

        let dir = std::env::temp_dir().join(format!("omall_img_limit_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ok_path = dir.join("ok.png");
        let img = image::DynamicImage::new_rgba8(4, 3);
        std::fs::write(&ok_path, crate::samples::encode_png(&img)).unwrap();
        let loaded = open_image_checked(&ok_path).unwrap();
        assert_eq!((loaded.width(), loaded.height()), (4, 3));

        let wide_path = dir.join("wide.png");
        let wide = image::DynamicImage::new_rgba8(13000, 1);
        std::fs::write(&wide_path, crate::samples::encode_png(&wide)).unwrap();
        let err = open_image_checked(&wide_path).unwrap_err();
        assert!(err.contains("图片尺寸过大"), "err={err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drop_opens_supported_image_and_skips_others() {
        let dir = std::env::temp_dir().join(format!("omall_img_drop_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let png_path = dir.join("drop.png");
        let img = image::DynamicImage::new_rgba8(4, 3);
        std::fs::write(&png_path, crate::samples::encode_png(&img)).unwrap();
        let txt_path = dir.join("note.txt");
        std::fs::write(&txt_path, b"not an image").unwrap();

        let mut view = ImageView::new();
        let before = view.items.len();
        view.drop_entered(vec![png_path.clone(), txt_path]);
        assert!(view.drag_hover);
        let opened = view.drop_submit();
        assert_eq!(opened, vec![png_path]);
        assert_eq!(view.items.len(), before + 1);
        assert!(!view.drag_hover);
        assert!(view.drop_paths.is_empty());
        assert!(view.notice.as_deref().unwrap_or("").contains("忽略 1 个"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pdf_text_extracts_simple_page() {
        let dir = std::env::temp_dir().join(format!("omall_test_pdf_text_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("text.pdf");
        std::fs::write(&path, minimal_pdf()).unwrap();
        let pages = super::extract_pdf_text_pages(&path).unwrap();
        assert_eq!(pages.len(), 1);
        assert!(pages[0].contains("Hello"), "extracted={pages:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn async_open_decodes_image_and_pdf_page() {
        let dir = std::env::temp_dir().join(format!("omall_img_async_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let png_path = dir.join("async.png");
        let img = image::DynamicImage::new_rgba8(8, 6);
        std::fs::write(&png_path, crate::samples::encode_png(&img)).unwrap();
        let pdf_path = dir.join("async.pdf");
        std::fs::write(&pdf_path, minimal_pdf()).unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut view = ImageView::new();
        view.open_path(png_path);
        assert!(view.current().loading);
        while view.current().loading {
            let _ = view.poll();
            assert!(std::time::Instant::now() < deadline, "图片异步解码超时");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!((view.current().width, view.current().height), (8, 6));

        view.open_path(pdf_path);
        while view.current().pdf.is_none() || view.current().loading {
            let _ = view.poll();
            assert!(std::time::Instant::now() < deadline, "PDF 异步加载超时");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(view.items.iter().filter(|i| i.pdf.is_some()).count(), 1);
        assert_eq!((view.current().width, view.current().height), (500, 250));
        assert!(view.current().name.contains("第 1/1 页"));
        // 单页 PDF 滚轮/上一张下一张不应跳到其它已打开文件
        let pdf_active = view.active;
        view.next();
        assert_eq!(view.active, pdf_active);
        view.prev();
        assert_eq!(view.active, pdf_active);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gallery_scans_siblings_switches_and_loads_thumbnails() {
        let dir = std::env::temp_dir().join(format!("omall_img_gallery_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.png");
        let b = dir.join("b.png");
        let txt = dir.join("c.txt");
        std::fs::write(&a, crate::samples::encode_png(&image::DynamicImage::new_rgba8(8, 6))).unwrap();
        std::fs::write(&b, crate::samples::encode_png(&image::DynamicImage::new_rgba8(6, 8))).unwrap();
        std::fs::write(&txt, b"skip").unwrap();

        let mut view = ImageView::new();
        view.open_path(a.clone());
        assert_eq!(view.gallery.len(), 2);
        assert_eq!(view.gallery_active, Some(0));
        assert_eq!(view.gallery[0].name, "a.png");
        assert_eq!(view.gallery[1].name, "b.png");

        view.next();
        assert_eq!(view.gallery_active, Some(1));
        assert_eq!(view.path.as_deref(), Some(b.as_path()));
        assert_eq!(view.current().source_path.as_deref(), Some(b.as_path()));
        view.prev();
        assert_eq!(view.gallery_active, Some(0));
        assert_eq!(view.path.as_deref(), Some(a.as_path()));
        // 图库激活索引缺失时仍按当前图片的同级图片切换
        view.gallery_active = None;
        view.next();
        assert_eq!(view.path.as_deref(), Some(b.as_path()));
        view.prev();
        assert_eq!(view.path.as_deref(), Some(a.as_path()));

        // 通过缩略图切换
        view.activate_gallery(1);
        assert_eq!(view.path.as_deref(), Some(b.as_path()));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !view
            .gallery
            .iter()
            .all(|g| matches!(g.thumb, ThumbState::Ready(_)))
        {
            let _ = view.poll();
            assert!(
                std::time::Instant::now() < deadline,
                "缩略图未在超时内生成"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drag_pan_clamps_to_zoomed_bounds() {
        let mut view = ImageView::new();
        let (handle, data) = super::dummy_image();
        view.items.push(super::ImageItem {
            name: "portrait".into(),
            width: 100,
            height: 400,
            size_label: String::new(),
            handle,
            data,
            pdf: None,
            is_gif: false,
            rendered: true,
            loading: false,
            source_path: None,
        });
        view.canvas_bounds.set(Some((0.0, 0.0, 400.0, 300.0)));
        view.zoom = 2.0;
        let (max_x, max_y) = view.pan_limits();
        assert_eq!(max_x, 0.0);
        assert!(max_y > 0.0);

        view.begin_pan(10.0, 10.0);
        assert!(view.is_panning());
        assert!(view.drag_pan(10.0, 500.0));
        assert_eq!(view.pan_x, 0.0);
        assert!((view.pan_y - max_y).abs() < 0.01);

        assert!(view.drag_pan(10.0, -1000.0));
        assert!((view.pan_y + max_y).abs() < 0.01);

        view.zoom_in();
        assert_eq!((view.pan_x, view.pan_y), (0.0, 0.0));
        assert!(!view.is_panning());
    }

    #[test]
    fn gif_stream_decodes_frames_and_delays() {
        let dir = std::env::temp_dir().join(format!("omall_gif_anim_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let gif_path = dir.join("anim.gif");
        let mut buf = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut buf);
            let red = image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
            let blue = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 255, 255]));
            let delay = image::Delay::from_numer_denom_ms(40, 1);
            enc.encode_frame(image::Frame::from_parts(red, 0, 0, delay)).unwrap();
            enc.encode_frame(image::Frame::from_parts(blue, 0, 0, delay)).unwrap();
        }
        std::fs::write(&gif_path, &buf).unwrap();
        let loaded = load_image_file(&gif_path).unwrap();
        assert!(loaded.is_gif);

        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_thread = cancel.clone();
        let path_thread = gif_path.clone();
        let handle = std::thread::spawn(move || {
            run_gif_decoder(path_thread, tx, cancel_thread);
        });
        let first = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("GIF 第一帧解码超时");
        assert_eq!((first.width, first.height), (4, 4));
        assert_eq!(first.delay_ms, 40);
        assert_eq!(&first.bgra[0..4], &[0, 0, 255, 255]);
        let second = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("GIF 第二帧解码超时");
        assert_eq!(&second.bgra[0..4], &[255, 0, 0, 255]);
        cancel.store(true, Ordering::Relaxed);
        drop(rx);
        let _ = handle.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
