use super::*;
use crate::manifest::StyleOverride;

const HISTORY_SCOPE_OPTIONS: [(&str, &str); 7] = [
    ("image", "图像"),
    ("text", "文本"),
    ("markdown", "Markdown"),
    ("office", "Office"),
    ("archive", "压缩包"),
    ("media", "媒体"),
    ("download", "下载"),
];

const CONTEXT_MENU_OPTIONS: [(&str, &str); 28] = [
    ("files-ctx-open-dir", "打开文件夹"),
    ("files-ctx-omall-extract", "使用 omall 解压…"),
    ("files-ctx-system-open", "用系统默认程序打开"),
    ("files-ctx-open-with", "打开方式…"),
    ("files-ctx-assoc-add", "加入关联"),
    ("files-ctx-copy", "复制"),
    ("files-ctx-cut", "剪切"),
    ("files-ctx-rename", "重命名"),
    ("files-ctx-delete", "删除到回收站"),
    ("files-ctx-delete-permanent", "永久删除"),
    ("files-ctx-copy-other-pane", "复制到另一窗格"),
    ("files-ctx-move-other-pane", "移到另一窗格"),
    ("files-ctx-compress-zip", "压缩为 ZIP"),
    ("files-ctx-lockers", "查看占用"),
    ("files-ctx-unlock", "解除占用"),
    ("files-ctx-favorite", "加入收藏夹"),
    ("files-ctx-reveal", "在资源管理器中显示"),
    ("files-ctx-copy-path", "复制路径"),
    ("files-ctx-properties", "属性"),
    ("files-ctx-new-folder", "新建文件夹"),
    ("files-ctx-new-text", "新建文本文档"),
    ("files-ctx-blank-paste", "粘贴"),
    ("files-ctx-blank-refresh", "刷新"),
    ("files-ctx-blank-terminal", "在终端中打开"),
    ("files-ctx-recycle-restore", "还原"),
    ("files-ctx-recycle-restore-all", "还原全部"),
    ("files-ctx-recycle-delete", "永久删除"),
    ("files-ctx-recycle-empty", "清空回收站"),
];

fn normalize_hex_color(raw: &str) -> Result<String, String> {
    let v = raw.trim();
    let hex = v
        .strip_prefix('#')
        .ok_or_else(|| format!("需要 #RRGGBB 颜色值：{v}"))?;
    if !(hex.len() == 3 || hex.len() == 6) || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("需要 #RRGGBB 颜色值：{v}"));
    }
    let full = if hex.len() == 3 {
        hex.chars().flat_map(|c| [c, c]).collect::<String>()
    } else {
        hex.to_string()
    };
    Ok(format!("#{}", full.to_ascii_uppercase()))
}

fn labeled_input(label: &'static str, state: &Entity<InputState>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(theme::space_xs())
        .child(
            div()
                .text_size(theme::text_meta())
                .text_color(theme::ink2())
                .child(crate::i18n::t(label)),
        )
        .child(
            div().h(px(32.)).flex().items_center().child(
                Input::new(state)
                    .appearance(false)
                    .bordered(true)
                    .w_full()
                    .h(px(32.))
                    .px(px(9.))
                    .text_size(theme::text_ui()),
            ),
        )
        .into_any_element()
}

fn action_btn(id: String, label: &'static str) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::radius_xs())
        .cursor_pointer()
        .bg(theme::panel_bg())
        .border_1()
        .border_color(theme::stroke())
        .text_size(theme::text_meta())
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::ink())
        .hover(|s| s.bg(theme::card()))
        .child(crate::i18n::t(label))
}

