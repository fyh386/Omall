//! 小程序：静态 HTML + JS 运行在精简 WebView 窗口中，复用浏览器 WebView2 能力但不带标签页/地址栏。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::assets::{self, Icon};
use crate::prefs::Prefs;
use crate::theme;

const BUILTIN_PROGRAMMER_TOOLS_HTML: &str =
    include_str!("../../assets/miniapps/programmer-tools/index.html");

#[derive(Clone)]
pub enum MiniAppSource {
    BuiltinHtml(&'static str),
    IndexFile(PathBuf),
}

#[derive(Clone)]
pub struct MiniAppInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub source: MiniAppSource,
}

fn sanitize_id(id: &str) -> String {
    let s: String = id
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() { "miniapp".into() } else { s }
}

fn miniapp_root() -> PathBuf {
    Prefs::dir().join("miniapps")
}

fn cache_dir(id: &str) -> PathBuf {
    Prefs::dir().join("miniapp_cache").join(sanitize_id(id))
}

fn webview_data_dir(id: &str) -> PathBuf {
    Prefs::dir().join("miniapp_webview").join(sanitize_id(id))
}

fn write_builtin_html(id: &str, html: &str) -> Result<PathBuf, String> {
    let dir = cache_dir(id);
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建小程序缓存目录失败：{e}"))?;
    let path = dir.join("index.html");
    let needs_write = std::fs::read_to_string(&path)
        .map(|old| old != html)
        .unwrap_or(true);
    if needs_write {
        std::fs::write(&path, html).map_err(|e| format!("写入小程序缓存失败：{e}"))?;
    }
    Ok(path)
}

fn file_url(path: &Path) -> Result<String, String> {
    url::Url::from_file_path(path)
        .map(|u| u.to_string())
        .map_err(|_| format!("无法打开本地页面：{}", path.display()))
}

/// 列出内置小程序与 `%APPDATA%\omall\miniapps\<id>\index.html` 中的本地小程序。
pub fn list_miniapps() -> Vec<MiniAppInfo> {
    let mut apps = vec![MiniAppInfo {
        id: "programmer-tools".into(),
        name: "编程工具集".into(),
        description:
            "JSON 校验 / 编解码 / 哈希与 AES / JWT / 时间戳 / 正则 / 进制与颜色转换等开发常用工具"
                .into(),
        source: MiniAppSource::BuiltinHtml(BUILTIN_PROGRAMMER_TOOLS_HTML),
    }];
    let root = miniapp_root();
    let Ok(entries) = std::fs::read_dir(&root) else {
        return apps;
    };
    let mut locals = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let index = dir.join("index.html");
        if !index.is_file() {
            continue;
        }
        let id = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "miniapp".into());
        if id.starts_with('.') || id == "programmer-tools" {
            continue;
        }
        let manifest_path = dir.join("manifest.json");
        let manifest: serde_json::Value = std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(serde_json::Value::Null);
        let name = manifest
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| id.clone());
        let description = manifest
            .get("description")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| "本地静态 HTML 小程序".into());
        locals.push(MiniAppInfo {
            id,
            name,
            description,
            source: MiniAppSource::IndexFile(index),
        });
    }
    locals.sort_by(|a, b| a.name.cmp(&b.name));
    apps.extend(locals);
    apps
}

fn open_external_url(url: &str) {
    let target = url.to_string();
    let _ = crate::files::shell_execute_async("open", std::ffi::OsStr::new(&target));
}

pub struct MiniAppView {
    info: MiniAppInfo,
    webview: Option<Entity<gpui_webview::WebView>>,
    error: Option<String>,
    menu_open: bool,
    _task: Task<()>,
}

