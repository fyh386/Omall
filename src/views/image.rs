use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use image::DynamicImage;

use crate::app::OneSoft;
use crate::manifest::Manifest;
use crate::prefs::Prefs;
use crate::samples;
use crate::theme;

const PDF_RENDER_MAX_SIDE: f32 = 1600.0;
const PDF_MAX_PAGES: usize = 2000;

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
    pub rendered: bool,
}

pub struct ImageView {
    pub items: Vec<ImageItem>,
    pub active: usize,
    pub zoom: f32,
    pub path: Option<PathBuf>,
    pub notice: Option<String>,
}

impl ImageView {
    pub fn new() -> Self {
        let items = samples::sample_images()
            .into_iter()
            .map(|(name, data)| build_item(name.to_string(), data, None))
            .collect();
        Self {
            items,
            active: 0,
            zoom: 1.0,
            path: None,
            notice: None,
        }
    }

    pub fn current(&self) -> &ImageItem {
        &self.items[self.active]
    }

    /// 懒加载 PDF 页面：切到某一页时才渲染，并释放其它 PDF 页的位图以节省内存。
    pub fn ensure_rendered(&mut self, index: usize) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        if item.rendered {
            return;
        }
        let Some(pdf) = item.pdf.clone() else {
            self.items[index].rendered = true;
            return;
        };
        let name = item.name.clone();
        let size_label = item.size_label.clone();
        match render_pdf_page(&pdf.path, pdf.page) {
            Ok(data) => {
                let (w, h) = (data.width(), data.height());
                let png = samples::encode_png(&data);
                let handle = Arc::new(Image::from_bytes(ImageFormat::Png, png));
                for (i, it) in self.items.iter_mut().enumerate() {
                    if i != index && it.pdf.is_some() && it.rendered {
                        let (dh, dd) = dummy_image();
                        it.handle = dh;
                        it.data = dd;
                        it.width = 0;
                        it.height = 0;
                        it.rendered = false;
                    }
                }
                self.items[index] = ImageItem {
                    name,
                    width: w,
                    height: h,
                    size_label,
                    handle,
                    data,
                    pdf: Some(pdf),
                    rendered: true,
                };
            }
            Err(e) => {
                self.notice = Some(format!("PDF 页面渲染失败：{e}"));
                self.items[index].rendered = true;
            }
        }
    }

    pub fn prev(&mut self) {
        let n = self.items.len();
        self.active = (self.active + n - 1) % n;
        self.zoom = 1.0;
    }

    pub fn next(&mut self) {
        let n = self.items.len();
        self.active = (self.active + 1) % n;
        self.zoom = 1.0;
    }

    pub fn zoom_in(&mut self) {
        self.zoom = (self.zoom * 1.25).min(4.0);
    }

    pub fn zoom_out(&mut self) {
        self.zoom = (self.zoom / 1.25).max(0.25);
    }

    pub fn fit(&mut self) {
        self.zoom = 1.0;
    }

    pub fn rotate_right(&mut self) {
        self.ensure_rendered(self.active);
        let item = &mut self.items[self.active];
        if item.width == 0 || item.height == 0 {
            return;
        }
        let rotated = item.data.rotate90();
        let name = item.name.clone();
        let size = item.size_label.clone();
        let rebuilt = build_item(name, rotated, Some(size));
        *item = rebuilt;
    }

    pub fn open_path(&mut self, path: PathBuf) {
        self.notice = None;
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        let is_pdf = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("pdf"))
            .unwrap_or(false);
        if is_pdf {
            match pdf_page_count(&path) {
                Ok(total) if total > 0 => {
                    let total = total.min(PDF_MAX_PAGES);
                    let start = self.items.len();
                    for page in 0..total {
                        let (handle, data) = dummy_image();
                        self.items.push(ImageItem {
                            name: format!("{file_name} · 第 {}/{} 页", page + 1, total),
                            width: 0,
                            height: 0,
                            size_label: format!("第 {}/{} 页", page + 1, total),
                            handle,
                            data,
                            pdf: Some(PdfRef {
                                path: path.clone(),
                                page,
                            }),
                            rendered: false,
                        });
                    }
                    self.active = start;
                    self.zoom = 1.0;
                    self.path = Some(path);
                    self.ensure_rendered(start);
                    if self.notice.is_none() {
                        self.notice = Some(format!("已打开 PDF：共 {total} 页"));
                    }
                }
                Ok(_) => self.notice = Some("PDF 没有可显示的页面".into()),
                Err(e) => self.notice = Some(format!("PDF 打开失败：{e}")),
            }
            return;
        }
        let Ok(img) = image::open(&path) else {
            self.notice = Some("无法解码该图片文件".into());
            return;
        };
        let (w, h) = (img.width(), img.height());
        let data = if w.max(h) > 2400 {
            img.thumbnail(2400, 2400)
        } else {
            img
        };
        let size = std::fs::metadata(&path)
            .map(|m| views_format_size(m.len() as usize))
            .ok();
        let item = build_item_with_size(file_name, data, w, h, size);
        self.items.push(item);
        self.active = self.items.len() - 1;
        self.zoom = 1.0;
        self.path = Some(path);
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
        rendered: true,
    }
}

