use super::*;

impl Omall {
    pub(crate) fn open_settings(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
        tab: SettingsTab,
    ) {
        if let Some((handle, view)) = self.settings_window.clone() {
            if cx
                .update_window(handle, |_root, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                view.update(cx, |view, cx| {
                    if view.tab != tab {
                        view.tab = tab;
                        view.feature_detail = None;
                        view.message = None;
                        cx.notify();
                    }
                });
                return;
            }
            self.settings_window = None;
        }
        if self.settings_opening {
            self.settings_pending_tab = Some(tab);
            return;
        }
        self.settings_opening = true;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1120.), px(760.)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("omall · {}", crate::i18n::t("设置")).into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(920.), px(640.))),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| SettingsView::new(window, cx, tab))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this: &mut Omall, cx| {
                this.settings_opening = false;
                if let Ok((handle, view)) = result {
                    let pending_view = view.clone();
                    this.settings_window = Some((handle, view));
                    if let Some(tab) = this.settings_pending_tab.take() {
                        pending_view.update(cx, |view, cx| {
                            view.tab = tab;
                            view.feature_detail = None;
                            view.message = None;
                            cx.notify();
                        });
                    }
                    cx.notify();
                } else {
                    this.settings_pending_tab = None;
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_browser_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_browser_with_url(None, window, cx);
    }

    pub(crate) fn open_browser_url(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_browser_with_url(Some(url), window, cx);
    }

    pub(super) fn open_browser_with_url(
        &mut self,
        url: Option<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((handle, weak)) = self.browser_window.clone() {
            if cx
                .update_window(handle, |_root, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                if let Some(url) = url {
                    let _ = weak.update(cx, |view, cx| view.open_url_from_external(&url, cx));
                }
                return;
            }
            self.browser_window = None;
        }
        if self.browser_opening {
            if let Some(url) = url {
                self.browser_pending_url = Some(url);
            }
            return;
        }
        self.browser_opening = true;
        let title = format!("omall · {}", self.manifests.browser.name);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1180.), px(780.)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(780.), px(520.))),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let initial_url = url;
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| crate::views::browser::BrowserView::new(window, cx, initial_url))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this: &mut Omall, cx| {
                this.browser_opening = false;
                let pending = this.browser_pending_url.take();
                if let Ok((handle, view)) = result {
                    let weak = view.downgrade();
                    this.browser_window = Some((handle, weak));
                    if let Some(url) = pending {
                        view.update(cx, |view, cx| {
                            view.open_url_from_external(&url, cx);
                        });
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_miniapp_home(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.miniapp_home_window {
            if cx
                .update_window(handle, |_root, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.miniapp_home_window = None;
        }
        if self.miniapp_home_opening {
            return;
        }
        self.miniapp_home_opening = true;
        let title = format!("omall · {}", crate::i18n::t("小程序"));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(860.), px(620.)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(680.), px(480.))),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| crate::views::miniapp::MiniAppHomeView::new(window, cx))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this: &mut Omall, cx| {
                this.miniapp_home_opening = false;
                if let Ok((handle, _view)) = result {
                    this.miniapp_home_window = Some(handle);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn detach_ai_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = &self.ai_dock {
            let handle = session.handle;
            let _ = cx.update_window(handle, |_, window, _| window.activate_window());
            return;
        }
        if self.ai_dock_opening {
            return;
        }
        if !Tab::Ai.enabled_in(cx.global::<Prefs>()) {
            return;
        }
        self.ai_dock_opening = true;
        let draft = self.ai.input.read(cx).value().to_string();
        self.ai
            .input
            .update(cx, |state, cx| state.set_value("", window, cx));
        // 停靠后会话由右侧独立窗口承载，主窗体不再保留重复的 AI 标签。
        self.remove_ai_tab_for_dock(window, cx);
        let shared = std::sync::Arc::new(AiDockShared::new());
        let main_bounds = window.bounds();
        let initial =
            ai_dock_initial_bounds(main_bounds, 420.0 * theme::ui_scale().clamp(0.85, 1.15));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(initial)),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("omall · {}", crate::i18n::t("AI 对话")).into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(320.), px(420.))),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let shared_for_window = shared.clone();
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            apply_component_theme(window, cx);
            cx.new(|cx| AiDockView::new(window, cx, shared_for_window, draft))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this: &mut Omall, cx| {
                this.ai_dock_opening = false;
                if let Ok((handle, view)) = result {
                    let side_hwnd = cx
                        .update_window(handle, |_, window, _| crate::tray::window_hwnd(window))
                        .unwrap_or(0);
                    this.ai_dock = Some(AiDockSession {
                        handle,
                        side_hwnd,
                        view: view.downgrade(),
                        shared,
                    });
                    this.sync_ai_dock(cx);
                    this.sync_ai_dock_geometry(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn remove_ai_tab_for_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|t| t.kind == Tab::Ai) else {
            return;
        };
        let was_active = self.tabs[index].id == self.active_tab_id;
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            let id = self.ensure_app_tab(Tab::Files, None, "文件管理".into());
            self.active_tab_id = u64::MAX;
            self.nav_suppress = true;
            self.activate_app_tab(id, window, cx);
            self.nav_suppress = false;
        } else if was_active {
            let target = index.saturating_sub(1).min(self.tabs.len() - 1);
            let id = self.tabs[target].id;
            self.active_tab_id = u64::MAX;
            self.nav_suppress = true;
            self.activate_app_tab(id, window, cx);
            self.nav_suppress = false;
        }
        cx.notify();
    }

    pub(crate) fn dock_ai_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dock_ai_back_with_draft(window, cx, String::new(), true);
    }

    pub(super) fn dock_ai_back_with_draft(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        draft: String,
        focus_tab: bool,
    ) {
        let Some(session) = self.ai_dock.take() else {
            return;
        };
        let _ = cx.update_window(session.handle, |_, window, _| {
            window.remove_window();
        });
        if !draft.is_empty() {
            self.ai
                .input
                .update(cx, |state, cx| state.set_value(draft, window, cx));
        }
        if focus_tab {
            self.show_ai_tab(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn export_ai_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut content = String::from(
            "# omall AI 对话

",
        );
        for msg in &self.ai.messages {
            match msg.role {
                crate::ai::Role::User => {
                    content.push_str(
                        "## 用户

",
                    );
                    content.push_str(&msg.content);
                    content.push_str(
                        "

",
                    );
                }
                crate::ai::Role::Assistant if !msg.content.trim().is_empty() => {
                    content.push_str(
                        "## AI

",
                    );
                    content.push_str(&msg.content);
                    content.push_str(
                        "

",
                    );
                }
                _ => {}
            }
        }
        crate::dialog::save_file(
            window,
            cx,
            |dialog| {
                dialog
                    .add_filter("Markdown", &["md"])
                    .set_file_name("omall-ai-chat.md")
            },
            move |picked, this, _window, cx| {
                if let Some(path) = picked {
                    match std::fs::write(&path, content.as_bytes()) {
                        Ok(()) => {
                            this.ai.notice = Some(format!("已导出会话：{}", path.display()));
                        }
                        Err(e) => {
                            this.ai.error = Some(format!("导出失败：{e}"));
                        }
                    }
                    cx.notify();
                }
            },
        );
    }

    pub(crate) fn focus_ai_dock(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.ai_dock {
            let handle = session.handle;
            let _ = cx.update_window(handle, |_, window, _| window.activate_window());
        }
    }

    pub(crate) fn close_ai_dock(&mut self, cx: &mut App) {
        if let Some(session) = self.ai_dock.take() {
            let _ = cx.update_window(session.handle, |_, window, _| {
                window.remove_window();
            });
        }
    }

    pub(super) fn ai_dock_alive(&self, cx: &mut Context<Self>) -> bool {
        let Some(session) = &self.ai_dock else {
            return false;
        };
        let handle = session.handle;
        cx.update_window(handle, |_, _, _| {}).is_ok()
    }

    pub(crate) fn process_ai_dock_commands(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = &self.ai_dock else {
            return false;
        };
        let shared = session.shared.clone();
        let cmds: Vec<AiDockCommand> = shared
            .commands
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default();
        if cmds.is_empty() {
            return false;
        }
        let mut changed = false;
        for cmd in cmds {
            match cmd {
                AiDockCommand::Send(text) => {
                    self.ai.send_text(text, cx);
                    changed = true;
                }
                AiDockCommand::Stop => {
                    self.ai.stop();
                    changed = true;
                }
                AiDockCommand::NewChat => {
                    self.ai.reset_conversation();
                    changed = true;
                }
                AiDockCommand::ToggleTool(id) => {
                    if !self.ai.expanded_tools.remove(&id) {
                        self.ai.expanded_tools.insert(id);
                    }
                    changed = true;
                }
                AiDockCommand::Regenerate => {
                    self.ai.regenerate(cx);
                    changed = true;
                }
                AiDockCommand::ExportChat => {
                    self.export_ai_chat(window, cx);
                }
                AiDockCommand::Decide(decision) => {
                    self.decide_ai_tool(window, cx, decision);
                    changed = true;
                }
                AiDockCommand::OpenSettings => {
                    self.open_settings(window, cx, SettingsTab::Ai);
                }
                AiDockCommand::DockBack(draft) => {
                    self.dock_ai_back_with_draft(window, cx, draft, true);
                    changed = true;
                }
            }
        }
        changed
    }

    pub(crate) fn sync_ai_dock(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.ai_dock else {
            return;
        };
        let shared = session.shared.clone();
        let view = session.view.clone();
        let prefs = cx.global::<Prefs>();
        let configured = !prefs.ai.base_url.trim().is_empty() && !prefs.ai.model.trim().is_empty();
        let format = prefs.ai.format.label().to_string();
        let model = prefs.ai.model.clone();
        let revision = shared.snapshot.lock().map(|s| s.revision + 1).unwrap_or(1);
        let snapshot = AiDockSnapshot {
            revision,
            messages: self.ai.messages.clone(),
            streaming: self.ai.streaming,
            error: self.ai.error.clone(),
            notice: self.ai.notice.clone(),
            pending_tool: self.ai.pending_tool.clone(),
            expanded_tools: self.ai.expanded_tools.clone(),
            configured,
            format,
            model,
        };
        if let Ok(mut slot) = shared.snapshot.lock() {
            *slot = snapshot;
        }
        let _ = view.update(cx, |view, cx| view.on_external_update(cx));
    }

    pub(super) fn sync_ai_dock_geometry(&mut self, cx: &mut Context<Self>) {
        let main_hwnd = cx
            .update_window(self.main_window, |_, window, _| {
                crate::tray::window_hwnd(window)
            })
            .unwrap_or(0);
        self.sync_ai_dock_geometry_with_main(main_hwnd, cx);
    }

    pub(super) fn sync_ai_dock_geometry_with_main(
        &mut self,
        main_hwnd: isize,
        _cx: &mut Context<Self>,
    ) {
        if main_hwnd == 0 {
            return;
        }
        let Some(side_hwnd) = self
            .ai_dock
            .as_ref()
            .map(|s| s.side_hwnd)
            .filter(|h| *h != 0)
        else {
            return;
        };
        let (Some(main_rect), Some(side_rect)) =
            (window_outer_rect(main_hwnd), window_outer_rect(side_hwnd))
        else {
            return;
        };
        // 用双方外框矩形对齐：顶边/底边与主窗体一致，宽度保留用户手动调整后的值。
        let target = ai_dock_outer_target(main_rect, side_rect.2);
        apply_ai_dock_window(main_hwnd, side_hwnd, target);
    }
}

pub(super) fn restore_window_foreground(window: &Window) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
        };
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(win) = handle.as_raw()
        {
            let hwnd = win.hwnd.get() as HWND;
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                } else {
                    ShowWindow(hwnd, SW_SHOW);
                }
                SetForegroundWindow(hwnd);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
    }
}