impl MiniAppView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, info: MiniAppInfo) -> Self {
        window.on_next_frame(|window, _| crate::window_frame::install(window));
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.ensure_webview(window, cx);
                cx.notify();
            });
        });
        Self {
            info,
            webview: None,
            error: None,
            menu_open: false,
            _task: task,
        }
    }

    fn ensure_webview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.webview.is_some() || self.error.is_some() {
            return;
        }
        match self.build_webview(window, cx) {
            Ok(webview) => {
                self.webview = Some(cx.new(|_| webview));
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
    }

    fn build_webview(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<gpui_webview::WebView, String> {
        let data_dir = webview_data_dir(&self.info.id);
        std::fs::create_dir_all(&data_dir).map_err(|e| format!("创建小程序运行目录失败：{e}"))?;
        let mut context = wry::WebContext::new(Some(data_dir));
        let mut builder = wry::WebViewBuilder::new_with_web_context(&mut context)
            .with_visible(true)
            .with_focused(true)
            .with_navigation_handler(move |url| {
                if url.starts_with("http://")
                    || url.starts_with("https://")
                    || url.starts_with("mailto:")
                {
                    open_external_url(&url);
                    false
                } else {
                    true
                }
            })
            .with_new_window_req_handler(move |url, _features| {
                open_external_url(&url);
                wry::NewWindowResponse::Deny
            });
        match &self.info.source {
            MiniAppSource::BuiltinHtml(html) => {
                let path = write_builtin_html(&self.info.id, html)?;
                builder = builder.with_url(file_url(&path)?);
            }
            MiniAppSource::IndexFile(path) => {
                builder = builder.with_url(file_url(path)?);
            }
        }
        gpui_webview::WebView::build(builder, window, cx).map_err(|e| e.to_string())
    }

    fn set_menu_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.menu_open == open {
            return;
        }
        self.menu_open = open;
        if let Some(wv) = &self.webview {
            wv.update(cx, |wv, _| {
                let _ = wv.set_visible(!open);
                if !open {
                    let _ = wv.focus();
                }
            });
        }
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(wv) = &self.webview {
            wv.update(cx, |wv, _| {
                let _ = wv.set_visible(true);
                let _ = wv.raw().reload();
                let _ = wv.focus();
            });
        }
    }

    fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        self.ensure_webview(window, cx);
        cx.notify();
    }

    fn render_titlebar(&self, cx: &mut Context<Self>) -> Div {
        let title = self.info.name.clone();
        let icon_btn = |id: &'static str, icon: Icon| {
            div()
                .id(id)
                .w(px(30.))
                .h(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(icon, 14., theme::ink()))
        };
        let sep = || div().w(px(1.)).h(px(12.)).bg(theme::stroke());
        div()
            .h(px(38.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(theme::panel_bg())
            .border_b_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .id("mini-drag-area")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .pl(theme::space_md())
                    .window_control_area(WindowControlArea::Drag)
                    .child(assets::icon(Icon::Miniapp, 14., theme::accent()))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(theme::text_label())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(title),
                    ),
            )
            .child(
                div()
                    .mr(px(8.))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .rounded(px(13.))
                    .border_1()
                    .border_color(theme::stroke())
                    .bg(theme::panel_bg())
                    .overflow_hidden()
                    .child(
                        icon_btn("mini-menu-btn", Icon::MiniDots)
                            .cursor_pointer()
                            .when(self.menu_open, |d| d.bg(theme::hover_strong()))
                            .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                                view.set_menu_open(!view.menu_open, cx);
                            })),
                    )
                    .child(sep())
                    .child(
                        icon_btn("mini-min-btn", Icon::WinMin)
                            .window_control_area(WindowControlArea::Min),
                    )
                    .child(sep())
                    .child(
                        icon_btn("mini-close-btn", Icon::MiniClose)
                            .window_control_area(WindowControlArea::Close),
                    ),
            )
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let item = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .h(px(30.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(theme::radius_xs())
                .cursor_pointer()
                .text_size(theme::text_ui())
                .text_color(theme::ink())
                .hover(|s| s.bg(theme::hover_strong()))
                .child(crate::i18n::t(label))
        };
        div()
            .id("mini-menu-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _: &MouseDownEvent, _window, cx| {
                    view.set_menu_open(false, cx);
                }),
            )
            .child(
                div()
                    .id("mini-menu-card")
                    .absolute()
                    .top(px(8.))
                    .right(px(10.))
                    .w(px(176.))
                    .p(px(5.))
                    .rounded(theme::radius_md())
                    .bg(theme::panel_bg())
                    .border_1()
                    .border_color(theme::stroke_strong())
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(item("mini-menu-reload", "刷新").on_click(cx.listener(
                        |view, _: &ClickEvent, _window, cx| {
                            view.set_menu_open(false, cx);
                            view.reload(cx);
                        },
                    )))
                    .child(item("mini-menu-close", "退出小程序").on_click(cx.listener(
                        |view, _: &ClickEvent, window, cx| {
                            view.set_menu_open(false, cx);
                            window.remove_window();
                        },
                    ))),
            )
            .into_any_element()
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(webview) = &self.webview {
            return div()
                .flex_1()
                .min_h_0()
                .relative()
                .bg(theme::window_bg())
                .child(webview.clone())
                .into_any_element();
        }
        let err = self.error.clone();
        let mut placeholder =
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .px(theme::space_xl())
                .bg(theme::window_bg())
                .text_color(theme::ink2())
                .child(div().text_size(theme::text_label()).child(crate::i18n::t(
                    if err.is_some() {
                        "小程序加载失败"
                    } else {
                        "正在启动小程序…"
                    },
                )));
        if let Some(err) = err {
            placeholder = placeholder
                .child(
                    div()
                        .max_w(px(560.))
                        .text_center()
                        .text_size(theme::text_meta())
                        .text_color(theme::danger())
                        .child(err),
                )
                .child(
                    div()
                        .id("mini-retry")
                        .h(px(28.))
                        .px(theme::space_md())
                        .flex()
                        .items_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .bg(theme::success())
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::hex(0xffffff))
                        .hover(|s| s.bg(theme::success_press()))
                        .child(crate::i18n::t("重试"))
                        .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                            view.retry(window, cx);
                        })),
                );
        }
        placeholder.into_any_element()
    }
}

