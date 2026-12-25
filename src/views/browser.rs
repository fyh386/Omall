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
use serde::{Deserialize, Serialize};

const SEARCH_PREFIX: &str = "https://www.bing.com/search?q=";
const HISTORY_LIMIT: usize = 200;
const START_PAGE_HTML: &str = r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>新标签页</title>
<style>
html,body{height:100%;margin:0;font-family:"Microsoft YaHei UI","Segoe UI",sans-serif;background:#f6f7f9;color:#1f2328}
html{scrollbar-width:none;-ms-overflow-style:none}
::-webkit-scrollbar{width:0;height:0;display:none}
body{display:flex;align-items:center;justify-content:center}
.box{text-align:center;padding:32px}
h1{font-size:28px;margin:0 0 10px;font-weight:600}
p{margin:0;color:#6b7280;font-size:14px}
</style></head><body><div class="box"><h1>omall 浏览器</h1><p>在上方地址栏输入网址或搜索内容后按 Enter</p></div></body></html>"#;

/// 默认隐藏网页滚动条（仍可正常滚动/滚轮/触控板操作）。
const HIDDEN_SCROLLBAR_JS: &str = r#"(function(){
  var css = 'html,body{scrollbar-width:none!important;-ms-overflow-style:none!important}::-webkit-scrollbar{width:0!important;height:0!important;display:none!important}';
  function apply(){
    try {
      if (document.getElementById('__omall_hide_scrollbar')) return;
      var style = document.createElement('style');
      style.id = '__omall_hide_scrollbar';
      style.textContent = css;
      (document.head || document.documentElement).appendChild(style);
    } catch (e) {}
  }
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', apply, { once: true });
  } else {
    apply();
  }
})();"#;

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

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct BrowserEntry {
    url: String,
    title: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct BrowserStore {
    #[serde(default)]
    favorites: Vec<BrowserEntry>,
    #[serde(default)]
    history: Vec<BrowserEntry>,
    #[serde(default)]
    homepage: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BrowserPanel {
    Favorites,
    History,
    Home,
}

pub struct BrowserView {
    tabs: Vec<BrowserTab>,
    active_id: u64,
    next_id: u64,
    address_input: Entity<InputState>,
    events_tx: mpsc::Sender<BrowserEvent>,
    events_rx: mpsc::Receiver<BrowserEvent>,
    favorites: Vec<BrowserEntry>,
    history: Vec<BrowserEntry>,
    homepage: String,
    panel: Option<BrowserPanel>,
    panel_tab: BrowserPanel,
    pending_address: Option<String>,
    initial_focus_done: bool,
    _address_sub: Subscription,
    _task: Task<()>,
}

fn browser_data_dir() -> PathBuf {
    Prefs::dir().join("browser")
}

fn store_path() -> PathBuf {
    browser_data_dir().join("store.json")
}

fn load_store() -> BrowserStore {
    std::fs::read_to_string(store_path())
        .ok()
        .and_then(|text| serde_json::from_str::<BrowserStore>(&text).ok())
        .unwrap_or_default()
}

fn save_store(store: &BrowserStore) {
    let dir = browser_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(text) = serde_json::to_string_pretty(store) {
        let _ = std::fs::write(store_path(), text);
    }
}

fn is_history_url(url: &str) -> bool {
    let u = url.trim();
    u.starts_with("http://") || u.starts_with("https://") || u.starts_with("file://")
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

/// 判断用户输入是否为网址（而非普通搜索词或文件路径），返回规范化 URL。
pub(crate) fn detect_url(input: &str) -> Option<String> {
    let s = input.trim();
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("file://") {
        return Some(s.to_string());
    }
    if s.contains('\\') || s.starts_with('/') || s.starts_with('.') {
        return None;
    }
    if lower.starts_with("www.") {
        return Some(format!("https://{s}"));
    }
    if lower.starts_with("localhost")
        || lower.starts_with("127.")
        || lower.starts_with("192.168.")
        || lower.starts_with("10.")
        || lower.starts_with("172.")
    {
        return Some(normalize_url(s));
    }
    let authority = s.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = authority.split(':').next().unwrap_or(authority);
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() < 2 || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let is_ip = parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok());
    if is_ip {
        return Some(format!("http://{s}"));
    }
    const COMMON_TLDS: &[&str] = &[
        "com", "cn", "net", "org", "io", "dev", "app", "ai", "co", "gov", "edu", "me", "tv", "cc",
        "xyz", "top", "info", "site", "online", "tech", "store", "shop", "cloud", "pro", "uk", "jp",
        "de", "fr", "ru", "hk", "tw", "mo", "sg", "us", "ca", "au", "in", "biz", "vip", "club", "live",
        "fun", "run", "so", "to", "gg", "fm", "it", "es", "nl", "se", "no", "pl", "ch", "at", "be", "dk",
        "fi", "kr", "my", "th", "vn", "ph", "id", "nz", "br", "mx", "ar", "tr", "il", "ir", "sa", "ae",
        "eg", "za",
    ];
    let tld = parts.last()?.to_ascii_lowercase();
    if COMMON_TLDS.contains(&tld.as_str()) {
        Some(format!("https://{s}"))
    } else {
        None
    }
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
    pub fn new(window: &mut Window, cx: &mut Context<Self>, initial_url: Option<String>) -> Self {
        window.on_next_frame(|window, _| crate::window_frame::install(window));
        let (events_tx, events_rx) = mpsc::channel();
        let address_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("输入网址或搜索内容"))
        });
        let store = load_store();
        let initial_url = initial_url
            .map(|u| normalize_url(&u))
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| normalize_url(&store.homepage));
        if !initial_url.is_empty() {
            address_input.update(cx, |state, cx| {
                state.set_value(&initial_url, window, cx);
            });
        }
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
        let initial_title = display_title_for_url(&initial_url);
        let view = Self {
            tabs: vec![BrowserTab {
                id: 1,
                title: initial_title,
                url: initial_url,
                loading: false,
                error: None,
                webview: None,
            }],
            active_id: 1,
            next_id: 2,
            address_input,
            events_tx,
            events_rx,
            favorites: store.favorites,
            history: store.history,
            homepage: normalize_url(&store.homepage),
            panel: None,
            panel_tab: BrowserPanel::Favorites,
            pending_address: None,
            initial_focus_done: false,
            _address_sub: address_sub,
            _task: task,
        };
        view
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

    fn show_active_webview(&self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            self.set_webview_visible(tab, true, cx);
            if let Some(wv) = &tab.webview {
                let _ = wv.update(cx, |wv, _| {
                    let _ = wv.focus();
                });
            }
        }
    }

    fn set_panel(&mut self, panel: Option<BrowserPanel>, cx: &mut Context<Self>) {
        match panel {
            Some(p) => {
                self.hide_active_webview(cx);
                self.panel_tab = p;
                self.panel = Some(p);
            }
            None => {
                self.panel = None;
                self.show_active_webview(cx);
            }
        }
        cx.notify();
    }

    fn save_state(&self) {
        save_store(&BrowserStore {
            favorites: self.favorites.clone(),
            history: self.history.clone(),
            homepage: self.homepage.clone(),
        });
    }

    fn set_homepage_current(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(url) = self.active_tab().map(|t| t.url.trim().to_string()) else {
            return false;
        };
        if !is_history_url(&url) {
            return false;
        }
        self.homepage = normalize_url(&url);
        self.save_state();
        cx.notify();
        true
    }

    fn clear_homepage(&mut self, cx: &mut Context<Self>) {
        if self.homepage.is_empty() {
            return;
        }
        self.homepage.clear();
        self.save_state();
        cx.notify();
    }

    fn open_start_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active_id) {
            tab.url.clear();
            tab.title = crate::i18n::t("新标签页").to_string();
            tab.loading = false;
            tab.error = None;
            if let Some(wv) = &tab.webview {
                let _ = wv.update(cx, |wv, _| {
                    let _ = wv.set_visible(true);
                    let _ = wv.raw().load_html(START_PAGE_HTML);
                    let _ = wv.focus();
                });
            }
        }
        self.address_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
        });
        cx.notify();
    }

    fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let home = self.homepage.clone();
        if home.is_empty() {
            self.open_start_page(window, cx);
        } else {
            self.navigate_active_to(home, cx);
        }
    }

    fn is_favorite(&self, url: &str) -> bool {
        !url.trim().is_empty() && self.favorites.iter().any(|e| e.url == url)
    }

    fn toggle_favorite(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let url = tab.url.trim().to_string();
        if !is_history_url(&url) {
            return;
        }
        if let Some(pos) = self.favorites.iter().position(|e| e.url == url) {
            self.favorites.remove(pos);
        } else {
            let title = if tab.title.trim().is_empty() {
                display_title_for_url(&url)
            } else {
                tab.title.clone()
            };
            self.favorites.insert(0, BrowserEntry { url, title });
        }
        self.save_state();
        cx.notify();
    }

    fn record_history(&mut self, url: &str, title: &str) {
        let url = url.trim();
        if !is_history_url(url) {
            return;
        }
        if let Some(pos) = self.history.iter().position(|e| e.url == url) {
            self.history.remove(pos);
        }
        let title = if title.trim().is_empty() {
            display_title_for_url(url)
        } else {
            title.trim().to_string()
        };
        self.history.insert(0, BrowserEntry {
            url: url.to_string(),
            title,
        });
        self.history.truncate(HISTORY_LIMIT);
        self.save_state();
    }

    fn navigate_active_to(&mut self, url: String, cx: &mut Context<Self>) {
        let target = normalize_url(&url);
        if target.is_empty() {
            return;
        }
        self.panel = None;
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active_id) {
            tab.url = target.clone();
            tab.loading = true;
            tab.error = None;
            if tab.title.is_empty() || tab.title == crate::i18n::t("新标签页") {
                tab.title = display_title_for_url(&target);
            }
            if let Some(wv) = &tab.webview {
                let _ = wv.update(cx, |wv, _| {
                    let _ = wv.set_visible(true);
                    wv.load_url(&target);
                    let _ = wv.focus();
                });
            }
        }
        self.pending_address = Some(target);
        cx.notify();
    }

    fn delete_entry(&mut self, panel: BrowserPanel, url: &str, cx: &mut Context<Self>) {
        match panel {
            BrowserPanel::Favorites => self.favorites.retain(|e| e.url != url),
            BrowserPanel::History => self.history.retain(|e| e.url != url),
            BrowserPanel::Home => {}
        }
        self.save_state();
        cx.notify();
    }

    fn clear_history(&mut self, cx: &mut Context<Self>) {
        self.history.clear();
        self.save_state();
        cx.notify();
    }

    fn add_tab(&mut self, url: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.panel = None;
        self.hide_active_webview(cx);
        let id = self.next_id;
        self.next_id += 1;
        let url = match url {
            Some(u) => normalize_url(&u),
            None => self.homepage.clone(),
        };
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
        self.panel = None;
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
        let panel_was_open = self.panel.take().is_some();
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
        } else if panel_was_open {
            self.show_active_webview(cx);
        }
    }

    /// 外部入口（文件管理地址栏/搜索栏输入网址）直接访问：已有空白标签则复用，否则新开标签。
    pub fn open_url_from_external(&mut self, raw: &str, cx: &mut Context<Self>) {
        let target = normalize_url(raw);
        if target.is_empty() {
            return;
        }
        self.panel = None;
        let active_empty = self
            .tabs
            .iter()
            .find(|t| t.id == self.active_id)
            .is_some_and(|t| t.url.trim().is_empty());
        if active_empty {
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active_id) {
                tab.url = target.clone();
                tab.title = display_title_for_url(&target);
                tab.loading = true;
                tab.error = None;
                if let Some(wv) = &tab.webview {
                    let _ = wv.update(cx, |wv, _| {
                        let _ = wv.set_visible(true);
                        wv.load_url(&target);
                        let _ = wv.focus();
                    });
                }
            }
            self.pending_address = Some(target);
            cx.notify();
            return;
        }
        self.hide_active_webview(cx);
        let id = self.next_id;
        self.next_id += 1;
        let title = display_title_for_url(&target);
        self.tabs.push(BrowserTab {
            id,
            title,
            url: target.clone(),
            loading: false,
            error: None,
            webview: None,
        });
        self.active_id = id;
        self.pending_address = Some(target);
        cx.notify();
    }

    fn submit_address(&mut self, raw: &str, cx: &mut Context<Self>) {
        let target = normalize_url(raw);
        if target.is_empty() {
            return;
        }
        self.panel = None;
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
                let _ = wv.set_visible(true);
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
            .with_initialization_script(HIDDEN_SCROLLBAR_JS)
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
        let mut history_to_add: Vec<(String, String)> = Vec::new();
        let mut favorite_titles: Vec<(String, String)> = Vec::new();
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
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                        if tab.title != title {
                            tab.title = title.clone();
                            changed = true;
                        }
                        if !tab.url.is_empty() {
                            favorite_titles.push((tab.url.clone(), title));
                        }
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
                            tab.url = url.clone();
                            changed = true;
                        }
                        if !started {
                            if self.active_id == id {
                                address_to_set = Some(tab.url.clone());
                            }
                            if !url.is_empty() {
                                history_to_add.push((url, tab.title.clone()));
                            }
                        }
                    }
                }
                BrowserEvent::NewTab(url) => {
                    self.add_tab(Some(url), window, cx);
                    changed = true;
                }
            }
        }
        if let Some(url) = self.pending_address.take() {
            address_to_set = Some(url);
        }
        if let Some(url) = address_to_set {
            self.address_input.update(cx, |state, cx| {
                state.set_value(&url, window, cx);
            });
        }
        let mut store_changed = false;
        for (url, title) in favorite_titles {
            if let Some(entry) = self.favorites.iter_mut().find(|e| e.url == url)
                && !title.is_empty()
                && entry.title != title
            {
                entry.title = title;
                store_changed = true;
            }
        }
        for (url, title) in history_to_add {
            if is_history_url(&url)
                && !self
                    .history
                    .first()
                    .is_some_and(|e| e.url == url && e.title == title)
            {
                self.record_history(&url, &title);
                changed = true;
            }
        }
        if store_changed {
            self.save_state();
            changed = true;
        }
        if self.panel.is_none() && self.ensure_active_webview(window, cx) {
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

    fn render_tabs(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let mut tabs_row = div()
            .flex_shrink_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .overflow_hidden();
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
                .rounded(px(8.))
                .cursor_pointer()
                .bg(theme::hover_strong())
                .hover(|s| s.bg(theme::press()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(12.))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(theme::ink())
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
                        .text_size(px(13.5))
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
        let new_tab = div()
            .id("browser-new-tab")
            .w(px(26.))
            .h(px(26.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(theme::hover_strong()))
            .child(assets::icon(Icon::Plus, 13., theme::ink2()))
            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                view.add_tab(None, window, cx);
                cx.notify();
            }));
        div()
            .h(px(38.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .pl(px(6.))
            .bg(theme::panel_bg())
            .border_b_1()
            .border_color(theme::stroke())
            .child(tabs_row)
            .child(new_tab)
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
                .rounded(px(8.))
                .cursor_pointer()
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(icon, 14., theme::ink2()))
                .on_click(cx.listener(move |view, _: &ClickEvent, _window, cx| {
                    action(view, cx);
                    cx.notify();
                }))
        };
        let current_url = self.active_tab().map(|t| t.url.clone()).unwrap_or_default();
        let starred = self.is_favorite(&current_url);
        let panel_open = self.panel.is_some();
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
                    .id("browser-home")
                    .w(px(28.))
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(
                        Icon::Home,
                        14.,
                        if self.homepage.is_empty() {
                            theme::ink2()
                        } else {
                            theme::accent()
                        },
                    ))
                    .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                        view.go_home(window, cx);
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .pl(px(9.))
                    .pr(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme::stroke())
                    .bg(theme::panel_bg())
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.address_input)
                                .appearance(false)
                                .bordered(false)
                                .w_full()
                                .text_size(px(12.5)),
                        ),
                    )
                    .child(
                        div()
                            .id("browser-star")
                            .w(px(24.))
                            .h(px(24.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::hover_strong()))
                            .child(assets::icon(
                                if starred { Icon::StarFilled } else { Icon::Star },
                                14.,
                                if starred {
                                    theme::accent()
                                } else {
                                    theme::ink2()
                                },
                            ))
                            .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                                view.toggle_favorite(cx);
                            })),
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
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(Icon::ArrowRight, 14., theme::accent()))
                    .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                        let value = view.address_input.read(cx).value().to_string();
                        view.submit_address(&value, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("browser-settings")
                    .w(px(28.))
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(panel_open, |d| d.bg(theme::hover_strong()))
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(
                        Icon::Settings,
                        14.,
                        if panel_open {
                            theme::accent()
                        } else {
                            theme::ink2()
                        },
                    ))
                    .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                        let next = if view.panel.is_some() {
                            None
                        } else {
                            Some(BrowserPanel::Favorites)
                        };
                        view.set_panel(next, cx);
                    })),
            )
    }

    fn render_panel(&self, panel: BrowserPanel, cx: &mut Context<Self>) -> AnyElement {
        let entries: Vec<BrowserEntry> = match panel {
            BrowserPanel::Favorites => self.favorites.clone(),
            BrowserPanel::History => self.history.clone(),
            BrowserPanel::Home => Vec::new(),
        };
        let panel_tab = self.panel_tab;
        let tab_btn = |kind: BrowserPanel,
                       label: String,
                       active: bool,
                       cx: &mut Context<Self>| {
            div()
                .id(SharedString::from(match kind {
                    BrowserPanel::Favorites => "browser-panel-favorites",
                    BrowserPanel::History => "browser-panel-history",
                    BrowserPanel::Home => "browser-panel-home",
                }))
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(if active { theme::accent() } else { theme::ink2() })
                .when(active, |d| d.bg(theme::accent().opacity(0.12)))
                .hover(|s| s.bg(theme::hover_strong()))
                .child(label)
                .on_click(cx.listener(move |view, _: &ClickEvent, _window, cx| {
                    view.set_panel(Some(kind), cx);
                }))
        };
        let mut header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::ink())
                    .child(crate::i18n::t("浏览器")),
            )
            .child(
                tab_btn(
                    BrowserPanel::Favorites,
                    format!("{} ({})", crate::i18n::t("收藏"), self.favorites.len()),
                    panel_tab == BrowserPanel::Favorites,
                    cx,
                ),
            )
            .child(tab_btn(
                BrowserPanel::History,
                format!("{} ({})", crate::i18n::t("历史记录"), self.history.len()),
                panel_tab == BrowserPanel::History,
                cx,
            ))
            .child(tab_btn(
                BrowserPanel::Home,
                crate::i18n::t("主页").to_string(),
                panel_tab == BrowserPanel::Home,
                cx,
            ))
            .child(div().flex_1());
        if panel_tab == BrowserPanel::History && !self.history.is_empty() {
            header = header.child(
                div()
                    .id("browser-panel-clear-history")
                    .h(px(26.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(theme::ink2())
                    .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                    .child(crate::i18n::t("清空历史"))
                    .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                        view.clear_history(cx);
                    })),
            );
        }
        header = header.child(
            div()
                .id("browser-panel-close")
                .w(px(26.))
                .h(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(px(14.))
                .text_color(theme::ink2())
                .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                .child("×")
                .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                    view.set_panel(None, cx);
                })),
        );
        let mut list = div()
            .id("browser-panel-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.))
            .pb(px(4.));
        if panel == BrowserPanel::Home {
            let home = self.homepage.clone();
            let current = self.active_tab().map(|t| t.url.clone()).unwrap_or_default();
            let can_set = is_history_url(&current);
            let mut body = div().flex().flex_col().gap(px(12.)).pt(px(4.)).child(
                div()
                    .text_size(px(12.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("打开新标签页时自动进入主页；未设置时打开默认起始页")),
            );
            if home.is_empty() {
                body = body.child(
                    div()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(theme::stroke())
                        .bg(theme::card())
                        .px(px(12.))
                        .py(px(12.))
                        .text_size(px(12.5))
                        .text_color(theme::ink2())
                        .child(crate::i18n::t("尚未设置主页")),
                );
            } else {
                let home_for_open = home.clone();
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(theme::stroke())
                        .bg(theme::card())
                        .px(px(12.))
                        .py(px(9.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme::ink())
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(display_title_for_url(&home)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(theme::ink2())
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(home.clone()),
                                ),
                        )
                        .child(
                            div()
                                .id("browser-home-open")
                                .h(px(26.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .bg(theme::accent().opacity(0.12))
                                .text_size(px(12.))
                                .text_color(theme::accent())
                                .hover(|s| s.bg(theme::accent().opacity(0.2)))
                                .child(crate::i18n::t("打开主页"))
                                .on_click(cx.listener(move |view, _: &ClickEvent, _window, cx| {
                                    view.navigate_active_to(home_for_open.clone(), cx);
                                })),
                        ),
                );
            }
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("browser-home-set")
                            .h(px(28.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .bg(theme::success())
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::hex(0xffffff))
                            .when(can_set, |d| {
                                d.hover(|s| s.bg(theme::success_press()))
                            })
                            .when(!can_set, |d| d.opacity(0.45))
                            .child(crate::i18n::t("设当前页为主页"))
                            .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                                view.set_homepage_current(cx);
                            })),
                    )
                    .when(!home.is_empty(), |d| {
                        d.child(
                            div()
                                .id("browser-home-clear")
                                .h(px(28.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(theme::stroke())
                                .cursor_pointer()
                                .bg(theme::panel_bg())
                                .text_size(px(12.))
                                .text_color(theme::ink())
                                .hover(|s| s.bg(theme::card()))
                                .child(crate::i18n::t("清除主页"))
                                .on_click(cx.listener(|view, _: &ClickEvent, _window, cx| {
                                    view.clear_homepage(cx);
                                })),
                        )
                    }),
            );
            list = list.child(body);
        } else if entries.is_empty() {
            list = list.child(
                div()
                    .flex_1()
                    .min_h(px(180.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.5))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t(match panel {
                        BrowserPanel::Favorites => "暂无收藏",
                        BrowserPanel::History => "暂无历史记录",
                        BrowserPanel::Home => "尚未设置主页",
                    })),
            );
        }
        for (idx, entry) in entries.into_iter().enumerate() {
            let url = entry.url.clone();
            let delete_url = url.clone();
            let title = if entry.title.trim().is_empty() {
                display_title_for_url(&entry.url)
            } else {
                entry.title.clone()
            };
            list = list.child(
                div()
                    .w_full()
                    .min_h(px(40.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(4.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme::stroke())
                    .bg(theme::panel_bg())
                    .hover(|s| s.bg(theme::card()))
                    .child(
                        div()
                            .id(SharedString::from(format!("browser-entry-{panel:?}-{idx}")))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .cursor_pointer()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(theme::ink())
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(theme::ink2())
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(url.clone()),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |view, _: &MouseDownEvent, _window, cx| {
                                    view.navigate_active_to(url.clone(), cx);
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("browser-entry-del-{panel:?}-{idx}")))
                            .w(px(26.))
                            .h(px(26.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::hover_strong()))
                            .child(assets::icon(Icon::Trash, 13., theme::ink2()))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |view, _: &MouseDownEvent, _window, cx| {
                                    cx.stop_propagation();
                                    view.delete_entry(panel, &delete_url, cx);
                                }),
                            ),
                    ),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .px(px(22.))
            .py(px(16.))
            .bg(theme::window_bg())
            .child(
                div()
                    .w_full()
                    .max_w(px(920.))
                    .mx_auto()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(12.))
                    .rounded(px(12.))
                    .bg(theme::panel_bg())
                    .border_1()
                    .border_color(theme::stroke())
                    .child(header)
                    .child(list),
            )
            .into_any_element()
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(panel) = self.panel {
            return self.render_panel(panel, cx);
        }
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
                    .text_size(px(13.))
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
                        .text_size(px(12.))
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
                        .rounded(px(8.))
                        .cursor_pointer()
                        .bg(theme::accent().opacity(0.14))
                        .text_size(px(12.))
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
            .child(self.render_tabs(window, cx))
            .child(self.render_nav(cx))
            .child(self.render_content(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{BrowserStore, HIDDEN_SCROLLBAR_JS, detect_url, normalize_url};

    #[test]
    fn detects_urls_without_treating_files_or_queries_as_urls() {
        assert_eq!(
            detect_url("https://example.com/a"),
            Some("https://example.com/a".into())
        );
        assert_eq!(
            detect_url("www.baidu.com"),
            Some("https://www.baidu.com".into())
        );
        assert_eq!(
            detect_url("github.com/fyh386/Omall"),
            Some("https://github.com/fyh386/Omall".into())
        );
        assert_eq!(
            detect_url("localhost:8080"),
            Some("http://localhost:8080".into())
        );
        assert_eq!(detect_url("report.pdf"), None);
        assert_eq!(detect_url("readme.md"), None);
        assert_eq!(detect_url("rust webview2"), None);
        assert_eq!(detect_url("C:\\Windows\\notepad.exe"), None);
    }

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

    #[test]
    fn browser_store_keeps_homepage_and_old_store_stays_compatible() {
        let old: BrowserStore =
            serde_json::from_str(r#"{"favorites":[],"history":[]}"#).unwrap();
        assert!(old.homepage.is_empty());
        let saved = BrowserStore {
            favorites: Vec::new(),
            history: Vec::new(),
            homepage: "https://example.com/".into(),
        };
        let text = serde_json::to_string(&saved).unwrap();
        let restored: BrowserStore = serde_json::from_str(&text).unwrap();
        assert_eq!(restored.homepage, "https://example.com/");
        assert!(HIDDEN_SCROLLBAR_JS.contains("::-webkit-scrollbar"));
    }
}