impl SettingsView {
    fn feature_name(pid: PanelId) -> &'static str {
        match pid {
            PanelId::History => "文件历史栏",
            PanelId::Image => "图像查看",
            PanelId::Text => "文本编辑器",
            PanelId::Markdown => "Markdown",
            PanelId::Office => "Office 查看",
            PanelId::Archive => "压缩包",
            PanelId::Media => "媒体播放",
            PanelId::Download => "下载",
            PanelId::Files => "文件管理",
            PanelId::Ai => "AI 对话",
            PanelId::Clean => "系统清理",
            PanelId::Notes => "记事本",
            PanelId::Monitor => "系统监控",
            PanelId::Clipboard => "剪贴板",
            PanelId::Desktop => "桌面整理",
            PanelId::Recommend => "软件推荐",
        }
    }

    fn feature_desc(pid: PanelId) -> &'static str {
        match pid {
            PanelId::History => {
                "已打开文件的历史记录；数据保存在程序同级目录 history.json，可放在上 / 下 / 左 / 右四个方位，支持停靠或悬浮"
            }
            PanelId::Image => {
                "图片 / PDF 页面查看、同级目录缩略图、拖拽打开与壁纸；白天主题自动跟随浅色样式"
            }
            PanelId::Text => {
                "纯文本编辑 + 实时统计；达到阈值自动进入只读大文件极速模式（内存映射 + 稀疏行索引）"
            }
            PanelId::Markdown => "大纲 + 阅读 / 编辑切换 + 衬线预览",
            PanelId::Office => {
                "DOCX / XLSX / PPTX 内嵌预览；菜单栏「编辑」调用系统「打开方式」选择本机 Office 编辑软件（DOC / XLS / PPT 交给系统 Office）"
            }
            PanelId::Archive => {
                "按目录层级查看 / 解压 / 新建压缩包（zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / lz4 / iso / cab / deb / rpm / cpio 等），限额配置位于 %APPDATA%\\omall\\archive_limits.json"
            }
            PanelId::Media => {
                "基于 mpv / libmpv 的音视频播放；可在播放栏临时切换解码方式，此处设置新打开媒体时的默认解码方式"
            }
            PanelId::Download => {
                "HTTP 多连接分片、磁力 / 种子（BT）与 m3u8 视频下载：断点续传、限速、暂停 / 继续 / 停止与文件删除；支持代理、Cookie 与自定义请求头"
            }
            PanelId::Files => {
                "Arke 风格本地文件管理器（默认首页）：侧栏收藏 / 直达 / 回收站 / 磁盘容量 / 多标签、多视图与 DOCX 预览"
            }
            PanelId::Ai => {
                "OpenAI 兼容 / Anthropic / Gemini 流式对话；服务地址、模型与 API Key 在左侧「AI 对话」页配置"
            }
            PanelId::Clean => {
                "无需管理员权限的用户级系统清理：临时文件、浏览器 / AI 工具 / 社交软件缓存、GPU 着色器缓存与崩溃转储"
            }
            PanelId::Notes => {
                "Obsidian 风格 Markdown 记事本：层级目录树、新建 / 删除 / 重命名与实时保存"
            }
            PanelId::Monitor => {
                "Argus Network 风格端口占用页与系统信息页：查看 TCP / UDP 端口占用、系统与硬件信息（标准用户权限，无需管理员）；内置任务栏 CPU / 内存 / 网速实时监控设置"
            }
            PanelId::Clipboard => {
                "本地剪贴板历史：自动记录文本、链接、图片与文件列表，支持搜索、置顶、删除与一键复制回剪贴板；完整遵守 Windows 隐私排除格式"
            }
            PanelId::Desktop => {
                "原生复刻 PecoFence 的桌面整理：栅栏浮窗收纳桌面图标、文件夹门户、智能栅栏、自动整理规则、标签页与布局快照备份；显示栅栏期间自动隐藏 Windows 桌面图标，退出或关闭功能时恢复"
            }
            PanelId::Recommend => {
                "精选近期值得关注的轻量原生 Windows 软件（ibisOffice、Argus、LightC、DBX、Electerm、Arke）及当前最新版，支持一键打开项目主页与下载最新安装包"
            }
        }
    }

    fn supports_style(pid: PanelId) -> bool {
        matches!(
            pid,
            PanelId::Image
                | PanelId::Text
                | PanelId::Markdown
                | PanelId::Office
                | PanelId::Archive
                | PanelId::Media
                | PanelId::Download
                | PanelId::Ai
                | PanelId::Clean
        )
    }

    pub(super) fn open_feature_detail(
        &mut self,
        pid: PanelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.feature_detail = Some(pid);
        self.message = None;
        let prefs = cx.global::<Prefs>().clone();
        let text = prefs
            .feature_styles
            .get(pid.key())
            .map(|o| serde_json::to_string_pretty(o).unwrap_or_default())
            .unwrap_or_default();
        self.style_editor
            .update(cx, |state, cx| state.set_value(&text, window, cx));
        cx.notify();
    }

    fn close_feature_detail(&mut self, cx: &mut Context<Self>) {
        self.feature_detail = None;
        self.message = None;
        cx.notify();
    }

    pub(super) fn choice_row<T: Copy + PartialEq + Send + 'static>(
        cx: &mut Context<Self>,
        label: &'static str,
        id_prefix: &'static str,
        current: T,
        options: &[(T, &'static str)],
        apply: fn(&mut Prefs, T),
    ) -> AnyElement {
        let mut controls: Vec<AnyElement> = Vec::new();
        for (i, (value, text)) in options.iter().enumerate() {
            let active = current == *value;
            let value = *value;
            controls.push(
                Self::seg_btn(format!("{id_prefix}-{i}"), text, active)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.apply_prefs_change(cx, |p| apply(p, value));
                    }))
                    .into_any_element(),
            );
        }
        Self::setting_row(label, vec![Self::seg_group(controls)])
    }

    fn detail_section(title: &'static str, children: Vec<AnyElement>) -> AnyElement {
        crate::ui::card()
            .w_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .w_full()
                    .px(px(20.))
                    .py(px(13.))
                    .bg(theme::card())
                    .border_b_1()
                    .border_color(theme::stroke())
                    .text_size(theme::text_body())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::ink())
                    .child(crate::i18n::t(title)),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(theme::space_sm())
                    .px(px(20.))
                    .pt(px(2.))
                    .pb(px(6.))
                    .children(children),
            )
            .into_any_element()
    }

    pub(super) fn render_layout(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(pid) = self.feature_detail {
            return self.render_feature_detail(pid, cx);
        }
        let window_prefs = cx.global::<Prefs>().clone();
        let order = [
            PanelId::History,
            PanelId::Image,
            PanelId::Text,
            PanelId::Markdown,
            PanelId::Office,
            PanelId::Archive,
            PanelId::Media,
            PanelId::Download,
            PanelId::Files,
            PanelId::Ai,
            PanelId::Clean,
            PanelId::Notes,
            PanelId::Monitor,
            PanelId::Clipboard,
            PanelId::Desktop,
            PanelId::Recommend,
        ];
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut iter = order.into_iter();
        loop {
            let Some(first) = iter.next() else {
                break;
            };
            let second = iter.next();
            let card_a = self.feature_card(
                cx,
                first,
                Self::feature_name(first),
                Self::feature_desc(first),
            );
            let card_b = second.map(|pid| {
                self.feature_card(cx, pid, Self::feature_name(pid), Self::feature_desc(pid))
            });
            let mut row = div()
                .w_full()
                .flex()
                .items_stretch()
                .gap(theme::space_md())
                .child(div().flex_1().min_w_0().child(card_a));
            if let Some(card_b) = card_b {
                row = row.child(div().flex_1().min_w_0().child(card_b));
            } else {
                row = row.child(div().flex_1().min_w_0());
            }
            rows.push(row.into_any_element());
        }
        div()
            .flex()
            .flex_col()
            .gap(theme::space_md())
            .children(rows)
            .child(
                div().pt(px(6.)).child(Self::detail_section(
                    "窗口行为",
                    vec![
                        Self::choice_row(
                            cx,
                            "点击关闭按钮时",
                            "layout-close-action",
                            window_prefs.close_action,
                            &[
                                (CloseAction::Ask, "每次询问"),
                                (CloseAction::MinimizeToTray, "最小化到任务栏"),
                                (CloseAction::Exit, "直接退出"),
                            ],
                            |p, v| p.close_action = v,
                        ),
                        div()
                            .pb(px(10.))
                            .text_size(theme::text_meta())
                            .line_height(relative(1.65))
                            .text_color(theme::ink2())
                            .child(crate::i18n::t("选择「每次询问」时，点击关闭按钮会弹出提示，可勾选「下次不再提醒」记住本次选择；选择「最小化到任务栏」后窗口隐藏到任务栏通知区域，点击托盘图标可恢复。"))
                            .into_any_element(),
                    ],
                ))
            )
            .child(
                div()
                    .text_size(theme::text_meta())
                    .line_height(relative(1.7))
                    .text_color(theme::ink2())
                    .child(crate::i18n::t("关闭某项功能后，打开对应类型文件时会提示前往此处重新开启。")),
            )
            .into_any_element()
    }

    fn render_feature_detail(&mut self, pid: PanelId, cx: &mut Context<Self>) -> AnyElement {
        let prefs = cx.global::<Prefs>().clone();
        let enabled = prefs.layout.panel(pid).enabled;
        let name = Self::feature_name(pid);
        let desc = Self::feature_desc(pid);
        let (t_bg, t_fg, t_border, t_label) = if enabled {
            (
                theme::panel_bg(),
                theme::ink(),
                theme::stroke(),
                "关闭该功能",
            )
        } else {
            (
                theme::success(),
                theme::hex(0xffffff),
                theme::success(),
                "开启该功能",
            )
        };
        let back_btn = div()
            .id("layout-detail-back")
            .flex()
            .items_center()
            .gap(px(5.))
            .h(px(28.))
            .px(theme::space_sm())
            .rounded(theme::radius_xs())
            .cursor_pointer()
            .text_size(theme::text_meta())
            .text_color(theme::ink2())
            .hover(|s| s.bg(theme::hover_strong()).text_color(theme::ink()))
            .child(assets::icon(Icon::Prev, 12., theme::ink2()))
            .child(crate::i18n::t("返回功能开关"))
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.close_feature_detail(cx);
            }));
        let toggle_btn = div()
            .id(SharedString::from(format!(
                "layout-detail-toggle-{}",
                pid.key()
            )))
            .flex()
            .items_center()
            .justify_center()
            .h(px(30.))
            .px(px(13.))
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(t_border)
            .cursor_pointer()
            .text_size(theme::text_ui())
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
            }));

        let mut sections: Vec<AnyElement> = Vec::new();
        let settings = self.feature_settings(pid, &prefs, cx);
        if !settings.is_empty() {
            sections.push(Self::detail_section("功能设置", settings));
        }
        let layout_rows = Self::feature_layout_settings(pid, &prefs, cx);
        if !layout_rows.is_empty() {
            sections.push(Self::detail_section("布局", layout_rows));
        }
        if Self::supports_style(pid) {
            sections.push(self.style_section(pid, cx));
        }
        if let Some(msg) = self.message.clone() {
            sections.push(
                div()
                    .text_size(theme::text_meta())
                    .text_color(theme::accent())
                    .child(msg)
                    .into_any_element(),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .child(back_btn)
                    .child(div().flex_1())
                    .child(toggle_btn),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::ink())
                            .child(crate::i18n::t(name)),
                    )
                    .child(
                        div()
                            .max_w(px(720.))
                            .text_size(theme::text_ui())
                            .line_height(relative(1.6))
                            .text_color(theme::ink2())
                            .child(crate::i18n::s(desc)),
                    ),
            )
            .children(sections)
            .into_any_element()
    }

    fn feature_settings(
        &mut self,
        pid: PanelId,
        prefs: &Prefs,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match pid {
            PanelId::Desktop => {
                let handle = cx.global::<crate::views::desktop::DesktopHandle>().clone();
                let (settings, active, item_count, hidden_all) = handle.snapshot();
                let mut rows: Vec<AnyElement> = Vec::new();
                rows.push(Self::setting_row(
                    "桌面栅栏",
                    vec![
                        Self::seg_btn(
                            "layout-desktop-show-fences-on".into(),
                            "显示桌面栅栏",
                            settings.show_fence_windows,
                        )
                        .on_click({
                            let handle = handle.clone();
                            cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                handle.update_settings(|s| s.show_fence_windows = true);
                                cx.refresh_windows();
                                cx.notify();
                                let _ = this;
                            })
                        })
                        .into_any_element(),
                        Self::seg_btn(
                            "layout-desktop-show-fences-off".into(),
                            "暂停显示桌面栅栏",
                            !settings.show_fence_windows,
                        )
                        .on_click({
                            let handle = handle.clone();
                            cx.listener(move |_this, _: &ClickEvent, _window, cx| {
                                handle.update_settings(|s| s.show_fence_windows = false);
                                cx.refresh_windows();
                                cx.notify();
                            })
                        })
                        .into_any_element(),
                        action_btn(
                            "layout-desktop-hide-all".into(),
                            if hidden_all {
                                "显示全部栅栏"
                            } else {
                                "隐藏全部栅栏"
                            },
                        )
                        .on_click({
                            let handle = handle.clone();
                            cx.listener(move |_this, _: &ClickEvent, _window, cx| {
                                handle.toggle_hidden_all();
                                cx.refresh_windows();
                                cx.notify();
                            })
                        })
                        .into_any_element(),
                    ],
                ));
                rows.push(Self::setting_row(
                    "自动整理规则",
                    vec![
                        Self::seg_btn(
                            "layout-desktop-auto-rules-on".into(),
                            "开启",
                            settings.auto_apply_rules,
                        )
                        .on_click({
                            let handle = handle.clone();
                            cx.listener(move |_this, _: &ClickEvent, _window, cx| {
                                handle.update_settings(|s| s.auto_apply_rules = true);
                                cx.refresh_windows();
                                cx.notify();
                            })
                        })
                        .into_any_element(),
                        Self::seg_btn(
                            "layout-desktop-auto-rules-off".into(),
                            "关闭",
                            !settings.auto_apply_rules,
                        )
                        .on_click({
                            let handle = handle.clone();
                            cx.listener(move |_this, _: &ClickEvent, _window, cx| {
                                handle.update_settings(|s| s.auto_apply_rules = false);
                                cx.refresh_windows();
                                cx.notify();
                            })
                        })
                        .into_any_element(),
                    ],
                ));
                rows.push(
                    div()
                        .text_size(theme::text_meta())
                        .line_height(relative(1.65))
                        .text_color(theme::ink2())
                        .child(crate::i18n::s(&format!(
                            "当前状态：{} · 桌面项 {} · 显示栅栏期间自动隐藏 Windows 桌面图标，退出、关闭功能或隐藏全部栅栏时恢复；栅栏、规则、智能栅栏、快照与备份请在主窗口「桌面整理」页管理。",
                            if active { "运行中" } else { "未激活" },
                            item_count
                        )))
                        .into_any_element(),
                );
                rows
            }
            PanelId::Recommend => Vec::new(),
            PanelId::History => {
                let mut rows = vec![
                    Self::choice_row(
                        cx,
                        "方位",
                        "layout-hist-side",
                        prefs.layout.history.side,
                        &[
                            (DockSide::Top, "上"),
                            (DockSide::Bottom, "下"),
                            (DockSide::Left, "左"),
                            (DockSide::Right, "右"),
                        ],
                        |p, v| p.layout.history.side = v,
                    ),
                    Self::choice_row(
                        cx,
                        "模式",
                        "layout-hist-mode",
                        prefs.layout.history.mode,
                        &[(PanelMode::Docked, "停靠"), (PanelMode::Floating, "悬浮")],
                        |p, v| p.layout.history.mode = v,
                    ),
                    Self::choice_row(
                        cx,
                        "默认固定展开",
                        "layout-hist-pinned",
                        prefs.history_pinned,
                        &[(true, "开启"), (false, "关闭")],
                        |p, v| p.history_pinned = v,
                    ),
                ];
                let mut scope: Vec<AnyElement> = Vec::new();
                for (key, label) in HISTORY_SCOPE_OPTIONS {
                    let active = prefs.history_applies_to(key);
                    let label = crate::i18n::t(label);
                    let text = if active {
                        format!("✓ {label}")
                    } else {
                        label.to_string()
                    };
                    scope.push(
                        Self::seg_btn(format!("layout-hist-scope-{key}"), &text, active)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.apply_prefs_change(cx, move |p| {
                                    p.toggle_history_scope(key);
                                });
                            }))
                            .into_any_element(),
                    );
                }
                rows.push(Self::setting_row("应用到", scope));
                rows.push(
                    div()
                        .text_size(theme::text_meta())
                        .line_height(relative(1.65))
                        .text_color(theme::ink2())
                        .child(crate::i18n::t("点击切换；未勾选的功能不显示文件历史栏。文件管理、记事本、AI 对话与系统清理等工具页不参与。"))
                        .into_any_element(),
                );
                rows
            }
            PanelId::Image => vec![
                Self::choice_row(
                    cx,
                    "滚轮操作",
                    "layout-image-wheel",
                    prefs.image_wheel_mode,
                    &[
                        (ImageWheelMode::Zoom, "缩放"),
                        (ImageWheelMode::PrevNext, "上一张 / 下一张"),
                    ],
                    |p, v| p.image_wheel_mode = v,
                ),
                Self::choice_row(
                    cx,
                    "同级图片栏固定",
                    "layout-image-gallery-pinned",
                    prefs.image_gallery_pinned,
                    &[(true, "固定展开"), (false, "自动隐藏")],
                    |p, v| p.image_gallery_pinned = v,
                ),
            ],
            PanelId::Text => vec![
                Self::choice_row(
                    cx,
                    "大文件只读阈值",
                    "layout-text-threshold",
                    prefs.text_large_threshold_kb,
                    &[
                        (512u32, "512 KB"),
                        (1024, "1 MB"),
                        (2048, "2 MB"),
                        (4096, "4 MB"),
                    ],
                    |p, v| p.text_large_threshold_kb = v,
                ),
                Self::choice_row(
                    cx,
                    "JSON 只读阈值",
                    "layout-json-threshold",
                    prefs.json_large_threshold_kb,
                    &[
                        (256u32, "256 KB"),
                        (512, "512 KB"),
                        (1024, "1 MB"),
                        (2048, "2 MB"),
                    ],
                    |p, v| p.json_large_threshold_kb = v,
                ),
            ],
            PanelId::Markdown => {
                let mode_val: u8 = if prefs.markdown_default_split {
                    2
                } else if prefs.markdown_default_edit {
                    1
                } else {
                    0
                };
                vec![Self::choice_row(
                    cx,
                    "打开默认模式",
                    "layout-md",
                    mode_val,
                    &[(0u8, "阅读"), (1, "编辑"), (2, "分栏")],
                    |p, v| {
                        p.markdown_default_split = v == 2;
                        p.markdown_default_edit = v == 1;
                    },
                )]
            }
            PanelId::Office => vec![Self::choice_row(
                cx,
                "预览字号",
                "layout-office",
                prefs.office_font_scale_percent,
                &[(90u16, "小"), (100, "标准"), (110, "大"), (120, "特大")],
                |p, v| p.office_font_scale_percent = v,
            )],
            PanelId::Archive => vec![Self::choice_row(
                cx,
                "右侧内嵌预览",
                "layout-archive-preview",
                prefs.archive_preview_enabled,
                &[(true, "开启"), (false, "关闭")],
                |p, v| p.archive_preview_enabled = v,
            )],
            PanelId::Media => {
                let mut rows = vec![
                    Self::choice_row(
                        cx,
                        "默认解码方式",
                        "layout-media-decode",
                        prefs.media_software_decode,
                        &[(false, "硬件解码优先"), (true, "软件解码")],
                        |p, v| p.media_software_decode = v,
                    ),
                    Self::choice_row(
                        cx,
                        "默认音量",
                        "layout-media-volume",
                        prefs.media_volume,
                        &[
                            (30.0f64, "30%"),
                            (50.0, "50%"),
                            (75.0, "75%"),
                            (100.0, "100%"),
                        ],
                        |p, v| p.media_volume = v,
                    ),
                ];
                let path_state = self.media_mpv_path.clone();
                let path_input = div()
                    .w(px(360.))
                    .h(px(32.))
                    .px(theme::space_sm())
                    .flex()
                    .items_center()
                    .rounded(theme::radius_sm())
                    .border_1()
                    .border_color(theme::stroke())
                    .bg(theme::window_bg())
                    .child(
                        Input::new(&path_state)
                            .appearance(false)
                            .bordered(false)
                            .w_full()
                            .text_size(theme::text_meta()),
                    );
                let pick_btn = action_btn("layout-media-mpv-pick".into(), "选择 DLL").on_click(
                    cx.listener(|_this, _: &ClickEvent, window, cx| {
                        crate::dialog::pick_file(
                            window,
                            cx,
                            |dialog| dialog.add_filter("libmpv", &["dll"]),
                            |picked, this, window, cx| {
                                let Some(path) = picked else {
                                    return;
                                };
                                let raw = path.to_string_lossy().to_string();
                                this.media_mpv_path.update(cx, |state, cx| {
                                    state.set_value(&raw, window, cx);
                                });
                                let stored = raw.clone();
                                this.apply_prefs_change(cx, move |p| {
                                    p.media_libmpv_path = Some(stored);
                                });
                                this.message =
                                    Some(format!("libmpv 路径已保存：{}", path.display()));
                                cx.notify();
                            },
                        );
                    }),
                );
                let save_btn = action_btn("layout-media-mpv-save".into(), "保存路径").on_click(
                    cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let raw = this.media_mpv_path.read(cx).value().trim().to_string();
                        let stored = if raw.is_empty() { None } else { Some(raw) };
                        this.apply_prefs_change(cx, move |p| {
                            p.media_libmpv_path = stored;
                        });
                        this.message = Some("libmpv 路径已保存".into());
                        cx.notify();
                    }),
                );
                let clear_btn = action_btn("layout-media-mpv-clear".into(), "清除").on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.media_mpv_path.update(cx, |state, cx| {
                            state.set_value("", window, cx);
                        });
                        this.apply_prefs_change(cx, |p| {
                            p.media_libmpv_path = None;
                        });
                        this.message = Some("已清除 libmpv 路径，将使用自动查找".into());
                        cx.notify();
                    }),
                );
                rows.push(Self::setting_row(
                    "libmpv 路径",
                    vec![
                        path_input.into_any_element(),
                        pick_btn.into_any_element(),
                        save_btn.into_any_element(),
                        clear_btn.into_any_element(),
                    ],
                ));
                rows.push(
                    div()
                        .text_size(theme::text_meta())
                        .line_height(relative(1.65))
                        .text_color(theme::ink2())
                        .child("可指定 libmpv-2.dll 文件或其所在目录；留空时依次查找 OMALL_MPV_DLL、程序同目录与 mpv 子目录。修改后对后续加载生效。")
                        .into_any_element(),
                );
                rows
            }
            PanelId::Download => self.download_settings(cx),
            PanelId::Files => {
                let mut rows = vec![Self::choice_row(
                    cx,
                    "默认显示隐藏文件",
                    "layout-files-hidden",
                    prefs.files_show_hidden,
                    &[(true, "显示"), (false, "隐藏")],
                    |p, v| p.files_show_hidden = v,
                )];
                let mut menu_controls: Vec<AnyElement> = Vec::new();
                for (id, label) in CONTEXT_MENU_OPTIONS {
                    let enabled = prefs.context_menu_enabled(id);
                    let label = crate::i18n::t(label);
                    let text = if enabled {
                        format!("✓ {label}")
                    } else {
                        label.to_string()
                    };
                    menu_controls.push(
                        Self::seg_btn(format!("layout-ctx-{id}"), &text, enabled)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.apply_prefs_change(cx, move |p| {
                                    p.toggle_context_menu_item(id);
                                });
                            }))
                            .into_any_element(),
                    );
                }
                rows.push(Self::setting_row("右键菜单", menu_controls));
                rows.push(
                    div()
                        .text_size(theme::text_meta())
                        .line_height(relative(1.65))
                        .text_color(theme::ink2())
                        .child("点击切换；未勾选的项目不会出现在文件管理右键菜单中。")
                        .into_any_element(),
                );
                rows
            }
            PanelId::Notes => vec![Self::choice_row(
                cx,
                "Markdown 目录导航",
                "layout-notes-outline",
                prefs.notes_show_outline,
                &[(true, "显示"), (false, "隐藏")],
                |p, v| p.notes_show_outline = v,
            )],
            PanelId::Clean => Vec::new(),
            PanelId::Clipboard => vec![
                Self::choice_row(
                    cx,
                    "最大保留条数",
                    "layout-clipboard-limit",
                    prefs.clipboard_history_limit,
                    &[
                        (50usize, "50 条"),
                        (100, "100 条"),
                        (200, "200 条"),
                        (500, "500 条"),
                    ],
                    |p, v| p.clipboard_history_limit = v,
                ),
                Self::choice_row(
                    cx,
                    "记录图片",
                    "layout-clipboard-images",
                    prefs.clipboard_capture_images,
                    &[(true, "开启"), (false, "关闭")],
                    |p, v| p.clipboard_capture_images = v,
                ),
                Self::choice_row(
                    cx,
                    "记录文件列表",
                    "layout-clipboard-files",
                    prefs.clipboard_capture_files,
                    &[(true, "开启"), (false, "关闭")],
                    |p, v| p.clipboard_capture_files = v,
                ),
                Self::choice_row(
                    cx,
                    "过滤敏感文本",
                    "layout-clipboard-secrets",
                    prefs.clipboard_filter_secrets,
                    &[(true, "开启"), (false, "关闭")],
                    |p, v| p.clipboard_filter_secrets = v,
                ),
            ],
            PanelId::Monitor => {
                let mut rows = vec![
                    Self::choice_row(
                        cx,
                        "任务栏监控",
                        "layout-monitor-taskbar",
                        prefs.layout.taskbar.enabled,
                        &[(true, "开启"), (false, "关闭")],
                        |p, v| p.layout.taskbar.enabled = v,
                    ),
                    Self::setting_row(
                        "端口占用",
                        vec![
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(theme::text_meta())
                                .line_height(relative(1.6))
                                .text_color(theme::ink2())
                                .child(crate::i18n::t(
                                    "主页面含「端口占用」「系统信息」两个页签：端口表每 2 秒自动刷新；系统信息首次进入时采集系统与硬件信息并支持手动刷新；离开页面或关闭功能后停止采集。",
                                ))
                                .into_any_element(),
                        ],
                    ),
                    Self::choice_row(
                        cx,
                        "显示 CPU",
                        "layout-taskbar-cpu",
                        prefs.taskbar_monitor.show_cpu,
                        &[(true, "显示"), (false, "隐藏")],
                        |p, v| p.taskbar_monitor.show_cpu = v,
                    ),
                    Self::choice_row(
                        cx,
                        "显示内存",
                        "layout-taskbar-memory",
                        prefs.taskbar_monitor.show_memory,
                        &[(true, "显示"), (false, "隐藏")],
                        |p, v| p.taskbar_monitor.show_memory = v,
                    ),
                    Self::choice_row(
                        cx,
                        "显示网速",
                        "layout-taskbar-network",
                        prefs.taskbar_monitor.show_network,
                        &[(true, "显示"), (false, "隐藏")],
                        |p, v| p.taskbar_monitor.show_network = v,
                    ),
                    Self::choice_row(
                        cx,
                        "刷新间隔",
                        "layout-taskbar-interval",
                        prefs.taskbar_monitor.interval_ms,
                        &[(1000u64, "1 秒"), (2000, "2 秒"), (5000, "5 秒")],
                        |p, v| p.taskbar_monitor.interval_ms = v,
                    ),
                ];
                let font_state = self.taskbar_font.clone();
                let cpu_state = self.taskbar_cpu_color.clone();
                let mem_state = self.taskbar_memory_color.clone();
                let net_state = self.taskbar_network_color.clone();
                rows.push(labeled_input(
                    "字体（本机字体名，如 Microsoft YaHei UI / Segoe UI）",
                    &font_state,
                ));
                rows.push(labeled_input("CPU 颜色（#RRGGBB）", &cpu_state));
                rows.push(labeled_input("内存 颜色（#RRGGBB）", &mem_state));
                rows.push(labeled_input("网速 颜色（#RRGGBB）", &net_state));
                let save_btn = action_btn("layout-taskbar-appearance-save".into(), "保存外观")
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        let font = this.taskbar_font.read(cx).value().trim().to_string();
                        if font.is_empty() {
                            this.message = Some("字体名称不能为空".into());
                            cx.notify();
                            return;
                        }
                        let cpu_raw = this.taskbar_cpu_color.read(cx).value().to_string();
                        let mem_raw = this.taskbar_memory_color.read(cx).value().to_string();
                        let net_raw = this.taskbar_network_color.read(cx).value().to_string();
                        let cpu = match normalize_hex_color(&cpu_raw) {
                            Ok(v) => v,
                            Err(e) => {
                                this.message = Some(format!("CPU 颜色：{e}"));
                                cx.notify();
                                return;
                            }
                        };
                        let memory = match normalize_hex_color(&mem_raw) {
                            Ok(v) => v,
                            Err(e) => {
                                this.message = Some(format!("内存 颜色：{e}"));
                                cx.notify();
                                return;
                            }
                        };
                        let network = match normalize_hex_color(&net_raw) {
                            Ok(v) => v,
                            Err(e) => {
                                this.message = Some(format!("网速 颜色：{e}"));
                                cx.notify();
                                return;
                            }
                        };
                        this.apply_prefs_change(cx, move |p| {
                            p.taskbar_monitor.font_family = font;
                            p.taskbar_monitor.cpu_color = cpu;
                            p.taskbar_monitor.memory_color = memory;
                            p.taskbar_monitor.network_color = network;
                        });
                        this.message = Some("任务栏监控外观已保存".into());
                        cx.notify();
                    }));
                let reset_btn = action_btn("layout-taskbar-appearance-reset".into(), "恢复默认")
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        let defaults = crate::prefs::TaskbarPrefs::default();
                        this.taskbar_font.update(cx, |state, cx| {
                            state.set_value(&defaults.font_family, window, cx)
                        });
                        this.taskbar_cpu_color.update(cx, |state, cx| {
                            state.set_value(&defaults.cpu_color, window, cx)
                        });
                        this.taskbar_memory_color.update(cx, |state, cx| {
                            state.set_value(&defaults.memory_color, window, cx)
                        });
                        this.taskbar_network_color.update(cx, |state, cx| {
                            state.set_value(&defaults.network_color, window, cx)
                        });
                        this.apply_prefs_change(cx, |p| p.taskbar_monitor = defaults);
                        this.message = Some("已恢复默认外观".into());
                        cx.notify();
                    }));
                rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::space_sm())
                        .child(save_btn.into_any_element())
                        .child(reset_btn.into_any_element())
                        .into_any_element(),
                );
                rows
            }
            PanelId::Ai => {
                let btn = action_btn("layout-ai-open-config".into(), "打开 AI 对话配置").on_click(
                    cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.tab = SettingsTab::Ai;
                        this.feature_detail = None;
                        this.message = None;
                        cx.notify();
                    }),
                );
                vec![Self::setting_row("服务配置", vec![btn.into_any_element()])]
            }
        }
    }

    fn feature_layout_settings(
        pid: PanelId,
        prefs: &Prefs,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match pid {
            PanelId::Notes => Vec::new(),
            PanelId::History => vec![Self::choice_row(
                cx,
                "侧栏宽度",
                "layout-hist-width",
                prefs.history_width(),
                &[(220.0f32, "窄 220"), (260.0, "标准 260"), (320.0, "宽 320")],
                |p, v| p.history_panel_width = v,
            )],
            PanelId::Files => vec![
                Self::choice_row(
                    cx,
                    "预览栏宽度",
                    "layout-files-preview-width",
                    prefs.files_preview_width(),
                    &[(320.0f32, "窄 320"), (420.0, "标准 420"), (520.0, "宽 520")],
                    |p, v| p.files_preview_width = v,
                ),
                Self::choice_row(
                    cx,
                    "复制日志（崩溃后续传）",
                    "layout-files-copy-journal",
                    prefs.copy_journal,
                    &[(false, "关闭"), (true, "开启")],
                    |p, v| p.copy_journal = v,
                ),
                Self::choice_row(
                    cx,
                    "复制后校验（大小与修改时间）",
                    "layout-files-copy-verify",
                    prefs.copy_verify_after,
                    &[(false, "关闭"), (true, "开启")],
                    |p, v| p.copy_verify_after = v,
                ),
            ],
            _ => Vec::new(),
        }
    }

    fn download_settings(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = Vec::new();
        let prefs = cx.global::<Prefs>().clone();
        let dir_text = prefs
            .download_dir
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "默认：用户下载文件夹".to_string());
        let choose_dir = action_btn("layout-download-dir".into(), "更改目录").on_click(
            cx.listener(|_this, _: &ClickEvent, window, cx| {
                let start = cx
                    .global::<Prefs>()
                    .download_dir
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .map(std::path::PathBuf::from);
                crate::dialog::pick_folder(
                    window,
                    cx,
                    move |mut dialog| {
                        dialog = dialog.set_title(crate::i18n::t("选择默认下载保存目录"));
                        if let Some(dir) = start {
                            dialog = dialog.set_directory(dir);
                        }
                        dialog
                    },
                    |picked, this, _window, cx| {
                        let Some(dir) = picked else {
                            return;
                        };
                        let text = dir.to_string_lossy().to_string();
                        this.apply_prefs_change(cx, |p| p.download_dir = Some(text));
                        this.message = Some(format!("默认下载保存目录已更新：{}", dir.display()));
                        cx.notify();
                    },
                );
            }),
        );
        out.push(
            div()
                .flex()
                .items_center()
                .gap(theme::space_sm())
                .min_w(px(0.))
                .child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(theme::ink2())
                        .flex_shrink_0()
                        .child(crate::i18n::t("默认保存目录")),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme::text_meta())
                        .text_color(theme::ink())
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(dir_text),
                )
                .child(choose_dir)
                .into_any_element(),
        );
        let proxy_state = self.download_proxy.clone();
        let headers_state = self.download_headers.clone();
        out.push(
            div()
                .flex()
                .flex_col()
                .gap(theme::space_xs())
                .child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(theme::ink2())
                        .child(crate::i18n::t("下载代理（HTTP / HLS；留空使用系统代理）")),
                )
                .child(
                    div().h(px(32.)).flex().items_center().child(
                        Input::new(&proxy_state)
                            .appearance(false)
                            .bordered(true)
                            .w_full()
                            .h(px(32.))
                            .px(px(9.))
                            .text_size(theme::text_ui()),
                    ),
                )
                .into_any_element(),
        );
        out.push(
            div()
                .flex()
                .flex_col()
                .gap(theme::space_xs())
                .child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(theme::ink2())
                        .child(crate::i18n::t("附加请求头 / Cookie（每行一个 Key: Value）")),
                )
                .child(
                    Textarea::new(&headers_state)
                        .appearance(false)
                        .bordered(true)
                        .w_full()
                        .min_h(px(54.))
                        .max_h(px(120.))
                        .px(px(9.))
                        .py(px(6.))
                        .text_size(theme::text_ui()),
                )
                .into_any_element(),
        );
        let save_btn = action_btn("layout-download-network-save".into(), "保存网络设置").on_click(
            cx.listener(|this, _: &ClickEvent, _window, cx| {
                let proxy = this.download_proxy.read(cx).value().trim().to_string();
                let raw = this.download_headers.read(cx).value().to_string();
                let mut headers = Vec::new();
                for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    let Some((name, value)) = line.split_once(':') else {
                        this.message = Some(format!(
                            "请求头格式应为 Key: Value，例如 Cookie: a=b（无效行：{line}）"
                        ));
                        cx.notify();
                        return;
                    };
                    if name.trim().is_empty() || value.trim().is_empty() {
                        this.message = Some(format!("请求头名称或值为空：{line}"));
                        cx.notify();
                        return;
                    }
                    headers.push(line.to_string());
                }
                this.apply_prefs_change(cx, |p| {
                    p.download_proxy = if proxy.is_empty() { None } else { Some(proxy) };
                    p.download_headers = headers;
                });
                this.message = Some("下载网络设置已保存（对 HTTP / HLS 新任务生效）".into());
                cx.notify();
            }),
        );
        out.push(save_btn.into_any_element());
        out.push(Self::choice_row(
            cx,
            "监听剪贴板下载",
            "layout-download-watch-clipboard",
            prefs.download_watch_clipboard,
            &[(false, "关闭"), (true, "开启")],
            |p, v| p.download_watch_clipboard = v,
        ));
        out.push(
            div()
                .text_size(theme::text_meta())
                .line_height(relative(1.65))
                .text_color(theme::ink2())
                .child(crate::i18n::t(
                    "开启后监听复制的下载链接（HTTP / m3u8 / magnet）与 .torrent 文件，命中时弹窗确认下载内容与保存目录",
                ))
                .into_any_element(),
        );
        // ---- 下载引擎设置：并发连接 / 同时任务数 / BT Tracker / 端口 / 对端上限 ----
        let trackers_state = self.download_trackers.clone();
        let connections_state = self.download_connections.clone();
        let bt_port_state = self.download_bt_port.clone();
        let peer_limit_state = self.download_peer_limit.clone();
        let max_concurrent_state = self.download_max_concurrent.clone();
        out.push(
            div()
                .flex()
                .flex_col()
                .gap(theme::space_sm())
                .child(
                    div()
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink())
                        .child(crate::i18n::t("下载引擎设置")),
                )
                .child(labeled_input(
                    "并发连接数（HTTP / HLS，1-32）",
                    &connections_state,
                ))
                .child(labeled_input(
                    "同时下载任务数（0 = 不限制）",
                    &max_concurrent_state,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme::space_xs())
                        .child(
                            div()
                                .text_size(theme::text_meta())
                                .text_color(theme::ink2())
                                .child(crate::i18n::t(
                                    "BT Tracker 列表（每行一个 http / https / udp 地址）",
                                )),
                        )
                        .child(
                            Textarea::new(&trackers_state)
                                .appearance(false)
                                .bordered(true)
                                .w_full()
                                .min_h(px(54.))
                                .max_h(px(120.))
                                .px(px(9.))
                                .py(px(6.))
                                .text_size(theme::text_ui()),
                        ),
                )
                .child(labeled_input("BT 监听端口（重启后生效）", &bt_port_state))
                .child(labeled_input(
                    "BT 对端连接上限（重启后生效）",
                    &peer_limit_state,
                ))
                .into_any_element(),
        );
        let engine_save =
            action_btn("layout-download-engine-save".into(), "保存引擎设置").on_click(
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let raw_connections =
                        this.download_connections.read(cx).value().trim().to_string();
                    let Ok(connections) = raw_connections.parse::<u16>() else {
                        this.message = Some(crate::i18n::t("并发连接数需为 1-32 的整数").into());
                        cx.notify();
                        return;
                    };
                    let min_c = crate::download::MIN_CONNECTIONS as u16;
                    let max_c = crate::download::MAX_CONNECTIONS as u16;
                    if !(min_c..=max_c).contains(&connections) {
                        this.message = Some(crate::i18n::t("并发连接数需为 1-32 的整数").into());
                        cx.notify();
                        return;
                    }
                    let raw_max = this
                        .download_max_concurrent
                        .read(cx)
                        .value()
                        .trim()
                        .to_string();
                    let Ok(max_concurrent) = raw_max.parse::<u16>() else {
                        this.message =
                            Some(crate::i18n::t("同时下载任务数需为 0-99 的整数").into());
                        cx.notify();
                        return;
                    };
                    if max_concurrent > 99 {
                        this.message =
                            Some(crate::i18n::t("同时下载任务数需为 0-99 的整数").into());
                        cx.notify();
                        return;
                    }
                    let raw_port = this.download_bt_port.read(cx).value().trim().to_string();
                    let bt_port = if raw_port.is_empty() {
                        None
                    } else {
                        match raw_port.parse::<u16>() {
                            Ok(0) => None,
                            Ok(p) => Some(p),
                            Err(_) => {
                                this.message =
                                    Some(crate::i18n::t("BT 监听端口需为 0-65535 的整数").into());
                                cx.notify();
                                return;
                            }
                        }
                    };
                    let raw_peer = this.download_peer_limit.read(cx).value().trim().to_string();
                    let peer_limit = if raw_peer.is_empty() {
                        None
                    } else {
                        match raw_peer.parse::<usize>() {
                            Ok(n) if (1..=10_000).contains(&n) => Some(n),
                            _ => {
                                this.message = Some(
                                    crate::i18n::t("BT 对端连接上限需为 1-10000 的整数").into(),
                                );
                                cx.notify();
                                return;
                            }
                        }
                    };
                    let raw_trackers = this.download_trackers.read(cx).value().to_string();
                    let lines: Vec<String> = raw_trackers.lines().map(str::to_string).collect();
                    let trackers = match crate::download::parse_trackers(&lines) {
                        Ok(t) => t,
                        Err(e) => {
                            this.message = Some(e);
                            cx.notify();
                            return;
                        }
                    };
                    this.apply_prefs_change(cx, |p| {
                        p.download_connections = connections;
                        p.download_max_concurrent = max_concurrent;
                        p.download_trackers = trackers;
                        p.download_bt_port = bt_port;
                        p.download_bt_peer_limit = peer_limit;
                    });
                    this.message = Some(crate::i18n::t(
                        "下载引擎设置已保存（并发连接数、同时任务数立即生效；Tracker 对新任务生效；BT 端口/对端上限重启后生效）",
                    ).into());
                    cx.notify();
                }),
            );
        out.push(engine_save.into_any_element());
        out
    }

    fn style_section(&mut self, pid: PanelId, cx: &mut Context<Self>) -> AnyElement {
        let editor = self.style_editor.clone();
        let save_btn = action_btn(format!("layout-style-save-{}", pid.key()), "保存样式").on_click(
            cx.listener(move |this, _: &ClickEvent, _window, cx| {
                let raw = this.style_editor.read(cx).value().trim().to_string();
                let parsed = if raw.is_empty() {
                    Ok(None)
                } else {
                    serde_json::from_str::<StyleOverride>(&raw).map(Some)
                };
                let parsed = match parsed {
                    Ok(v) => v,
                    Err(e) => {
                        this.message = Some(format!("样式 JSON 无效：{e}"));
                        cx.notify();
                        return;
                    }
                };
                if let Some(ov) = &parsed
                    && let Err(e) = ov.validate()
                {
                    this.message = Some(e);
                    cx.notify();
                    return;
                }
                let key = pid.key().to_string();
                this.apply_prefs_change(cx, move |p| match parsed {
                    Some(ov) if !ov.is_empty() => {
                        p.feature_styles.insert(key, ov);
                    }
                    _ => {
                        p.feature_styles.remove(&key);
                    }
                });
                this.message = Some("样式覆盖已保存，立即生效".into());
                cx.notify();
            }),
        );
        let clear_btn = action_btn(format!("layout-style-clear-{}", pid.key()), "恢复默认")
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.style_editor
                    .update(cx, |state, cx| state.set_value("", window, cx));
                let key = pid.key().to_string();
                this.apply_prefs_change(cx, move |p| {
                    p.feature_styles.remove(&key);
                });
                this.message = Some("已恢复该功能的默认样式".into());
                cx.notify();
            }));
        let hint = "使用 JSON 覆盖当前功能的样式 token，例如：\n{ \"accent\": \"#ff8800\", \"canvas\": \"#101418\", \"preview_font\": \"Microsoft YaHei\" }\n可用键：surface（dark / paper）、canvas、paper、toolbar、panel、ink、muted、accent、line、preview_font、editor_font；留空保存即恢复默认。";
        Self::detail_section(
            "样式注入",
            vec![
                div()
                    .text_size(theme::text_meta())
                    .line_height(relative(1.65))
                    .text_color(theme::ink2())
                    .child(hint)
                    .into_any_element(),
                div()
                    .w_full()
                    .min_h(px(96.))
                    .max_h(px(190.))
                    .flex()
                    .child(
                        Textarea::new(&editor)
                            .appearance(false)
                            .bordered(true)
                            .w_full()
                            .min_h(px(96.))
                            .px(px(9.))
                            .py(px(6.))
                            .text_size(theme::text_ui()),
                    )
                    .into_any_element(),
                div()
                    .flex()
                    .items_center()
                    .gap(theme::space_sm())
                    .child(save_btn.into_any_element())
                    .child(clear_btn.into_any_element())
                    .into_any_element(),
            ],
        )
    }
}