impl Render for MiniAppView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = div()
            .id("miniapp-body")
            .flex_1()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .child(self.render_content(cx));
        if self.menu_open {
            body = body.child(self.render_menu(cx));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .font_family(theme::ui_font_family())
            .text_size(px(theme::ui_font_size()))
            .text_color(theme::ink())
            .child(self.render_titlebar(cx))
            .child(body)
    }
}

pub struct MiniAppHomeView {
    apps: Vec<MiniAppInfo>,
    windows: HashMap<String, AnyWindowHandle>,
    menu_open: bool,
}

impl MiniAppHomeView {
    pub fn new(window: &mut Window, _cx: &mut Context<Self>) -> Self {
        window.on_next_frame(|window, _| crate::window_frame::install(window));
        Self {
            apps: list_miniapps(),
            windows: HashMap::new(),
            menu_open: false,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.apps = list_miniapps();
        cx.notify();
    }

    fn open_app(&mut self, index: usize, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(info) = self.apps.get(index).cloned() else {
            return;
        };
        if let Some(handle) = self.windows.get(&info.id).copied() {
            if cx
                .update_window(handle, |_root, window, _cx| {
                    window.activate_window();
                })
                .is_ok()
            {
                return;
            }
            self.windows.remove(&info.id);
        }
        let id = info.id.clone();
        let title = format!("{} · {}", crate::i18n::t("小程序"), info.name);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1120.), px(740.)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(760.), px(520.))),
            window_background: WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| MiniAppView::new(window, cx, info))
        });
        cx.spawn(async move |this, cx| {
            if let Ok((handle, _view)) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.windows.insert(id, handle);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn render_titlebar(&self, cx: &mut Context<Self>) -> Div {
        let icon_btn = |id: &'static str, icon: Icon| {
            div()
                .id(id)
                .w(px(30.))
                .h(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(icon, 14., theme::ink()))
        };
        let sep = || div().w(px(1.)).h(px(12.)).bg(theme::stroke());
        div()
            .h(px(38.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(theme::panel_bg())
            .border_b_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .id("mini-home-drag")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .pl(theme::space_md())
                    .window_control_area(WindowControlArea::Drag)
                    .child(assets::icon(Icon::Miniapp, 14., theme::accent()))
                    .child(
                        div()
                            .text_size(theme::text_label())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(crate::i18n::t("小程序")),
                    ),
            )
            .child(
                div()
                    .mr(px(8.))
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .rounded(px(13.))
                    .border_1()
                    .border_color(theme::stroke())
                    .bg(theme::panel_bg())
                    .overflow_hidden()
                    .child(
                        icon_btn("mini-home-menu-btn", Icon::MiniDots)
                            .cursor_pointer()
                            .when(self.menu_open, |d| d.bg(theme::hover_strong()))
                            .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                                view.menu_open = !view.menu_open;
                                cx.notify();
                            })),
                    )
                    .child(sep())
                    .child(
                        icon_btn("mini-home-min-btn", Icon::WinMin)
                            .window_control_area(WindowControlArea::Min),
                    )
                    .child(sep())
                    .child(
                        icon_btn("mini-home-close-btn", Icon::MiniClose)
                            .window_control_area(WindowControlArea::Close),
                    ),
            )
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("mini-home-menu-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _: &MouseDownEvent, _window, cx| {
                    view.menu_open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("mini-home-menu-card")
                    .absolute()
                    .top(px(46.))
                    .right(px(10.))
                    .w(px(176.))
                    .p(px(5.))
                    .rounded(theme::radius_md())
                    .bg(theme::panel_bg())
                    .border_1()
                    .border_color(theme::stroke_strong())
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .id("mini-home-refresh")
                            .h(px(30.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .text_size(theme::text_ui())
                            .text_color(theme::ink())
                            .hover(|s| s.bg(theme::hover_strong()))
                            .child(crate::i18n::t("刷新列表"))
                            .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                                view.menu_open = false;
                                view.refresh(cx);
                            })),
                    )
                    .child(
                        div()
                            .id("mini-home-close")
                            .h(px(30.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .text_size(theme::text_ui())
                            .text_color(theme::ink())
                            .hover(|s| s.bg(theme::hover_strong()))
                            .child(crate::i18n::t("关闭"))
                            .on_click(cx.listener(|_view, _: &ClickEvent, window, _cx| {
                                window.remove_window();
                            })),
                    ),
            )
            .into_any_element()
    }
}

