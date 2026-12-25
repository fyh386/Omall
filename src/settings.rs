//! 设置窗口：文件关联 / 主题 / 功能插件市场 / 关于。

use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app;
use crate::assets::{self, Icon};
use crate::assoc;
use crate::manifest;
use crate::prefs::{CloseAction, DockSide, ImageWheelMode, PanelId, PanelMode, Prefs, ThemePref};
use crate::theme;

mod about;
mod ai;
mod appearance_page;
mod associations;
mod general_page;
mod language_page;
mod layout;
mod market;
mod shortcut_page;
mod style_page;
mod theme_page;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
    Layout,
    Associations,
    Ai,
    Language,
    Shortcuts,
    Market,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ShortcutCaptureTarget {
    Screenshot,
    Recording,
}

impl ShortcutCaptureTarget {
    fn key(self) -> &'static str {
        match self {
            ShortcutCaptureTarget::Screenshot => "screenshot",
            ShortcutCaptureTarget::Recording => "recording",
        }
    }
}

#[derive(Clone)]
pub(super) enum UpdateUiState {
    Idle,
    Checking,
    Latest(crate::update::UpdateInfo),
    Available(crate::update::UpdateInfo),
    Error(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StyleFontTarget {
    Global,
    Text,
}

pub struct AiInputs {
    pub base: Entity<InputState>,
    pub model: Entity<InputState>,
    pub key: Entity<InputState>,
}

pub struct SettingsView {
    pub tab: SettingsTab,
    pub prefs: Prefs,
    pub message: Option<String>,
    pub(super) log_view_open: bool,
    assoc_inputs: Vec<(&'static str, Entity<InputState>)>,
    ai_inputs: AiInputs,
    download_proxy: Entity<InputState>,
    download_headers: Entity<TextareaState>,
    download_trackers: Entity<TextareaState>,
    download_connections: Entity<InputState>,
    download_bt_port: Entity<InputState>,
    download_peer_limit: Entity<InputState>,
    download_max_concurrent: Entity<InputState>,
    pub(super) feature_detail: Option<PanelId>,
    pub(super) style_editor: Entity<TextareaState>,
    pub(super) theme_editor: Entity<TextareaState>,
    taskbar_font: Entity<InputState>,
    taskbar_cpu_color: Entity<InputState>,
    taskbar_memory_color: Entity<InputState>,
    taskbar_network_color: Entity<InputState>,
    pub(super) style_font_size: Entity<InputState>,
    pub(super) style_font_family: Entity<InputState>,
    pub(super) style_text_font_size: Entity<InputState>,
    pub(super) style_text_font_family: Entity<InputState>,
    pub(super) style_text_line_height: Entity<InputState>,
    pub(super) style_text_letter_spacing: Entity<InputState>,
    pub(super) style_font_picker: Option<(StyleFontTarget, Vec<String>)>,
    pub(super) search_input: Entity<InputState>,
    pub(super) search_text: String,
    _search_sub: Subscription,
    pub(super) font_search: Entity<InputState>,
    pub(super) font_search_text: String,
    _font_search_sub: Subscription,
    pub(super) accent_input: Entity<InputState>,
    pub(super) media_mpv_path: Entity<InputState>,
    pub(super) shortcut_capture: Option<ShortcutCaptureTarget>,
    pub(super) shortcut_focus: FocusHandle,
    pub(super) shortcut_save_dir: Entity<InputState>,
    pub(super) update_state: UpdateUiState,
    pub(super) ai_testing: bool,
    pub(super) ai_test_result: Option<Result<String, String>>,
    pub(super) monitor_view_open: bool,
    pub(super) monitor_samples: Vec<crate::self_monitor::Sample>,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, tab: SettingsTab) -> Self {
        window.on_next_frame(|window, _| crate::window_frame::install(window));
        let prefs = cx.global::<Prefs>().clone();
        let assoc_inputs = assoc::FEATURES
            .iter()
            .map(|f| {
                let state = cx.new(|cx| {
                    InputState::new(window, cx).placeholder(crate::i18n::t("输入扩展名，如 rar"))
                });
                (f.key, state)
            })
            .collect();
        let ai_prefs = prefs.ai.clone();
        let ai_base =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://api.openai.com/v1"));
        ai_base.update(cx, |state, cx| {
            state.set_value(&ai_prefs.base_url, window, cx);
        });
        let ai_model = cx.new(|cx| InputState::new(window, cx).placeholder("gpt-4o-mini"));
        ai_model.update(cx, |state, cx| {
            state.set_value(&ai_prefs.model, window, cx);
        });
        let ai_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(crate::i18n::t("sk-...（留空表示不需要 Key）"))
        });
        let key = crate::ai::load_api_key();
        ai_key.update(cx, |state, cx| {
            state.set_value(&key, window, cx);
        });
        let dl_proxy = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(crate::i18n::t("http://127.0.0.1:7890（留空使用系统代理）"))
        });
        let proxy_text = prefs.download_proxy.clone().unwrap_or_default();
        dl_proxy.update(cx, |state, cx| {
            state.set_value(&proxy_text, window, cx);
        });
        let dl_headers = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(crate::i18n::t(
                    "每行一个，如 Cookie: a=b\nReferer: https://example.com",
                ))
        });
        let headers_text = prefs.download_headers.join(
            "
",
        );
        dl_headers.update(cx, |state, cx| {
            state.set_value(&headers_text, window, cx);
        });
        let dl_trackers = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(crate::i18n::t(
                    "每行一个，如 udp://tracker.example.com:80/announce",
                ))
        });
        let trackers_text = prefs.download_trackers.join("\n");
        dl_trackers.update(cx, |state, cx| {
            state.set_value(&trackers_text, window, cx);
        });
        let dl_connections = cx.new(|cx| InputState::new(window, cx).placeholder("1-32"));
        dl_connections.update(cx, |state, cx| {
            state.set_value(prefs.download_connections.to_string(), window, cx);
        });
        let dl_bt_port = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("留空或 0 为随机端口"))
        });
        let bt_port_text = prefs
            .download_bt_port
            .map(|v| v.to_string())
            .unwrap_or_default();
        dl_bt_port.update(cx, |state, cx| {
            state.set_value(&bt_port_text, window, cx);
        });
        let dl_peer_limit =
            cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("留空使用默认")));
        let peer_limit_text = prefs
            .download_bt_peer_limit
            .map(|v| v.to_string())
            .unwrap_or_default();
        dl_peer_limit.update(cx, |state, cx| {
            state.set_value(&peer_limit_text, window, cx);
        });
        let dl_max_concurrent = cx.new(|cx| InputState::new(window, cx).placeholder("0"));
        dl_max_concurrent.update(cx, |state, cx| {
            state.set_value(prefs.download_max_concurrent.to_string(), window, cx);
        });
        let style_editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder("{ \"accent\": \"#ff8800\" }")
        });
        let theme_editor = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 10)
                .placeholder("{ \"accent\": \"#7aa2f7\", \"window_bg\": \"#16161e\" }")
        });
        let theme_override_text = if prefs.theme_override.is_empty() {
            String::new()
        } else {
            serde_json::to_string_pretty(&prefs.theme_override).unwrap_or_default()
        };
        theme_editor.update(cx, |state, cx| {
            state.set_value(&theme_override_text, window, cx);
        });
        let taskbar_font =
            cx.new(|cx| InputState::new(window, cx).placeholder("Microsoft YaHei UI"));
        let tb_prefs = prefs.taskbar_monitor.clone();
        taskbar_font.update(cx, |state, cx| {
            state.set_value(&tb_prefs.font_family, window, cx);
        });
        let taskbar_cpu_color = cx.new(|cx| InputState::new(window, cx).placeholder("#6EC8FF"));
        taskbar_cpu_color.update(cx, |state, cx| {
            state.set_value(&tb_prefs.cpu_color, window, cx);
        });
        let taskbar_memory_color = cx.new(|cx| InputState::new(window, cx).placeholder("#BCAAFF"));
        taskbar_memory_color.update(cx, |state, cx| {
            state.set_value(&tb_prefs.memory_color, window, cx);
        });
        let taskbar_network_color = cx.new(|cx| InputState::new(window, cx).placeholder("#7FE0C0"));
        taskbar_network_color.update(cx, |state, cx| {
            state.set_value(&tb_prefs.network_color, window, cx);
        });
        let style_font_size = cx.new(|cx| InputState::new(window, cx).placeholder("13.5"));
        style_font_size.update(cx, |state, cx| {
            state.set_value(format!("{}", prefs.style_font_size()), window, cx);
        });
        let style_font_family = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(crate::i18n::t("留空使用默认字体（Segoe UI Variable Text）"))
        });
        style_font_family.update(cx, |state, cx| {
            state.set_value(&prefs.style.font_family, window, cx);
        });
        let style_text_font_size =
            cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("跟随全局默认")));
        style_text_font_size.update(cx, |state, cx| {
            let text = prefs
                .style
                .text
                .font_size
                .map(|v| v.to_string())
                .unwrap_or_default();
            state.set_value(&text, window, cx);
        });
        let style_text_font_family = cx
            .new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("跟随全局默认字体")));
        style_text_font_family.update(cx, |state, cx| {
            let text = prefs.style.text.font_family.clone().unwrap_or_default();
            state.set_value(&text, window, cx);
        });
        let style_text_line_height = cx
            .new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("1.65（跟随默认）")));
        style_text_line_height.update(cx, |state, cx| {
            let text = prefs
                .style
                .text
                .line_height
                .map(|v| v.to_string())
                .unwrap_or_default();
            state.set_value(&text, window, cx);
        });
        let style_text_letter_spacing = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("0（跟随默认，单位 px）"))
        });
        style_text_letter_spacing.update(cx, |state, cx| {
            let text = prefs
                .style
                .text
                .letter_spacing
                .map(|v| v.to_string())
                .unwrap_or_default();
            state.set_value(&text, window, cx);
        });
        let accent_initial = prefs
            .theme_override
            .accent
            .clone()
            .or_else(|| prefs.theme_override.content_accent.clone())
            .unwrap_or_default();
        let accent_input = cx.new(|cx| InputState::new(window, cx).placeholder("#RRGGBB"));
        accent_input.update(cx, |state, cx| {
            state.set_value(&accent_initial, window, cx);
        });
        let media_mpv_path = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(crate::i18n::t("留空自动查找（同目录 / OMALL_MPV_DLL）"))
        });
        let media_path_initial = prefs.media_libmpv_path.clone().unwrap_or_default();
        media_mpv_path.update(cx, |state, cx| {
            state.set_value(&media_path_initial, window, cx);
        });
        let shortcut_focus = cx.focus_handle();
        let shortcut_save_dir = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("留空使用 图片\\omall"))
        });
        let shortcut_dir_text = prefs.shortcuts.save_dir.clone().unwrap_or_default();
        shortcut_save_dir.update(cx, |state, cx| {
            state.set_value(&shortcut_dir_text, window, cx);
        });
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("搜索设置…")));
        let search_sub = cx.subscribe_in(
            &search_input,
            window,
            |this: &mut SettingsView, input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.search_text = input.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let font_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(crate::i18n::t("搜索系统字体")));
        let font_search_sub = cx.subscribe_in(
            &font_search,
            window,
            |this: &mut SettingsView, input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.font_search_text = input.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        Self {
            tab,
            prefs,
            message: None,
            log_view_open: false,
            assoc_inputs,
            ai_inputs: AiInputs {
                base: ai_base,
                model: ai_model,
                key: ai_key,
            },
            download_proxy: dl_proxy,
            download_headers: dl_headers,
            download_trackers: dl_trackers,
            download_connections: dl_connections,
            download_bt_port: dl_bt_port,
            download_peer_limit: dl_peer_limit,
            download_max_concurrent: dl_max_concurrent,
            feature_detail: None,
            style_editor,
            theme_editor,
            taskbar_font,
            taskbar_cpu_color,
            taskbar_memory_color,
            taskbar_network_color,
            style_font_size,
            style_font_family,
            style_text_font_size,
            style_text_font_family,
            style_text_line_height,
            style_text_letter_spacing,
            style_font_picker: None,
            search_input,
            search_text: String::new(),
            _search_sub: search_sub,
            font_search,
            font_search_text: String::new(),
            _font_search_sub: font_search_sub,
            accent_input,
            media_mpv_path,
            shortcut_capture: None,
            shortcut_focus,
            shortcut_save_dir,
            update_state: UpdateUiState::Idle,
            ai_testing: false,
            ai_test_result: None,
            monitor_view_open: false,
            monitor_samples: Vec::new(),
        }
    }

    fn render_title_bar(window: &Window) -> Div {
        crate::ui::title_bar()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(img(assets::brand_image()).w(px(22.)).h(px(22.)))
                    .child(
                        div()
                            .text_size(theme::text_body())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::ink())
                            .child("omall"),
                    ),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(14.))
                    .mx(theme::space_md())
                    .bg(theme::stroke()),
            )
            .child(
                div()
                    .text_size(theme::text_ui())
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("设置")),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(app::caption_button(
                "settings-win-min",
                Icon::WinMin,
                WindowControlArea::Min,
                false,
            ))
            .child(if window.is_maximized() {
                app::caption_button(
                    "settings-win-restore",
                    Icon::WinMax,
                    WindowControlArea::Max,
                    false,
                )
                .into_any_element()
            } else {
                app::caption_button(
                    "settings-win-max",
                    Icon::WinMax,
                    WindowControlArea::Max,
                    false,
                )
                .into_any_element()
            })
            .child(app::caption_button(
                "settings-win-close",
                Icon::WinClose,
                WindowControlArea::Close,
                true,
            ))
    }

    fn tab_meta(tab: SettingsTab) -> (&'static str, &'static str, Icon, &'static str) {
        match tab {
            SettingsTab::General => (
                "常规",
                "启动与关闭、开机自启、数据与缓存、运行日志查看与删除、配置备份与恢复。",
                Icon::Settings,
                "startup close auto start data cache backup restore log 启动 关闭 开机 自启 备份 恢复 缓存 历史 日志",
            ),
            SettingsTab::Appearance => (
                "外观",
                "主题与强调色、界面字体与字号、界面缩放、列表密度、文件管理背景与编辑器样式。",
                Icon::Sun,
                "appearance theme accent font size scale density background 主题 强调色 字体 字号 缩放 密度 背景 样式",
            ),
            SettingsTab::Language => (
                "语言",
                "选择界面语言，或跟随系统显示语言自动切换。",
                Icon::Info,
                "language locale english chinese traditional system 语言 简体 繁体 英文 跟随系统",
            ),
            SettingsTab::Shortcuts => (
                "快捷键",
                "配置全局截图 / 录屏快捷键、保存目录与录制参数；快捷键修改后立即生效。",
                Icon::Cut,
                "shortcut hotkey key screenshot record capture 快捷键 截图 录屏 录制 保存目录 马赛克",
            ),
            SettingsTab::Layout => (
                "功能开关",
                "每个功能均可独立开启或关闭；进入功能设置可调整布局、右键菜单与样式。",
                Icon::Layout,
                "features switch layout panel 功能 开关 布局 面板",
            ),
            SettingsTab::Associations => (
                "文件关联",
                "为每个功能自定义关联的扩展名；同一扩展名只能属于一个功能，冲突会被拒绝。",
                Icon::Link,
                "association extension file type default 关联 扩展名 默认 文件类型",
            ),
            SettingsTab::Ai => (
                "AI 对话",
                "配置服务地址、模型与 API Key，并测试连接是否可用。",
                Icon::Ai,
                "ai chat model api key endpoint test 对话 模型 接口 测试 连接",
            ),
            SettingsTab::Market => (
                "功能插件市场",
                "所有工具以声明式插件接入：功能注册、文件类型与界面风格均由 manifest 声明。",
                Icon::Store,
                "plugins market 插件 市场",
            ),
            SettingsTab::About => (
                "关于与更新",
                "版本信息、检查更新、自动更新设置、更新日志与开源许可。",
                Icon::Info,
                "about update version release changelog license 关于 更新 版本 日志 许可",
            ),
        }
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> Div {
        let query = self.search_text.trim().to_lowercase();
        let matches = |tab: SettingsTab| -> bool {
            if query.is_empty() {
                return true;
            }
            let (title, desc, _, keywords) = Self::tab_meta(tab);
            let hay = format!(
                "{} {} {} {}",
                crate::i18n::t(title),
                crate::i18n::t(desc),
                keywords,
                title
            )
            .to_lowercase();
            hay.contains(&query)
        };
        let ui = theme::ui_scale();
        let item_height = (31.0 * theme::density_scale() * ui).round();
        let nav_item = |tab: SettingsTab, cx: &mut Context<Self>| -> AnyElement {
            let (title, _, icon, _) = Self::tab_meta(tab);
            let display = tab;
            let active = self.tab == display;
            div()
                .id(SharedString::from(format!(
                    "settings-nav-{}",
                    tab_label_id(tab)
                )))
                .w_full()
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(item_height))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .border_1()
                .border_color(if active {
                    theme::accent().opacity(0.16)
                } else {
                    theme::accent().opacity(0.0)
                })
                .cursor_pointer()
                .text_size(px(theme::TEXT_LABEL * ui))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    theme::accent()
                } else {
                    theme::ink()
                })
                .when(active, |d| d.bg(theme::accent_soft()))
                .hover(|s| s.bg(theme::hover_strong()))
                .child(assets::icon(
                    icon,
                    16.,
                    if active {
                        theme::accent()
                    } else {
                        theme::ink2()
                    },
                ))
                .child(crate::i18n::t(title))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.tab = display;
                    this.feature_detail = None;
                    this.message = None;
                    this.shortcut_capture = None;
                    cx.notify();
                }))
                .into_any_element()
        };

        let groups: [(&'static str, &[SettingsTab]); 3] = [
            (
                "偏好",
                &[
                    SettingsTab::General,
                    SettingsTab::Appearance,
                    SettingsTab::Language,
                    SettingsTab::Shortcuts,
                ],
            ),
            (
                "功能",
                &[
                    SettingsTab::Layout,
                    SettingsTab::Associations,
                    SettingsTab::Ai,
                ],
            ),
            ("其他", &[SettingsTab::Market, SettingsTab::About]),
        ];
        let mut nav: Vec<AnyElement> = Vec::new();
        let mut any_match = false;
        for (group, tabs) in groups {
            let visible: Vec<SettingsTab> =
                tabs.iter().copied().filter(|tab| matches(*tab)).collect();
            if visible.is_empty() {
                continue;
            }
            any_match = true;
            nav.push(
                div()
                    .pt(px(14.))
                    .pb(px(6.))
                    .px(px(10.))
                    .text_size(theme::text_label())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::ink())
                    .child(crate::i18n::t(group))
                    .into_any_element(),
            );
            for tab in visible {
                nav.push(nav_item(tab, cx));
            }
        }
        if !any_match {
            nav.push(
                div()
                    .px(px(10.))
                    .py(px(14.))
                    .text_size(theme::text_ui())
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("没有匹配的设置"))
                    .into_any_element(),
            );
        }

        div()
            .w(px((232.0 * ui).round()))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(theme::space_md())
            .pt(theme::space_lg())
            .pb(theme::space_md())
            .bg(theme::window_bg())
            .border_r_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .h(px((34.0 * ui).round()))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .rounded(theme::radius_sm())
                    .bg(theme::card())
                    .border_1()
                    .border_color(theme::stroke())
                    .child(assets::icon(Icon::Search, 15., theme::ink2().opacity(0.8)))
                    .child(
                        Input::new(&self.search_input)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .h(px(28.))
                            .text_size(theme::text_label()),
                    ),
            )
            .child(
                div()
                    .id("settings-sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(nav),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(theme::stroke())
                    .px(theme::space_xs())
                    .text_size(theme::text_micro())
                    .text_color(theme::ink2())
                    .child(concat!("omall v", env!("CARGO_PKG_VERSION")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(assets::icon(Icon::Info, 11., theme::ink2().opacity(0.7)))
                            .child(crate::i18n::t("本地优先")),
                    ),
            )
    }

    fn page_header(_title: &'static str, _desc: &'static str) -> Div {
        div()
    }

    fn apply_prefs_change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Prefs)) {
        let mut prefs = cx.global::<Prefs>().clone();
        change(&mut prefs);
        commit_prefs(cx, &prefs);
        self.prefs = prefs;
        cx.notify();
    }

    fn seg_btn(id: String, label: &str, active: bool) -> Stateful<Div> {
        let density = theme::density_scale();
        div()
            .id(SharedString::from(id))
            .h(px((24.0 * density).round()))
            .px(px((10.0 * density).round()))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(if active {
                theme::stroke()
            } else {
                theme::accent().opacity(0.0)
            })
            .cursor_pointer()
            .text_size(theme::text_meta())
            .font_weight(if active {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .text_color(if active { theme::ink() } else { theme::ink2() })
            .when(active, |d| d.bg(theme::panel_bg()))
            .hover(|s| s.text_color(theme::ink()))
            .child(crate::i18n::s(label))
    }

    pub(super) fn seg_group(children: Vec<AnyElement>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .p(px(2.))
            .gap(px(2.))
            .rounded(theme::radius_sm())
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .children(children)
            .into_any_element()
    }

    pub(super) fn toggle_switch(id: SharedString, on: bool) -> Stateful<Div> {
        div()
            .id(id)
            .relative()
            .w(px(34.))
            .h(px(19.))
            .flex_shrink_0()
            .rounded_full()
            .cursor_pointer()
            .bg(if on {
                theme::accent()
            } else {
                theme::stroke_strong()
            })
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .left(px(if on { 17. } else { 2. }))
                    .w(px(15.))
                    .h(px(15.))
                    .rounded_full()
                    .bg(theme::hex(0xffffff)),
            )
    }

    fn card_icon(title: &str) -> Option<Icon> {
        Some(match title {
            "启动与关闭" => Icon::Settings,
            "数据与缓存" => Icon::Files,
            "配置备份与恢复" => Icon::History,
            "自身运行监控" => Icon::Chip,
            "主题" => Icon::Sun,
            "强调色" => Icon::Edit,
            "界面与排版" | "界面缩放与密度" | "字体预览" => Icon::Text,
            "界面语言" => Icon::Info,
            "全局快捷键" => Icon::Cut,
            "保存与录制" => Icon::Media,
            "使用说明" | "隐私与说明" | "开源许可" => Icon::Info,
            "扩展名规则" => Icon::Link,
            "服务配置" | "AI 对话" => Icon::Ai,
            "内置插件" => Icon::Store,
            "自动检查" => Icon::Refresh,
            "更新日志" => Icon::File,
            _ => return None,
        })
    }

    pub(super) fn settings_card(
        title: &'static str,
        desc: &'static str,
        children: Vec<AnyElement>,
    ) -> AnyElement {
        let head = div()
            .w_full()
            .flex()
            .items_start()
            .gap(theme::space_md())
            .px(px(20.))
            .py(px(14.))
            .bg(theme::card())
            .border_b_1()
            .border_color(theme::stroke())
            .when_some(Self::card_icon(title), |d, icon| {
                d.child(
                    div()
                        .w(px(28.))
                        .h(px(28.))
                        .flex_shrink_0()
                        .rounded(theme::radius_sm())
                        .bg(theme::panel_bg())
                        .border_1()
                        .border_color(theme::stroke())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(assets::icon(icon, 15., theme::ink2())),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(theme::text_body())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::ink())
                            .child(crate::i18n::t(title)),
                    )
                    .child(
                        div()
                            .text_size(theme::text_meta())
                            .line_height(relative(1.55))
                            .text_color(theme::ink2())
                            .child(crate::i18n::t(desc)),
                    ),
            );
        let mut card = crate::ui::card()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(head);
        if !children.is_empty() {
            card = card.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::space_sm())
                    .px(px(20.))
                    .pt(px(2.))
                    .pb(px(6.))
                    .children(children),
            );
        }
        card.into_any_element()
    }

    fn setting_row(label: &'static str, controls: Vec<AnyElement>) -> AnyElement {
        Self::setting_row_with_hint(label, None, controls)
    }

    pub(super) fn setting_row_with_hint(
        label: &'static str,
        hint: Option<&'static str>,
        controls: Vec<AnyElement>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(theme::space_xl())
            .py(theme::space_md())
            .min_h(px((46.0 * theme::density_scale()).round()))
            .border_b_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(theme::text_label())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(crate::i18n::t(label)),
                    )
                    .when_some(hint, |d, hint| {
                        d.child(
                            div()
                                .text_size(theme::text_caption())
                                .line_height(relative(1.5))
                                .text_color(theme::ink2())
                                .child(crate::i18n::t(hint)),
                        )
                    }),
            )
            .children(controls)
            .into_any_element()
    }

    fn feature_card(
        &mut self,
        cx: &mut Context<Self>,
        pid: PanelId,
        name: &'static str,
        desc: &'static str,
    ) -> AnyElement {
        let prefs = cx.global::<Prefs>().clone();
        let enabled = prefs.layout.panel(pid).enabled;
        let icon = match pid {
            PanelId::History => Icon::History,
            PanelId::Image => Icon::Image,
            PanelId::Text => Icon::Text,
            PanelId::Markdown => Icon::Markdown,
            PanelId::Office => Icon::Office,
            PanelId::Archive => Icon::Archive,
            PanelId::Media => Icon::Media,
            PanelId::Download => Icon::Download,
            PanelId::Files => Icon::Files,
            PanelId::Ai => Icon::Ai,
            PanelId::Clean => Icon::Clean,
            PanelId::Notes => Icon::Markdown,
            PanelId::Taskbar => Icon::Chip,
            PanelId::Clipboard => Icon::Clipboard,
            PanelId::Desktop => Icon::Desktop,
            PanelId::Recommend => Icon::Recommend,
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded(theme::radius_md())
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(30.))
                            .h(px(30.))
                            .flex_shrink_0()
                            .rounded(theme::radius_sm())
                            .bg(theme::card())
                            .border_1()
                            .border_color(theme::stroke())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(assets::icon(icon, 15., theme::ink2())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::text_label())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::ink())
                            .child(crate::i18n::t(name)),
                    )
                    .child(
                        Self::toggle_switch(
                            SharedString::from(format!("layout-toggle-{}", pid.key())),
                            enabled,
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _window, cx| {
                                this.apply_prefs_change(cx, |p| {
                                    let panel = p.layout.panel_mut(pid);
                                    panel.enabled = !panel.enabled;
                                });
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .max_h(px(34.))
                    .overflow_hidden()
                    .text_size(theme::text_meta())
                    .line_height(relative(1.55))
                    .text_color(theme::ink2())
                    .child(crate::i18n::s(desc)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(theme::text_caption())
                            .text_color(theme::ink2())
                            .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(if enabled {
                                theme::success_press()
                            } else {
                                theme::ink2().opacity(0.5)
                            }))
                            .child(crate::i18n::t(if enabled {
                                "已开启"
                            } else {
                                "已关闭"
                            })),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("layout-settings-{}", pid.key())))
                            .flex()
                            .items_center()
                            .gap(px(3.))
                            .h(px(24.))
                            .px(px(6.))
                            .rounded(theme::radius_xs())
                            .cursor_pointer()
                            .text_size(theme::text_meta())
                            .text_color(theme::ink2())
                            .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                            .child(crate::i18n::t("设置"))
                            .child(assets::icon(
                                Icon::ChevronRight,
                                11.,
                                theme::ink2().opacity(0.7),
                            ))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.open_feature_detail(pid, window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn apply_full_prefs(
        &mut self,
        prefs: Prefs,
        window: &mut Window,
        cx: &mut Context<Self>,
        message: &str,
    ) {
        commit_prefs(cx, &prefs);
        self.sync_style_inputs(window, cx, &prefs);
        let accent = prefs
            .theme_override
            .accent
            .clone()
            .or_else(|| prefs.theme_override.content_accent.clone())
            .unwrap_or_default();
        self.accent_input
            .update(cx, |st, cx| st.set_value(&accent, window, cx));
        let theme_text = if prefs.theme_override.is_empty() {
            String::new()
        } else {
            serde_json::to_string_pretty(&prefs.theme_override).unwrap_or_default()
        };
        self.theme_editor
            .update(cx, |st, cx| st.set_value(&theme_text, window, cx));
        let shortcut_dir_text = prefs.shortcuts.save_dir.clone().unwrap_or_default();
        self.shortcut_save_dir
            .update(cx, |st, cx| st.set_value(&shortcut_dir_text, window, cx));
        self.shortcut_capture = None;
        self.prefs = prefs;
        self.message = Some(message.to_string());
        app::apply_component_theme(window, cx);
        cx.notify();
    }

    fn reset_current_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut prefs = cx.global::<Prefs>().clone();
        let mut message = "已重置本页设置";
        match self.tab {
            SettingsTab::General => {
                prefs.close_action = CloseAction::default();
                prefs.auto_check_update = true;
                prefs.update_interval_hours = 24;
                prefs.ignored_update_version = None;
                prefs.last_update_check_unix = 0;
                prefs.context_menu_hidden.clear();
                let _ = crate::autostart::set_enabled(false);
                self.update_state = UpdateUiState::Idle;
            }
            SettingsTab::Appearance => {
                prefs.style = crate::prefs::StylePrefs::default();
                prefs.ui_scale_percent = 100;
                prefs.density = crate::prefs::UiDensity::Standard;
                prefs.files_background_image = None;
                prefs.files_background_opacity = 0.25;
                prefs.theme = ThemePref::default();
                prefs.theme_override = crate::theme::ThemeOverride::default();
                self.style_font_picker = None;
                self.font_search_text.clear();
                self.style_font_size.update(cx, |st, cx| {
                    st.set_value(format!("{}", prefs.style_font_size()), window, cx)
                });
                self.style_font_family.update(cx, |st, cx| {
                    st.set_value(&prefs.style.font_family, window, cx)
                });
                self.style_text_font_size
                    .update(cx, |st, cx| st.set_value("", window, cx));
                self.style_text_font_family
                    .update(cx, |st, cx| st.set_value("", window, cx));
                self.style_text_line_height
                    .update(cx, |st, cx| st.set_value("", window, cx));
                self.style_text_letter_spacing
                    .update(cx, |st, cx| st.set_value("", window, cx));
                self.accent_input
                    .update(cx, |st, cx| st.set_value("", window, cx));
            }
            SettingsTab::Language => {
                prefs.language = crate::i18n::LanguagePref::default();
                message = "已恢复默认语言";
            }
            SettingsTab::Shortcuts => {
                prefs.shortcuts = crate::prefs::ShortcutPrefs::default();
                self.shortcut_capture = None;
                self.shortcut_save_dir
                    .update(cx, |st, cx| st.set_value("", window, cx));
            }
            SettingsTab::Layout => {
                prefs.layout = crate::prefs::LayoutPrefs::default();
                prefs.history_pinned = false;
                prefs.history_scope = crate::prefs::HISTORY_SCOPE_KEYS
                    .iter()
                    .map(|key| (*key).to_string())
                    .collect();
                prefs.history_panel_width = 260.0;
                prefs.files_preview_width = 420.0;
                prefs.feature_styles.clear();
                self.feature_detail = None;
            }
            SettingsTab::Associations => {
                prefs.assoc_rules = crate::assoc::default_rules();
            }
            SettingsTab::Ai => {
                prefs.ai = crate::prefs::AiPrefs::default();
                let _ = crate::ai::save_api_key("");
                self.ai_test_result = None;
                self.ai_testing = false;
            }
            SettingsTab::Market => {}
            SettingsTab::About => {
                prefs.auto_check_update = true;
                prefs.update_interval_hours = 24;
                prefs.ignored_update_version = None;
                prefs.last_update_check_unix = 0;
                self.update_state = UpdateUiState::Idle;
            }
        }
        self.apply_full_prefs(prefs, window, cx, message);
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.maybe_auto_update(cx);
        let ui = theme::ui_scale();
        let display_tab = self.tab;
        let (title, desc, _icon, _) = Self::tab_meta(display_tab);
        let content = match self.tab {
            SettingsTab::General => self.render_general(cx),
            SettingsTab::Appearance => self.render_appearance(cx),
            SettingsTab::Layout => self.render_layout(cx),
            SettingsTab::Associations => self.render_associations(cx),
            SettingsTab::Ai => self.render_ai(cx),
            SettingsTab::Language => self.render_language(cx),
            SettingsTab::Shortcuts => self.render_shortcuts(cx),
            SettingsTab::Market => self.render_market(cx),
            SettingsTab::About => self.render_about(cx),
        };
        let title_bar = Self::render_title_bar(window);
        let show_header = self.feature_detail.is_none();
        let reset = (show_header && self.tab != SettingsTab::Market).then(|| {
            div()
                .id("settings-reset-page")
                .h(px(28.))
                .px(theme::space_sm())
                .flex()
                .items_center()
                .gap(px(5.))
                .rounded(theme::radius_xs())
                .cursor_pointer()
                .text_size(theme::text_meta())
                .text_color(theme::ink2())
                .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                .child(assets::icon(
                    Icon::Refresh,
                    12.,
                    theme::ink2().opacity(0.75),
                ))
                .child(crate::i18n::t("重置本页"))
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.reset_current_page(window, cx);
                }))
        });
        let header = show_header.then(|| {
            div()
                .w_full()
                .flex()
                .items_end()
                .justify_between()
                .gap(theme::space_xl())
                .pb(theme::space_xs())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(theme::space_xs())
                        .child(
                            div()
                                .text_size(theme::text_micro())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::ink2().opacity(0.75))
                                .child(format!("SETTINGS · {}", tab_number(display_tab))),
                        )
                        .child(
                            div()
                                .text_size(px(20.0 * ui))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::ink())
                                .child(crate::i18n::t(title)),
                        )
                        .child(
                            div()
                                .max_w(px(660.))
                                .text_size(px(theme::TEXT_UI * ui))
                                .line_height(relative(1.6))
                                .text_color(theme::ink2())
                                .child(crate::i18n::t(desc)),
                        ),
                )
                .when_some(reset, |d, button| d.child(button))
        });
        let message = self.message.clone().map(|msg| {
            div()
                .w_full()
                .px(px(10.))
                .py(px(7.))
                .rounded(theme::radius_xs())
                .bg(theme::accent().opacity(0.07))
                .border_1()
                .border_color(theme::accent().opacity(0.2))
                .text_size(theme::text_meta())
                .line_height(relative(1.55))
                .text_color(theme::accent())
                .child(crate::i18n::s(&msg))
        });
        div()
            .id("settings-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .font_family(theme::ui_font_family())
            .text_size(px(theme::ui_font_size()))
            .text_color(theme::ink())
            .track_focus(&self.shortcut_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                let Some(target) = this.shortcut_capture else {
                    return;
                };
                let key = ev.keystroke.key.to_ascii_lowercase();
                if key == "escape" {
                    this.shortcut_capture = None;
                    this.message = Some(crate::i18n::t("已取消快捷键设置").to_string());
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                if matches!(
                    key.as_str(),
                    "control"
                        | "ctrl"
                        | "alt"
                        | "shift"
                        | "platform"
                        | "super"
                        | "meta"
                        | "win"
                        | "function"
                        | "fn"
                ) {
                    cx.stop_propagation();
                    return;
                }
                let modifiers = &ev.keystroke.modifiers;
                match crate::hotkey::shortcut_from_parts(
                    modifiers.control,
                    modifiers.alt,
                    modifiers.shift,
                    modifiers.platform,
                    &key,
                ) {
                    Some(combo) => {
                        let display = crate::hotkey::display_shortcut(&combo);
                        this.apply_prefs_change(cx, move |p| match target {
                            ShortcutCaptureTarget::Screenshot => {
                                p.shortcuts.screenshot_hotkey = combo.clone()
                            }
                            ShortcutCaptureTarget::Recording => {
                                p.shortcuts.recording_hotkey = combo.clone()
                            }
                        });
                        this.shortcut_capture = None;
                        this.message = Some(format!(
                            "{}：{}",
                            crate::i18n::t(match target {
                                ShortcutCaptureTarget::Screenshot => "截图快捷键已更新",
                                ShortcutCaptureTarget::Recording => "录屏快捷键已更新",
                            }),
                            display
                        ));
                    }
                    None => {
                        this.message = Some(
                            crate::i18n::t("快捷键至少需要 Ctrl / Alt / Shift / Win 之一")
                                .to_string(),
                        );
                    }
                }
                cx.notify();
                cx.stop_propagation();
            }))
            .child(title_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.render_sidebar(cx))
                    .child(
                        div()
                            .id("settings-content")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .bg(theme::panel_bg())
                            .px(px((42.0 * ui).round()))
                            .pt(px((30.0 * ui).round()))
                            .pb(px(56.))
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(1000.))
                                    .mx_auto()
                                    .flex()
                                    .flex_col()
                                    .gap(px(18.))
                                    .when_some(header, |d, header| d.child(header))
                                    .when_some(message, |d, msg| d.child(msg))
                                    .child(content),
                            ),
                    ),
            )
    }
}

