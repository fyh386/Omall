use gpui_kit::component::input::InputEvent;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::assets::{self, Icon};
use crate::history::History;
use crate::manifest::{self, BuiltinManifests};
use crate::prefs::{DockSide, PanelId, PanelMode, Prefs};
use crate::settings::{SettingsTab, SettingsView};
use crate::theme;
use crate::views::image::ImageView;
use crate::views::markdown::{MarkdownState, MdMode};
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
    pub history: History,
    pub menu_open: bool,
    _subs: Vec<Subscription>,
}

/// 同步 GPUI Component 的输入组件主题（Textarea 等）到当前全局主题。
pub fn apply_component_theme(window: &mut Window, cx: &mut App) {
    let dark = theme::is_dark();
    Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx);
    let theme = Theme::global_mut(cx);
    if dark {
        theme.colors.background = theme::hex(0x17191d);
        theme.colors.foreground = theme::hex(0xe7e9ef);
        theme.colors.primary = theme::hex(0x4cc2ff);
        theme.colors.primary_foreground = theme::hex(0x00213b);
        theme.colors.border = theme::hex(0x272a33);
        theme.colors.muted = theme::hex(0x20232a);
        theme.colors.muted_foreground = theme::hex(0x8d94a4);
        theme.colors.input = theme::hex(0x1d2026);
        theme.colors.ring = theme::hex(0x4cc2ff);
        theme.colors.secondary = theme::hex(0x22252c);
        theme.colors.secondary_foreground = theme::hex(0xe7e9ef);
        theme.colors.accent = theme::hex(0x262a33);
        theme.colors.accent_foreground = theme::hex(0xe7e9ef);
    } else {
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
    }
    theme.font_family = theme::FONT_UI.to_string().into();
    theme.mono_font_family = theme::FONT_MONO.to_string().into();
}

