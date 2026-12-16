#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod archive;
mod assoc;
mod docx;
mod download;
mod encoding;
mod files;
mod assets;
mod history;
mod large_text;
mod manifest;
mod media;
mod office;
mod prefs;
mod samples;
mod settings;
mod theme;
mod views;
mod window_tabs;

use gpui_kit::prelude::*;
use gpui_kit::*;

fn main() {
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            prefs::init(cx);
            assoc::refresh_capabilities_async(cx.global::<prefs::Prefs>().assoc_rules.clone());
            let bounds = WindowBounds::centered(None, size(px(1280.), px(840.)), cx);
            let options = WindowOptions {
                window_bounds: Some(bounds),
                titlebar: Some(TitlebarOptions {
                    title: Some("OneSoft".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_min_size: Some(size(px(1000.), px(640.))),
                window_background: WindowBackgroundAppearance::Opaque,
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                app::apply_component_theme(window, cx);
                cx.new(|cx| app::OneSoft::new(window, cx))
            })
            .expect("failed to open OneSoft window");
        });
}