pub(super) fn ai_dock_initial_bounds(main_bounds: Bounds<Pixels>, width: f32) -> Bounds<Pixels> {
    let mx = main_bounds.origin.x.as_f32();
    let my = main_bounds.origin.y.as_f32();
    let mw = main_bounds.size.width.as_f32();
    let mh = main_bounds.size.height.as_f32();
    let width = width.clamp(300.0, 560.0);
    Bounds::new(point(px(mx + mw + 4.0), px(my)), size(px(width), px(mh)))
}

#[cfg(windows)]
pub(super) fn window_outer_rect(hwnd: isize) -> Option<(f32, f32, f32, f32)> {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    if hwnd == 0 {
        return None;
    }
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetWindowRect(hwnd as HWND, &mut r) } == 0 {
        return None;
    }
    Some((
        r.left as f32,
        r.top as f32,
        (r.right - r.left) as f32,
        (r.bottom - r.top) as f32,
    ))
}

#[cfg(not(windows))]
pub(super) fn window_outer_rect(_hwnd: isize) -> Option<(f32, f32, f32, f32)> {
    None
}

pub(super) fn ai_dock_outer_target(
    main_rect: (f32, f32, f32, f32),
    side_width: f32,
) -> (f32, f32, f32, f32) {
    let (mx, my, mw, mh) = main_rect;
    let width = side_width.clamp(300.0, 720.0);
    let gap = 4.0;
    let mut x = mx + mw + gap;
    let mut y = my;
    let height = mh;
    let monitors = crate::desktop::win::monitors();
    let center_x = mx + mw / 2.0;
    let center_y = my + mh / 2.0;
    let work = monitors
        .iter()
        .find(|m| {
            center_x >= m.bounds.x
                && center_x <= m.bounds.x + m.bounds.w
                && center_y >= m.bounds.y
                && center_y <= m.bounds.y + m.bounds.h
        })
        .or_else(|| monitors.first())
        .map(|m| (m.work.x, m.work.y, m.work.w, m.work.h));
    if let Some((wx, wy, ww, wh)) = work {
        if x + width > wx + ww {
            x = (wx + ww - width).max(wx);
        }
        let h = height.min(wh);
        y = my.clamp(wy, (wy + wh - h).max(wy));
        return (x, y, width, h);
    }
    (x, y, width, height)
}

pub(super) fn apply_ai_dock_window(main_hwnd: isize, side_hwnd: isize, rect: (f32, f32, f32, f32)) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GWLP_HWNDPARENT, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos,
        };
        if side_hwnd == 0 {
            return;
        }
        let h = side_hwnd as HWND;
        let (x, y, w, hh) = rect;
        unsafe {
            if main_hwnd != 0 {
                let _ = SetWindowLongPtrW(h, GWLP_HWNDPARENT, main_hwnd);
            }
            SetWindowPos(
                h,
                std::ptr::null_mut(),
                x.round() as i32,
                y.round() as i32,
                w.round() as i32,
                hh.round() as i32,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (main_hwnd, side_hwnd, rect);
    }
}
