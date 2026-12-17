use super::*;

/// 正在拖拽的文件集合（对照 Arke dnd::DraggedFiles / ShelfDrag）。
#[derive(Clone)]
pub(super) struct FilesDrag {
    pub paths: Vec<PathBuf>,
    pub from_recycle: bool,
    pub from_shelf: bool,
}

/// 拖拽跟随卡片：只显示项目数/名称。
pub(super) struct FilesDragGhost {
    label: String,
}

impl FilesDragGhost {
    pub(super) fn new(drag: &FilesDrag) -> Self {
        let label = match drag.paths.as_slice() {
            [] => "0 个项目".into(),
            [one] => one
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "1 个项目".into()),
            many => format!("{} 个项目", many.len()),
        };
        Self { label }
    }
}

impl Render for FilesDragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(8.))
            .bg(theme::panel_bg())
            .border_1()
            .border_color(theme::accent())
            .text_size(px(12.))
            .text_color(theme::ink())
            .child(self.label.clone())
    }
}

/// 拖拽时的修饰键（Arke dnd::Keys）。
#[derive(Clone, Copy, Default)]
pub(super) struct DragKeys {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl DragKeys {
    pub(super) fn from_modifiers(m: &Modifiers) -> Self {
        Self {
            ctrl: super::primary_mod(m),
            shift: m.shift,
            alt: m.alt,
        }
    }
}

fn path_key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// 卷标识：本地盘符或 UNC `\\server\share`（Arke dnd::volume）；macOS 为挂载点。
fn volume_of(path: &Path) -> String {
    #[cfg(target_os = "macos")]
    {
        let s = path.to_string_lossy();
        if let Some(rest) = s.strip_prefix("/Volumes/") {
            let name = rest.split('/').next().unwrap_or("");
            if !name.is_empty() {
                return format!("/Volumes/{name}");
            }
        }
        return "/".into();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let s = path.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\") {
            let mut it = rest.split('\\');
            let server = it.next().unwrap_or("");
            let share = it.next().unwrap_or("");
            return format!("\\\\{}\\{}", server.to_lowercase(), share.to_lowercase());
        }
        let b = s.as_bytes();
        if b.len() >= 2 && b[1] == b':' {
            return s[..2].to_ascii_uppercase();
        }
        String::new()
    }
}

fn same_volume(a: &Path, b: &Path) -> bool {
    let va = volume_of(a);
    !va.is_empty() && va == volume_of(b)
}

/// 目标不能是被拖项自身或拖拽文件夹内部（Arke dnd::into_itself）。
pub(super) fn into_itself(sources: &[PathBuf], dest: &Path) -> bool {
    let dest_key = path_key(dest);
    for s in sources {
        let sk = path_key(s);
        if dest_key == sk {
            return true;
        }
        let prefix = if sk.ends_with('\\') {
            sk.clone()
        } else {
            format!("{sk}\\")
        };
        if dest_key.starts_with(&prefix) {
            return true;
        }
    }
    false
}

/// 目标文件夹是否就是拖拽项当前所在文件夹（没有可移动目的地）。
pub(super) fn same_dir_as_sources(sources: &[PathBuf], dest: &Path) -> bool {
    let Some(first) = sources.first() else {
        return false;
    };
    first
        .parent()
        .map(|p| path_key(p) == path_key(dest))
        .unwrap_or(false)
}

impl FilesState {
    /// 为一个列表/图标/照片/分栏条目构造拖拽载荷：拖动已选中的条目带走整个选区。
    pub(super) fn drag_for_row(&self, tab_i: usize, pane_idx: usize, idx: usize) -> FilesDrag {
        let Some(tab) = self.tabs.get(tab_i) else {
            return FilesDrag {
                paths: Vec::new(),
                from_recycle: false,
                from_shelf: false,
            };
        };
        let Some(pane) = tab.panes.get(pane_idx) else {
            return FilesDrag {
                paths: Vec::new(),
                from_recycle: false,
                from_shelf: false,
            };
        };
        let collect = |sel: bool| -> Vec<PathBuf> {
            if sel && !pane.selected.is_empty() {
                pane.selected
                    .iter()
                    .filter_map(|&i| pane.entries.get(i))
                    .filter(|e| !e.is_drive)
                    .map(|e| e.path.clone())
                    .collect()
            } else {
                pane.entries
                    .get(idx)
                    .filter(|e| !e.is_drive)
                    .map(|e| vec![e.path.clone()])
                    .unwrap_or_default()
            }
        };
        FilesDrag {
            paths: collect(pane.selected.contains(&idx)),
            from_recycle: matches!(pane.location, Location::RecycleBin),
            from_shelf: false,
        }
    }

