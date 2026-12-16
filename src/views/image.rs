use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::*;
use image::DynamicImage;

use crate::app::OneSoft;
use crate::assets::{self, Icon};
use crate::manifest::Manifest;
use crate::samples;
use crate::theme;

pub struct ImageItem {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub size_label: String,
    pub handle: Arc<Image>,
    pub thumb: Arc<Image>,
    pub data: DynamicImage,
}

pub struct ImageView {
    pub items: Vec<ImageItem>,
    pub active: usize,
    pub zoom: f32,
    pub path: Option<PathBuf>,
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
        }
    }

    pub fn current(&self) -> &ImageItem {
        &self.items[self.active]
    }

    pub fn select(&mut self, index: usize) {
        if index < self.items.len() {
            self.active = index;
            self.zoom = 1.0;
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
        let item = &mut self.items[self.active];
        let rotated = item.data.rotate90();
        let name = item.name.clone();
        let size = item.size_label.clone();
        let rebuilt = build_item(name, rotated, Some(size));
        *item = rebuilt;
    }

    pub fn open_path(&mut self, path: PathBuf) {
        let Ok(img) = image::open(&path) else {
            return;
        };
        let (w, h) = (img.width(), img.height());
        let data = if w.max(h) > 2400 {
            img.thumbnail(2400, 2400)
        } else {
            img
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "image".into());
        let size = std::fs::metadata(&path)
            .map(|m| views_format_size(m.len() as usize))
            .ok();
        let item = build_item_with_size(name, data, w, h, size);
        self.items.push(item);
        self.active = self.items.len() - 1;
        self.zoom = 1.0;
        self.path = Some(path);
    }
}

fn views_format_size(bytes: usize) -> String {
    crate::views::format_size(bytes)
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
    let thumb_img = samples::thumbnail(&data, 160);
    let thumb = Arc::new(Image::from_bytes(
        ImageFormat::Png,
        samples::encode_png(&thumb_img),
    ));
    ImageItem {
        name,
        width,
        height,
        size_label,
        handle,
        thumb,
        data,
    }
}

fn command_icon(id: &str) -> Icon {
    match id {
        "image.open" => Icon::Open,
        "image.prev" => Icon::Prev,
        "image.next" => Icon::Next,
        "image.zoom_out" => Icon::ZoomOut,
        "image.zoom_in" => Icon::ZoomIn,
        "image.rotate" => Icon::Rotate,
        "image.fit" => Icon::Fit,
        _ => Icon::Open,
    }
}

fn toolbar_button(
    id: String,
    icon: Icon,
    label: String,
    fg: Hsla,
    hover: Hsla,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(30.))
        .px(px(9.))
        .rounded(px(8.))
        .cursor_pointer()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .hover(move |s| s.bg(hover))
        .child(assets::icon(icon, 15., fg))
        .child(label)
}

impl OneSoft {
    pub fn render_image(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let manifest: &Manifest = &self.manifests.image;
        let style = manifest.style().clone();
        let commands = manifest.toolbar_commands("viewer.toolbar");
        let fields = manifest.status_fields();
        let thumb_height = manifest
            .layout_prop("thumbnail_strip", "height")
            .and_then(|v| v.as_f64())
            .unwrap_or(64.) as f32;
        let _ = manifest.layout_has("image_viewport");
        let _ = manifest.layout_has("thumbnail_strip");

        let canvas_bg = theme::parse_hex(&style.canvas, theme::hex(0x0b0d12));
        let panel_bg = theme::parse_hex(&style.panel, theme::hex(0x14171e));
        let ink = theme::parse_hex(&style.ink, theme::ink());
        let muted = theme::parse_hex(&style.muted, theme::ink2());
        let accent = theme::parse_hex(&style.accent, theme::accent());
        let line = theme::parse_hex(&style.line, theme::hex(0x252a35));

        let current = self.image.current();
        let file_name = current.name.clone();
        let item_handle = current.handle.clone();
        let img_w = current.width as f32;
        let img_h = current.height as f32;
        let size_label = current.size_label.clone();
        let index_label = format!("{} / {}", self.image.active + 1, self.image.items.len());
        let zoom = self.image.zoom;

        let render_image = item_handle.clone().use_render_image(window, cx);

        // ---- toolbar ----
        let mut toolbar_buttons: Vec<AnyElement> = Vec::new();
        for cmd in &commands {
            let icon = command_icon(&cmd.id);
            let label = cmd.title.clone();
            let is_open = cmd.id == "image.open";
            let (fg, hover) = if is_open {
                (accent, accent.opacity(0.14))
            } else {
                (ink, theme::hover_strong())
            };
            let cmd_id = cmd.id.clone();
            let btn = toolbar_button(
                format!("image-tb-{}", cmd.id),
                icon,
                label,
                fg,
                hover,
            )
            .when(is_open, |d| d.bg(accent.opacity(0.12)))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                match cmd_id.as_str() {
                    "image.open" => {
                        let picked = rfd::FileDialog::new()
                            .add_filter(
                                "图片",
                                &["png", "jpg", "jpeg", "gif", "webp", "bmp"],
                            )
                            .pick_file();
                        if let Some(path) = picked {
                            this.image.open_path(path);
                        }
                    }
                    "image.prev" => this.image.prev(),
                    "image.next" => this.image.next(),
                    "image.zoom_out" => this.image.zoom_out(),
                    "image.zoom_in" => this.image.zoom_in(),
                    "image.rotate" => this.image.rotate_right(),
                    "image.fit" => this.image.fit(),
                    _ => {}
                }
                let _ = window;
                cx.notify();
            }));
            toolbar_buttons.push(btn.into_any_element());
        }

        let toolbar = div()
            .h(px(46.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(14.))
            .bg(panel_bg)
            .border_b_1()
            .border_color(line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(assets::icon(Icon::Image, 16., accent))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(file_name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(format!("{img_w:.0} × {img_h:.0}")),
                    ),
            )
            .child(div().flex_1())
            .children(toolbar_buttons);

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

        // ---- thumbnails ----
        let mut thumbs: Vec<AnyElement> = Vec::new();
        for (i, item) in self.image.items.iter().enumerate() {
            let active = i == self.image.active;
            let thumb = item.thumb.clone();
            thumbs.push(
                div()
                    .id(SharedString::from(format!("image-thumb-{i}")))
                    .w(px(78.))
                    .h(px(thumb_height - 16.))
                    .rounded(px(7.))
                    .overflow_hidden()
                    .cursor_pointer()
                    .border_1()
                    .border_color(if active { accent } else { line })
                    .when(active, |d| d.bg(theme::white(0.06)))
                    .hover(move |s| s.border_color(theme::white(0.3)))
                    .child(
                        img(thumb)
                            .size_full()
                            .object_fit(ObjectFit::Cover),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.image.select(i);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        let strip = div()
            .h(px(thumb_height))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .bg(panel_bg)
            .border_t_1()
            .border_color(line)
            .children(thumbs)
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child("点击缩略图切换"),
            );

        // ---- status bar ----
        let field_value = |field: &str| -> Option<String> {
            match field {
                "name" => Some(file_name.clone()),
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
            .child(toolbar)
            .child(canvas_area)
            .child(strip)
            .child(status_bar)
            .into_any_element()
    }
}
