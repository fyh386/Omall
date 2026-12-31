use super::*;

const SHELL_FLYOUT_W: f32 = 236.0;

impl FilesState {
    pub(super) fn open_context_menu(&mut self, pos: (f32, f32)) {
        self.context_menu = Some(pos);
        self.ctx_menu_seq = self.ctx_menu_seq.wrapping_add(1);
    }

    pub(super) fn poll_ctx_shell(&mut self) -> bool {
        let result = match self.ctx_shell_rx.as_ref() {
            Some(rx) => rx.try_recv(),
            None => return false,
        };
        match result {
            Ok(Some(model)) => {
                crate::logging::info(format!(
                    "files.context-menu shell ready entries={}",
                    model.entries.len()
                ));
                self.ctx_shell_rx = None;
                self.ctx_shell = Some(model);
                self.ctx_shell_failed = false;
                true
            }
            Ok(None) => {
                crate::logging::warn("files.context-menu shell build returned none");
                self.ctx_shell_rx = None;
                self.ctx_shell = None;
                self.ctx_shell_failed = true;
                true
            }
            // Empty 只表示 Shell 仍在枚举，接收端必须保留，否则稍后送达的结果会被丢弃。
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                crate::logging::warn("files.context-menu shell build channel closed");
                self.ctx_shell_rx = None;
                self.ctx_shell = None;
                self.ctx_shell_failed = true;
                true
            }
        }
    }
}