fn command_icon(id: &str) -> Icon {
    match id {
        "image.open" | "text.open" | "md.open" => Icon::Open,
        "image.prev" => Icon::Prev,
        "image.next" => Icon::Next,
        "image.zoom_out" => Icon::ZoomOut,
        "image.zoom_in" => Icon::ZoomIn,
        "image.rotate" => Icon::Rotate,
        "image.fit" => Icon::Fit,
        "text.save" | "md.save" => Icon::Save,
        "md.toggle" => Icon::Edit,
        _ => Icon::Open,
    }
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
            history: History::load(),
            menu_open: false,
            _subs: subs,
        };

        // 单文件默认程序：命令行传入的文件路径由 manifest.file_bindings 按扩展名 + priority 路由。
        if let Some(path) = std::env::args().nth(1).map(std::path::PathBuf::from) {
            if path.is_file() {
                this.route_path(path, window, cx);
            }
        }
        this
    }

    /// 按 manifest.file_bindings 路由文件到对应视图，并记录到文件历史。
    pub fn route_path(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !path.is_file() {
            return;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut best: Option<(i32, Tab)> = None;
        for (manifest, tab) in [
            (&self.manifests.image, Tab::Image),
            (&self.manifests.text, Tab::Text),
            (&self.manifests.markdown, Tab::Markdown),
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
        let tab = best.map(|(_, tab)| tab).unwrap_or(Tab::Text);
        let kind = match tab {
            Tab::Image => "image",
            Tab::Text => "text",
            Tab::Markdown => "markdown",
        };
        match tab {
            Tab::Markdown => self.md.open(path.clone(), window, cx),
            Tab::Image => self.image.open_path(path.clone()),
            Tab::Text => self.text.open(path.clone(), window, cx),
        }
        self.active = tab;
        self.history.record(&path, kind);
    }

    fn current_file_name(&self) -> String {
        match self.active {
            Tab::Image => self.image.current().name.clone(),
            Tab::Text => self.text.file_name.clone(),
            Tab::Markdown => self.md.file_name.clone(),
        }
    }

    fn handle_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "image.open" => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("图片", &["png", "jpg", "jpeg", "gif", "webp", "bmp"])
                    .pick_file()
                {
                    self.route_path(path, window, cx);
                }
            }
            "image.prev" => self.image.prev(),
            "image.next" => self.image.next(),
            "image.zoom_out" => self.image.zoom_out(),
            "image.zoom_in" => self.image.zoom_in(),
            "image.rotate" => self.image.rotate_right(),
            "image.fit" => self.image.fit(),
            "text.open" => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(
                        "文本",
                        &[
                            "txt", "log", "json", "xml", "yaml", "yml", "toml", "ini", "csv", "md",
                        ],
                    )
                    .pick_file()
                {
                    self.route_path(path, window, cx);
                }
            }
            "text.save" => self.text.save(cx),
            "md.open" => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Markdown", &["md", "markdown", "mdown", "mkd", "txt"])
                    .pick_file()
                {
                    self.route_path(path, window, cx);
                }
            }
            "md.save" => self.md.save(cx),
            "md.toggle" => {
                self.md.mode = match self.md.mode {
                    MdMode::Read => MdMode::Edit,
                    MdMode::Edit => MdMode::Read,
                };
            }
            _ => {}
        }
        cx.notify();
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
        let file_name = self.current_file_name();
        let menu_fg = if self.menu_open {
            theme::accent()
        } else {
            theme::ink2()
        };
        let menu_btn = div()
            .id("title-menu-btn")
            .w(px(46.))
            .h(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(self.menu_open, |d| d.bg(theme::accent().opacity(0.14)))
            .hover(|s| s.bg(theme::hover_strong()))
            .child(assets::icon(Icon::Menu, 15., menu_fg))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.menu_open = !this.menu_open;
                cx.notify();
            }));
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
                    .w(px(1.))
                    .h(px(12.))
                    .mx(px(10.))
                    .bg(theme::stroke_strong()),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(theme::ink2())
                    .child(file_name),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(menu_btn)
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

    /// 顶部工具菜单栏：根据当前打开的视图，渲染其 manifest 声明的工具栏命令。
    fn render_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let (manifest, tab_icon) = match self.active {
            Tab::Image => (&self.manifests.image, Icon::Image),
            Tab::Text => (&self.manifests.text, Icon::Text),
            Tab::Markdown => (&self.manifests.markdown, Icon::Markdown),
        };
        let commands = manifest.toolbar_commands("viewer.toolbar");
        let title = manifest.name.clone();
        let version = manifest.version.clone();

        let mut els: Vec<AnyElement> = Vec::new();
        for cmd in commands {
            if cmd.id == "md.toggle" {
                continue;
            }
            let icon = command_icon(&cmd.id);
            let label = cmd.title.clone();
            let is_open = cmd.id.ends_with(".open");
            let fg = if is_open { theme::accent() } else { theme::ink() };
            let hover_bg = if is_open {
                theme::accent().opacity(0.2)
            } else {
                theme::hover_strong()
            };
            let cmd_id = cmd.id.clone();
            els.push(
                div()
                    .id(SharedString::from(format!("toolbar-{}", cmd.id)))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .when(is_open, |d| d.bg(theme::accent().opacity(0.12)))
                    .hover(move |s| s.bg(hover_bg))
                    .child(assets::icon(icon, 15., fg))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.handle_command(&cmd_id, window, cx);
                    }))
                    .into_any_element(),
            );
        }

        div()
            .h(px(44.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(12.))
            .bg(theme::window_bg())
            .border_b_1()
            .border_color(theme::stroke())
            .children(els)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(24.))
                    .px(px(10.))
                    .rounded_full()
                    .bg(theme::layer())
                    .child(assets::icon(tab_icon, 13., theme::accent()))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::ink2())
                            .child(format!("{title} · v{version}")),
                    ),
            )
    }

    fn open_settings(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
        tab: SettingsTab,
    ) {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(860.), px(600.)), cx)),
            titlebar: Some(TitlebarOptions {
                title: Some("OneSoft 设置".into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(760.), px(520.))),
            ..Default::default()
        };
        let _ = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| SettingsView::new(window, cx, tab))
        });
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let items = [
            (SettingsTab::Layout, "设置", Icon::Settings, "menu-settings"),
            (SettingsTab::Market, "功能插件市场", Icon::Store, "menu-market"),
            (SettingsTab::About, "关于", Icon::Info, "menu-about"),
        ];
        let mut rows: Vec<AnyElement> = Vec::new();
        for (tab, label, icon, id) in items {
            rows.push(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(theme::ink())
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(icon, 15., theme::ink2()))
                    .child(label)
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.menu_open = false;
                        this.open_settings(window, cx, tab);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        div()
            .id("menu-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    if this.menu_open {
                        this.menu_open = false;
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .id("menu-panel")
                    .absolute()
                    .top(px(34.))
                    .right(px(138.))
                    .w(px(228.))
                    .p(px(6.))
                    .rounded(px(10.))
                    .bg(theme::panel_bg())
                    .border_1()
                    .border_color(theme::stroke_strong())
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_history_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.history.entries.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .rounded(px(10.))
                .bg(theme::layer())
                .border_1()
                .border_color(theme::stroke())
                .child(assets::icon(Icon::History, 26., theme::ink2()))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(theme::ink())
                        .child("还没有打开记录"),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme::ink2())
                        .child("打开文件后会出现在这里"),
                )
                .into_any_element();
        }
        let entries = self.history.entries.clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, entry) in entries.iter().enumerate() {
            let icon = match entry.kind.as_str() {
                "image" => Icon::Image,
                "markdown" => Icon::Markdown,
                _ => Icon::Text,
            };
            let path = std::path::PathBuf::from(&entry.path);
            let time = History::format_time(entry.opened_at);
            rows.push(
                div()
                    .id(SharedString::from(format!("history-item-{i}")))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(px(8.))
                    .py(px(7.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::hover_strong()))
                    .child(assets::icon(icon, 15., theme::accent()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::ink())
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(entry.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme::ink2())
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(entry.path.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(theme::ink2())
                            .child(time),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if path.is_file() {
                            this.route_path(path.clone(), window, cx);
                            cx.notify();
                        }
                    }))
                    .into_any_element(),
            );
        }
        div()
            .id("history-scroll")
            .size_full()
            .rounded(px(10.))
            .bg(theme::layer())
            .border_1()
            .border_color(theme::stroke())
            .overflow_y_scroll()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(rows)
            .into_any_element()
    }

    fn render_panel(
        &mut self,
        id: PanelId,
        elevated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, icon): (String, Icon) = match id {
            PanelId::History => ("文件历史".to_string(), Icon::History),
            PanelId::Image => (self.manifests.image.name.clone(), Icon::Image),
            PanelId::Text => (self.manifests.text.name.clone(), Icon::Text),
            PanelId::Markdown => (self.manifests.markdown.name.clone(), Icon::Markdown),
        };
        let mut header = div()
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(7.))
            .px(px(12.))
            .bg(if elevated {
                theme::panel_bg()
            } else {
                theme::window_bg()
            })
            .border_b_1()
            .border_color(theme::stroke())
            .child(assets::icon(icon, 14., theme::ink2()))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::ink2())
                    .child(title),
            )
            .child(div().flex_1());
        if id == PanelId::History {
            header = header.child(
                div()
                    .id("history-clear")
                    .px(px(8.))
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(11.))
                    .text_color(theme::ink2())
                    .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
                    .child("清空")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.history.clear();
                        cx.notify();
                    })),
            );
        }
        let body: AnyElement = match id {
            PanelId::History => self.render_history_body(cx),
            PanelId::Image => self.render_image(window, cx),
            PanelId::Text => self.render_text(window, cx),
            PanelId::Markdown => self.render_markdown(window, cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(if elevated {
                theme::stroke_strong()
            } else {
                theme::stroke()
            })
            .bg(if elevated {
                theme::panel_bg()
            } else {
                theme::window_bg()
            })
            .overflow_hidden()
            .child(header)
            .child(div().flex_1().min_h_0().p(px(8.)).child(body))
            .into_any_element()
    }

    fn render_overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let file = self.current_file_name();
        let panel = match self.active {
            Tab::Image => self.manifests.image.name.clone(),
            Tab::Text => self.manifests.text.name.clone(),
            Tab::Markdown => self.manifests.markdown.name.clone(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .rounded(px(12.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .w(px(56.))
                    .h(px(56.))
                    .rounded(px(16.))
                    .bg(theme::accent().opacity(0.14))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(assets::icon(Icon::Brand, 28., theme::accent())),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::ink())
                    .child("工作台"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(theme::ink2())
                    .child(format!("当前文件「{file}」正在「{panel}」面板中显示")),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::ink2())
                    .child("可在 设置 → 布局 中启用 / 关闭各功能面板，并选择上 / 下 / 左 / 右停靠或悬浮"),
            )
            .child(
                div()
                    .id("overview-open-layout")
                    .mt(px(6.))
                    .h(px(32.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .bg(theme::accent().opacity(0.14))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::accent())
                    .hover(|s| s.bg(theme::accent().opacity(0.22)))
                    .child("打开布局设置")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.open_settings(window, cx, SettingsTab::Layout);
                    })),
            )
            .into_any_element()
    }
}