impl Render for MiniAppHomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut cards: Vec<AnyElement> = Vec::with_capacity(self.apps.len());
        for (idx, app) in self.apps.iter().enumerate() {
            let local = matches!(app.source, MiniAppSource::IndexFile(_));
            cards.push(
                div()
                    .id(SharedString::from(format!("miniapp-card-{idx}")))
                    .w_full()
                    .min_h(px(128.))
                    .p(px(14.))
                    .rounded(theme::radius_lg())
                    .border_1()
                    .border_color(theme::stroke())
                    .bg(theme::panel_bg())
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap(theme::space_sm())
                    .hover(|s| {
                        s.border_color(theme::accent().opacity(0.5))
                            .bg(theme::card())
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .child(
                                div()
                                    .w(px(38.))
                                    .h(px(38.))
                                    .flex_shrink_0()
                                    .rounded(theme::radius_md())
                                    .bg(theme::accent().opacity(0.12))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(assets::icon(Icon::Miniapp, 20., theme::accent())),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(theme::text_body())
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme::ink())
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .whitespace_nowrap()
                                            .child(app.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(theme::text_caption())
                                            .text_color(theme::ink2())
                                            .child(crate::i18n::t(if local {
                                                "本地"
                                            } else {
                                                "内置"
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(theme::text_meta())
                            .line_height(relative(1.55))
                            .text_color(theme::ink2())
                            .child(app.description.clone()),
                    )
                    .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                        view.open_app(idx, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        let grid = div()
            .w_full()
            .grid()
            .grid_cols(2)
            .gap(theme::space_md())
            .children(cards);
        let mut body = div()
            .id("miniapp-home-body")
            .flex_1()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .child(
                div()
                    .id("miniapp-home-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(18.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(theme::space_xs())
                            .child(
                                div()
                                    .text_size(px(17.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::ink())
                                    .child(crate::i18n::t("小程序")),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_meta())
                                    .text_color(theme::ink2())
                                    .child(crate::i18n::t(
                                        "静态 HTML + JS 小程序，复用内置浏览器 WebView 运行",
                                    )),
                            ),
                    )
                    .child(grid)
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(theme::text_caption())
                            .text_color(theme::ink2().opacity(0.85))
                            .child(format!(
                                "{}：{}",
                                crate::i18n::t("扩展方式"),
                                crate::i18n::t(
                                    "在 %APPDATA%\\omall\\miniapps\\<名称>\\ 放置 index.html（可选 manifest.json）"
                                )
                            )),
                    ),
            );
        if self.menu_open {
            body = body.child(self.render_menu(cx));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .font_family(theme::ui_font_family())
            .text_size(px(theme::ui_font_size()))
            .text_color(theme::ink())
            .child(self.render_titlebar(cx))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{list_miniapps, sanitize_id};

    #[test]
    fn builtin_programmer_tools_is_listed_first() {
        let apps = list_miniapps();
        assert_eq!(
            apps.first().map(|a| a.id.as_str()),
            Some("programmer-tools")
        );
        assert_eq!(apps[0].name, "编程工具集");
    }

    #[test]
    fn sanitizes_miniapp_webview_directory_names() {
        assert_eq!(sanitize_id("programmer-tools"), "programmer-tools");
        assert_eq!(sanitize_id("工具 集/1"), "工具_集_1");
        assert_eq!(sanitize_id(""), "miniapp");
    }
}
