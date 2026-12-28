use super::*;

impl Omall {
    pub(super) fn shortcut_matches(shortcut: &str, ev: &KeyDownEvent) -> bool {
        let mut ctrl = false;
        let mut shift = false;
        let mut alt = false;
        let mut key = String::new();
        for part in shortcut.split('+') {
            let lower = part.trim().to_ascii_lowercase();
            match lower.as_str() {
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                "alt" => alt = true,
                "" => key = "+".to_string(),
                other => key = other.to_string(),
            }
        }
        if key.is_empty() {
            return false;
        }
        let m = &ev.keystroke.modifiers;
        m.control == ctrl
            && m.shift == shift
            && m.alt == alt
            && ev.keystroke.key.eq_ignore_ascii_case(&key)
    }

    /// 全局快捷键事件：截图打开选区覆盖层，录屏在录制中切换停止。
    pub(super) fn handle_hotkey_event(&mut self, ev: HotkeyEvent, cx: &mut Context<Self>) {
        match ev {
            HotkeyEvent::Screenshot => {
                if crate::screenshot::overlay_active() {
                    return;
                }
                let save_dir = cx.global::<Prefs>().shortcuts.save_dir_path();
                crate::views::overlay::open_overlay(
                    crate::screenshot::OverlayMode::Screenshot,
                    save_dir,
                    cx,
                );
            }
            HotkeyEvent::Recording => {
                if crate::record::is_recording() {
                    crate::record::stop();
                    return;
                }
                if crate::screenshot::overlay_active() {
                    return;
                }
                let save_dir = cx.global::<Prefs>().shortcuts.save_dir_path();
                crate::views::overlay::open_overlay(
                    crate::screenshot::OverlayMode::RecordRegion,
                    save_dir,
                    cx,
                );
            }
        }
    }

    /// 根节点统一承接 manifest 中声明的快捷键（文件管理已有自己的键盘处理）。
    pub(super) fn handle_manifest_shortcut(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modal_blocks_pane_keys() {
            return false;
        }
        if self.active == Tab::Files {
            return false;
        }
        // 功能关闭时不响应其 manifest 快捷键。
        if !self.active.enabled_in(cx.global::<Prefs>()) {
            return false;
        }
        let manifest = self.active.manifest(&self.manifests);
        let Some(cmd) = manifest
            .commands
            .iter()
            .find(|c| {
                c.shortcut
                    .as_deref()
                    .is_some_and(|s| Self::shortcut_matches(s, ev))
            })
            .cloned()
        else {
            return false;
        };
        self.handle_command(&cmd.id, window, cx);
        true
    }

