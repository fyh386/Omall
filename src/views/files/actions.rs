use super::*;

impl FilesState {
    /// 同一时刻只允许一个文件操作/传输扫描在途，防止覆盖 op_pending 与并发写 journal。
    pub(super) fn reject_if_busy(&mut self) -> bool {
        if self.op_pending.is_some()
            || self.transfer_scan_pending.is_some()
            || self.conflict_dialog.is_some()
        {
            self.notice = Some("已有文件操作正在进行，请稍候".into());
            return true;
        }
        false
    }

    pub(super) fn refresh_pending_copy(&mut self) {
        let journal = Prefs::dir().join(crate::file_copy::JOURNAL_FILE);
        self.pending_copy = crate::file_copy::pending_copy(&journal);
    }

    /// 明确恢复入口：绕过冲突扫描与改名，按未完成日志续传同一源/目标。
    pub fn resume_interrupted_copy(&mut self) {
        if self.reject_if_busy() {
            return;
        }
        if self.pending_copy.is_none() {
            self.notice = Some("没有未完成的复制任务".into());
            return;
        }
        let opts = crate::file_copy::CopyOptions::resume_default();
        self.spawn_op(
            move || match crate::file_copy::resume_pending_copy(&opts)? {
                Some(msg) => Ok(msg),
                None => Err("没有可恢复的复制任务".into()),
            },
        );
    }

    pub(super) fn selected_targets(&self) -> Vec<DeleteTarget> {
        self.selected_entries()
            .into_iter()
            .filter(|e| !e.is_drive)
            .map(|e| DeleteTarget {
                name: e.name,
                path: e.path,
            })
            .collect()
    }

    pub fn new_folder(&mut self) {
        if self.reject_if_busy() {
            return;
        }
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入一个文件夹".into());
            return;
        };
        let path = match files::plan_unique_folder(&dir, "新建文件夹") {
            Ok(p) => p,
            Err(e) => {
                self.notice = Some(e);
                return;
            }
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.pending_after_op = Some(PendingAfterOp::SelectAndRename(path.clone()));
        self.run_actions(
            "新建文件夹",
            format!("已新建文件夹：{name}"),
            vec![files::FileAction::CreateDir(path)],
            false,
        );
    }

