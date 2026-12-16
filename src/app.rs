use gpui_kit::component::input::InputEvent;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::assets::{self, Icon};
use crate::manifest::{self, BuiltinManifests};
use crate::theme;
use crate::views::image::ImageView;
use crate::views::markdown::MarkdownState;
use crate::views::text::TextState;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Image,
    Text,
    Markdown,
}

pub struct OneSoft {
    pub manifests: BuiltinManifests,
    pub active: Tab,
    pub image: ImageView,
    pub text: TextState,
    pub md: MarkdownState,
    _subs: Vec<Subscription>,
}

/// GPUI Component 的输入组件主题切到纸面浅色，供文本/Markdown 编辑器使用。
pub fn install_theme(window: &mut Window, cx: &mut App) {
    Theme::change(ThemeMode::Light, Some(window), cx);
    let theme = Theme::global_mut(cx);
    theme.colors.background = theme::hex(0xfaf7f0);
    theme.colors.foreground = theme::hex(0x26231d);
    theme.colors.primary = theme::hex(0xb45309);
    theme.colors.primary_foreground = theme::hex(0xffffff);
    theme.colors.border = theme::hex(0xe6dfd1);
    theme.colors.muted = theme::hex(0xf3eee3);
    theme.colors.muted_foreground = theme::hex(0x8c8475);
    theme.colors.input = theme::hex(0xffffff);
    theme.colors.ring = theme::hex(0xb45309);
    theme.colors.secondary = theme::hex(0xf3eee3);
    theme.colors.secondary_foreground = theme::hex(0x26231d);
    theme.colors.accent = theme::hex(0xede6d8);
    theme.colors.accent_foreground = theme::hex(0x26231d);
    theme.font_family = theme::FONT_UI.to_string().into();
    theme.mono_font_family = theme::FONT_MONO.to_string().into();
}

impl OneSoft {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let manifests = manifest::load_builtin();
        let image = ImageView::new();
        let text = TextState::new(window, cx);
        let md = MarkdownState::new(window, cx);

        let mut subs = Vec::new();
        let text_editor = text.editor.clone();
        subs.push(cx.subscribe_in(
            &text_editor,
            window,
            |_this: &mut OneSoft, _editor, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        let md_editor = md.editor.clone();
        subs.push(cx.subscribe_in(
            &md_editor,
            window,
            |_this: &mut OneSoft, _editor, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));

        let mut this = Self {
            manifests,
            active: Tab::Image,
            image,
            text,
            md,
            _subs: subs,
        };

        // 单文件默认程序：命令行传入的文件路径由 manifest.file_bindings 按扩展名 + priority 路由。
        if let Some(path) = std::env::args().nth(1).map(std::path::PathBuf::from) {
            if path.is_file() {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let mut best: Option<(i32, Tab)> = None;
                for (manifest, tab) in [
                    (&this.manifests.image, Tab::Image),
                    (&this.manifests.text, Tab::Text),
                    (&this.manifests.markdown, Tab::Markdown),
                ] {
                    for binding in &manifest.file_bindings {
                        let matched = binding
                            .extensions
                            .iter()
                            .any(|e| e.eq_ignore_ascii_case(&ext));
                        if matched && best.is_none_or(|(p, _)| binding.priority > p) {
                            best = Some((binding.priority, tab));
                        }
                    }
                }
                match best.map(|(_, tab)| tab).unwrap_or(Tab::Text) {
                    Tab::Markdown => {
                        this.md.open(path, window, cx);
                        this.active = Tab::Markdown;
                    }
                    Tab::Image => {
                        this.image.open_path(path);
                        this.active = Tab::Image;
                    }
                    Tab::Text => {
                        this.text.open(path, window, cx);
                        this.active = Tab::Text;
                    }
                }
            }
        }
        this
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

    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let _ = cx;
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
                    .child(assets::icon(Icon::Brand, 16., theme::accent()))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child("OneSoft"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(Self::caption_button("win-min", Icon::WinMin, WindowControlArea::Min, false))
            .child(if window.is_maximized() {
                Self::caption_button("win-restore", Icon::WinMax, WindowControlArea::Max, false)
                    .into_any_element()
            } else {
                Self::caption_button("win-max", Icon::WinMax, WindowControlArea::Max, false)
                    .into_any_element()
            })
            .child(Self::caption_button("win-close", Icon::WinClose, WindowControlArea::Close, true))
    }

    fn render_nav_bar(&self, cx: &mut Context<Self>) -> Div {
        let tabs = [
            (Tab::Image, "图像查看", Icon::Image, "nav-image"),
            (Tab::Text, "文本编辑器", Icon::Text, "nav-text"),
            (Tab::Markdown, "Markdown", Icon::Markdown, "nav-markdown"),
        ];
        let mut tab_els: Vec<AnyElement> = Vec::new();
        for (tab, label, icon, id) in tabs {
            let active = self.active == tab;
            tab_els.push(
                div()
                    .id(id)
                    .relative()
                    .h_full()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .cursor_pointer()
                    .rounded(px(4.))
                    .text_size(px(13.))
                    .text_color(if active { theme::ink() } else { theme::ink2() })
                    .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                    .hover(|s| s.bg(theme::hover()).text_color(theme::ink()))
                    .child(assets::icon(
                        icon,
                        15.,
                        if active { theme::accent() } else { theme::ink3() },
                    ))
                    .child(label)
                    .when(active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(1.))
                                .left_0()
                                .right_0()
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .w(px(18.))
                                        .h(px(3.))
                                        .rounded_full()
                                        .bg(theme::accent()),
                                ),
                        )
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.active = tab;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        div()
            .h(px(44.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(12.))
            .bg(theme::window_bg())
            .border_b_1()
            .border_color(theme::stroke())
            .children(tab_els)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .h(px(24.))
                            .px(px(10.))
                            .rounded_full()
                            .bg(theme::layer())
                            .text_size(px(11.5))
                            .text_color(theme::ink2())
                            .child(
                                div()
                                    .w(px(6.))
                                    .h(px(6.))
                                    .rounded_full()
                                    .bg(theme::accent()),
                            )
                            .child("声明式插件 · 3"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .h(px(24.))
                            .px(px(10.))
                            .rounded_full()
                            .bg(theme::layer())
                            .text_size(px(11.5))
                            .text_color(theme::ink3())
                            .child("v0.1.0"),
                    ),
            )
    }
}

impl Render for OneSoft {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.render_title_bar(window, cx);
        let nav = self.render_nav_bar(cx);
        let content = match self.active {
            Tab::Image => self.render_image(window, cx),
            Tab::Text => self.render_text(window, cx),
            Tab::Markdown => self.render_markdown(window, cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .font_family(theme::FONT_UI)
            .text_size(px(13.))
            .text_color(theme::ink())
            .child(title)
            .child(nav)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(12.))
                    .pb(px(12.))
                    .child(content),
            )
    }
}
