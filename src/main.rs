#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod ai;
mod archive;
mod assoc;
mod docx;
mod download;
mod encoding;
mod files;
mod fullscreen;
mod assets;
mod clean;
mod history;
mod instance;
mod large_text;
mod manifest;
mod media;
mod office;
mod prefs;
mod samples;
mod settings;
mod taskbar_monitor;
mod theme;
mod views;

use gpui_kit::prelude::*;
use gpui_kit::*;

fn main() {
    let cli = instance::CliRequest::from_env();
    let ipc_rx = match instance::startup(&cli) {
        instance::Startup::Forwarded => return,
        instance::Startup::Primary(rx) => rx,
    };
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            prefs::init(cx);
            assoc::refresh_capabilities_async(cx.global::<prefs::Prefs>().assoc_rules.clone());
            let bounds = WindowBounds::centered(None, size(px(1280.), px(840.)), cx);
            let options = WindowOptions {
                window_bounds: Some(bounds),
                titlebar: Some(TitlebarOptions {
                    title: Some("omall".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_min_size: Some(size(px(1000.), px(640.))),
                window_background: WindowBackgroundAppearance::Opaque,
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                app::apply_component_theme(window, cx);
                cx.new(|cx| app::Omall::new(window, cx, cli, ipc_rx))
            })
            .expect("failed to open omall window");
        });
}
