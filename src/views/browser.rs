//! 最精简的内置浏览器弹窗：基于系统 WebView2（wry + gpui-webview），支持多网页标签。

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::caption_button;
use crate::assets::{self, Icon};
use crate::prefs::Prefs;
use crate::theme;

const SEARCH_PREFIX: &str = "https://www.bing.com/search?q=";
const START_PAGE_HTML: &str = r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>新标签页</title>
<style>
html,body{height:100%;margin:0;font-family:"Microsoft YaHei UI","Segoe UI",sans-serif;background:#f6f7f9;color:#1f2328}
body{display:flex;align-items:center;justify-content:center}
.box{text-align:center;padding:32px}
h1{font-size:28px;margin:0 0 10px;font-weight:600}
p{margin:0;color:#6b7280;font-size:14px}
</style></head><body><div class="box"><h1>omall 浏览器</h1><p>在上方地址栏输入网址或搜索内容后按 Enter</p></div></body></html>"#;

enum BrowserEvent {
    Title(u64, String),
    Navigating(u64, String),
    Load(u64, bool, String),
    NewTab(String),
}

struct BrowserTab {
    id: u64,
    title: String,
    url: String,
    loading: bool,
    error: Option<String>,
    webview: Option<Entity<gpui_webview::WebView>>,
}

pub struct BrowserView {
    tabs: Vec<BrowserTab>,
    active_id: u64,
    next_id: u64,
    address_input: Entity<InputState>,
    events_tx: mpsc::Sender<BrowserEvent>,
    events_rx: mpsc::Receiver<BrowserEvent>,
    initial_focus_done: bool,
    _address_sub: Subscription,
    _task: Task<()>,
}

fn browser_data_dir() -> PathBuf {
    Prefs::dir().join("browser")
}

fn normalize_url(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return String::new();
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
        || lower.starts_with("about:")
        || lower.starts_with("data:")
    {
        return s.to_string();
    }
    let local = lower.starts_with("localhost")
        || lower.starts_with("127.")
        || lower.starts_with("192.168.")
        || lower.starts_with("10.")
        || lower.starts_with("172.");
    let looks_like_host = !s.chars().any(char::is_whitespace)
        && (s.contains('.') || local || lower.contains("://"));
    if looks_like_host {
        let scheme = if local { "http" } else { "https" };
        return format!("{scheme}://{s}");
    }
    let encoded: String = url::form_urlencoded::byte_serialize(s.as_bytes()).collect();
    format!("{SEARCH_PREFIX}{encoded}")
}

fn display_title_for_url(url: &str) -> String {
    if url.is_empty() {
        return crate::i18n::t("新标签页").to_string();
    }
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_else(|| url.chars().take(40).collect())
}

impl BrowserView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (events_tx, events_rx) = mpsc::channel();
        let address_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("输入网址或搜索内容"))
        });
        let address_sub = cx.subscribe_in(
            &address_input,
            window,
            |view: &mut BrowserView, input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let value = input.read(cx).value().to_string();
                    view.submit_address(&value, cx);
                    cx.notify();
                }
            },
        );
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            loop {
                if this
                    .update_in(cx, |view, window, cx| view.tick(window, cx))
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
        });
        Self {
            tabs: vec![BrowserTab {
                id: 1,
                title: crate::i18n::t("新标签页").to_string(),
                url: String::new(),
                loading: false,
                error: None,
                webview: None,
            }],
            active_id: 1,
            next_id: 2,
            address_input,
            events_tx,
            events_rx,
            initial_focus_done: false,
            _address_sub: address_sub,
            _task: task,
        }
    }

    fn active_tab(&self) -> Option<&BrowserTab> {
        self.tabs.iter().find(|t| t.id == self.active_id)
    }

    fn active_webview(&self) -> Option<Entity<gpui_webview::WebView>> {
        self.active_tab().and_then(|t| t.webview.clone())
    }

    fn set_webview_visible(&self, tab: &BrowserTab, visible: bool, cx: &mut Context<Self>) {
        if let Some(wv) = &tab.webview {
            let _ = wv.update(cx, |wv, _| {
                let _ = wv.set_visible(visible);
            });
        }
    }

    fn hide_active_webview(&self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            self.set_webview_visible(tab, false, cx);
        }
    }

    fn add_tab(&mut self, url: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_active_webview(cx);
        let id = self.next_id;
        self.next_id += 1;
        let url = url.map(|u| normalize_url(&u)).unwrap_or_default();
        let title = display_title_for_url(&url);
        self.tabs.push(BrowserTab {
            id,
            title,
            url: url.clone(),
            loading: false,
            error: None,
            webview: None,
        });
        self.active_id = id;
        self.address_input.update(cx, |state, cx| {
            state.set_value(&url, window, cx);
            state.focus(window, cx);
        });
    }

    fn switch_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if id == self.active_id || !self.tabs.iter().any(|t| t.id == id) {
            return;
        }
        self.hide_active_webview(cx);
        self.active_id = id;
        let Some(idx) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let url = self.tabs[idx].url.clone();
        let webview = self.tabs[idx].webview.clone();
        if let Some(wv) = webview {
            let _ = wv.update(cx, |wv, _| {
                let _ = wv.set_visible(true);
                let _ = wv.focus();
            });
        }
        self.address_input.update(cx, |state, cx| {
            state.set_value(&url, window, cx);
        });
    }

    fn close_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let closing_active = self.active_id == id;
        let removed = self.tabs.remove(idx);
        if let Some(wv) = removed.webview {
            let _ = wv.update(cx, |wv, _| {
                let _ = wv.set_visible(false);
            });
        }
        if self.tabs.is_empty() {
            let _ = window.remove_window();
            return;
        }
        if closing_active {
            let next_idx = idx.min(self.tabs.len() - 1);
            self.active_id = self.tabs[next_idx].id;
            let url = self.tabs[next_idx].url.clone();
            let webview = self.tabs[next_idx].webview.clone();
            if let Some(wv) = webview {
                let _ = wv.update(cx, |wv, _| {
                    let _ = wv.set_visible(true);
                    let _ = wv.focus();
                });
            }
            self.address_input.update(cx, |state, cx| {
                state.set_value(&url, window, cx);
            });
        }
    }

    fn submit_address(&mut self, raw: &str, cx: &mut Context<Self>) {
        let target = normalize_url(raw);
        if target.is_empty() {
            return;
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active_id) else {
            return;
        };
        tab.url = target.clone();
        tab.loading = true;
        tab.error = None;
        if tab.title.is_empty() || tab.title == crate::i18n::t("新标签页") {
            tab.title = display_title_for_url(&target);
        }
        if let Some(wv) = tab.webview.clone() {
            let _ = wv.update(cx, |wv, _| {
                wv.load_url(&target);
                let _ = wv.focus();
            });
        }
    }

    fn build_webview(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        id: u64,
        url: &str,
    ) -> Result<gpui_webview::WebView, String> {
        let data_dir = browser_data_dir();
        let _ = std::fs::create_dir_all(&data_dir);
        let tx_title = self.events_tx.clone();
        let tx_nav = self.events_tx.clone();
        let tx_load = self.events_tx.clone();
        let tx_new = self.events_tx.clone();
        let mut context = wry::WebContext::new(Some(data_dir));
        let mut builder = wry::WebViewBuilder::new_with_web_context(&mut context)
            .with_visible(true)
            .with_focused(false)
            .with_navigation_handler(move |url| {
                let _ = tx_nav.send(BrowserEvent::Navigating(id, url));
                true
            })
            .with_on_page_load_handler(move |event, url| {
                let finished = matches!(event, wry::PageLoadEvent::Finished);
                let _ = tx_load.send(BrowserEvent::Load(id, !finished, url));
            })
            .with_document_title_changed_handler(move |title| {
                let _ = tx_title.send(BrowserEvent::Title(id, title));
            })
            .with_new_window_req_handler(move |url, _features| {
                let _ = tx_new.send(BrowserEvent::NewTab(url));
                wry::NewWindowResponse::Deny
            });
        if url.is_empty() {
            builder = builder.with_html(START_PAGE_HTML);
        } else {
            builder = builder.with_url(url.to_string());
        }
        gpui_webview::WebView::build(builder, window, cx).map_err(|e| e.to_string())
    }

    fn ensure_active_webview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(idx) = self.tabs.iter().position(|t| t.id == self.active_id) else {
            return false;
        };
        if self.tabs[idx].webview.is_some() || self.tabs[idx].error.is_some() {
            return false;
        }
        let id = self.tabs[idx].id;
        let url = self.tabs[idx].url.clone();
        match self.build_webview(window, cx, id, &url) {
            Ok(webview) => {
                let entity = cx.new(|_| webview);
                self.tabs[idx].webview = Some(entity);
                true
            }
            Err(err) => {
                self.tabs[idx].error = Some(err);
                true
            }
        }
    }

    fn retry_webview(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active_id) {
            tab.error = None;
        }
        cx.notify();
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed = false;
        let mut address_to_set: Option<String> = None;
        let mut events = Vec::new();
        while let Ok(ev) = self.events_rx.try_recv() {
            events.push(ev);
        }
        for ev in events {
            match ev {
                BrowserEvent::Title(id, title) => {
                    let title = title.trim().to_string();
                    if title.is_empty() {
                        continue;
                    }
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
                        && tab.title != title
                    {
                        tab.title = title;
                        changed = true;
                    }
                }
                BrowserEvent::Navigating(id, url) => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
                        && tab.url != url
                    {
                        tab.url = url;
                        changed = true;
                    }
                }
                BrowserEvent::Load(id, started, url) => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                        if tab.loading != started {
                            tab.loading = started;
                            changed = true;
                        }
                        if !url.is_empty() && tab.url != url {
                            tab.url = url;
                            changed = true;
                        }
                        if !started && self.active_id == id {
                            address_to_set = Some(tab.url.clone());
                        }
                    }
                }
                BrowserEvent::NewTab(url) => {
                    self.add_tab(Some(url), window, cx);
                    changed = true;
                }
            }
        }
        if let Some(url) = address_to_set {
            self.address_input.update(cx, |state, cx| {
                state.set_value(&url, window, cx);
            });
        }
        if self.ensure_active_webview(window, cx) {
            changed = true;
        }
        if !self.initial_focus_done {
            self.initial_focus_done = true;
            self.address_input.update(cx, |state, cx| {
                state.focus(window, cx);
            });
        }
        if changed {
            cx.notify();
        }
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(wv) = self.active_webview() {
            let _ = wv.update(cx, |wv, _| {
                let _ = wv.back();
                let _ = wv.focus();
            });
        }
    }

    fn go_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(wv) = self.active_webview() {
            let _ = wv.update(cx, |wv, _| {
                let _ = wv.forward();
                let _ = wv.focus();
            });
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(wv) = self.active_webview() {
            let _ = wv.update(cx, |wv, _| {
                let _ = wv.raw().reload();
                let _ = wv.focus();
            });
        }
    }

    fn render_title_bar(window: &Window) -> Div {
        div()
            .h(px(38.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(px(13.))
            .bg(theme::card())
            .border_b_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(img(assets::brand_image()).w(px(19.)).h(px(19.)))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::ink())
                            .child("omall"),
                    ),
            )
            .child(div().w(px(1.)).h(px(13.)).mx(px(10.)).bg(theme::stroke()))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("浏览器")),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(caption_button(
                "browser-win-min",
                Icon::WinMin,
                WindowControlArea::Min,
                false,
            ))
            .child(if window.is_maximized() {
                caption_button(
                    "browser-win-restore",
                    Icon::WinMax,
                    WindowControlArea::Max,
                    false,
                )
                .into_any_element()
            } else {
                caption_button(
                    "browser-win-max",
                    Icon::WinMax,
                    WindowControlArea::Max,
                    false,
                )
                .into_any_element()
            })
            .child(caption_button(
                "browser-win-close",
                Icon::WinClose,
                WindowControlArea::Close,
                true,
            ))
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> Div {
        let mut tabs_row = div().flex_1().min_w_0().flex().items_center().gap(px(4.)).overflow_hidden();
        for tab in &self.tabs {
            let id = tab.id;
            let active = id == self.active_id;
            let title = if tab.title.trim().is_empty() {
                crate::i18n::t("新标签页").to_string()
            } else {
                tab.title.clone()
            };
            let tab_el = div()
                .id(SharedString::from(format!("browser-tab-{id}")))
                .h(px(26.))
                .min_w(px(86.))
                .max_w(px(180.))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(9.))
                .rounded(px(7.))
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(theme::card())
                        .border_1()
                        .border_color(theme::stroke())
                })
                .when(!active, |d| d.hover(|s| s.bg(theme::hover_strong())))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            theme::ink()
                        } else {
                            theme::ink2()
                        })
                        .child(title),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("browser-tab-close-{id}")))
                        .w(px(17.))
                        .h(px(17.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_size(px(13.))
                        .text_color(theme::ink2())
                        .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                        .child("×")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |view, _: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                view.close_tab(id, window, cx);
                                cx.notify();
                            }),
                        ),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |view, _: &MouseDownEvent, window, cx| {
                        view.switch_tab(id, window, cx);
                        cx.notify();
                    }),
                );
            tabs_row = tabs_row.child(tab_el);
        }
        tabs_row = tabs_row.child(
            div()
                .id("browser-new-tab")
                .w(px(26.))
                .h(px(26.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .cursor_pointer()
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(Icon::Plus, 13., theme::ink2()))
                .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                    view.add_tab(None, window, cx);
                    cx.notify();
                })),
        );
        div()
            .h(px(34.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(6.))
            .bg(theme::panel_bg())
            .border_b_1()
            .border_color(theme::stroke())
            .child(tabs_row)
    }

    fn render_nav(&self, cx: &mut Context<Self>) -> Div {
        let btn = |id: &'static str,
                   icon: Icon,
                   cx: &mut Context<Self>,
                   action: fn(&mut BrowserView, &mut Context<BrowserView>)| {
            div()
                .id(id)
                .w(px(28.))
                .h(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .cursor_pointer()
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(icon, 14., theme::ink2()))
                .on_click(cx.listener(move |view, _: &ClickEvent, _window, cx| {
                    action(view, cx);
                    cx.notify();
                }))
        };
        div()
            .h(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .bg(theme::window_bg())
            .border_b_1()
            .border_color(theme::stroke())
            .child(btn("browser-back", Icon::Prev, cx, |view, cx| view.go_back(cx)))
            .child(btn("browser-forward", Icon::Next, cx, |view, cx| view.go_forward(
                cx,
            )))
            .child(btn("browser-reload", Icon::Refresh, cx, |view, cx| {
                view.reload(cx)
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme::stroke())
                    .bg(theme::panel_bg())
                    .child(
                        Input::new(&self.address_input)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .text_size(px(12.)),
                    ),
            )
            .child(
                div()
                    .id("browser-go")
                    .w(px(28.))
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(Icon::ArrowRight, 14., theme::accent()))
                    .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                        let value = view.address_input.read(cx).value().to_string();
                        view.submit_address(&value, cx);
                        cx.notify();
                    })),
            )
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().flex_1().min_h_0().into_any_element();
        };
        if let Some(webview) = &tab.webview {
            return div()
                .flex_1()
                .min_h_0()
                .relative()
                .bg(theme::window_bg())
                .child(webview.clone())
                .into_any_element();
        }
        let err = tab.error.clone();
        let mut placeholder = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .px(px(24.))
            .bg(theme::window_bg())
            .text_color(theme::ink2())
            .child(
                div()
                    .text_size(px(12.5))
                    .child(crate::i18n::t(if err.is_some() {
                        "浏览器初始化失败"
                    } else {
                        "正在启动浏览器…"
                    })),
            );
        if let Some(err) = err {
            placeholder = placeholder
                .child(
                    div()
                        .max_w(px(560.))
                        .text_center()
                        .text_size(px(11.))
                        .text_color(theme::danger())
                        .child(err),
                )
                .child(
                    div()
                        .id("browser-retry")
                        .h(px(28.))
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .bg(theme::accent().opacity(0.14))
                        .text_size(px(11.5))
                        .text_color(theme::accent())
                        .hover(|s| s.bg(theme::accent().opacity(0.22)))
                        .child(crate::i18n::t("重试"))
                        .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                            view.retry_webview(cx);
                        })),
                );
        }
        placeholder.into_any_element()
    }
}

impl Render for BrowserView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .font_family(theme::ui_font_family())
            .text_size(px(theme::ui_font_size()))
            .text_color(theme::ink())
            .child(Self::render_title_bar(window))
            .child(self.render_tabs(cx))
            .child(self.render_nav(cx))
            .child(self.render_content(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_url;

    #[test]
    fn normalizes_urls_and_search_queries() {
        assert_eq!(normalize_url("https://example.com/a"), "https://example.com/a");
        assert_eq!(normalize_url("example.com"), "https://example.com");
        assert_eq!(normalize_url("localhost:8080"), "http://localhost:8080");
        assert_eq!(
            normalize_url("rust webview2"),
            "https://www.bing.com/search?q=rust+webview2"
        );
        assert_eq!(normalize_url("   "), "");
    }
}