impl Omall {
    pub(super) fn render_files_context_menu(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let card = theme::card();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let danger = theme::danger();
        let (mx, my) = self.files.context_menu.unwrap_or((16.0, 16.0));
        let entries = self.files.selected_entries();
        let single = if entries.len() == 1 {
            entries.first().cloned()
        } else {
            None
        };
        let is_recycle = matches!(self.files.active_pane().location, Location::RecycleBin);
        let feature = single
            .as_ref()
            .filter(|e| !e.is_dir)
            .and_then(|e| self.omall_feature_for(&e.path, cx));

        // 原生 Shell 菜单：按当前选中文件 / 当前目录懒枚举；新右键打开时重试失败项，成功结果缓存复用。
        let menu_seq = self.files.ctx_menu_seq;
        if self.files.ctx_shell_seq != menu_seq {
            self.files.ctx_shell_seq = menu_seq;
            self.files.ctx_flyout.clear();
            self.files.ctx_shell_failed = false;
            crate::logging::info(format!(
                "files.context-menu open seq={menu_seq} selected={} recycle={is_recycle}",
                entries.len()
            ));
        }
        if !is_recycle {
            let (shell_paths, shell_bg, shell_key) = if entries.is_empty() {
                match self.files.active_pane().location.clone() {
                    Location::Dir(dir) => (
                        Vec::new(),
                        Some(dir.clone()),
                        format!("bg|{}", dir.display()),
                    ),
                    _ => (Vec::new(), None, String::new()),
                }
            } else {
                let paths: Vec<PathBuf> = entries
                    .iter()
                    .filter(|e| !e.is_drive)
                    .map(|e| e.path.clone())
                    .collect();
                if paths.is_empty() {
                    (paths, None, String::new())
                } else {
                    let mut parts: Vec<String> =
                        paths.iter().map(|p| p.display().to_string()).collect();
                    parts.sort();
                    (paths, None, format!("files|{}", parts.join("|")))
                }
            };
            if shell_key.is_empty() {
                self.files.ctx_shell = None;
                self.files.ctx_shell_rx = None;
                self.files.ctx_shell_key.clear();
            } else if self.files.ctx_shell_key == shell_key
                && (self.files.ctx_shell.is_some()
                    || self.files.ctx_shell_rx.is_some()
                    || self.files.ctx_shell_failed)
            {
                // 命中缓存 / 正在构建 / 本轮已失败：同一目标不重复构建，保证多次右键结果一致。
            } else {
                crate::logging::info(format!(
                    "files.context-menu start shell build seq={menu_seq} files={} bg={} key={shell_key}",
                    shell_paths.len(),
                    shell_bg.is_some()
                ));
                self.files.ctx_shell_key = shell_key;
                self.files.ctx_shell = None;
                // 目标已变化：丢弃上一次尚未返回的构建结果，避免旧结果串到新目标。
                self.files.ctx_shell_rx = None;
                self.files.ctx_shell_failed = false;
                let (tx, rx) = mpsc::channel();
                self.files.ctx_shell_rx = Some(rx);
                crate::shell_menu::build_async(shell_paths, shell_bg, tx);
            }
        } else {
            self.files.ctx_shell = None;
            self.files.ctx_shell_rx = None;
        }

        let hidden_menu = cx.global::<Prefs>().context_menu_hidden.clone();
        let item = |id: &'static str, label: String, is_danger: bool| {
            if hidden_menu.iter().any(|hidden| hidden == id) {
                return div().id(id).w(px(0.)).h(px(0.)).overflow_hidden();
            }
            let icon = menu_item_icon(id);
            let hint = menu_item_hint(id);
            let fg = if is_danger { danger } else { ink };
            let hover_bg = if is_danger {
                danger.opacity(0.08)
            } else {
                soft
            };
            let mut row = div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(34.))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .cursor_pointer()
                .text_size(theme::text_body())
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .hover(move |s| s.bg(hover_bg))
                .child(
                    div()
                        .w(px(18.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .when_some(icon, move |d, icon| {
                            d.child(assets::icon(
                                icon,
                                15.,
                                if is_danger { danger } else { ink2 },
                            ))
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(crate::i18n::s(&label)),
                );
            if let Some(hint) = hint {
                row = row.child(
                    div()
                        .pl(px(14.))
                        .flex_shrink_0()
                        .text_size(theme::text_micro())
                        .font_weight(FontWeight::NORMAL)
                        .text_color(ink2.opacity(0.6))
                        .child(hint),
                );
            }
            row
        };
        let separator = || {
            div()
                .mx(px(5.))
                .my(px(4.))
                .h(px(1.))
                .bg(line.opacity(0.85))
                .into_any_element()
        };

        let mut rows: Vec<AnyElement> = Vec::new();
        let mut shell_root: Option<Vec<crate::shell_menu::ShellMenuEntry>> = None;
        if is_recycle {
            if let Some(entry) = &single {
                let e = entry.clone();
                rows.push(
                    item("files-ctx-recycle-restore", "还原".into(), false)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.restore_recycle_entry(&e);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                item("files-ctx-recycle-restore-all", "还原全部".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.restore_all_recycle();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if single.is_some() {
                rows.push(
                    item("files-ctx-recycle-delete", "永久删除".into(), true)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.begin_delete();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                item("files-ctx-recycle-empty", "清空回收站".into(), true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.empty_recycle_bin();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else if entries.is_empty() {
            rows.push(
                item("files-ctx-new-folder", "新建文件夹".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.new_folder();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(
                item("files-ctx-new-text", "新建文本文档".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.new_text_file();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(separator());
            rows.push(
                item("files-ctx-blank-paste", "粘贴".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.paste();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(
                item("files-ctx-blank-refresh", "刷新".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.refresh();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(separator());
            rows.push(
                item("files-ctx-blank-terminal", "在终端中打开".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.open_current_in_terminal();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        } else {
            let undo_label = self
                .files
                .undo_entries
                .last()
                .map(|e| crate::i18n::undo_action(&crate::i18n::s(e.verb())));
            if let Some(label) = undo_label {
                rows.push(
                    item("files-ctx-undo", label, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.undo();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            let redo_label = self
                .files
                .redo_entries
                .last()
                .map(|e| crate::i18n::redo_action(&crate::i18n::s(e.verb())));
            if let Some(label) = redo_label {
                rows.push(
                    item("files-ctx-redo", label, false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.redo();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            if self.files.undo_entries.last().is_some() || self.files.redo_entries.last().is_some()
            {
                rows.push(separator());
            }
            if let Some(entry) = &single {
                if entry.is_dir {
                    let e = entry.clone();
                    rows.push(
                        item("files-ctx-open-dir", "打开文件夹".into(), false)
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.files.context_menu = None;
                                this.files.open_dir(e.path.clone(), window, cx);
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    rows.push(separator());
                } else {
                    if let Some(feat) = feature {
                        let label = crate::assoc::open_verb_label(feat);
                        let e = entry.clone();
                        rows.push(
                            item("files-ctx-omall-open", label.into(), false)
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.files.context_menu = None;
                                    this.route_path(e.path.clone(), window, cx);
                                    this.files.notice = Some(format!("已在标签页打开：{}", e.name));
                                    cx.notify();
                                }))
                                .into_any_element(),
                        );
                        if feat == "archive" {
                            rows.push(
                                item("files-ctx-omall-extract", "使用 omall 解压…".into(), false)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                        this.files.context_menu = None;
                                        this.extract_selected_file_dialog(cx);
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            );
                        }
                    }
                    let e = entry.clone();
                    rows.push(
                        item("files-ctx-system-open", "用系统默认程序打开".into(), false)
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.files.context_menu = None;
                                match crate::files::open_with_system(&e.path) {
                                    Ok(()) => {
                                        this.files.notice =
                                            Some(format!("已用系统默认程序打开：{}", e.name))
                                    }
                                    Err(err) => this.files.notice = Some(err),
                                }
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    rows.push(
                        item("files-ctx-open-with", "打开方式…".into(), false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.context_menu = None;
                                this.files.open_selected_with_dialog();
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    rows.push(
                        item("files-ctx-assoc-add", "加入关联…".into(), false)
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.files.context_menu = None;
                                this.files.begin_add_assoc();
                                cx.notify();
                            }))
                            .into_any_element(),
                    );
                    rows.push(separator());
                }
            }
            let all_favorite = entries
                .iter()
                .filter(|e| !e.is_drive)
                .all(|e| self.files.is_favorite(&e.path));
            let favorite_label = if all_favorite {
                "从收藏夹移除"
            } else {
                "加入收藏夹"
            };
            rows.push(
                item("files-ctx-favorite", favorite_label.into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.toggle_selected_favorites(cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            let n = entries.len();
            rows.push(
                item(
                    "files-ctx-copy",
                    if n > 1 {
                        crate::i18n::copy_selected(n)
                    } else {
                        crate::i18n::t("复制").into()
                    },
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.context_menu = None;
                    this.files.copy_selection(false);
                    cx.notify();
                }))
                .into_any_element(),
            );
            rows.push(
                item(
                    "files-ctx-cut",
                    if n > 1 {
                        crate::i18n::cut_selected(n)
                    } else {
                        crate::i18n::t("剪切").into()
                    },
                    false,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.files.context_menu = None;
                    this.files.copy_selection(true);
                    cx.notify();
                }))
                .into_any_element(),
            );
            if single.is_some() {
                rows.push(
                    item("files-ctx-rename", "重命名".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.context_menu = None;
                            this.files.begin_rename(window, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                item("files-ctx-delete", "删除到回收站".into(), true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.begin_delete();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            rows.push(
                item("files-ctx-delete-permanent", "永久删除".into(), true)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.begin_permanent_delete();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if self.files.active_tab().panes.len() > 1 {
                rows.push(
                    item("files-ctx-copy-other-pane", "复制到另一窗格".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.copy_move_to_other_pane(false);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                rows.push(
                    item("files-ctx-move-other-pane", "移到另一窗格".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.copy_move_to_other_pane(true);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(
                item("files-ctx-compress-zip", "压缩为 ZIP".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.compress_selected_to_zip();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if entries.iter().any(|e| !e.is_drive) {
                rows.push(
                    item("files-ctx-lockers", "查看占用".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.begin_view_lockers();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                rows.push(
                    item("files-ctx-unlock", "解除占用".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.begin_unlock_lockers();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            if single.is_some() {
                rows.push(
                    item("files-ctx-reveal", "在资源管理器中显示".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.files.context_menu = None;
                            this.files.reveal_selected_in_explorer();
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            rows.push(separator());
            rows.push(
                item("files-ctx-copy-path", "复制路径".into(), false)
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.copy_selected_path();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
            if single.is_some() {
                rows.push(
                    item("files-ctx-properties", "属性".into(), false)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.files.context_menu = None;
                            this.files.open_entry_properties(window);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            let shell_filtered = self
                .files
                .ctx_shell
                .as_ref()
                .map(|model| filter_shell_entries(&model.entries))
                .filter(|entries| entries.iter().any(|entry| !entry.separator));
            let shell_loading = self.files.ctx_shell.is_none()
                && self.files.ctx_shell_rx.is_some()
                && !self.files.ctx_shell_failed;
            let shell_open = !self.files.ctx_flyout.is_empty();
            if let Some(entries) = shell_filtered {
                rows.push(separator());
                rows.push(system_menu_entry(false, shell_open, cx));
                shell_root = Some(entries);
            } else if shell_loading {
                rows.push(separator());
                rows.push(system_menu_entry(true, false, cx));
            }
        }

        div()
            .id("files-ctx-backdrop")
            .absolute()
            .left_0()
            .top_0()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                    this.files.context_menu = None;
                    cx.notify();
                }),
            )
            .child({
                let mut container = div()
                    .absolute()
                    .left(px(mx))
                    .top(px(my))
                    .flex()
                    .items_end()
                    .gap(px(6.))
                    .child(
                        div()
                            .id("files-ctx-menu")
                            .w(px(super::CONTEXT_MENU_W))
                            .max_h(px(super::CONTEXT_MENU_MAX_H))
                            .overflow_y_scroll()
                            .p(px(6.))
                            .rounded(theme::radius_lg())
                            .bg(card)
                            .border_1()
                            .border_color(line)
                            .shadow(vec![
                                gpui_kit::base::box_shadow(
                                    0.,
                                    10.,
                                    28.,
                                    -2.,
                                    theme::black(if theme::is_dark() { 0.45 } else { 0.14 }),
                                ),
                                gpui_kit::base::box_shadow(
                                    0.,
                                    1.,
                                    4.,
                                    0.,
                                    theme::black(if theme::is_dark() { 0.35 } else { 0.06 }),
                                ),
                            ])
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .children(rows),
                    );
                if let (Some(root), Some(model)) =
                    (shell_root.as_deref(), self.files.ctx_shell.as_ref())
                    && !self.files.ctx_flyout.is_empty()
                {
                    container = container.children(build_shell_flyout_panels(
                        &self.files.ctx_flyout,
                        root,
                        model,
                        cx,
                    ));
                }
                container
            })
            .into_any_element()
    }
}

/// 归一化原生菜单文案用于去重：去助记符 &、去掉快捷键括号与首尾空白。
fn normalize_shell_label(label: &str) -> String {
    let cleaned: String = label.chars().filter(|c| *c != '&').collect();
    let trimmed = cleaned.trim();
    let base = trimmed.split(['(', '（']).next().unwrap_or(trimmed).trim();
    base.to_lowercase()
}

fn shell_label_duplicates_ours(norm: &str) -> bool {
    if norm.contains("omall") {
        return true;
    }
    const SKIP: &[&str] = &[
        "打开",
        "open",
        "用系统默认程序打开",
        "打开方式",
        "open with",
        "属性",
        "properties",
        "复制",
        "copy",
        "剪切",
        "cut",
        "删除",
        "delete",
        "重命名",
        "rename",
        "还原",
        "restore",
        "复制路径",
        "copy as path",
        "复制文件地址",
        "在终端中打开",
        "open in terminal",
        "在资源管理器中显示",
        "show in explorer",
        "新建",
        "new",
        "新建文件夹",
        "new folder",
        "新建文本文档",
        "new text document",
        "粘贴",
        "paste",
        "刷新",
        "refresh",
        "固定到快速访问",
        "pin to quick access",
        "查看",
        "view",
        "排序方式",
        "sort by",
        "分组依据",
        "group by",
    ];
    SKIP.contains(&norm)
}

fn trim_shell_separators(
    entries: Vec<crate::shell_menu::ShellMenuEntry>,
) -> Vec<crate::shell_menu::ShellMenuEntry> {
    let mut out: Vec<crate::shell_menu::ShellMenuEntry> = Vec::new();
    for entry in entries {
        if entry.separator {
            if out.is_empty() || out.last().is_some_and(|last| last.separator) {
                continue;
            }
        }
        out.push(entry);
    }
    while out.last().is_some_and(|last| last.separator) {
        out.pop();
    }
    out
}

fn filter_shell_entries(
    entries: &[crate::shell_menu::ShellMenuEntry],
) -> Vec<crate::shell_menu::ShellMenuEntry> {
    let mut out: Vec<crate::shell_menu::ShellMenuEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for entry in entries {
        if entry.separator {
            if !out.is_empty() && !out.last().is_some_and(|last| last.separator) {
                out.push(entry.clone());
            }
            continue;
        }
        let norm = normalize_shell_label(&entry.label);
        if norm.is_empty() || shell_label_duplicates_ours(&norm) || !seen.insert(norm) {
            continue;
        }
        if entry.children.is_empty() {
            if entry.command.is_none() {
                continue;
            }
            out.push(entry.clone());
        } else {
            let children = trim_shell_separators(filter_shell_entries(&entry.children));
            if !children.is_empty() {
                let mut item = entry.clone();
                item.children = children;
                item.command = None;
                out.push(item);
            }
        }
    }
    trim_shell_separators(out)
}

fn menu_item_icon(id: &str) -> Option<Icon> {
    Some(match id {
        "files-ctx-undo"
        | "files-ctx-redo"
        | "files-ctx-blank-refresh"
        | "files-ctx-refresh-recycle" => Icon::Refresh,
        "files-ctx-open-dir"
        | "files-ctx-move-other-pane"
        | "files-ctx-recycle-restore"
        | "files-ctx-recycle-restore-all" => Icon::ArrowRight,
        "files-ctx-omall-open" | "files-ctx-system-open" | "files-ctx-omall-extract" => Icon::Open,
        "files-ctx-open-with" => Icon::File,
        "files-ctx-assoc-add" => Icon::Link,
        "files-ctx-favorite" => Icon::Star,
        "files-ctx-copy" | "files-ctx-copy-path" | "files-ctx-copy-other-pane" => Icon::Copy,
        "files-ctx-cut" => Icon::Cut,
        "files-ctx-rename" => Icon::Edit,
        "files-ctx-delete"
        | "files-ctx-delete-permanent"
        | "files-ctx-recycle-delete"
        | "files-ctx-recycle-empty" => Icon::Trash,
        "files-ctx-compress-zip" => Icon::Archive,
        "files-ctx-lockers" | "files-ctx-unlock" => Icon::Chip,
        "files-ctx-reveal" => Icon::Desktop,
        "files-ctx-properties" => Icon::Info,
        "files-ctx-new-folder" | "files-ctx-new-text" => Icon::Plus,
        "files-ctx-blank-paste" => Icon::Paste,
        _ => return None,
    })
}

fn menu_item_hint(id: &str) -> Option<&'static str> {
    Some(match id {
        "files-ctx-copy" => "Ctrl+C",
        "files-ctx-cut" => "Ctrl+X",
        "files-ctx-blank-paste" => "Ctrl+V",
        "files-ctx-copy-path" => "Ctrl+Shift+C",
        "files-ctx-rename" => "F2",
        "files-ctx-delete" => "Delete",
        "files-ctx-undo" => "Ctrl+Z",
        _ => return None,
    })
}

fn system_menu_entry(loading: bool, open: bool, cx: &mut Context<Omall>) -> AnyElement {
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let soft = theme::hover_strong();
    let fg = if loading { ink2.opacity(0.6) } else { ink };
    let mut row = div()
        .id("files-ctx-system-menu")
        .flex()
        .items_center()
        .gap(px(9.))
        .h(px(34.))
        .px(px(10.))
        .rounded(theme::radius_sm())
        .text_size(theme::text_body())
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(
            div()
                .w(px(18.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(assets::icon(Icon::Menu, 15., ink2)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(crate::i18n::t("系统菜单")),
        );
    if loading {
        return row
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(theme::text_micro())
                    .text_color(ink2.opacity(0.6))
                    .child(crate::i18n::t("加载中…")),
            )
            .into_any_element();
    }
    if open {
        row = row.bg(soft);
    }
    row.cursor_pointer()
        .hover(move |s| s.bg(soft))
        .child(assets::icon(Icon::ChevronRight, 12., ink2))
        .on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _window, cx| {
            if this.files.ctx_flyout != vec![0] {
                this.files.ctx_flyout = vec![0];
                cx.notify();
            }
        }))
        .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
            if this.files.ctx_flyout.is_empty() {
                this.files.ctx_flyout = vec![0];
                cx.notify();
            }
        }))
        .into_any_element()
}

fn build_shell_flyout_panels(
    chain: &[usize],
    root: &[crate::shell_menu::ShellMenuEntry],
    model: &crate::shell_menu::ShellMenuModel,
    cx: &mut Context<Omall>,
) -> Vec<AnyElement> {
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let accent = theme::accent();
    let line = theme::stroke();
    let soft = theme::hover_strong();
    let mut levels: Vec<&[crate::shell_menu::ShellMenuEntry]> = vec![root];
    let mut current = root;
    for &idx in chain.iter().skip(1) {
        let Some(entry) = current.get(idx) else {
            break;
        };
        if entry.children.is_empty() {
            break;
        }
        current = &entry.children;
        levels.push(current);
    }
    let mut panels = Vec::new();
    for (depth, entries) in levels.iter().enumerate() {
        let prefix: Vec<usize> = chain[..=depth].to_vec();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, entry) in entries.iter().enumerate() {
            if entry.separator {
                rows.push(
                    div()
                        .mx(px(5.))
                        .my(px(4.))
                        .h(px(1.))
                        .bg(line.opacity(0.85))
                        .into_any_element(),
                );
                continue;
            }
            let has_children = !entry.children.is_empty();
            let enabled = entry.enabled;
            let mut row = div()
                .id(SharedString::from(format!("files-ctx-shell-{depth}-{i}")))
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(34.))
                .px(px(10.))
                .rounded(theme::radius_sm())
                .text_size(theme::text_body())
                .font_weight(FontWeight::MEDIUM)
                .text_color(if enabled { ink } else { ink2.opacity(0.45) })
                .child(div().w(px(18.)).flex_shrink_0())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(entry.label.clone()),
                );
            if entry.checked {
                row = row.child(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(accent)
                        .child("✓"),
                );
            }
            if has_children {
                row = row.child(assets::icon(Icon::ChevronRight, 12., ink2));
            }
            if enabled {
                let mut target = prefix.clone();
                if has_children {
                    target.push(i);
                }
                let target_hover = target.clone();
                row = row
                    .cursor_pointer()
                    .hover(move |s| s.bg(soft))
                    .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _window, cx| {
                        if this.files.ctx_flyout != target_hover {
                            this.files.ctx_flyout = target_hover.clone();
                            cx.notify();
                        }
                    }));
                if has_children {
                    let target_click = target;
                    row = row.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.files.ctx_flyout = target_click.clone();
                        cx.notify();
                    }));
                } else if let Some(command) = entry.command {
                    let model_click = model.clone();
                    row = row.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.files.context_menu = None;
                        this.files.ctx_flyout.clear();
                        this.files.ctx_shell = None;
                        this.files.ctx_shell_key.clear();
                        model_click.invoke(command);
                        cx.notify();
                    }));
                }
            }
            rows.push(row.into_any_element());
        }
        panels.push(
            div()
                .id(SharedString::from(format!("files-ctx-flyout-{depth}")))
                .w(px(SHELL_FLYOUT_W))
                .max_h(px(super::CONTEXT_MENU_MAX_H))
                .overflow_y_scroll()
                .p(px(6.))
                .rounded(theme::radius_lg())
                .bg(theme::card())
                .border_1()
                .border_color(line)
                .shadow(vec![
                    gpui_kit::base::box_shadow(
                        0.,
                        10.,
                        28.,
                        -2.,
                        theme::black(if theme::is_dark() { 0.45 } else { 0.14 }),
                    ),
                    gpui_kit::base::box_shadow(
                        0.,
                        1.,
                        4.,
                        0.,
                        theme::black(if theme::is_dark() { 0.35 } else { 0.06 }),
                    ),
                ])
                .flex()
                .flex_col()
                .gap(px(1.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(rows)
                .into_any_element(),
        );
    }
    panels
}

#[cfg(test)]
mod tests {
    use super::{filter_shell_entries, normalize_shell_label, shell_label_duplicates_ours};
    use crate::shell_menu::ShellMenuEntry;

    fn leaf(label: &str, cmd: u32) -> ShellMenuEntry {
        ShellMenuEntry {
            label: label.to_string(),
            enabled: true,
            command: Some(cmd),
            ..Default::default()
        }
    }

    #[test]
    fn filters_native_menu_duplicates_and_dedups_same_labels() {
        let entries = vec![
            leaf("上传到123云盘", 33),
            leaf("Edit with DataGrip", 34),
            leaf("Edit with DataGrip", 35),
            ShellMenuEntry {
                separator: true,
                ..Default::default()
            },
            leaf("剪切(T)", 24),
            leaf("复制(C)", 25),
            ShellMenuEntry {
                separator: true,
                ..Default::default()
            },
            leaf("创建快捷方式(S)", 16),
            leaf("删除(D)", 17),
            leaf("属性(R)", 19),
            leaf("使用 omall 打开", 20),
            ShellMenuEntry {
                label: "新建(W)".into(),
                children: vec![leaf("文件夹(F)", 1), leaf("文本文档", 2)],
                ..Default::default()
            },
        ];
        let out = filter_shell_entries(&entries);
        let labels: Vec<&str> = out
            .iter()
            .filter(|e| !e.separator)
            .map(|e| e.label.as_str())
            .collect();
        assert_eq!(
            labels,
            vec!["上传到123云盘", "Edit with DataGrip", "创建快捷方式(S)"]
        );
        assert_eq!(normalize_shell_label("打开(&O)"), "打开");
        assert!(shell_label_duplicates_ours("打开方式"));
        assert!(shell_label_duplicates_ours("使用 omall 解压"));
        assert!(!shell_label_duplicates_ours("创建快捷方式"));
        // 重复分隔符被压缩且首尾分隔符被去除
        assert!(!out.first().is_some_and(|e| e.separator));
        assert!(!out.last().is_some_and(|e| e.separator));
        assert!(out.windows(2).all(|w| !(w[0].separator && w[1].separator)));
    }
}