impl Render for OneSoft {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.render_title_bar(window, cx);
        let toolbar = self.render_toolbar(cx);
        let layout = cx.global::<Prefs>().layout;

        let mut top: Vec<PanelId> = Vec::new();
        let mut bottom: Vec<PanelId> = Vec::new();
        let mut left: Vec<PanelId> = Vec::new();
        let mut right: Vec<PanelId> = Vec::new();
        let mut floats: Vec<(PanelId, DockSide)> = Vec::new();
        for id in PanelId::ALL {
            let cfg = layout.panel(id);
            if !cfg.enabled {
                continue;
            }
            if cfg.mode == PanelMode::Floating {
                floats.push((id, cfg.side));
            } else {
                match cfg.side {
                    DockSide::Top => top.push(id),
                    DockSide::Bottom => bottom.push(id),
                    DockSide::Left => left.push(id),
                    DockSide::Right => right.push(id),
                }
            }
        }

        let left_strip = if left.is_empty() {
            None
        } else {
            let thickness = if left.iter().any(|id| !matches!(id, PanelId::History)) {
                400.
            } else {
                260.
            };
            let mut els: Vec<AnyElement> = Vec::new();
            for id in left {
                let el = self.render_panel(id, false, window, cx);
                els.push(div().flex_1().min_h_0().child(el).into_any_element());
            }
            Some(
                div()
                    .w(px(thickness))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(els),
            )
        };
        let right_strip = if right.is_empty() {
            None
        } else {
            let thickness = if right.iter().any(|id| !matches!(id, PanelId::History)) {
                400.
            } else {
                260.
            };
            let mut els: Vec<AnyElement> = Vec::new();
            for id in right {
                let el = self.render_panel(id, false, window, cx);
                els.push(div().flex_1().min_h_0().child(el).into_any_element());
            }
            Some(
                div()
                    .w(px(thickness))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(els),
            )
        };
        let top_strip = if top.is_empty() {
            None
        } else {
            let mut els: Vec<AnyElement> = Vec::new();
            for id in top {
                let el = self.render_panel(id, false, window, cx);
                els.push(div().flex_1().min_w_0().h_full().child(el).into_any_element());
            }
            Some(
                div()
                    .w_full()
                    .h(px(250.))
                    .flex_shrink_0()
                    .flex()
                    .gap(px(8.))
                    .children(els),
            )
        };
        let bottom_strip = if bottom.is_empty() {
            None
        } else {
            let mut els: Vec<AnyElement> = Vec::new();
            for id in bottom {
                let el = self.render_panel(id, false, window, cx);
                els.push(div().flex_1().min_w_0().h_full().child(el).into_any_element());
            }
            Some(
                div()
                    .w_full()
                    .h(px(250.))
                    .flex_shrink_0()
                    .flex()
                    .gap(px(8.))
                    .children(els),
            )
        };