fn pdf_page_count(path: &std::path::Path) -> Result<usize, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let pdf = hayro::hayro_syntax::Pdf::new(bytes).map_err(|e| format!("{e:?}"))?;
    Ok(pdf.pages().len())
}

fn render_pdf_page(path: &std::path::Path, page_index: usize) -> Result<DynamicImage, String> {
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::hayro_syntax::Pdf;
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let pdf = Pdf::new(bytes).map_err(|e| format!("{e:?}"))?;
    let pages = pdf.pages();
    let page = pages
        .get(page_index)
        .ok_or_else(|| "页码超出范围".to_string())?;
    let (pw, ph) = page.render_dimensions();
    let max_side = pw.max(ph).max(1.0);
    let scale = (PDF_RENDER_MAX_SIDE / max_side).clamp(1.0, 2.5);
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

impl OneSoft {
    pub fn render_image(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.image.ensure_rendered(self.image.active);
        let manifest: &Manifest = &self.manifests.image;
        let style = manifest.style().clone();
        let fields = manifest.status_fields();

        let canvas_bg = theme::parse_hex(&style.canvas, theme::hex(0x0b0d12));
        let panel_bg = theme::parse_hex(&style.panel, theme::hex(0x14171e));
        let muted = theme::parse_hex(&style.muted, theme::ink2());
        let accent = theme::parse_hex(&style.accent, theme::accent());
        let line = theme::parse_hex(&style.line, theme::hex(0x252a35));

        let notice = self.image.notice.clone();
        let current = self.image.current();
        let item_handle = current.handle.clone();
        let img_w = current.width as f32;
        let img_h = current.height as f32;
        let size_label = current.size_label.clone();
        let index_label = format!("{} / {}", self.image.active + 1, self.image.items.len());
        let zoom = self.image.zoom;

        let render_image = item_handle.clone().use_render_image(window, cx);

        // ---- canvas ----
        let canvas_el = canvas(
            |_, _, _| (),
            move |bounds, _, window, _cx| {
                let Some(render) = render_image.clone() else {
                    return;
                };
                if img_w <= 0. || img_h <= 0. {
                    return;
                }
                let bw = bounds.size.width.as_f32();
                let bh = bounds.size.height.as_f32();
                if bw <= 1. || bh <= 1. {
                    return;
                }
                let pad = 26.0;
                let fit = ((bw - pad * 2.) / img_w)
                    .min((bh - pad * 2.) / img_h)
                    .max(0.01);
                let scale = fit * zoom;
                let dw = img_w * scale;
                let dh = img_h * scale;
                let ox = bounds.left() + px((bw - dw) / 2.);
                let oy = bounds.top() + px((bh - dh) / 2.);
                let img_bounds = Bounds::new(point(ox, oy), size(px(dw), px(dh)));
                let _ = window.paint_image(
                    bounds,
                    img_bounds,
                    Corners::all(px(6.)),
                    render,
                    0,
                    false,
                );
            },
        )
        .size_full();

        let canvas_area = div()
            .id("image-canvas")
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(canvas_bg)
            .overflow_hidden()
            .child(canvas_el);

        // ---- status bar ----
        let field_value = |field: &str| -> Option<String> {
            match field {
                "dimensions" => Some(format!("{img_w:.0} × {img_h:.0}")),
                "size" => Some(size_label.clone()),
                "zoom" => Some(format!("缩放 {}%", (zoom * 100.).round() as i32)),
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

        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(canvas_bg)
            .overflow_hidden()
            .child(canvas_area)
            .child(status_bar)
            .into_any_element()
    }
}


#[cfg(test)]
mod tests {
    use super::{pdf_page_count, render_pdf_page};

    fn minimal_pdf() -> Vec<u8> {
        let content = "BT /F1 24 Tf 20 40 Td (Hello) Tj ET";
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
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
        let dir = std::env::temp_dir().join("onesoft_test_pdf");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.pdf");
        std::fs::write(&path, minimal_pdf()).unwrap();
        assert_eq!(pdf_page_count(&path).unwrap(), 1);
        let img = render_pdf_page(&path, 0).unwrap();
        assert_eq!((img.width(), img.height()), (500, 250));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