    pub(super) fn set_drag_keys(&mut self, m: &Modifiers) {
        let k = DragKeys::from_modifiers(m);
        self.drag_keys = (k.ctrl, k.shift, k.alt);
    }

    pub(super) fn clear_drag_hover(&mut self, m: &Modifiers) {
        self.set_drag_keys(m);
        self.drag_hover = None;
        self.drag_special_hover = None;
    }

    pub(super) fn hover_folder_target(&mut self, path: Option<PathBuf>, m: &Modifiers) {
        self.set_drag_keys(m);
        self.drag_hover = path;
        self.drag_special_hover = None;
    }

    pub(super) fn hover_special_target(&mut self, key: &str, m: &Modifiers) {
        self.set_drag_keys(m);
        self.drag_hover = None;
        self.drag_special_hover = Some(key.to_string());
    }

    fn current_drag_keys(&self) -> DragKeys {
        let (ctrl, shift, alt) = self.drag_keys;
        DragKeys { ctrl, shift, alt }
    }

    /// 松开到文件夹（列表行文件夹 / 路径面包屑 / 侧栏收藏 / 标签页 / 列表空白=当前目录）。
    pub(super) fn perform_drop_on_folder(&mut self, drag: FilesDrag, dest: PathBuf) {
        if drag.paths.is_empty() {
            return;
        }
        if drag.from_recycle {
            self.notice = Some("暂不支持从回收站拖出还原".into());
            return;
        }
        if into_itself(&drag.paths, &dest) {
            self.notice = Some("不能拖动到自身或子文件夹中".into());
            return;
        }
        let keys = self.current_drag_keys();
        if keys.alt {
            self.drop_ask = Some(DropAskState {
                paths: drag.paths,
                dest,
                from_shelf: drag.from_shelf,
                at: (120., 120.),
            });
            self.notice = Some("请选择拖放操作".into());
            return;
        }
        let same_dir = same_dir_as_sources(&drag.paths, &dest);
        // Ctrl+Shift 创建快捷方式（本地/共享文件夹）
        if keys.ctrl && keys.shift && !drag.from_shelf {
            self.create_shortcuts_into(&drag.paths, &dest);
            return;
        }
        let default_move = !drag.from_shelf
            && same_volume(drag.paths.first().map(PathBuf::as_path).unwrap_or(Path::new("")), &dest);
        let is_move = if drag.from_shelf {
            keys.shift && !keys.ctrl
        } else if keys.ctrl {
            false
        } else if keys.shift {
            true
        } else {
            default_move
        };
        self.execute_drop_transfer(drag.paths, dest, is_move, drag.from_shelf, same_dir);
    }

    fn execute_drop_transfer(
        &mut self,
        paths: Vec<PathBuf>,
        dest: PathBuf,
        is_move: bool,
        from_shelf: bool,
        same_dir: bool,
    ) {
        if same_dir && is_move {
            self.notice = Some("项目已在该文件夹中".into());
            return;
        }
        if is_move && from_shelf {
            self.op_remove_shelf = Some(paths.clone());
        }
        self.begin_transfer(paths, dest, is_move);
    }