        let active_panel = match self.active {
            Tab::Image => PanelId::Image,
            Tab::Text => PanelId::Text,
            Tab::Markdown => PanelId::Markdown,
        };
        let center: AnyElement = if layout.panel(active_panel).enabled {
            self.render_overview(cx)
        } else {
            match self.active {
                Tab::Image => self.render_image(window, cx),
                Tab::Text => self.render_text(window, cx),
                Tab::Markdown => self.render_markdown(window, cx),
            }
        };

        let mut middle_children: Vec<AnyElement> = Vec::new();
        if let Some(strip) = top_strip {
            middle_children.push(strip.into_any_element());
        }
        middle_children.push(div().flex_1().min_h_0().child(center).into_any_element());
        if let Some(strip) = bottom_strip {
            middle_children.push(strip.into_any_element());
        }
        let middle = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(middle_children);

        let mut content_children: Vec<AnyElement> = Vec::new();
        if let Some(strip) = left_strip {
            content_children.push(strip.into_any_element());
        }
        content_children.push(middle.into_any_element());
        if let Some(strip) = right_strip {
            content_children.push(strip.into_any_element());
        }

        let mut root = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .font_family(theme::FONT_UI)
            .text_size(px(13.))
            .text_color(theme::ink())
            .child(title)
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(12.))
                    .pb(px(12.))
                    .flex()
                    .gap(px(8.))
                    .children(content_children),
            );

        for (i, (id, side)) in floats.into_iter().enumerate() {
            let el = self.render_panel(id, true, window, cx);
            let (w, h) = match id {
                PanelId::History => (px(280.), px(340.)),
                _ => (px(500.), px(360.)),
            };
            let base = div().absolute().w(w).h(h);
            let pos = match side {
                DockSide::Top => base
                    .top(px(66. + i as f32 * 24.))
                    .left(px(280. + i as f32 * 24.)),
                DockSide::Bottom => base
                    .bottom(px(24. + i as f32 * 24.))
                    .left(px(280. + i as f32 * 24.)),
                DockSide::Left => base
                    .left(px(20. + i as f32 * 24.))
                    .top(px(92. + i as f32 * 24.)),
                DockSide::Right => base
                    .right(px(20. + i as f32 * 24.))
                    .top(px(92. + i as f32 * 24.)),
            };
            root = root.child(pos.child(el));
        }
        root.when(self.menu_open, |d| d.child(self.render_menu(cx)))
    }
}
