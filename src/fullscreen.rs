//! 窗口真全屏：使用 GPUI 平台自带的 toggle_fullscreen（无边框覆盖显示器），
//! 保证窗口尺寸/渲染表面与 GPUI 内部状态同步。

use gpui_kit::Window;

pub fn is_fullscreen(window: &Window) -> bool {
    window.is_fullscreen()
}


pub fn exit(window: &Window) -> bool {
    if window.is_fullscreen() {
        window.toggle_fullscreen();
    }
    false
}

pub fn toggle(window: &Window) -> bool {
    window.toggle_fullscreen();
    window.is_fullscreen()
}
