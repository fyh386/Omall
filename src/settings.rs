//! 设置窗口：文件关联 / 主题 / 功能插件市场 / 关于。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app;
use crate::assoc;
use crate::assets::{self, Icon};
use crate::manifest;
use crate::prefs::{DockSide, ImageWheelMode, PanelId, PanelMode, Prefs, ThemePref};
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Layout,
    Associations,
    Theme,
    Market,
    About,
}

pub struct SettingsView {
    pub tab: SettingsTab,
    pub prefs: Prefs,
    pub message: Option<String>,
    assoc_inputs: Vec<(&'static str, Entity<InputState>)>,
}

impl SettingsView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, tab: SettingsTab) -> Self {
        let prefs = cx.global::<Prefs>().clone();
        let assoc_inputs = assoc::FEATURES
            .iter()
            .map(|f| {
                let state = cx.new(|cx| InputState::new(window, cx));
                (f.key, state)
            })
            .collect();
        Self {
            tab,
            prefs,
            message: None,
            assoc_inputs,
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
        settings: Vec<AnyElement>,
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
            .when(!settings.is_empty(), |d| {
                d.child(
                    div()
                        .pt(px(2.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .children(settings),
                )
            })
            .into_any_element()
    }

    fn render_layout(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let prefs = cx.global::<Prefs>().clone();
        let layout = prefs.layout;
        let mut cards: Vec<AnyElement> = Vec::new();

        // ---- 文件历史栏 ----
        let hcfg = layout.history;
        let mut hist_controls: Vec<AnyElement> = Vec::new();
        for side in [DockSide::Top, DockSide::Bottom, DockSide::Left, DockSide::Right] {
            let active = hcfg.side == side;
            hist_controls.push(
                Self::seg_btn(
                    format!("layout-hist-side-{}", side.label()),
                    side.label(),
                    active,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.apply_prefs_change(cx, |p| p.layout.history.side = side);
                }))
                .into_any_element(),
            );
        }
        let hist_settings = vec![Self::setting_row("方位", hist_controls)];
        let mut mode_controls: Vec<AnyElement> = Vec::new();
        for mode in [PanelMode::Docked, PanelMode::Floating] {
            let active = hcfg.mode == mode;
            mode_controls.push(
                Self::seg_btn(
                    format!("layout-hist-mode-{}", mode.label()),
                    mode.label(),
                    active,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.apply_prefs_change(cx, |p| p.layout.history.mode = mode);
                }))
                .into_any_element(),
            );
        }
        let mut hist_settings = hist_settings;
        hist_settings.push(Self::setting_row("模式", mode_controls));
        cards.push(self.feature_card(
            cx,
            PanelId::History,
            "文件历史栏",
            "已打开文件的历史记录；数据保存在程序同级目录 history.json，可放在上 / 下 / 左 / 右四个方位，支持停靠或悬浮",
            hist_settings,
        ));

        // ---- 图像查看 ----
        let mut wheel_controls: Vec<AnyElement> = Vec::new();
        for (mode, id) in [
            (ImageWheelMode::Zoom, "layout-image-wheel-zoom"),
            (ImageWheelMode::PrevNext, "layout-image-wheel-nav"),
        ] {
            let active = prefs.image_wheel_mode == mode;
            wheel_controls.push(
                Self::seg_btn(id.to_string(), mode.label(), active)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.apply_prefs_change(cx, |p| p.image_wheel_mode = mode);
                    }))
                    .into_any_element(),
            );
        }
        cards.push(self.feature_card(
            cx,
            PanelId::Image,
            "图像查看",
            "图片 / PDF 页面查看、同级目录缩略图、拖拽打开与壁纸；白天主题自动跟随浅色样式",
            vec![Self::setting_row("滚轮操作", wheel_controls)],
        ));

        // ---- 文本编辑器 ----
        let mut threshold_controls: Vec<AnyElement> = Vec::new();
        for (label, kb) in [("512 KB", 512u32), ("1 MB", 1024), ("2 MB", 2048), ("4 MB", 4096)] {
            let active = prefs.text_large_threshold_kb == kb;
            threshold_controls.push(
                Self::seg_btn(format!("layout-text-threshold-{kb}"), label, active)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.apply_prefs_change(cx, |p| p.text_large_threshold_kb = kb);
                    }))
                    .into_any_element(),
            );
        }
        cards.push(self.feature_card(
            cx,
            PanelId::Text,
            "文本编辑器",
            "纯文本编辑 + 实时统计；达到阈值自动进入只读大文件极速模式（内存映射 + 稀疏行索引）",
            vec![Self::setting_row("大文件只读阈值", threshold_controls)],
        ));

        // ---- Markdown ----
        let mut md_controls: Vec<AnyElement> = Vec::new();
        for (label, edit, id) in [
            ("阅读", false, "layout-md-read"),
            ("编辑", true, "layout-md-edit"),
        ] {
            let active = prefs.markdown_default_edit == edit;
            md_controls.push(
                Self::seg_btn(id.to_string(), label, active)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.apply_prefs_change(cx, |p| p.markdown_default_edit = edit);
                    }))
                    .into_any_element(),
            );
        }
        cards.push(self.feature_card(
            cx,
            PanelId::Markdown,
            "Markdown",
            "大纲 + 阅读 / 编辑切换 + 衬线预览",
            vec![Self::setting_row("打开默认模式", md_controls)],
        ));

        // ---- Office 查看 ----
        let mut office_controls: Vec<AnyElement> = Vec::new();
        for (label, pct, id) in [
            ("小", 90u16, "layout-office-90"),
            ("标准", 100, "layout-office-100"),
            ("大", 110, "layout-office-110"),
            ("特大", 120, "layout-office-120"),
        ] {
            let active = prefs.office_font_scale_percent == pct;
            office_controls.push(
                Self::seg_btn(id.to_string(), label, active)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.apply_prefs_change(cx, |p| p.office_font_scale_percent = pct);
                    }))
                    .into_any_element(),
            );
        }
        cards.push(self.feature_card(
            cx,
            PanelId::Office,
            "Office 查看",
            "DOCX / XLSX / PPTX 内嵌预览；菜单栏「编辑」调用系统「打开方式」选择本机 Office 编辑软件（DOC / XLS / PPT 交给系统 Office）",
            vec![Self::setting_row("预览字号", office_controls)],
        ));

        // ---- 压缩包 ----
        let mut arc_controls: Vec<AnyElement> = Vec::new();
        for (label, on, id) in [
            ("开启", true, "layout-archive-preview-on"),
            ("关闭", false, "layout-archive-preview-off"),
        ] {
            let active = prefs.archive_preview_enabled == on;
            arc_controls.push(
                Self::seg_btn(id.to_string(), label, active)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.apply_prefs_change(cx, |p| p.archive_preview_enabled = on);
                    }))
                    .into_any_element(),
            );
        }
        cards.push(self.feature_card(
            cx,
            PanelId::Archive,
            "压缩包",
            "按目录层级查看 / 解压 / 新建压缩包（zip / 7z / tar / tar.gz / tar.xz / tar.zst / tar.bz2 等）",
            vec![Self::setting_row("右侧内嵌预览", arc_controls)],
        ));

        // ---- 媒体播放 ----
        let mut media_controls: Vec<AnyElement> = Vec::new();
        for (label, software, id) in [
            ("硬件解码优先", false, "layout-media-hw"),
            ("软件解码", true, "layout-media-sw"),
        ] {
            let active = prefs.media_software_decode == software;
            media_controls.push(
                Self::seg_btn(id.to_string(), label, active)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.apply_prefs_change(cx, |p| p.media_software_decode = software);
                    }))
                    .into_any_element(),
            );
        }
        cards.push(self.feature_card(
            cx,
            PanelId::Media,
            "媒体播放",
            "基于 mpv / libmpv 的音视频播放；可在播放栏临时切换解码方式，此处设置新打开媒体时的默认解码方式",
            vec![Self::setting_row("默认解码方式", media_controls)],
        ));

        // ---- 文件下载 ----
        let dir_text = prefs
            .download_dir
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "默认：用户下载文件夹".to_string());
        let choose_dir = div()
            .id("layout-download-dir")
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .cursor_pointer()
            .bg(theme::accent().opacity(0.14))
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::accent())
            .hover(|s| s.bg(theme::accent().opacity(0.22)))
            .child("更改目录")
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                let start = cx
                    .global::<Prefs>()
                    .download_dir
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .map(std::path::PathBuf::from);
                let mut dialog = rfd::FileDialog::new().set_title("选择默认下载保存目录");
                if let Some(dir) = start {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(dir) = dialog.pick_folder() {
                    let text = dir.to_string_lossy().to_string();
                    this.apply_prefs_change(cx, |p| p.download_dir = Some(text));
                    this.message = Some(format!("默认下载保存目录已更新：{}", dir.display()));
                    cx.notify();
                }
            }));
        let download_settings = vec![div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::ink2())
                    .flex_shrink_0()
                    .child("默认保存目录"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.5))
                    .text_color(theme::ink())
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(dir_text),
            )
            .child(choose_dir)
            .into_any_element()];
        cards.push(self.feature_card(
            cx,
            PanelId::Download,
            "文件下载",
            "HTTP 多连接分片、磁力 / 种子（BT）与 m3u8 视频下载：断点续传、限速、暂停 / 继续 / 停止与文件删除",
            download_settings,
        ));

        // ---- 文件管理 ----
        let mut files_controls: Vec<AnyElement> = Vec::new();
        for (label, show, id) in [
            ("显示", true, "layout-files-hidden-on"),
            ("隐藏", false, "layout-files-hidden-off"),
        ] {
            let active = prefs.files_show_hidden == show;
            files_controls.push(
                Self::seg_btn(id.to_string(), label, active)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.apply_prefs_change(cx, |p| p.files_show_hidden = show);
                    }))
                    .into_any_element(),
            );
        }
        cards.push(self.feature_card(
            cx,
            PanelId::Files,
            "文件管理",
            "Arke 风格本地文件管理器（默认首页）：侧栏收藏 / 回收站 / 暂存架 / 磁盘容量 / 多标签、多视图与 DOCX 预览",
            vec![Self::setting_row("默认显示隐藏文件", files_controls)],
        ));

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::page_header(
                "功能开关",
                "每个功能（包括文件历史栏）均可独立开启或关闭，并配置各自选项；修改立即生效并同步所有窗口。",
            ))
            .children(cards)
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(relative(1.7))
                    .text_color(theme::ink2())
                    .child("关闭某项功能后，打开对应类型文件时会提示前往此处重新开启。"),
            )
            .into_any_element()
    }

    fn render_associations(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut cards: Vec<AnyElement> = Vec::new();
        for f in assoc::FEATURES {
            let fkey = f.key;
            let exts = self.prefs.rules_for(fkey);
            let total = exts.len();
            let linked = exts.iter().filter(|e| assoc::is_ext_associated(f, e)).count();

            let mut chips: Vec<AnyElement> = Vec::new();
            for ext in &exts {
                let ext_rm = ext.clone();
                let is_linked = assoc::is_ext_associated(f, ext);
                chips.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.))
                        .h(px(26.))
                        .pl(px(9.))
                        .pr(px(4.))
                        .rounded(px(6.))
                        .bg(if is_linked {
                            theme::accent().opacity(0.14)
                        } else {
                            theme::hover_strong()
                        })
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(11.5))
                                .text_color(if is_linked {
                                    theme::accent()
                                } else {
                                    theme::ink2()
                                })
                                .child(format!(".{ext}")),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("assoc-rm-{fkey}-{ext}")))
                                .w(px(18.))
                                .h(px(18.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_size(px(13.))
                                .text_color(theme::ink2())
                                .hover(|s| {
                                    s.bg(theme::hover_strong()).text_color(theme::ink())
                                })
                                .child("×")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    let mut prefs = cx.global::<Prefs>().clone();
                                    let mut prevs = prefs.previous_defaults.clone();
                                    prefs.remove_assoc_rule(fkey, &ext_rm);
                                    let restore = assoc::feature(fkey)
                                        .map(|feat| assoc::restore_ext(feat, &ext_rm, &mut prevs));
                                    prefs.previous_defaults = prevs;
                                    let caps = assoc::refresh_capabilities(&prefs.assoc_rules);
                                    prefs.save();
                                    cx.set_global(prefs.clone());
                                    this.prefs = prefs;
                                    let mut msg = match restore {
                                        Some(Ok(())) => format!("已移除 .{ext_rm} 并恢复原关联"),
                                        Some(Err(e)) => format!("已移除 .{ext_rm}，但恢复原关联失败：{e}"),
                                        None => format!("已移除 .{ext_rm}"),
                                    };
                                    if let Err(e) = caps {
                                        msg.push_str(&format!("；刷新系统注册失败：{e}"));
                                    }
                                    this.message = Some(msg);
                                    cx.refresh_windows();
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
            }

            let input_entity = self
                .assoc_inputs
                .iter()
                .find(|(k, _)| *k == fkey)
                .map(|(_, e)| e.clone());
            let mut input_area: Vec<AnyElement> = Vec::new();
            if let Some(state) = input_entity {
                let state_for_add = state.clone();
                input_area.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .w(px(150.))
                                .child(
                                    Input::new(&state)
                                        .appearance(false)
                                        .bordered(true)
                                        .h(px(30.))
                                        .px(px(8.))
                                        .text_size(px(12.)),
                                ),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("assoc-add-{fkey}")))
                                .h(px(30.))
                                .px(px(11.))
                                .flex()
                                .items_center()
                                .rounded(px(7.))
                                .cursor_pointer()
                                .bg(theme::accent().opacity(0.14))
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::accent())
                                .hover(|s| s.bg(theme::accent().opacity(0.22)))
                                .child("添加")
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    let raw = state_for_add.read(cx).value().to_string();
                                    let mut prefs = cx.global::<Prefs>().clone();
                                    match prefs.add_assoc_rule(&raw, fkey) {
                                        Err(e) => {
                                            this.message = Some(e);
                                        }
                                        Ok(ext) => {
                                            let mut prevs = prefs.previous_defaults.clone();
                                            let res = assoc::feature(fkey).map(|feat| {
                                                assoc::associate_ext(feat, &ext, &mut prevs)
                                            });
                                            prefs.previous_defaults = prevs;
                                            let caps =
                                                assoc::refresh_capabilities(&prefs.assoc_rules);
                                            prefs.save();
                                            cx.set_global(prefs.clone());
                                            this.prefs = prefs;
                                            state_for_add.update(cx, |s, cx| {
                                                s.set_value("", window, cx)
                                            });
                                            let mut msg = match res {
                                                Some(Ok(true)) => {
                                                    format!("已添加 .{ext} 并设为默认打开方式")
                                                }
                                                Some(Ok(false)) => format!(
                                                    "已添加 .{ext}，但该格式正由 Windows 系统应用（如照片）占用，系统不允许程序静默替换；请打开系统「默认应用」设置选择 OneSoft，或在双击弹窗中勾选「始终使用此应用」"
                                                ),
                                                Some(Err(e)) => {
                                                    format!("已添加 .{ext}，但写入默认关联失败：{e}")
                                                }
                                                None => format!("已添加 .{ext}"),
                                            };
                                            if let Err(e) = caps {
                                                msg.push_str(&format!("；刷新系统注册失败：{e}"));
                                            }
                                            this.message = Some(msg);
                                        }
                                    }
                                    cx.refresh_windows();
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
            }

            let badge_text = if total == 0 {
                "未配置格式".to_string()
            } else {
                format!("已生效 {linked}/{total}")
            };
            let apply_btn = div()
                .id(SharedString::from(format!("assoc-apply-{fkey}")))
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .cursor_pointer()
                .flex_shrink_0()
                .bg(if total > 0 {
                    theme::accent().opacity(0.14)
                } else {
                    theme::hover_strong()
                })
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if total > 0 {
                    theme::accent()
                } else {
                    theme::ink2()
                })
                .child("全部设为默认")
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    let Some(feat) = assoc::feature(fkey) else {
                        return;
                    };
                    let mut prefs = cx.global::<Prefs>().clone();
                    let exts_now = prefs.rules_for(fkey);
                    if exts_now.is_empty() {
                        this.message = Some(format!("「{}」尚未配置任何扩展名", feat.title));
                        cx.notify();
                        return;
                    }
                    let mut prevs = prefs.previous_defaults.clone();
                    let res = assoc::associate_exts(feat, &exts_now, &mut prevs);
                    prefs.previous_defaults = prevs;
                    let caps = assoc::refresh_capabilities(&prefs.assoc_rules);
                    prefs.save();
                    cx.set_global(prefs.clone());
                    this.prefs = prefs;
                    let mut msg = match res {
                        Ok((n, 0)) => {
                            format!("已把「{}」的 {n} 个格式设为默认打开方式", feat.title)
                        }
                        Ok((n, w)) => {
                            let ok = n.saturating_sub(w);
                            let open_msg = match assoc::open_default_apps_settings() {
                                Ok(()) => "已打开系统「默认应用」设置，请选择 OneSoft 并设为默认（Windows 10：底部「按应用设置默认值」→ OneSoft；Windows 11：在 OneSoft 页面点击「设置默认值」）".to_string(),
                                Err(e) => format!("打开系统默认应用设置失败（{e}），请手动前往 设置 → 应用 → 默认应用 选择 OneSoft"),
                            };
                            format!(
                                "已把 {ok} 个格式设为默认；另有 {w} 个格式正由系统应用（如照片）占用，Windows 不允许程序静默替换。{open_msg}"
                            )
                        }
                        Err(e) => format!("设置默认失败：{e}"),
                    };
                    if let Err(e) = caps {
                        msg.push_str(&format!("；刷新系统注册失败：{e}"));
                    }
                    this.message = Some(msg);
                    cx.refresh_windows();
                    cx.notify();
                }));

            cards.push(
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
                                    .child(f.title),
                            )
                            .child(
                                div()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded_full()
                                    .bg(if linked > 0 {
                                        theme::accent().opacity(0.14)
                                    } else {
                                        theme::hover_strong()
                                    })
                                    .text_size(px(11.))
                                    .text_color(if linked > 0 {
                                        theme::accent()
                                    } else {
                                        theme::ink2()
                                    })
                                    .child(badge_text),
                            )
                            .child(div().flex_1())
                            .child(apply_btn),
                    )
                    .child(div().flex().flex_wrap().gap(px(6.)).children(chips))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .flex_wrap()
                            .children(input_area)
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(theme::ink2())
                                    .child("输入扩展名（如 webp），添加后立即设为默认；点击 × 移除并恢复原关联"),
                            ),
                    )
                    .into_any_element(),
            );
        }

        let mut page = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::page_header(
                "文件关联",
                "为每个功能自定义关联的扩展名；同一扩展名只能属于一个功能，冲突会被拒绝。",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .flex_wrap()
                    .child(
                        div()
                            .id("assoc-open-system")
                            .h(px(28.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .bg(theme::accent().opacity(0.14))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::accent())
                            .hover(|s| s.bg(theme::accent().opacity(0.22)))
                            .child("打开系统「默认应用」设置")
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                let caps = assoc::refresh_capabilities(&this.prefs.assoc_rules);
                                let mut msg = match assoc::open_default_apps_settings() {
                                    Ok(()) => "已打开系统「默认应用」设置：Windows 10 在底部「按应用设置默认值」选择 OneSoft；Windows 11 在 OneSoft 页面点击「设置默认值」".to_string(),
                                    Err(e) => format!("打开系统默认应用设置失败：{e}"),
                                };
                                if let Err(e) = caps {
                                    msg.push_str(&format!("；刷新系统注册失败：{e}"));
                                }
                                this.message = Some(msg);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::ink2())
                            .child("系统照片等受保护的默认应用需由你在系统设置中确认，程序无法静默替换"),
                    ),
            )
            .children(cards)
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(relative(1.7))
                    .text_color(theme::ink2())
                    .child("关联写入当前用户注册表（HKCU\\Software\\Classes + Windows 默认应用能力注册 + 通知资源管理器刷新）；未被系统应用占用的格式会直接生效，系统照片等受保护的默认应用需在系统「默认应用」中确认，或在双击弹窗中选择 OneSoft 并勾选「始终使用此应用」。"),
            );
        if let Some(msg) = &self.message {
            let is_err = msg.contains("失败") || msg.contains("冲突") || msg.contains("拒绝");
            let color = if is_err {
                theme::danger()
            } else {
                theme::accent()
            };
            page = page.child(div().text_size(px(12.)).text_color(color).child(msg.clone()));
        }
        page.into_any_element()
    }

    fn render_theme(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.prefs.theme;
        let options = [
            (
                ThemePref::Light,
                "白天",
                "全局采用暖纸面浅色样式，内联文本查看与 Markdown 阅读 / 编辑为截图的纸面色彩。",
                Icon::Sun,
            ),
            (
                ThemePref::Dark,
                "暗黑",
                "全局采用 Argus 暗色样式，文本查看与 Markdown 编辑同样保持暗色一致。",
                Icon::Moon,
            ),
        ];
        let mut cards: Vec<AnyElement> = Vec::new();
        for (pref, title, desc, icon) in options {
            let selected = current == pref;
            let is_light = pref == ThemePref::Light;
            let (pv_bg, pv_ink, pv_muted, pv_accent) = if is_light {
                (
                    theme::hex(0xfaf7f0),
                    theme::hex(0x26231d),
                    theme::hex(0x8c8475),
                    theme::hex(0xb45309),
                )
            } else {
                (
                    theme::hex(0x17191d),
                    theme::hex(0xe7e9ef),
                    theme::hex(0x4a5060),
                    theme::hex(0x4cc2ff),
                )
            };
            let preview = div()
                .w_full()
                .h(px(104.))
                .rounded(px(8.))
                .bg(pv_bg)
                .border_1()
                .border_color(theme::stroke())
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(
                    div()
                        .w(px(98.))
                        .h(px(9.))
                        .rounded_full()
                        .bg(pv_ink),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(5.))
                        .rounded_full()
                        .bg(pv_muted),
                )
                .child(
                    div()
                        .w(px(170.))
                        .h(px(5.))
                        .rounded_full()
                        .bg(pv_muted),
                )
                .child(
                    div()
                        .w(px(64.))
                        .h(px(6.))
                        .rounded_full()
                        .bg(pv_accent),
                );

            cards.push(
                div()
                    .id(SharedString::from(if is_light {
                        "theme-light"
                    } else {
                        "theme-dark"
                    }))
                    .w(px(286.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(14.))
                    .rounded(px(12.))
                    .bg(theme::card())
                    .border_1()
                    .border_color(if selected {
                        theme::accent()
                    } else {
                        theme::stroke()
                    })
                    .cursor_pointer()
                    .hover(|s| s.border_color(theme::accent()))
                    .child(preview)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(assets::icon(icon, 16., theme::accent()))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::ink())
                                    .child(title),
                            )
                            .child(div().flex_1())
                            .when(selected, |d| {
                                d.child(
                                    div()
                                        .px(px(8.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(theme::accent().opacity(0.14))
                                        .text_size(px(11.))
                                        .text_color(theme::accent())
                                        .child("当前使用"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(relative(1.7))
                            .text_color(theme::ink2())
                            .child(desc),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        let mut prefs = cx.global::<Prefs>().clone();
                        prefs.theme = pref;
                        prefs.save();
                        theme::set_dark(prefs.theme == ThemePref::Dark);
                        cx.set_global(prefs.clone());
                        this.prefs = prefs;
                        app::apply_component_theme(window, cx);
                        cx.refresh_windows();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(Self::page_header(
                "主题设置",
                "切换后立即生效并同步到所有窗口。",
            ))
            .child(div().flex().gap(px(14.)).children(cards))
            .into_any_element()
    }

    fn render_market(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let _ = cx;
        let builtin = manifest::load_builtin();
        let mut cards: Vec<AnyElement> = Vec::new();
        let enabled: [(Icon, &str, String, &str); 8] = [
            (
                Icon::Image,
                &builtin.image.name,
                builtin.image.version.clone(),
                &builtin.image.description,
            ),
            (
                Icon::Text,
                &builtin.text.name,
                builtin.text.version.clone(),
                &builtin.text.description,
            ),
            (
                Icon::Markdown,
                &builtin.markdown.name,
                builtin.markdown.version.clone(),
                &builtin.markdown.description,
            ),
            (
                Icon::Office,
                &builtin.office.name,
                builtin.office.version.clone(),
                &builtin.office.description,
            ),
            (
                Icon::Archive,
                &builtin.archive.name,
                builtin.archive.version.clone(),
                &builtin.archive.description,
            ),
            (
                Icon::Media,
                &builtin.media.name,
                builtin.media.version.clone(),
                &builtin.media.description,
            ),
            (
                Icon::Download,
                &builtin.download.name,
                builtin.download.version.clone(),
                &builtin.download.description,
            ),
            (
                Icon::Files,
                &builtin.files.name,
                builtin.files.version.clone(),
                &builtin.files.description,
            ),
        ];
        for (icon, name, version, desc) in enabled {
            cards.push(Self::market_card(
                icon,
                name,
                &format!("v{version}"),
                desc,
                "已启用",
                true,
            ));
        }
        let planned: [(Icon, &str, &str); 2] = [
            (Icon::Image, "图片格式转换", "PNG / JPEG / WebP 互转，本地完成"),
            (Icon::Link, "哈希校验", "本地计算 SHA-256 / SHA-512"),
        ];
        for (icon, name, desc) in planned {
            cards.push(Self::market_card(icon, name, "", desc, "规划中", false));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(Self::page_header(
                "功能插件市场",
                "所有工具以声明式插件接入：功能注册、文件类型与界面风格均由 manifest 声明。",
            ))
            .children(cards)
            .into_any_element()
    }

    fn market_card(
        icon: Icon,
        name: &str,
        version: &str,
        desc: &str,
        tag: &str,
        enabled: bool,
    ) -> AnyElement {
        let tag_bg = if enabled {
            theme::accent().opacity(0.14)
        } else {
            theme::hover_strong()
        };
        let tag_fg = if enabled {
            theme::accent()
        } else {
            theme::ink2()
        };
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .p(px(14.))
            .rounded(px(10.))
            .bg(theme::card())
            .border_1()
            .border_color(theme::stroke())
            .child(
                div()
                    .w(px(38.))
                    .h(px(38.))
                    .flex_shrink_0()
                    .rounded(px(10.))
                    .bg(theme::accent().opacity(0.14))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(assets::icon(icon, 18., theme::accent())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::ink())
                            .child(name.to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::ink2())
                            .child(desc.to_string()),
                    ),
            )
            .when(!version.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme::ink2())
                        .child(version.to_string()),
                )
            })
            .child(
                div()
                    .px(px(9.))
                    .py(px(3.))
                    .rounded_full()
                    .bg(tag_bg)
                    .text_size(px(11.))
                    .text_color(tag_fg)
                    .child(tag.to_string()),
            )
            .into_any_element()
    }

    fn render_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let _ = cx;
        let bullets = [
            "Rust + GPUI 原生绘制，不使用 WebView2",
            "主程序单文件绿色运行（媒体播放需同目录 libmpv-2.dll）",
            "插件以 manifest 声明命令、文件绑定、界面配置与风格 token",
            "本地优先：文件默认留在本机",
            "视觉基准参考 Argus / Arke 的开源实现思路",
        ];
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .pt(px(26.))
            .child(
                div()
                    .w(px(64.))
                    .h(px(64.))
                    .rounded(px(18.))
                    .bg(theme::accent().opacity(0.14))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(assets::icon(Icon::Brand, 32., theme::accent())),
            )
            .child(
                div()
                    .text_size(px(22.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::ink())
                    .child("OneSoft"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(theme::ink2())
                    .child(concat!(
                        "v",
                        env!("CARGO_PKG_VERSION"),
                        " · 一个入口，装下所有小工具"
                    )),
            )
            .child(
                div()
                    .mt(px(8.))
                    .w(px(520.))
                    .max_w_full()
                    .p(px(16.))
                    .rounded(px(10.))
                    .bg(theme::card())
                    .border_1()
                    .border_color(theme::stroke())
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(bullets.iter().map(|b| {
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(
                                div()
                                    .mt(px(7.))
                                    .w(px(5.))
                                    .h(px(5.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(theme::accent()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .line_height(relative(1.7))
                                    .text_color(theme::ink2())
                                    .child((*b).to_string()),
                            )
                            .into_any_element()
                    })),
            )
            .into_any_element()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.tab {
            SettingsTab::Layout => self.render_layout(cx),
            SettingsTab::Associations => self.render_associations(cx),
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
