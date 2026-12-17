//! 设置窗口：文件关联 / 主题 / 功能插件市场 / 关于。

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app;
use crate::assoc;
use crate::assets::{self, Icon};
use crate::manifest;
use crate::prefs::{CloseAction, DockSide, ImageWheelMode, PanelId, PanelMode, Prefs, ThemePref};
use crate::theme;

mod about;
mod ai;
mod associations;
mod layout;
mod market;
mod theme_page;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Layout,
    Associations,
    Ai,
    Theme,
    Market,
    About,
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
    assoc_inputs: Vec<(&'static str, Entity<InputState>)>,
    ai_inputs: AiInputs,
    download_proxy: Entity<InputState>,
    download_headers: Entity<TextareaState>,
    pub(super) feature_detail: Option<PanelId>,
    pub(super) style_editor: Entity<TextareaState>,
    pub(super) theme_editor: Entity<TextareaState>,
    taskbar_font: Entity<InputState>,
    taskbar_cpu_color: Entity<InputState>,
    taskbar_memory_color: Entity<InputState>,
    taskbar_network_color: Entity<InputState>,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, tab: SettingsTab) -> Self {
        let prefs = cx.global::<Prefs>().clone();
        let assoc_inputs = assoc::FEATURES
            .iter()
            .map(|f| {
                let state = cx.new(|cx| InputState::new(window, cx).placeholder("输入扩展名，如 rar"));
                (f.key, state)
            })
            .collect();
        let ai_prefs = prefs.ai.clone();
        let ai_base = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://api.openai.com/v1")
        });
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
                .placeholder("sk-...（留空表示不需要 Key）")
        });
        let key = crate::ai::load_api_key();
        ai_key.update(cx, |state, cx| {
            state.set_value(&key, window, cx);
        });
        let dl_proxy = cx.new(|cx| {
            InputState::new(window, cx).placeholder("http://127.0.0.1:7890（留空使用系统代理）")
        });
        let proxy_text = prefs
            .download_proxy
            .clone()
            .unwrap_or_default();
        dl_proxy.update(cx, |state, cx| {
            state.set_value(&proxy_text, window, cx);
        });
        let dl_headers = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("每行一个，如 Cookie: a=b
Referer: https://example.com")
        });
        let headers_text = prefs.download_headers.join("
");
        dl_headers.update(cx, |state, cx| {
            state.set_value(&headers_text, window, cx);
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
        let taskbar_font = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Microsoft YaHei UI")
        });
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
        Self {
            tab,
            prefs,
            message: None,
            assoc_inputs,
            ai_inputs: AiInputs {
                base: ai_base,
                model: ai_model,
                key: ai_key,
            },
            download_proxy: dl_proxy,
            download_headers: dl_headers,
            feature_detail: None,
            style_editor,
            theme_editor,
            taskbar_font,
            taskbar_cpu_color,
            taskbar_memory_color,
            taskbar_network_color,
        }
    }

    fn caption_button(
        id: &'static str,
        icon: Icon,
        area: WindowControlArea,
        close: bool,
    ) -> Stateful<Div> {
        let fg = if close { theme::ink() } else { theme::ink2() };
        div()
            .id(id)
            .w(px(46.))
            .h(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .window_control_area(area)
            .hover(move |s| {
                if close {
                    s.bg(theme::danger()).text_color(theme::danger_ink())
                } else {
                    s.bg(theme::hover_strong())
                }
            })
            .active(move |s| {
                if close {
                    s.bg(theme::danger_press())
                } else {
                    s.bg(theme::press())
                }
            })
            .child(assets::icon(icon, 14., fg))
    }

    fn render_title_bar(window: &Window) -> Div {
        div()
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .pl(px(12.))
            .bg(theme::window_bg())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(img(assets::brand_image()).w(px(22.)).h(px(22.)))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child("omall"),
                    ),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(12.))
                    .mx(px(10.))
                    .bg(theme::stroke_strong()),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(theme::ink2())
                    .child("设置"),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(Self::caption_button(
                "settings-win-min",
                Icon::WinMin,
                WindowControlArea::Min,
                false,
            ))
            .child(if window.is_maximized() {
                Self::caption_button(
                    "settings-win-restore",
                    Icon::WinMax,
                    WindowControlArea::Max,
                    false,
                )
                .into_any_element()
            } else {
                Self::caption_button(
                    "settings-win-max",
                    Icon::WinMax,
                    WindowControlArea::Max,
                    false,
                )
                .into_any_element()
            })
            .child(Self::caption_button(
                "settings-win-close",
                Icon::WinClose,
                WindowControlArea::Close,
                true,
            ))
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> Div {
        let items = [
            (SettingsTab::Layout, "功能开关", Icon::Layout),
            (SettingsTab::Associations, "文件关联", Icon::Link),
            (SettingsTab::Ai, "AI 对话", Icon::Ai),
            (SettingsTab::Theme, "主题", Icon::Sun),
            (SettingsTab::Market, "功能插件市场", Icon::Store),
            (SettingsTab::About, "关于", Icon::Info),
        ];
        let mut nav: Vec<AnyElement> = Vec::new();
        for (tab, label, icon) in items {
            let active = self.tab == tab;
            nav.push(
                div()
                    .id(SharedString::from(format!("settings-nav-{label}")))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(if active { theme::ink() } else { theme::ink2() })
                    .when(active, |d| {
                        d.bg(theme::accent().opacity(0.14))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(
                        icon,
                        15.,
                        if active { theme::accent() } else { theme::ink2() },
                    ))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.tab = tab;
                        this.feature_detail = None;
                        this.message = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        div()
            .w(px(196.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .px(px(12.))
            .py(px(12.))
            .bg(theme::window_bg())
            .border_r_1()
            .border_color(theme::stroke())
            .children(nav)
            .child(div().flex_1())
            .child(
                div()
                    .px(px(8.))
                    .text_size(px(11.))
                    .text_color(theme::ink2())
                    .child(concat!("v", env!("CARGO_PKG_VERSION"))),
            )
    }

    fn page_header(title: &'static str, desc: &'static str) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::ink())
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(theme::ink2())
                    .child(desc),
            )
    }


    fn apply_prefs_change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Prefs)) {
        let mut prefs = cx.global::<Prefs>().clone();
        change(&mut prefs);
        prefs.save();
        cx.set_global(prefs.clone());
        self.prefs = prefs;
        cx.refresh_windows();
        cx.notify();
    }

    fn seg_btn(id: String, label: &str, active: bool) -> Stateful<Div> {
        div()
            .id(SharedString::from(id))
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(11.5))
            .text_color(if active {
                theme::accent()
            } else {
                theme::ink2()
            })
            .when(active, |d| {
                d.bg(theme::accent().opacity(0.14))
                    .font_weight(FontWeight::MEDIUM)
            })
            .hover(|s| s.bg(theme::hover_strong()))
            .child(label.to_string())
    }

    fn setting_row(label: &'static str, controls: Vec<AnyElement>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .flex_wrap()
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::ink2())
                    .child(label),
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
        let (t_bg, t_fg, t_label) = if enabled {
            (theme::hover_strong(), theme::ink(), "关闭")
        } else {
            (theme::accent().opacity(0.14), theme::accent(), "开启")
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded(px(10.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(name),
                    )
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(if enabled {
                                theme::accent().opacity(0.14)
                            } else {
                                theme::hover_strong()
                            })
                            .text_size(px(11.))
                            .text_color(if enabled {
                                theme::accent()
                            } else {
                                theme::ink2()
                            })
                            .child(if enabled { "已开启" } else { "已关闭" }),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id(SharedString::from(format!("layout-settings-{}", pid.key())))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .justify_center()
                            .h(px(32.))
                            .px(px(12.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .flex_shrink_0()
                            .text_size(px(12.))
                            .text_color(theme::ink2())
                            .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                            .child(assets::icon(Icon::Settings, 13., theme::ink2()))
                            .child("设置")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.open_feature_detail(pid, window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("layout-toggle-{}", pid.key())))
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(px(32.))
                            .px(px(14.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .flex_shrink_0()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t_fg)
                            .bg(t_bg)
                            .hover(|s| s.opacity(0.85))
                            .child(t_label)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.apply_prefs_change(cx, |p| {
                                    let panel = p.layout.panel_mut(pid);
                                    panel.enabled = !panel.enabled;
                                });
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(relative(1.5))
                    .text_color(theme::ink2())
                    .child(desc),
            )
            .into_any_element()
    }


}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.tab {
            SettingsTab::Layout => self.render_layout(cx),
            SettingsTab::Associations => self.render_associations(cx),
            SettingsTab::Ai => self.render_ai(cx),
            SettingsTab::Theme => self.render_theme(cx),
            SettingsTab::Market => self.render_market(cx),
            SettingsTab::About => self.render_about(cx),
        };
        let title_bar = Self::render_title_bar(window);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .font_family(theme::FONT_UI)
            .text_size(px(13.))
            .text_color(theme::ink())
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
                            .p(px(24.))
                            .child(content),
                    ),
            )
    }
}
