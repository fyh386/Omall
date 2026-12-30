#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// 历史 GPUI 视图与归档逻辑沿用现有风格，以下结构类 lint 不阻塞 CI；其余告警按 -D warnings 严格拦截。
#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::enum_variant_names,
    clippy::unnecessary_sort_by,
    clippy::field_reassign_with_default,
    clippy::chunks_exact_to_as_chunks,
    clippy::while_let_loop,
    clippy::vec_init_then_push
)]

mod ai;
mod ai_tools;
mod app;
mod archive;
mod assets;
mod assoc;
mod autostart;
mod clean;
mod clipboard;
mod desktop;
mod dialog;
mod dir_watch;
mod docx;
mod download;
mod dpapi;
mod encoding;
mod everything;
mod file_copy;
mod file_locks;
mod files;
mod folder_handler;
mod fullscreen;
mod history;
mod hotkey;
mod i18n;
mod instance;
mod json_format;
mod large_text;
mod logging;
mod manifest;
mod media;
mod office;
mod prefs;
mod recommend;
mod record;
mod samples;
mod screenshot;
mod search;
mod self_monitor;
mod settings;
mod shell_menu;
mod startup;
mod style_fonts;
mod system_info;
mod system_monitor;
mod taskbar_monitor;
mod theme;
mod tray;
mod ui;
mod update;
mod views;
mod window_frame;

use gpui_kit::prelude::*;
use gpui_kit::*;

fn main() {
    // 桌面管理看护子进程：父进程异常退出时恢复 Windows 桌面图标，不进入 GUI。
    if crate::desktop::win::run_watchdog_from_args() {
        return;
    }
    if startup::enabled() {
        startup::mark_detail("process.enter", &format!("pid={}", std::process::id()));
    }
    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if raw_args
        .iter()
        .any(|a| a.to_str() == Some(folder_handler::CLI_RESTORE_FLAG))
    {
        match folder_handler::restore_from_cli() {
            Ok(()) => crate::logging::info("已通过命令行恢复 Windows 文件夹接管"),
            Err(e) => crate::logging::info(format!("恢复 Windows 文件夹接管失败：{e}")),
        }
        return;
    }
    let cli = instance::CliRequest::from_args(raw_args.into_iter());
    if let Some(path) = &cli.path
        && folder_handler::is_virtual_shell_path(path)
    {
        if let Err(e) = folder_handler::open_with_explorer(path) {
            crate::logging::info(e);
        }
        return;
    }
    let ipc_rx = match instance::startup(&cli) {
        instance::Startup::Forwarded => {
            crate::logging::info("单实例转发到已有窗口");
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
            crate::logging::info(format!(
                "启动 omall v{}（pid={}）",
                env!("CARGO_PKG_VERSION"),
                std::process::id()
            ));
            startup::mark("ui.prefs_init");
            assoc::refresh_capabilities_async(cx.global::<prefs::Prefs>().assoc_rules.clone());
            folder_handler::repair_if_enabled_async();
            startup::mark("ui.assoc_spawned");
            let bounds = WindowBounds::centered(None, size(px(1664.), px(1092.)), cx);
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
            .detach_and_log_err(cx);
            startup::mark("ui.open_window_returned");
        });
}
