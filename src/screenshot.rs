//! 截图与录屏共用能力：虚拟屏幕抓取（GDI）、选区取景与标注合成（矩形 / 箭头 / 文字 / 不可逆马赛克）、
//! PNG 编码保存与剪贴板写入；马赛克直接改写像素，落盘与复制前原始像素已被破坏。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use image::{Rgba, RgbaImage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl PRect {
    pub fn from_points(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        let (left, right) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
        let (top, bottom) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
        Self {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        }
    }
}

/// 标注坐标均以选区左上角为原点的物理像素；`Mosaic.block` 为逻辑块大小，合成时按窗口缩放换算。
#[derive(Clone, Debug)]
pub enum Annotation {
    Rect {
        rect: PRect,
    },
    Arrow {
        from: (f32, f32),
        to: (f32, f32),
    },
    Text {
        pos: (f32, f32),
        text: String,
        size: f32,
    },
    Mosaic {
        rect: PRect,
        block: u32,
    },
    Redact {
        rect: PRect,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OverlayMode {
    Screenshot,
    RecordRegion,
}

#[derive(Clone, Copy, Debug)]
pub struct OverlayOutcome {
    pub mode: OverlayMode,
    pub selection: Option<PRect>,
}

static OVERLAY_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn overlay_active() -> bool {
    OVERLAY_ACTIVE.load(Ordering::SeqCst)
}

pub fn set_overlay_active(active: bool) {
    OVERLAY_ACTIVE.store(active, Ordering::SeqCst);
}

fn outcome_slot() -> &'static Mutex<Option<OverlayOutcome>> {
    static OUTCOME: OnceLock<Mutex<Option<OverlayOutcome>>> = OnceLock::new();
    OUTCOME.get_or_init(|| Mutex::new(None))
}

pub fn push_outcome(outcome: OverlayOutcome) {
    *outcome_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
}

pub fn take_outcome() -> Option<OverlayOutcome> {
    outcome_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

/// 抓取整个虚拟屏幕（物理像素，RGBA），返回图像与虚拟屏幕左上角的物理坐标。
pub fn capture_virtual_screen() -> Result<(RgbaImage, (i32, i32)), String> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::mem::size_of;
        use std::ptr;
        use windows_sys::Win32::Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
            DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY, SelectObject,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        };
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if w <= 0 || h <= 0 {
                return Err("无法读取屏幕尺寸".into());
            }
            let screen_dc = GetDC(ptr::null_mut());
            if screen_dc.is_null() {
                return Err("无法获取屏幕画布".into());
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_null() {
                ReleaseDC(ptr::null_mut(), screen_dc);
                return Err("无法创建离屏画布".into());
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = ptr::null_mut();
            let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            if dib.is_null() || bits.is_null() {
                DeleteDC(mem_dc);
                ReleaseDC(ptr::null_mut(), screen_dc);
                return Err("无法创建屏幕位图".into());
            }
            let old = SelectObject(mem_dc, dib);
            let blt = BitBlt(mem_dc, 0, 0, w, h, screen_dc, x, y, SRCCOPY);
            let image = if blt == 0 {
                Err("屏幕抓取失败".to_string())
            } else {
                let len = (w as usize) * (h as usize) * 4;
                let raw = std::slice::from_raw_parts(bits as *const u8, len);
                let mut rgba = Vec::with_capacity(len);
                for pixel in raw.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
                }
                RgbaImage::from_raw(w as u32, h as u32, rgba)
                    .ok_or_else(|| "截图数据无效".to_string())
            };
            SelectObject(mem_dc, old);
            DeleteObject(dib);
            DeleteDC(mem_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
            image.map(|img| (img, (x, y)))
        }
    }
    #[cfg(not(windows))]
    {
        Err("仅支持 Windows".into())
    }
}

