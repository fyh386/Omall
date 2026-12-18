//! 系统文件对话框：`rfd` 的阻塞式对话框会进入嵌套消息循环，若直接在 GPUI 回调线程调用会重入事件调度并触发崩溃。
//! 统一改为后台线程打开对话框，再回到原窗口上下文处理结果。

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

fn run_dialog<T, R>(
    window: &Window,
    cx: &mut Context<T>,
    job: impl FnOnce() -> R + Send + 'static,
    on_done: impl FnOnce(R, &mut T, &mut Window, &mut Context<T>) + 'static,
) where
    T: 'static,
    R: Send + Default + 'static,
{
    let (tx, rx) = mpsc::channel::<R>();
    if std::thread::Builder::new()
        .name("omall-file-dialog".into())
        .spawn(move || {
            let _ = tx.send(job());
        })
        .is_err()
    {
        return;
    }
    let mut on_done = Some(on_done);
    cx.spawn_in(window, async move |weak, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            match rx.try_recv() {
                Ok(result) => {
                    if let Some(done) = on_done.take() {
                        let _ = weak.update_in(cx, |this, window, cx| {
                            done(result, this, window, cx);
                        });
                    }
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if let Some(done) = on_done.take() {
                        let _ = weak.update_in(cx, |this, window, cx| {
                            done(R::default(), this, window, cx);
                        });
                    }
                    break;
                }
            }
        }
    })
    .detach();
}

fn run_dialog_ctx<T, R>(
    cx: &mut Context<T>,
    job: impl FnOnce() -> R + Send + 'static,
    on_done: impl FnOnce(R, &mut T, &mut Context<T>) + 'static,
) where
    T: 'static,
    R: Send + Default + 'static,
{
    let (tx, rx) = mpsc::channel::<R>();
    if std::thread::Builder::new()
        .name("omall-file-dialog".into())
        .spawn(move || {
            let _ = tx.send(job());
        })
        .is_err()
    {
        return;
    }
    let mut on_done = Some(on_done);
    cx.spawn(async move |weak, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            match rx.try_recv() {
                Ok(result) => {
                    if let Some(done) = on_done.take() {
                        let _ = weak.update(cx, |this, cx| {
                            done(result, this, cx);
                        });
                    }
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if let Some(done) = on_done.take() {
                        let _ = weak.update(cx, |this, cx| {
                            done(R::default(), this, cx);
                        });
                    }
                    break;
                }
            }
        }
    })
    .detach();
}

fn open_dialog<T, R>(
    window: &Window,
    cx: &mut Context<T>,
    action: fn(rfd::FileDialog) -> R,
    configure: impl FnOnce(rfd::FileDialog) -> rfd::FileDialog + Send + 'static,
    on_done: impl FnOnce(R, &mut T, &mut Window, &mut Context<T>) + 'static,
) where
    T: 'static,
    R: Send + Default + 'static,
{
    run_dialog(
        window,
        cx,
        move || action(configure(rfd::FileDialog::new())),
        on_done,
    );
}

pub fn pick_file<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    configure: impl FnOnce(rfd::FileDialog) -> rfd::FileDialog + Send + 'static,
    on_done: impl FnOnce(Option<PathBuf>, &mut T, &mut Window, &mut Context<T>) + 'static,
) {
    open_dialog(window, cx, rfd::FileDialog::pick_file, configure, on_done);
}

pub fn pick_files<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    configure: impl FnOnce(rfd::FileDialog) -> rfd::FileDialog + Send + 'static,
    on_done: impl FnOnce(Option<Vec<PathBuf>>, &mut T, &mut Window, &mut Context<T>) + 'static,
) {
    open_dialog(window, cx, rfd::FileDialog::pick_files, configure, on_done);
}

pub fn pick_folder<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    configure: impl FnOnce(rfd::FileDialog) -> rfd::FileDialog + Send + 'static,
    on_done: impl FnOnce(Option<PathBuf>, &mut T, &mut Window, &mut Context<T>) + 'static,
) {
    open_dialog(window, cx, rfd::FileDialog::pick_folder, configure, on_done);
}

pub fn save_file<T: 'static>(
    window: &Window,
    cx: &mut Context<T>,
    configure: impl FnOnce(rfd::FileDialog) -> rfd::FileDialog + Send + 'static,
    on_done: impl FnOnce(Option<PathBuf>, &mut T, &mut Window, &mut Context<T>) + 'static,
) {
    open_dialog(window, cx, rfd::FileDialog::save_file, configure, on_done);
}

/// 不携带 Window 上下文的目录选择（例如由主循环触发的解压入口）。
pub fn pick_folder_ctx<T: 'static>(
    cx: &mut Context<T>,
    configure: impl FnOnce(rfd::FileDialog) -> rfd::FileDialog + Send + 'static,
    on_done: impl FnOnce(Option<PathBuf>, &mut T, &mut Context<T>) + 'static,
) {
    run_dialog_ctx(
        cx,
        move || configure(rfd::FileDialog::new()).pick_folder(),
        on_done,
    );
}
