#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

#[cfg(not(any(windows, target_os = "macos")))]
compile_error!("omall 目前仅支持 Windows 与 macOS");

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
mod search;
mod settings;
mod startup;
mod taskbar_monitor;
mod theme;
#[cfg(windows)]
mod tray;
#[cfg(target_os = "macos")]
#[path = "tray_mac.rs"]
mod tray;
mod views;

use gpui_kit::prelude::*;
use gpui_kit::*;

fn main() {
    if startup::enabled() {
        startup::mark_detail("process.enter", &format!("pid={}", std::process::id()));
    }
    let cli = instance::CliRequest::from_env();
    let ipc_rx = match instance::startup(&cli) {
        instance::Startup::Forwarded => {
            startup::mark("process.forwarded_exit");
            return;
        }
        instance::Startup::Primary(rx) => rx,
    };
    startup::mark("process.instance_ready");
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
            startup::mark("ui.run_begin");
            gpui_kit::init(cx);
            startup::mark("ui.gpui_init");
            prefs::init(cx);
            startup::mark("ui.prefs_init");
            assoc::refresh_capabilities_async(cx.global::<prefs::Prefs>().assoc_rules.clone());
            startup::mark("ui.assoc_spawned");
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
                startup::mark("ui.root_build_begin");
                app::apply_component_theme(window, cx);
                startup::mark("ui.theme_applied");
                let root = cx.new(|cx| app::Omall::new(window, cx, cli, ipc_rx));
                startup::mark("ui.root_built");
                root
            })
            .expect("failed to open omall window");
            startup::mark("ui.open_window_returned");
        });
}