/// 从整屏截图里裁出物理矩形区域（坐标为虚拟屏幕物理坐标）。
pub fn crop_region(full: &RgbaImage, origin: (i32, i32), rect: PRect) -> RgbaImage {
    let max_w = full.width() as i32;
    let max_h = full.height() as i32;
    if max_w <= 0 || max_h <= 0 {
        return RgbaImage::new(1, 1);
    }
    let x0 = (rect.x - origin.0).clamp(0, max_w - 1) as u32;
    let y0 = (rect.y - origin.1).clamp(0, max_h - 1) as u32;
    let x1 = ((rect.x - origin.0) + rect.w).clamp(x0 as i32 + 1, max_w) as u32;
    let y1 = ((rect.y - origin.1) + rect.h).clamp(y0 as i32 + 1, max_h) as u32;
    image::imageops::crop_imm(full, x0, y0, x1 - x0, y1 - y0).to_image()
}

/// 将标注按顺序直接写入选区像素（不可逆），返回合成后的选区图像。
pub fn render_selection(
    full: &RgbaImage,
    origin: (i32, i32),
    selection: PRect,
    annotations: &[Annotation],
    scale: f32,
) -> RgbaImage {
    let mut out = crop_region(full, origin, selection);
    let scale = scale.max(0.5);
    let color = Rgba([229u8, 62, 62, 255]);
    for annotation in annotations {
        match annotation {
            Annotation::Rect { rect } => {
                draw_rect_outline(
                    &mut out,
                    *rect,
                    (3.0 * scale).round().max(2.0) as i32,
                    color,
                );
            }
            Annotation::Arrow { from, to } => {
                draw_arrow(&mut out, *from, *to, (3.0 * scale).round().max(2.0), color);
            }
            Annotation::Mosaic { rect, block } => {
                apply_mosaic(
                    &mut out,
                    *rect,
                    (*block as f32 * scale).round().max(6.0) as i32,
                );
            }
            Annotation::Redact { rect } => {
                if let Some((x0, y0, x1, y1)) = clip_rect(&out, *rect) {
                    fill_span(&mut out, x0, y0, x1, y1, Rgba([0, 0, 0, 255]));
                }
            }
            Annotation::Text { pos, text, size } => draw_text_gdi(&mut out, *pos, text, *size),
        }
    }
    out
}

fn clip_rect(img: &RgbaImage, rect: PRect) -> Option<(i32, i32, i32, i32)> {
    let x0 = rect.x.max(0);
    let y0 = rect.y.max(0);
    let x1 = (rect.x + rect.w).min(img.width() as i32);
    let y1 = (rect.y + rect.h).min(img.height() as i32);
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
}

fn fill_span(img: &mut RgbaImage, x0: i32, y0: i32, x1: i32, y1: i32, color: Rgba<u8>) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x as u32, y as u32, color);
        }
    }
}

fn draw_rect_outline(img: &mut RgbaImage, rect: PRect, thickness: i32, color: Rgba<u8>) {
    let Some((x0, y0, x1, y1)) = clip_rect(img, rect) else {
        return;
    };
    let t = thickness.max(1);
    fill_span(img, x0, y0, x1, (y0 + t).min(y1), color);
    fill_span(img, x0, (y1 - t).max(y0), x1, y1, color);
    fill_span(img, x0, y0, (x0 + t).min(x1), y1, color);
    fill_span(img, (x1 - t).max(x0), y0, x1, y1, color);
}

fn draw_arrow(
    img: &mut RgbaImage,
    from: (f32, f32),
    to: (f32, f32),
    thickness: f32,
    color: Rgba<u8>,
) {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return;
    }
    draw_thick_line(img, from, to, thickness, color);
    let angle = dy.atan2(dx);
    let head = (thickness * 5.0).max(10.0).min(len * 0.45);
    for sign in [-1.0f32, 1.0f32] {
        let wing_angle = angle + std::f32::consts::PI + sign * 0.5;
        let wing = (
            to.0 + wing_angle.cos() * head,
            to.1 + wing_angle.sin() * head,
        );
        draw_thick_line(img, to, wing, thickness, color);
    }
}

fn draw_thick_line(
    img: &mut RgbaImage,
    from: (f32, f32),
    to: (f32, f32),
    thickness: f32,
    color: Rgba<u8>,
) {
    let radius = (thickness * 0.5).max(0.8);
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let len = (dx * dx + dy * dy).sqrt();
    let steps = ((len / (radius * 0.7).max(0.6)).ceil() as i32).max(1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        draw_disc(img, from.0 + dx * t, from.1 + dy * t, radius, color);
    }
}

