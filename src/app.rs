use gpui_kit::component::input::InputEvent;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::assets::{self, Icon};
use crate::manifest::{self, BuiltinManifests};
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
            menu_open: false,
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
                    self.image.open_path(path);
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
                    self.text.open(path, window, cx);
                }
            }
            "text.save" => self.text.save(cx),
            "md.open" => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Markdown", &["md", "markdown", "mdown", "mkd", "txt"])
                    .pick_file()
                {
                    self.md.open(path, window, cx);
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
        let _ = cx;
        let file_name = self.current_file_name();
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

        let menu_fg = if self.menu_open {
            theme::accent()
        } else {
            theme::ink()
        };
        let menu_btn = div()
            .id("toolbar-menu-btn")
            .w(px(32.))
            .h(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .when(self.menu_open, |d| d.bg(theme::accent().opacity(0.14)))
            .hover(|s| s.bg(theme::hover_strong()))
            .child(assets::icon(Icon::Menu, 17., menu_fg))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.menu_open = !this.menu_open;
                cx.notify();
            }));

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
            .child(menu_btn)
            .child(
                div()
                    .w(px(1.))
                    .h(px(16.))
                    .mx(px(6.))
                    .bg(theme::stroke()),
            )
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
            (SettingsTab::Associations, "设置", Icon::Settings, "menu-settings"),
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
                    .top(px(74.))
                    .left(px(12.))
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
}

impl Render for OneSoft {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.render_title_bar(window, cx);
        let toolbar = self.render_toolbar(cx);
        let content = match self.active {
            Tab::Image => self.render_image(window, cx),
            Tab::Text => self.render_text(window, cx),
            Tab::Markdown => self.render_markdown(window, cx),
        };
        div()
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
                    .child(content),
            )
            .when(self.menu_open, |d| d.child(self.render_menu(cx)))
    }
}
