use super::*;

impl SettingsView {
    pub(super) fn render_layout(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
            "按目录层级查看 / 解压 / 新建压缩包（zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 等）",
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

        cards.push(self.feature_card(
            cx,
            PanelId::Ai,
            "AI 对话",
            "OpenAI 兼容 / Anthropic / Gemini 流式对话；服务地址、模型与 API Key 在左侧「AI 对话」页配置",
            Vec::new(),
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
}