fn draw_disc(img: &mut RgbaImage, cx: f32, cy: f32, r: f32, color: Rgba<u8>) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    if w <= 0 || h <= 0 {
        return;
    }
    let x0 = (cx - r).floor() as i32;
    let x1 = (cx + r).ceil() as i32;
    let y0 = (cy - r).floor() as i32;
    let y1 = (cy + r).ceil() as i32;
    if x1 < 0 || y1 < 0 || x0 >= w || y0 >= h {
        return;
    }
    let r2 = r * r;
    for y in y0.max(0)..=y1.min(h - 1) {
        for x in x0.max(0)..=x1.min(w - 1) {
            let ddx = x as f32 + 0.5 - cx;
            let ddy = y as f32 + 0.5 - cy;
            if ddx * ddx + ddy * ddy <= r2 {
                img.put_pixel(x as u32, y as u32, color);
            }
        }
    }
}

/// 马赛克：按块求平均色后覆盖整块像素，原图细节被直接抹除，避免以独立图层叠放。
fn apply_mosaic(img: &mut RgbaImage, rect: PRect, block: i32) {
    let Some((x0, y0, x1, y1)) = clip_rect(img, rect) else {
        return;
    };
    let block = block.max(2);
    let mut by = y0;
    while by < y1 {
        let y_end = (by + block).min(y1);
        let mut bx = x0;
        while bx < x1 {
            let x_end = (bx + block).min(x1);
            let mut sum = [0u64; 3];
            let mut count = 0u64;
            for y in by..y_end {
                for x in bx..x_end {
                    let p = img.get_pixel(x as u32, y as u32).0;
                    sum[0] += p[0] as u64;
                    sum[1] += p[1] as u64;
                    sum[2] += p[2] as u64;
                    count += 1;
                }
            }
            if count > 0 {
                let divisor = count.max(1);
                let avg = [
                    (sum[0] / divisor) as u8,
                    (sum[1] / divisor) as u8,
                    (sum[2] / divisor) as u8,
                ];
                for y in by..y_end {
                    for x in bx..x_end {
                        img.put_pixel(x as u32, y as u32, Rgba([avg[0], avg[1], avg[2], 255]));
                    }
                }
            }
            bx = x_end;
        }
        by = y_end;
    }
}

/// 使用 GDI 将文字光栅化进选区像素（白色覆盖率提取后按标注红色混合）。
fn draw_text_gdi(img: &mut RgbaImage, pos: (f32, f32), text: &str, size: f32) {
    if text.is_empty() {
        return;
    }
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::mem::size_of;
        use std::ptr;
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::Graphics::Gdi::{
            ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
            CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
            DIB_RGB_COLORS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_TOP, DeleteDC, DeleteObject,
            DrawTextW, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
            VARIABLE_PITCH,
        };
        let x = pos.0.round() as i32;
        let y = pos.1.round() as i32;
        let img_w = img.width() as i32;
        let img_h = img.height() as i32;
        if x >= img_w || y >= img_h {
            return;
        }
        let area_w = (img_w - x).max(1);
        let font_h = (size.round() as i32).max(8);
        let area_h = ((font_h as f32 * 1.8).ceil() as i32 + 8).min((img_h - y).max(1));
        if area_h < 1 {
            return;
        }
        let face: Vec<u16> = "Microsoft YaHei UI"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let dc = CreateCompatibleDC(ptr::null_mut());
            if dc.is_null() {
                return;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: area_w,
                    biHeight: -area_h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = ptr::null_mut();
            let dib = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
            if dib.is_null() || bits.is_null() {
                DeleteDC(dc);
                return;
            }
            let old_bmp = SelectObject(dc, dib);
            let font = CreateFontW(
                -font_h,
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                ANTIALIASED_QUALITY as u32,
                (DEFAULT_PITCH | VARIABLE_PITCH) as u32,
                face.as_ptr(),
            );
            let old_font = SelectObject(dc, font);
            let _ = SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00FF_FFFF);
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: area_w,
                bottom: area_h,
            };
            let wide: Vec<u16> = text.encode_utf16().collect();
            DrawTextW(
                dc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut rect,
                DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX,
            );
            let pixels =
                std::slice::from_raw_parts(bits as *const u8, (area_w * area_h * 4) as usize);
            let fg = [229u8, 62, 62];
            for ay in 0..area_h {
                let iy = y + ay;
                if iy < 0 || iy >= img_h {
                    continue;
                }
                for ax in 0..area_w {
                    let ix = x + ax;
                    if ix < 0 || ix >= img_w {
                        continue;
                    }
                    let off = ((ay * area_w + ax) * 4) as usize;
                    let b = pixels[off] as f32;
                    let g = pixels[off + 1] as f32;
                    let r = pixels[off + 2] as f32;
                    let cov = r.max(g).max(b) / 255.0;
                    if cov <= 0.01 {
                        continue;
                    }
                    let px = img.get_pixel_mut(ix as u32, iy as u32);
                    for c in 0..3 {
                        px.0[c] = (px.0[c] as f32 * (1.0 - cov) + fg[c] as f32 * cov).round() as u8;
                    }
                    px.0[3] = 255;
                }
            }
            SelectObject(dc, old_font);
            DeleteObject(font);
            SelectObject(dc, old_bmp);
            DeleteObject(dib);
            DeleteDC(dc);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (img, pos, text, size);
    }
}