    pub fn begin_rename(&mut self, window: &mut Window, cx: &mut App) {
        if self.reject_if_busy() {
            return;
        }
        let Some(entry) = self.selected_entry() else {
            self.notice = Some("请先选择一个文件或文件夹".into());
            return;
        };
        if entry.is_drive {
            self.notice = Some("不能重命名磁盘".into());
            return;
        }
        if matches!(self.active_pane().location, Location::RecycleBin) {
            self.notice = Some("回收站项目不能重命名".into());
            return;
        }
        let name = entry.name.clone();
        self.delete_targets.clear();
        self.rename_target = Some(entry.path);
        let stem_len = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.len())
            .unwrap_or(name.len());
        self.rename_input.update(cx, |st, cx| {
            st.set_value(name, window, cx);
            st.set_selected_range(0..stem_len, cx);
        });
        self.rename_input.update(cx, |st, cx| st.focus(window, cx));
    }

    pub fn cancel_rename(&mut self) {
        self.rename_target = None;
    }

    pub fn confirm_rename(&mut self, cx: &App) {
        if self.reject_if_busy() {
            return;
        }
        let Some(old) = self.rename_target.take() else {
            return;
        };
        let new_name = self.rename_input.read(cx).value().to_string();
        if new_name.trim().is_empty() {
            self.notice = Some("名称不能为空".into());
            return;
        }
        let old_name = old
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let action = match files::plan_rename(&old, &new_name) {
            Ok(Some(a)) => a,
            Ok(None) => {
                self.notice = Some("名称未变化".into());
                return;
            }
            Err(e) => {
                self.notice = Some(format!("重命名失败：{e}"));
                return;
            }
        };
        let new_display = new_name.trim().to_string();
        self.run_actions(
            "重命名",
            format!("已重命名：{old_name} → {new_display}"),
            vec![action],
            false,
        );
    }

    pub fn begin_delete(&mut self) {
        self.begin_delete_with(false);
    }

    pub fn begin_permanent_delete(&mut self) {
        self.begin_delete_with(true);
    }

    pub(super) fn begin_delete_with(&mut self, permanent: bool) {
        let targets = self.selected_targets();
        if targets.is_empty() {
            self.notice = Some("请先选择要删除的文件或文件夹".into());
            return;
        }
        self.rename_target = None;
        self.delete_permanent = permanent;
        self.delete_targets = targets;
    }

    pub fn cancel_delete(&mut self) {
        self.delete_targets.clear();
        self.delete_permanent = false;
    }

    pub fn confirm_delete(&mut self) {
        if self.reject_if_busy() {
            return;
        }
        if self.delete_targets.is_empty() {
            return;
        }
        let targets = std::mem::take(&mut self.delete_targets);
        let permanent = std::mem::take(&mut self.delete_permanent);
        let is_recycle = matches!(self.active_pane().location, Location::RecycleBin);
        self.pending_blocked = Some(if is_recycle || permanent {
            "永久删除".to_string()
        } else {
            "移到回收站".to_string()
        });
        if is_recycle {
            let items: Vec<RecycleItem> = targets
                .iter()
                .filter_map(|t| self.recycle_lookup.get(&t.path).cloned())
                .collect();
            self.spawn_op(move || {
                for it in &items {
                    files::delete_recycle_item(it)?;
                }
                Ok(format!("已永久删除 {} 项", items.len()))
            });
        } else if permanent {
            let paths: Vec<PathBuf> = targets.iter().map(|t| t.path.clone()).collect();
            let count = paths.len();
            self.spawn_op(move || {
                files::permanent_delete_many(&paths)?;
                Ok(format!("已永久删除 {count} 项"))
            });
        } else {
            let paths: Vec<PathBuf> = targets.iter().map(|t| t.path.clone()).collect();
            let count = paths.len();
            self.spawn_op(move || {
                files::move_many_to_recycle_bin(&paths)?;
                Ok(format!("已移入回收站 {count} 项"))
            });
        }
    }

    pub(super) fn copy_selection(&mut self, cut: bool) {
        let entries: Vec<FileEntry> = self
            .selected_entries()
            .into_iter()
            .filter(|e| !e.is_drive)
            .collect();
        if entries.is_empty() {
            self.notice = Some("请先选择文件或文件夹".into());
            return;
        }
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let n = paths.len();
        match files::set_clipboard_files(&paths, cut) {
            Ok(()) => {
                self.clipboard_has_files = true;
                self.notice = Some(if cut {
                    format!("已剪切 {n} 项，按 Ctrl+V 粘贴到当前文件夹")
                } else {
                    format!("已复制 {n} 项，按 Ctrl+V 粘贴到当前文件夹")
                });
            }
            Err(e) => self.notice = Some(format!("写入系统剪贴板失败：{e}")),
        }
    }

    pub(super) fn paste(&mut self) {
        let Some(dest) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入目标文件夹再粘贴".into());
            return;
        };
        if matches!(self.active_pane().location, Location::RecycleBin) {
            return;
        }
        match files::clipboard_files() {
            Ok(Some(clip)) => {
                self.begin_transfer(clip.paths, dest, clip.cut);
            }
            Ok(None) => {
                if let Ok(Some(text)) = files::clipboard_text()
                    && !text.trim().is_empty()
                {
                    self.op_pending_move = None;
                    let stamp = local_stamp();
                    let base = format!("粘贴 {stamp}.txt");
                    let bytes = text.into_bytes();
                    match files::plan_unique_file(&dest, &base) {
                        Ok(path) => {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            self.run_actions(
                                "粘贴文本",
                                format!("已粘贴为 {name}"),
                                vec![files::FileAction::CreateFile(path, bytes)],
                                false,
                            );
                        }
                        Err(e) => self.notice = Some(e),
                    }
                    return;
                }
                if let Ok(Some(png)) = files::clipboard_image_png() {
                    self.op_pending_move = None;
                    let stamp = local_stamp();
                    let base = format!("粘贴 {stamp}.png");
                    match files::plan_unique_file(&dest, &base) {
                        Ok(path) => {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
                            self.run_actions(
                                "粘贴图片",
                                format!("已粘贴为 {name}"),
                                vec![files::FileAction::CreateFile(path, png)],
                                false,
                            );
                        }
                        Err(e) => self.notice = Some(e),
                    }
                    return;
                }
                self.notice = Some("剪贴板为空，请先复制或剪切文件".into());
            }
            Err(e) => self.notice = Some(e),
        }
    }

    /// 后台扫描目标重名冲突（对照 Arke conflicts::scan），之后直接执行或打开逐项冲突对话框。
    pub(super) fn begin_transfer(&mut self, paths: Vec<PathBuf>, dest: PathBuf, cut: bool) {
        if paths.is_empty() {
            self.notice = Some("没有可操作的项目".into());
            return;
        }
        if self.reject_if_busy() {
            return;
        }
        if !cut
            && self
                .pending_copy
                .as_ref()
                .is_some_and(|pending| pending.matches_paste(&paths, &dest))
        {
            self.resume_interrupted_copy();
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.transfer_scan_pending = Some(rx);
        self.notice = Some("正在检查目标文件夹…".into());
        let _ = std::thread::Builder::new()
            .name("omall-files-scan".into())
            .spawn(move || {
                let scan = files::scan_transfer(&paths, &dest, cut);
                let _ = tx.send(Ok(scan));
            });
    }

    pub(super) fn start_settled_transfer(
        &mut self,
        scan: files::TransferScan,
        choices: &[files::ConflictChoice],
    ) {
        if self.reject_if_busy() {
            return;
        }
        let cut = scan.is_move;
        let sources = scan.sources.clone();
        let settled = files::settle_transfer(&scan, choices);
        if settled.actions.is_empty() {
            self.notice = Some(format!("已跳过 {} 项", settled.skipped));
            return;
        }
        let mut notice = format!(
            "已{} {} 项",
            if cut { "移动" } else { "复制" },
            settled.placed
        );
        if settled.skipped > 0 {
            notice.push_str(&format!("，跳过 {} 项", settled.skipped));
        }
        if settled.replaced > 0 {
            notice.push_str(&format!("，替换 {} 项", settled.replaced));
        }
        let verb = format!(
            "{} {} 项",
            if cut { "移动" } else { "复制" },
            settled.placed
        );
        self.op_pending_move = if cut { Some(sources) } else { None };
        // 含替换的操作无法恢复被覆盖文件，按不可撤销记录（与 Arke 未保留原件时一致）。
        self.run_actions(&verb, notice, settled.actions, settled.replaced > 0);
    }

    pub(super) fn push_history(&mut self, mut entry: HistoryEntry) {
        self.next_history_id += 1;
        match &mut entry {
            HistoryEntry::Doable { id, .. } | HistoryEntry::Blocked { id, .. } => {
                *id = self.next_history_id;
            }
        }
        if matches!(entry, HistoryEntry::Doable { .. }) {
            self.redo_entries.clear();
        }
        self.undo_entries.push(entry);
        if self.undo_entries.len() > UNDO_MAX {
            self.undo_entries.remove(0);
        }
    }

    pub(super) fn run_actions(
        &mut self,
        verb: &str,
        notice: String,
        actions: Vec<files::FileAction>,
        blocked: bool,
    ) {
        if actions.is_empty() {
            self.notice = Some(notice);
            return;
        }
        if self.reject_if_busy() {
            return;
        }
        self.notice = Some(notice.clone());
        if blocked {
            self.pending_blocked = Some(verb.to_string());
        } else {
            self.pending_record = Some(HistoryEntry::Doable {
                id: 0,
                verb: verb.to_string(),
                actions: actions.clone(),
            });
        }
        self.spawn_op(move || {
            files::apply_actions(&actions, false)?;
            Ok(notice)
        });
    }

    pub fn undo(&mut self) {
        if self.reject_if_busy() {
            return;
        }
        let Some(entry) = self.undo_entries.pop() else {
            self.notice = Some("没有可撤销的操作".into());
            return;
        };
        let entry_verb = entry.verb().to_string();
        match entry {
            HistoryEntry::Blocked { .. } => {
                self.undo_entries.push(entry);
                self.notice = Some(format!("无法撤销：{entry_verb}"));
            }
            HistoryEntry::Doable { verb, actions, .. } => {
                self.notice = Some(format!("正在撤销：{verb}…"));
                let acts = actions.clone();
                let verb_msg = verb.clone();
                self.pending_history_op = Some((
                    HistoryDir::Undo,
                    HistoryEntry::Doable {
                        id: 0,
                        verb,
                        actions,
                    },
                ));
                self.spawn_op(move || {
                    files::apply_actions(&acts, true)?;
                    Ok(verb_msg)
                });
            }
        }
    }

    pub fn redo(&mut self) {
        if self.reject_if_busy() {
            return;
        }
        let Some(entry) = self.redo_entries.pop() else {
            self.notice = Some("没有可重做的操作".into());
            return;
        };
        let entry_verb = entry.verb().to_string();
        match entry {
            HistoryEntry::Blocked { .. } => {
                self.redo_entries.push(entry);
                self.notice = Some(format!("无法重做：{entry_verb}"));
            }
            HistoryEntry::Doable { verb, actions, .. } => {
                self.notice = Some(format!("正在重做：{verb}…"));
                let acts = actions.clone();
                let verb_msg = verb.clone();
                self.pending_history_op = Some((
                    HistoryDir::Redo,
                    HistoryEntry::Doable {
                        id: 0,
                        verb,
                        actions,
                    },
                ));
                self.spawn_op(move || {
                    files::apply_actions(&acts, false)?;
                    Ok(verb_msg)
                });
            }
        }
    }

    pub fn handle_conflict_key(&mut self, ev: &KeyDownEvent) -> bool {
        if self.conflict_dialog.is_none() {
            return false;
        }
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control;
        let shift = ev.keystroke.modifiers.shift;
        match key {
            "up" => {
                if let Some(d) = &mut self.conflict_dialog {
                    d.cursor = d.cursor.saturating_sub(1);
                }
            }
            "down" => {
                if let Some(d) = &mut self.conflict_dialog {
                    d.cursor = (d.cursor + 1).min(d.choices.len().saturating_sub(1));
                }
            }
            "home" => {
                if let Some(d) = &mut self.conflict_dialog {
                    d.cursor = 0;
                }
            }
            "end" => {
                if let Some(d) = &mut self.conflict_dialog {
                    d.cursor = d.choices.len().saturating_sub(1);
                }
            }
            "left" if !ctrl => self.step_conflict_choice(false, shift),
            "right" if !ctrl => self.step_conflict_choice(true, shift),
            "1" | "2" | "3" => {
                let idx = match key {
                    "1" => 0,
                    "2" => 1,
                    _ => 2,
                };
                let choice = files::ConflictChoice::ALL[idx];
                if ctrl {
                    self.conflict_choose_all(choice);
                } else {
                    self.conflict_choose_at_cursor(choice);
                }
            }
            "enter" => self.conflict_go(),
            "escape" => {
                self.conflict_dialog = None;
                self.notice = Some("已取消".into());
            }
            _ => {}
        }
        true
    }

    pub(super) fn step_conflict_choice(&mut self, forward: bool, _shift: bool) {
        let Some(d) = &self.conflict_dialog else {
            return;
        };
        let Some(conflict) = d.scan.conflicts.get(d.cursor) else {
            return;
        };
        let allowed: Vec<files::ConflictChoice> = files::ConflictChoice::ALL
            .into_iter()
            .filter(|c| conflict.allows(*c))
            .collect();
        let Some(now) = allowed.iter().position(|c| *c == d.choices[d.cursor]) else {
            return;
        };
        let next = if forward {
            (now + 1).min(allowed.len() - 1)
        } else {
            now.saturating_sub(1)
        };
        if let Some(choice) = allowed.get(next).copied() {
            self.conflict_choose_at_cursor(choice);
        }
    }

    pub fn conflict_choose_at_cursor(&mut self, choice: files::ConflictChoice) {
        let Some(d) = &mut self.conflict_dialog else {
            return;
        };
        let Some(conflict) = d.scan.conflicts.get(d.cursor) else {
            return;
        };
        if conflict.allows(choice) {
            d.choices[d.cursor] = choice;
            d.take_effect = Instant::now();
        }
    }

    pub fn conflict_choose_at(&mut self, ix: usize, choice: files::ConflictChoice) {
        let Some(d) = &mut self.conflict_dialog else {
            return;
        };
        let Some(conflict) = d.scan.conflicts.get(ix) else {
            return;
        };
        if conflict.allows(choice) {
            d.choices[ix] = choice;
            d.cursor = ix;
            d.take_effect = Instant::now();
        }
    }

    pub fn conflict_choose_all(&mut self, choice: files::ConflictChoice) {
        let Some(d) = &mut self.conflict_dialog else {
            return;
        };
        for (slot, conflict) in d.choices.iter_mut().zip(&d.scan.conflicts) {
            if conflict.allows(choice) {
                *slot = choice;
            }
        }
        d.take_effect = Instant::now();
    }

    pub fn conflict_go(&mut self) {
        let Some(d) = self.conflict_dialog.take() else {
            return;
        };
        self.start_settled_transfer(d.scan, &d.choices);
    }

    pub fn move_to_new_folder(&mut self) {
        if self.reject_if_busy() {
            return;
        }
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入一个文件夹".into());
            return;
        };
        let targets: Vec<PathBuf> = self
            .selected_entries()
            .into_iter()
            .filter(|e| !e.is_drive)
            .map(|e| e.path)
            .collect();
        if targets.is_empty() {
            self.notice = Some("请先选择要移动的项目".into());
            return;
        }
        let folder = match files::plan_unique_folder(&dir, "新建文件夹") {
            Ok(p) => p,
            Err(e) => {
                self.notice = Some(e);
                return;
            }
        };
        let mut actions = vec![files::FileAction::CreateDir(folder.clone())];
        let mut count = 0usize;
        for src in targets {
            let Some(name) = src.file_name().map(|n| n.to_os_string()) else {
                continue;
            };
            actions.push(files::FileAction::Move {
                from: src,
                to: folder.join(name),
                overwrite: false,
                expected: None,
            });
            count += 1;
        }
        let fname = folder
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.pending_after_op = Some(PendingAfterOp::SelectAndRename(folder));
        self.run_actions(
            "移到新文件夹",
            format!("已移动 {count} 项到 {fname}"),
            actions,
            false,
        );
    }

    pub fn copy_move_to_other_pane(&mut self, cut: bool) {
        let tab = &self.tabs[self.active_tab];
        if tab.panes.len() < 2 {
            self.notice = Some("请先拆分窗格".into());
            return;
        }
        let cur = self.active_pane_index();
        let other = if cur == 0 { 1 } else { 0 };
        let Some(dest) = tab.panes.get(other).and_then(|p| p.location.dir().cloned()) else {
            self.notice = Some("另一个窗格不在本地文件夹".into());
            return;
        };
        let paths: Vec<PathBuf> = self
            .selected_entries()
            .into_iter()
            .filter(|e| !e.is_drive)
            .map(|e| e.path)
            .collect();
        self.begin_transfer(paths, dest, cut);
    }

    pub fn maybe_start_pending_rename(&mut self, window: &mut Window, cx: &mut Context<Omall>) {
        let Some(path) = self.pending_rename.clone() else {
            return;
        };
        if self.active_pane().loading {
            return;
        }
        self.pending_rename = None;
        let Some(idx) = self
            .active_pane()
            .entries
            .iter()
            .position(|e| e.path == path)
        else {
            return;
        };
        {
            let pane = self.active_pane_mut();
            pane.selected.clear();
            pane.selected.insert(idx);
            pane.cursor = Some(idx);
            pane.anchor = Some(idx);
        }
        self.begin_rename(window, cx);
    }

    pub(super) fn copy_selected_path(&mut self) {
        let paths: Vec<String> = self
            .selected_entries()
            .into_iter()
            .map(|e| e.path.to_string_lossy().to_string())
            .collect();
        self.copy_path_text(paths, "路径");
    }

    /// 复制所选项目相对当前文件夹的路径（不在当前文件夹下的保留完整路径）。
    pub(super) fn copy_relative_paths(&mut self) {
        let base = self.active_pane().location.dir().cloned();
        let paths: Vec<String> = self
            .selected_entries()
            .into_iter()
            .map(
                |e| match base.as_ref().and_then(|b| e.path.strip_prefix(b).ok()) {
                    Some(rel) => rel.to_string_lossy().to_string(),
                    None => e.path.to_string_lossy().to_string(),
                },
            )
            .collect();
        self.copy_path_text(paths, "相对路径");
    }

    pub(super) fn copy_path_text(&mut self, paths: Vec<String>, label: &str) {
        if paths.is_empty() {
            self.notice = Some("请先选择项目".into());
            return;
        }
        let text = paths.join("\n");
        match files::set_clipboard_text(&text) {
            Ok(()) => self.notice = Some(format!("已复制 {} 个{label}", paths.len())),
            Err(e) => self.notice = Some(e),
        }
    }

    pub fn new_text_file(&mut self) {
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入一个文件夹".into());
            return;
        };
        let path = match files::plan_unique_file(&dir, "新建文本文档.txt") {
            Ok(p) => p,
            Err(e) => {
                self.notice = Some(e);
                return;
            }
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.run_actions(
            "新建文本文档",
            format!("已新建文本文件：{name}"),
            vec![files::FileAction::CreateFile(path, Vec::new())],
            false,
        );
    }

    pub fn compress_selected_to_zip(&mut self) {
        if self.reject_if_busy() {
            return;
        }
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入一个文件夹".into());
            return;
        };
        let sources: Vec<PathBuf> = self
            .selected_entries()
            .into_iter()
            .filter(|e| !e.is_drive)
            .map(|e| e.path)
            .collect();
        if sources.is_empty() {
            self.notice = Some("请先选择要压缩的项目".into());
            return;
        }
        let base = if sources.len() == 1 {
            format!(
                "{}.zip",
                sources[0]
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "archive".into())
            )
        } else {
            "压缩包.zip".to_string()
        };
        let out = match files::plan_unique_file(&dir, &base) {
            Ok(p) => p,
            Err(e) => {
                self.notice = Some(e);
                return;
            }
        };
        self.notice = Some(format!("正在压缩 {} 项…", sources.len()));
        self.pending_blocked = Some("压缩为 ZIP".into());
        self.spawn_op(move || {
            let sum = crate::archive::create_zip(&out, &sources, None)?;
            Ok(format!(
                "已创建压缩包（{} 个文件，{}）",
                sum.files,
                crate::views::format_size(sum.bytes.min(usize::MAX as u64) as usize)
            ))
        });
    }

    pub fn open_current_in_terminal(&mut self) {
        let Some(dir) = self.active_pane().location.dir().cloned() else {
            self.notice = Some("请先进入一个文件夹".into());
            return;
        };
        match files::open_terminal(&dir) {
            Ok(()) => self.notice = Some("已在终端中打开当前文件夹".into()),
            Err(e) => self.notice = Some(e),
        }
    }

    pub fn reveal_selected_in_explorer(&mut self) {
        let Some(entry) = self.selected_entries().into_iter().next() else {
            self.notice = Some("请先选择一个项目".into());
            return;
        };
        if let Err(e) = files::reveal_in_explorer(&entry.path) {
            self.notice = Some(e);
        } else {
            self.notice = Some("已在资源管理器中显示".into());
        }
    }

    pub fn open_entry_properties(&mut self) {
        let Some(entry) = self.selected_entries().into_iter().next() else {
            self.notice = Some("请先选择一个项目".into());
            return;
        };
        match files::shell_execute_async("properties", entry.path.as_os_str()) {
            Ok(()) => self.notice = Some("已打开属性窗口".into()),
            Err(e) => self.notice = Some(e),
        }
    }

    pub fn open_selected_with_dialog(&mut self) {
        let Some(entry) = self.selected_entries().into_iter().next() else {
            self.notice = Some("请先选择一个项目".into());
            return;
        };
        if let Err(e) = files::open_with_dialog(&entry.path) {
            self.notice = Some(format!("打开“打开方式”失败：{e}"));
        } else {
            self.notice = Some("已打开“打开方式”对话框".into());
        }
    }

    pub fn restore_all_recycle(&mut self) {
        if self.reject_if_busy() {
            return;
        }
        let items = files::list_recycle_bin();
        if items.is_empty() {
            self.notice = Some("回收站为空".into());
            return;
        }
        self.spawn_op(move || {
            let mut ok = 0usize;
            let mut first_err: Option<String> = None;
            for it in &items {
                match files::restore_recycle_item(it) {
                    Ok(_) => ok += 1,
                    Err(e) => {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
            }
            match first_err {
                Some(e) => Err(format!("已还原 {ok} 项，其余失败：{e}")),
                None => Ok(format!("已还原全部 {ok} 项")),
            }
        });
    }

    pub fn empty_recycle_bin(&mut self) {
        if self.reject_if_busy() {
            return;
        }
        let items = files::list_recycle_bin();
        if items.is_empty() {
            self.notice = Some("回收站为空".into());
            return;
        }
        self.spawn_op(move || {
            for it in &items {
                files::delete_recycle_item(it)?;
            }
            Ok(format!("已清空回收站（{} 项）", items.len()))
        });
    }

    pub(super) fn save_favorites(&mut self, cx: &mut App) {
        let mut prefs = cx.global::<Prefs>().clone();
        prefs.files_favorites = self
            .favorites
            .iter()
            .filter_map(|f| f.location.as_ref())
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        crate::settings::commit_prefs(cx, &prefs);
    }

    pub(super) fn is_favorite(&self, path: &Path) -> bool {
        self.favorites
            .iter()
            .any(|f| f.location.as_deref() == Some(path))
    }

    pub(super) fn toggle_selected_favorites(&mut self, cx: &mut App) {
        let entries = self.selected_entries();
        let targets: Vec<PathBuf> = entries
            .iter()
            .filter(|e| !e.is_drive)
            .map(|e| e.path.clone())
            .collect();
        if targets.is_empty() {
            self.notice = Some("请先选择要收藏的项目".into());
            return;
        }
        let all_fav = targets.iter().all(|p| self.is_favorite(p));
        if all_fav {
            self.favorites
                .retain(|f| f.location.as_ref().is_some_and(|p| !targets.contains(p)));
            self.notice = Some(format!("已从收藏夹移除 {} 项", targets.len()));
        } else {
            let mut added = 0;
            for p in &targets {
                if !self.is_favorite(p) {
                    self.favorites.push(favorite_place(p.clone()));
                    added += 1;
                }
            }
            self.notice = Some(if added > 0 {
                format!("已加入收藏夹 {added} 项")
            } else {
                "所选项目已在收藏夹中".into()
            });
        }
        self.save_favorites(cx);
    }

    pub(super) fn remove_favorite(&mut self, path: &Path, cx: &mut App) {
        self.favorites
            .retain(|f| f.location.as_deref() != Some(path));
        self.save_favorites(cx);
    }

    pub(super) fn restore_recycle_entry(&mut self, entry: &FileEntry) {
        if self.reject_if_busy() {
            return;
        }
        let Some(item) = self.recycle_lookup.get(&entry.path).cloned() else {
            self.notice = Some("未找到回收站记录".into());
            return;
        };
        self.spawn_op(move || {
            let dest = files::restore_recycle_item(&item)?;
            Ok(format!("已还原：{}", dest.display()))
        });
    }

    pub(super) fn toggle_tree(&mut self, path: &Path) {
        if self.expanded.contains(path) {
            self.expanded.remove(path);
            return;
        }
        if !self.tree_children.contains_key(path) && !self.tree_loading.contains(path) {
            self.tree_loading.insert(path.to_path_buf());
            let (tx, rx) = mpsc::channel();
            self.tree_pending.push(rx);
            let p = path.to_path_buf();
            let _ = std::thread::Builder::new()
                .name("omall-files-tree".into())
                .spawn(move || {
                    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&p)
                        .map(|rd| {
                            rd.flatten()
                                .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                                .map(|e| e.path())
                                .collect()
                        })
                        .unwrap_or_default();
                    dirs.sort_by(|a, b| {
                        a.file_name()
                            .map(|n| n.to_string_lossy().to_lowercase())
                            .cmp(&b.file_name().map(|n| n.to_string_lossy().to_lowercase()))
                    });
                    dirs.truncate(TREE_CHILD_LIMIT);
                    let _ = tx.send(TreeMsg { path: p, dirs });
                });
        }
        self.expanded.insert(path.to_path_buf());
    }

    pub fn toggle_cursor_selection(&mut self) {
        let Some(idx) = self
            .active_pane()
            .cursor
            .or_else(|| self.active_pane().selected.iter().next().copied())
        else {
            return;
        };
        {
            let pane = self.active_pane_mut();
            if !pane.selected.remove(&idx) {
                pane.selected.insert(idx);
            }
            pane.anchor = Some(idx);
        }
        self.refresh_preview();
    }

    pub fn open_dir_new_tab(&mut self, path: PathBuf, window: &mut Window, cx: &mut App) -> bool {
        let Ok(abs) = files::absolute(&path) else {
            return false;
        };
        if !abs.is_dir() {
            return false;
        }
        let show_hidden = cx.global::<Prefs>().files_show_hidden;
        self.tabs
            .push(TabState::new(Location::Dir(abs), show_hidden));
        self.active_tab = self.tabs.len() - 1;
        self.sync_inputs(window, cx);
        self.load_active_pane(true);
        self.refresh_preview();
        self.persist_dir(cx);
        true
    }

    pub fn new_tab(&mut self, window: &mut Window, cx: &mut App) {
        let loc = self.active_pane().location.clone();
        let show_hidden = cx.global::<Prefs>().files_show_hidden;
        self.tabs.push(TabState::new(loc, show_hidden));
        self.active_tab = self.tabs.len() - 1;
        self.sync_inputs(window, cx);
        self.load_active_pane(false);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    pub(super) fn duplicate_tab(&mut self, window: &mut Window, cx: &mut App) {
        let loc = self.active_pane().location.clone();
        let show_hidden = cx.global::<Prefs>().files_show_hidden;
        self.tabs.push(TabState::new(loc, show_hidden));
        self.active_tab = self.tabs.len() - 1;
        self.sync_inputs(window, cx);
        self.load_active_pane(true);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    pub(super) fn close_tab(&mut self, idx: usize, window: &mut Window, cx: &mut App) {
        if self.tabs.len() <= 1 {
            self.notice = Some("至少保留一个标签页".into());
            return;
        }
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        } else if self.active_tab > idx {
            self.active_tab -= 1;
        }
        self.sync_inputs(window, cx);
        self.load_active_pane(false);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    pub(super) fn switch_tab(&mut self, idx: usize, window: &mut Window, cx: &mut App) {
        if idx >= self.tabs.len() || idx == self.active_tab {
            return;
        }
        self.active_tab = idx;
        self.rename_target = None;
        self.delete_targets.clear();
        self.path_menu_open = false;
        self.sync_inputs(window, cx);
        self.load_active_pane(false);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    pub(super) fn next_tab(&mut self, delta: isize, window: &mut Window, cx: &mut App) {
        if self.tabs.len() <= 1 {
            return;
        }
        let n = self.tabs.len() as isize;
        let next = (self.active_tab as isize + delta).rem_euclid(n) as usize;
        self.switch_tab(next, window, cx);
    }

    pub(super) fn toggle_split(&mut self, window: &mut Window, cx: &mut App) {
        let show_hidden = cx.global::<Prefs>().files_show_hidden;
        let tab = self.active_tab_mut();
        if tab.panes.len() == 1 {
            let loc = tab.active().location.clone();
            tab.panes.push(PaneState::new(loc, show_hidden));
            tab.active_pane = 1;
        } else {
            tab.panes.truncate(1);
            tab.active_pane = 0;
        }
        self.sync_inputs(window, cx);
        self.load_active_pane(false);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    pub(super) fn activate_pane(&mut self, pane_idx: usize, window: &mut Window, cx: &mut App) {
        let tab = self.active_tab_mut();
        if pane_idx >= tab.panes.len() || tab.active_pane == pane_idx {
            return;
        }
        tab.active_pane = pane_idx;
        self.last_click = None;
        self.path_editing = false;
        self.sync_inputs(window, cx);
        self.refresh_preview();
        self.persist_dir(cx);
    }

    pub(super) fn has_split(&self) -> bool {
        self.active_tab().panes.len() > 1
    }

    pub(super) fn has_back(&self) -> bool {
        !self.active_pane().back.is_empty()
    }

    pub(super) fn has_forward(&self) -> bool {
        !self.active_pane().forward.is_empty()
    }

    pub(super) fn path_segments(&self) -> Vec<(String, Location)> {
        let loc = self.active_pane().location.clone();
        match loc {
            Location::Home => vec![("主页".into(), Location::Home)],
            Location::RecycleBin => vec![("回收站".into(), Location::RecycleBin)],
            Location::Dir(path) => {
                let mut chain: Vec<&Path> = path.ancestors().collect();
                chain.reverse();
                chain
                    .into_iter()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(|p| {
                        let name = if p.parent().is_none() {
                            p.to_string_lossy().to_string()
                        } else {
                            p.file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| p.to_string_lossy().to_string())
                        };
                        (name, Location::Dir(p.to_path_buf()))
                    })
                    .collect()
            }
        }
    }

    pub fn cancel_path_edit(&mut self) -> bool {
        if self.path_editing {
            self.path_editing = false;
            true
        } else {
            false
        }
    }

    pub(super) fn begin_path_edit(&mut self, window: &mut Window, cx: &mut App) {
        let text = self
            .active_pane()
            .location
            .dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        self.path_editing = true;
        self.path_menu_open = false;
        self.path_input
            .update(cx, |st, cx| st.set_value(text, window, cx));
        self.path_input.update(cx, |st, cx| st.focus(window, cx));
    }
}