    pub(super) fn perform_drop_background(&mut self, drag: FilesDrag) {
        let Some(dest) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("当前页面不能放入文件".into());
            return;
        };
        self.perform_drop_on_folder(drag, dest);
    }

    /// 丢到回收站：沿用现有删除确认条（Shift 为永久删除）。
    pub(super) fn perform_drop_recycle(&mut self, drag: FilesDrag) {
        let paths: Vec<PathBuf> = drag
            .paths
            .into_iter()
            .filter(|p| p.file_name().is_some())
            .collect();
        if paths.is_empty() {
            return;
        }
        if drag.from_recycle {
            self.notice = Some("项目已在回收站".into());
            return;
        }
        let keys = self.current_drag_keys();
        let targets: Vec<DeleteTarget> = paths
            .into_iter()
            .map(|p| DeleteTarget {
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                path: p,
            })
            .collect();
        self.rename_target = None;
        self.delete_permanent = keys.shift;
        self.delete_targets = targets;
    }

    pub(super) fn perform_drop_shelf(&mut self, drag: FilesDrag, cx: &mut App) {
        if drag.from_shelf || drag.from_recycle {
            return;
        }
        let mut added = 0;
        for p in drag.paths {
            if p.file_name().is_some() && !self.shelf.contains(&p) {
                self.shelf.push(p);
                added += 1;
            }
        }
        if added > 0 {
            self.shelf_expanded = true;
            self.save_shelf(cx);
            self.notice = Some(format!("已加入暂存架 {added} 项"));
        }
    }

    fn create_shortcuts_into(&mut self, paths: &[PathBuf], dest: &Path) {
        let paths = paths.to_vec();
        let dest = dest.to_path_buf();
        for p in &paths {
            let Some(name) = p.file_name().map(|n| n.to_string_lossy().to_string()) else {
                continue;
            };
            let base = if cfg!(target_os = "macos") {
                format!("{name} 快捷方式")
            } else {
                format!("{name} - 快捷方式.lnk")
            };
            let Ok(lnk) = files::plan_unique_file(&dest, &base) else {
                continue;
            };
            if let Err(e) = files::create_shortcut(&lnk, p) {
                self.notice = Some(format!("创建快捷方式失败：{e}"));
                return;
            }
        }
        self.push_history(HistoryEntry::Blocked {
            id: 0,
            verb: "创建快捷方式".into(),
        });
        self.notice = Some(format!("已创建 {} 个快捷方式", paths.len()));
        // 复用 poll 的刷新（无后台线程，直接触发目录重载）
        self.load_active_pane(false);
    }

    pub(super) fn perform_external_drop(&mut self, paths: Vec<PathBuf>) {
        let Some(dest) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("当前页面不能放入文件".into());
            return;
        };
        let paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.exists()).collect();
        if paths.is_empty() {
            return;
        }
        // 外部拖入：按 Arke 默认规则由拖拽来源程序给出按键；这里取当前修饰键，无键按复制处理。
        let keys = self.current_drag_keys();
        let is_move = keys.shift && !keys.ctrl;
        self.begin_transfer(paths, dest, is_move);
    }

    pub(super) fn resolve_drop_ask(&mut self, kind: u8) {
        let Some(ask) = self.drop_ask.take() else {
            return;
        };
        match kind {
            0 => self.execute_drop_transfer(ask.paths, ask.dest, false, ask.from_shelf, false),
            1 => self.execute_drop_transfer(ask.paths, ask.dest, true, ask.from_shelf, false),
            2 => self.create_shortcuts_into(&ask.paths, &ask.dest),
            _ => self.notice = Some("已取消".into()),
        }
    }
}

impl Omall {
    /// Alt/右键拖放后的操作选择菜单。
    pub(super) fn render_drop_ask(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ask = self.files.drop_ask.clone()?;
        let (x, y) = ask.at;
        let ink = theme::ink();
        let muted = theme::ink2();
        let line = theme::stroke();
        let soft = theme::hover_strong();
        let dest_name = ask
            .dest
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| ask.dest.display().to_string());
        let count = ask.paths.len();
        let btn = |id: &'static str, label: &'static str, kind: u8| {
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(30.))
                .px(px(10.))
                .rounded(px(7.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(ink)
                .hover(move |s| s.bg(soft))
                .child(label)
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.files.resolve_drop_ask(kind);
                    cx.notify();
                }))
        };
        Some(
            div()
                .id("drop-ask-backdrop")
                .absolute()
                .left_0()
                .top_0()
                .size_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _window, cx| {
                        this.files.resolve_drop_ask(3);
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("drop-ask-menu")
                        .absolute()
                        .left(px(x.clamp(8.0, 860.0)))
                        .top(px(y.clamp(8.0, 600.0)))
                        .w(px(220.))
                        .p(px(6.))
                        .rounded(px(10.))
                        .bg(theme::panel_bg())
                        .border_1()
                        .border_color(line)
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .px(px(8.))
                                .py(px(4.))
                                .text_size(px(11.))
                                .text_color(muted)
                                .child(format!("{count} 个项目 → {dest_name}")),
                        )
                        .child(btn("drop-ask-move", "移动到此处", 1))
                        .child(btn("drop-ask-copy", "复制到此处", 0))
                        .child(btn("drop-ask-shortcut", "创建快捷方式", 2))
                        .child(btn("drop-ask-cancel", "取消", 3)),
                )
                .into_any_element(),
        )
    }
}