/// 设置保存唯一出口：写盘并同步语言、媒体路径、主题、字体与全局 Prefs，最后刷新所有窗口。
pub(crate) fn commit_prefs(cx: &mut gpui_kit::App, prefs: &Prefs) {
    prefs.save();
    crate::i18n::set_language(prefs.language);
    crate::media::set_configured_path(prefs.media_mpv_path());
    crate::theme::configure(prefs.theme, &prefs.theme_override);
    crate::style_fonts::apply(cx, prefs);
    crate::clipboard::apply_prefs(prefs);
    cx.set_global(prefs.clone());
    cx.refresh_windows();
}

fn tab_number(tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::General => "01",
        SettingsTab::Appearance => "02",
        SettingsTab::Language => "03",
        SettingsTab::Shortcuts => "04",
        SettingsTab::Layout => "05",
        SettingsTab::Associations => "06",
        SettingsTab::Ai => "07",
        SettingsTab::Market => "08",
        SettingsTab::About => "09",
    }
}

fn tab_label_id(tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::General => "general",
        SettingsTab::Appearance => "appearance",
        SettingsTab::Layout => "layout",
        SettingsTab::Associations => "associations",
        SettingsTab::Ai => "ai",
        SettingsTab::Language => "language",
        SettingsTab::Shortcuts => "shortcuts",
        SettingsTab::Market => "market",
        SettingsTab::About => "about",
    }
}