    pub(crate) fn handle_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "ai.new" => {
                self.ai.new_chat(window, cx);
                cx.notify();
            }
            "clean.scan" => {
                self.clean.start_scan();
                cx.notify();
            }
            "clean.clean" => {
                self.clean.request_clean();
                cx.notify();
            }
            "monitor.refresh" => {
                self.monitor.refresh();
                cx.notify();
            }
            "ai.settings" => {
                self.open_settings(window, cx, SettingsTab::Ai);
            }
            "image.open" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| dialog.add_filter(crate::i18n::t("图片"), crate::views::IMAGE_EXTS),
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "image.prev" => self.image.prev(),
            "image.next" => self.image.next(),
            "image.find" => self.open_pdf_find(window, cx),
            "image.zoom_out" => self.image.zoom_out(),
            "image.zoom_in" => self.image.zoom_in(),
            "image.rotate" => self.image.rotate_right(),
            "image.fit" => self.image.fit(),
            "image.set_wallpaper" => match self.image.set_wallpaper() {
                Ok(()) => self.image.notice = Some("已设为桌面壁纸".into()),
                Err(e) => self.image.notice = Some(format!("设置壁纸失败：{e}")),
            },
            "text.open" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("文本"),
                            &[
                                "txt", "log", "json", "xml", "yaml", "yml", "toml", "ini", "csv",
                                "md",
                            ],
                        )
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "text.find" => self.open_text_find(false, window, cx),
            "text.replace" => self.open_text_find(true, window, cx),
            "text.format_json" => {
                self.text.format_json(window, cx);
                cx.notify();
            }
            "text.save" => {
                if self.text.path.is_some() {
                    self.text.save(cx);
                } else {
                    let file_name = self.text.file_name.clone();
                    let text = self.text.editor.read(cx).value().to_string();
                    crate::dialog::save_file(
                        window,
                        cx,
                        move |dialog| dialog.set_file_name(file_name),
                        |picked, this, _window, cx| {
                            if let Some(path) = picked {
                                this.text.write_to(path, text);
                                cx.notify();
                            }
                        },
                    );
                }
            }
            "md.open" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter("Markdown", &["md", "markdown", "mdown", "mkd", "txt"])
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "md.find" => self.open_markdown_find(false, window, cx),
            "md.replace" => self.open_markdown_find(true, window, cx),
            "md.save" => {
                if self.md.path.is_some() {
                    self.md.save(cx);
                } else {
                    let file_name = self.md.file_name.clone();
                    let text = self.md.editor.read(cx).value().to_string();
                    crate::dialog::save_file(
                        window,
                        cx,
                        move |dialog| dialog.set_file_name(file_name),
                        |picked, this, _window, cx| {
                            if let Some(path) = picked {
                                this.md.write_to(path, text);
                                cx.notify();
                            }
                        },
                    );
                }
            }
            "md.toggle" => {
                self.md.mode = match self.md.mode {
                    MdMode::Read => MdMode::Edit,
                    MdMode::Edit => MdMode::Split,
                    MdMode::Split => MdMode::Read,
                };
            }
            "office.open" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("Office 文档"),
                            &["doc", "docx", "xls", "xlsx", "ppt", "pptx"],
                        )
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "office.find" => self.open_office_find(window, cx),
            "office.edit" => {
                if let Some(path) = self.office.path.clone() {
                    match crate::office::open_as_with_editor(&path) {
                        Ok(()) => {
                            self.office.notice =
                                Some("已打开系统「打开方式」，请选择本机 Office 编辑软件".into())
                        }
                        Err(e) => self.office.notice = Some(e),
                    }
                } else {
                    self.office.notice = Some("请先打开一个 Office 文件".into());
                }
            }
            "archive.open" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("压缩包"),
                            &[
                                "zip", "7z", "rar", "tar", "tgz", "gz", "txz", "xz", "tzst", "zst",
                                "tbz2", "bz2", "lz4", "iso", "cab", "deb", "rpm", "cpio", "jar",
                                "apk", "whl", "epub",
                            ],
                        )
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "archive.extract_all" => {
                if let Some(path) = self.archive.path.clone() {
                    self.extract_archive_dialog(path, cx);
                } else {
                    self.archive.notice = Some("请先打开一个压缩包".into());
                }
            }
            "archive.create" => {
                crate::dialog::pick_files(
                    window,
                    cx,
                    |dialog| dialog.set_title(crate::i18n::t("选择要压缩的文件")),
                    |picked, _this, window, cx| {
                        let Some(files) = picked else {
                            return;
                        };
                        if files.is_empty() {
                            return;
                        }
                        crate::dialog::save_file(
                            window,
                            cx,
                            |dialog| {
                                dialog
                                    .add_filter(crate::i18n::t("ZIP 压缩包"), &["zip"])
                                    .add_filter(crate::i18n::t("RAR 压缩包"), &["rar"])
                                    .add_filter(crate::i18n::t("7Z 压缩包"), &["7z"])
                                    .add_filter(
                                        crate::i18n::t("TAR / 压缩 TAR"),
                                        &["tar", "gz", "xz", "zst", "bz2", "lz4"],
                                    )
                                    .set_file_name("archive.zip")
                            },
                            |picked_out, this, window, cx| {
                                let Some(mut out) = picked_out else {
                                    return;
                                };
                                if out.extension().is_none() {
                                    out.set_extension("zip");
                                }
                                let lower = out
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                                    .unwrap_or_default();
                                let creatable = [
                                    ".zip", ".rar", ".7z", ".tar", ".tar.gz", ".tgz", ".tar.xz",
                                    ".txz", ".tar.zst", ".tzst", ".tar.bz2", ".tbz2", ".tbz",
                                    ".tar.lz4", ".tlz4", ".gz", ".xz", ".zst", ".bz2", ".lz4",
                                ]
                                .iter()
                                .any(|suffix| lower.ends_with(suffix));
                                if creatable {
                                    this.open_password_prompt(
                                        crate::i18n::t("创建压缩包"),
                                        crate::i18n::t(
                                            "设置压缩密码（留空则不加密）：仅 ZIP 使用 AES-256、RAR 使用 RAR5 AES-256；其他格式请留空",
                                        ),
                                        "创建",
                                        PasswordAction::CreateArchive { out, files },
                                        true,
                                        None,
                                        window,
                                        cx,
                                    );
                                } else {
                                    this.archive.notice =
                                        Some(format!("不支持的压缩创建格式：{lower}"));
                                    cx.notify();
                                }
                            },
                        );
                    },
                );
            }
            "media.open" => {
                let exts: Vec<String> = self
                    .manifests
                    .media
                    .file_bindings
                    .iter()
                    .flat_map(|b| b.extensions.iter().cloned())
                    .collect();
                crate::dialog::pick_file(
                    window,
                    cx,
                    move |dialog| {
                        let refs: Vec<&str> = exts.iter().map(String::as_str).collect();
                        dialog.add_filter(crate::i18n::t("音视频"), &refs)
                    },
                    |picked, this, window, cx| {
                        if let Some(path) = picked {
                            this.route_path(path, window, cx);
                        }
                    },
                );
            }
            "media.toggle_play" => self.media.toggle_play(),
            "media.stop" => self.media.stop(),
            "media.toggle_hwdec" => self.media.toggle_hw(),
            "media.fullscreen" => {
                crate::fullscreen::toggle(window);
                cx.notify();
            }
            "media.open_subtitle" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| {
                        dialog.add_filter(
                            crate::i18n::t("字幕文件"),
                            &["srt", "ass", "ssa", "vtt", "sub"],
                        )
                    },
                    |picked, this, _window, cx| {
                        if let Some(path) = picked {
                            this.media.open_subtitle(&path);
                        } else {
                            this.media.notice = Some(crate::i18n::t("已取消加载字幕").to_string());
                        }
                        cx.notify();
                    },
                );
            }
            "media.speed" => self.media.cycle_speed(),
            "download.open_torrent" => {
                crate::dialog::pick_file(
                    window,
                    cx,
                    |dialog| dialog.add_filter(crate::i18n::t("BitTorrent 种子"), &["torrent"]),
                    |picked, this, _window, cx| {
                        if let Some(path) = picked {
                            this.download.add_torrent_file(&path);
                            cx.notify();
                        }
                    },
                );
            }
            "download.pause_all" => self.download.manager.pause_all(),
            "download.resume_all" => self.download.manager.resume_all(),
            "files.up" => self.files.go_up(window, cx),
            "files.refresh" => self.files.refresh(),
            "files.new_folder" => self.files.new_folder(),
            "files.rename" => self.files.begin_rename(window, cx),
            "files.delete" => self.files.begin_delete(),
            "recommend.open_ibisoffice" => self.open_recommend_target("ibisoffice"),
            "recommend.open_argus" => self.open_recommend_target("argus"),
            "recommend.open_lightc" => self.open_recommend_target("lightc"),
            "recommend.open_arke" => self.open_recommend_target("arke"),
            _ => {}
        }
        cx.notify();
    }
}