/// 给文件条目挂上拖拽源（内部拖拽 + 拖出到系统）与可选文件夹落点。
pub(super) fn with_item_drag(
    el: Stateful<Div>,
    cx: &mut Context<Omall>,
    drag: FilesDrag,
    path: PathBuf,
    is_dir: bool,
    highlighted: bool,
) -> Stateful<Div> {
    let mut el = el
        .when(highlighted, |d| d.bg(theme::accent().opacity(0.22)))
        .on_drag(drag, |drag, _, _, cx| {
            cx.new(|_| FilesDragGhost::new(drag))
        })
        .external_drag_payload::<FilesDrag>(|drag, _window, _cx| {
            let entries: Vec<(PathBuf, bool)> = drag
                .paths
                .iter()
                .map(|p| (p.clone(), p.is_dir()))
                .collect();
            Some(gpui_kit::ExternalDragPayload::Files(
                gpui_kit::FileDragPaths::new(entries),
            ))
        });
    let hover_path = path.clone();
    el = el.on_drag_move(cx.listener(move |this, e: &DragMoveEvent<FilesDrag>, _window, cx| {
        let keys = DragKeys::from_modifiers(&e.event.modifiers);
        this.files.set_drag_keys(&e.event.modifiers);
        this.files.drag_hover = if is_dir { Some(hover_path.clone()) } else { None };
        this.files.drag_special_hover = None;
        let _ = keys;
        cx.notify();
    }));
    if is_dir {
        let dest = path;
        el = el.on_drop(cx.listener(move |this, drag: &FilesDrag, _window, cx| {
            this.files.perform_drop_on_folder(drag.clone(), dest.clone());
            cx.stop_propagation();
            cx.notify();
        }));
    }
    el
}

/// 文件夹落点（侧栏收藏 / 路径面包屑 / 标签页 / 暂存架 / 回收站等）通用装饰。
pub(super) fn with_folder_target(
    el: Stateful<Div>,
    cx: &mut Context<Omall>,
    dest: PathBuf,
    highlighted: bool,
) -> Stateful<Div> {
    let hover_dest = dest.clone();
    let el = el
        .when(highlighted, |d| d.bg(theme::accent().opacity(0.22)))
        .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<FilesDrag>, _window, cx| {
            this.files.hover_folder_target(Some(hover_dest.clone()), &e.event.modifiers);
            cx.notify();
        }))
        .on_drop(cx.listener(move |this, drag: &FilesDrag, _window, cx| {
            this.files.perform_drop_on_folder(drag.clone(), dest.clone());
            cx.stop_propagation();
            cx.notify();
        }));
    el
}

pub(super) fn with_special_target(
    el: Stateful<Div>,
    cx: &mut Context<Omall>,
    key: &'static str,
    kind: u8,
    highlighted: bool,
) -> Stateful<Div> {
    let key_owned = key.to_string();
    let el = el
        .when(highlighted, |d| d.bg(theme::accent().opacity(0.22)))
        .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<FilesDrag>, _window, cx| {
            this.files.hover_special_target(&key_owned, &e.event.modifiers);
            cx.notify();
        }))
        .on_drop(cx.listener(move |this, drag: &FilesDrag, _window, cx| {
            match kind {
                0 => this.files.perform_drop_recycle(drag.clone()),
                1 => this.files.perform_drop_shelf(drag.clone(), cx),
                _ => {}
            }
            cx.stop_propagation();
            cx.notify();
        }));
    el
}
