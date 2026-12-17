//! macOS 托盘占位：Dock 本身就是常驻入口，关闭窗口时由主界面直接最小化到 Dock，
//! 菜单栏状态项（NSStatusBar）后续版本再接入。
#![allow(dead_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Restore,
    Quit,
}

pub struct Tray;

impl Tray {
    pub fn new() -> Self {
        Self
    }

    pub fn show(&mut self, _main_hwnd: isize) {}

    pub fn poll(&mut self) -> Vec<TrayEvent> {
        Vec::new()
    }

    pub fn stop(&mut self) {}
}

/// macOS 不使用 HWND，统一返回 0。
pub fn window_hwnd(_window: &gpui_kit::Window) -> isize {
    0
}