pub fn encode_png(img: &RgbaImage) -> Vec<u8> {
    crate::samples::encode_png(&image::DynamicImage::ImageRgba8(img.clone()))
}

/// 生成 `prefix_YYYYMMDD_HHMMSS.ext`，同秒重名自动追加序号。
pub fn unique_file_path(dir: &Path, prefix: &str, ext: &str) -> PathBuf {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    let base = format!(
        "{prefix}_{:04}{:02}{:02}_{:02}{:02}{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    );
    let mut path = dir.join(format!("{base}.{ext}"));
    let mut index = 1;
    while path.exists() {
        path = dir.join(format!("{base}_{index}.{ext}"));
        index += 1;
    }
    path
}

/// 保存截图 PNG 并返回落盘路径。
pub fn save_png_bytes(dir: &Path, png: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建保存目录失败：{e}"))?;
    let path = unique_file_path(dir, "screenshot", "png");
    std::fs::write(&path, png).map_err(|e| format!("保存截图失败：{e}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_annotations_render_into_pixels() {
        let mut full = RgbaImage::from_pixel(300, 200, Rgba([240, 240, 240, 255]));
        for y in 40..80 {
            for x in 40..120 {
                full.put_pixel(
                    x,
                    y,
                    Rgba([(x % 2 * 200) as u8, (y % 2 * 150) as u8, 40, 255]),
                );
            }
        }
        let selection = PRect {
            x: 20,
            y: 20,
            w: 200,
            h: 120,
        };
        let anns = vec![
            Annotation::Mosaic {
                rect: PRect {
                    x: 20,
                    y: 20,
                    w: 100,
                    h: 44,
                },
                block: 8,
            },
            Annotation::Redact {
                rect: PRect {
                    x: 130,
                    y: 10,
                    w: 40,
                    h: 20,
                },
            },
            Annotation::Rect {
                rect: PRect {
                    x: 5,
                    y: 5,
                    w: 30,
                    h: 20,
                },
            },
            Annotation::Arrow {
                from: (10.0, 80.0),
                to: (80.0, 80.0),
            },
            Annotation::Text {
                pos: (10.0, 90.0),
                text: "测试 Text".into(),
                size: 18.0,
            },
        ];
        let out = render_selection(&full, (0, 0), selection, &anns, 1.0);
        assert_eq!(out.dimensions(), (200, 120));
        // redact区域为纯黑
        assert_eq!(out.get_pixel(150, 20).0, [0, 0, 0, 255]);
        // 文本区域出现红色像素
        let text_pixels = (90..120)
            .flat_map(|y| (10..120).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let p = out.get_pixel(x, y).0;
                p[0] as i32 > p[1] as i32 + 20 && p[0] > 120
            })
            .count();
        assert!(
            text_pixels > 5,
            "text annotation did not draw: {text_pixels}"
        );
        // 马赛克区域出现方块平均色变化
        let mosaic_pixels = (20..64)
            .flat_map(|y| (20..120).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let p = out.get_pixel(x, y).0;
                p != [240, 240, 240, 255]
            })
            .count();
        assert!(mosaic_pixels > 0);
    }
}
