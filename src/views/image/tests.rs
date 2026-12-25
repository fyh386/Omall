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
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            content.len(),
            content
        ),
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
    assert_eq!(
        img.width().max(img.height()),
        super::PDF_RENDER_MAX_SIDE as u32
    );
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
    std::fs::write(
        &a,
        crate::samples::encode_png(&image::DynamicImage::new_rgba8(8, 6)),
    )
    .unwrap();
    std::fs::write(
        &b,
        crate::samples::encode_png(&image::DynamicImage::new_rgba8(6, 8)),
    )
    .unwrap();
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
        assert!(std::time::Instant::now() < deadline, "缩略图未在超时内生成");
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
        enc.encode_frame(image::Frame::from_parts(red, 0, 0, delay))
            .unwrap();
        enc.encode_frame(image::Frame::from_parts(blue, 0, 0, delay))
            .unwrap();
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
