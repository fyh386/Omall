use super::*;

pub(super) async fn ensure_session(
    shared: &Arc<Mutex<Shared>>,
    session_lock: &tokio::sync::Mutex<()>,
) -> Result<Arc<Session>, String> {
    if let Some(s) = lock(shared).session.clone() {
        return Ok(s);
    }
    let _guard = session_lock.lock().await;
    if let Some(s) = lock(shared).session.clone() {
        return Ok(s);
    }
    let (speed_limit, listen_port, peer_limit) = {
        let s = lock(shared);
        (s.speed_limit, s.bt_listen_port, s.bt_peer_limit)
    };
    let default_dir = Prefs::dir().join("downloads");
    let _ = fs::create_dir_all(&default_dir);
    let bps = speed_limit.and_then(|v| NonZeroU32::new(v.min(u32::MAX as u64) as u32));
    let listen_addr: std::net::SocketAddr =
        (std::net::Ipv6Addr::UNSPECIFIED, listen_port.unwrap_or(0)).into();
    let opts = SessionOptions {
        listen: Some(ListenerOptions {
            listen_addr,
            ..Default::default()
        }),
        ratelimits: LimitsConfig {
            upload_bps: None,
            download_bps: bps,
        },
        client_name_and_version: Some(USER_AGENT.to_string()),
        peer_limit,
        ..Default::default()
    };
    let session = Session::new_with_opts(default_dir, opts)
        .await
        .map_err(|e| format!("初始化 BT 引擎失败：{e}"))?;
    lock(shared).session = Some(session.clone());
    Ok(session)
}

pub(super) fn torrent_meta(handle: &Arc<ManagedTorrent>) -> (Option<String>, Vec<String>) {
    let name = handle.name();
    let files = handle
        .with_metadata(|m| {
            m.file_infos
                .iter()
                .map(|f| {
                    handle
                        .output_folder()
                        .join(&f.relative_filename)
                        .to_string_lossy()
                        .to_string()
                })
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    (name, files)
}

pub(super) fn torrent_file_infos(handle: &Arc<ManagedTorrent>) -> Vec<TorrentFileInfo> {
    handle
        .with_metadata(|m| {
            m.file_infos
                .iter()
                .enumerate()
                .map(|(index, f)| TorrentFileInfo {
                    index,
                    path: f.relative_filename.to_string_lossy().to_string(),
                    size: f.len,
                    selected: true,
                })
                .collect::<Vec<TorrentFileInfo>>()
        })
        .unwrap_or_default()
}

pub(super) async fn run_torrent_add(
    shared: Arc<Mutex<Shared>>,
    session_lock: Arc<tokio::sync::Mutex<()>>,
    id: u64,
) {
    let result: Result<(), String> = async {
        let (source, save_dir, trackers) = {
            let s = lock(&shared);
            let Some(t) = s.tasks.iter().find(|t| t.id == id) else {
                return Ok(());
            };
            (
                t.source.clone(),
                t.save_dir.clone(),
                s.bt_trackers.clone(),
            )
        };
        let session = ensure_session(&shared, &session_lock).await?;
        let add = if Path::new(&source).is_file() {
            let bytes = tokio::fs::read(&source)
                .await
                .map_err(|e| format!("读取种子文件失败：{e}"))?;
            AddTorrent::from_bytes(bytes)
        } else if source.starts_with("magnet:") {
            // 自定义 Tracker 需并入磁力链接（librqbit 添加磁力时不读取 opts.trackers）。
            AddTorrent::from_url(append_magnet_trackers(&source, &trackers))
        } else {
            AddTorrent::from_url(source.clone())
        };
        let opts = AddTorrentOptions {
            paused: true,
            overwrite: true,
            output_folder: Some(save_dir),
            trackers: if trackers.is_empty() {
                None
            } else {
                Some(trackers.clone())
            },
            ..Default::default()
        };
        let resp = session
            .add_torrent(add, Some(opts))
            .await
            .map_err(|e| format!("添加种子任务失败：{e}"))?;
        let (torrent_id, handle) = match resp {
            AddTorrentResponse::Added(tid, h)
            | AddTorrentResponse::AlreadyManaged(tid, h) => (tid, h),
            _ => return Err("无法解析种子内容".into()),
        };
        let (name, files) = torrent_meta(&handle);
        let mut file_infos = torrent_file_infos(&handle);
        let pre_selected = lock(&shared).pending_selection.remove(&id);
        let mut applied_selection = None;
        if let Some(mut sel) = pre_selected {
            sel.retain(|idx| file_infos.iter().any(|f| f.index == *idx));
            if sel.is_empty() {
                let mut s = lock(&shared);
                if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
                    t.status = TaskStatus::Failed;
                    t.error = Some("请至少选择一个文件".into());
                    s.persist_version += 1;
                }
                return Err("请至少选择一个文件".into());
            }
            let chosen: HashSet<usize> = sel.iter().copied().collect();
            if chosen.len() < file_infos.len() {
                session
                    .update_only_files(&handle, &chosen)
                    .await
                    .map_err(|e| format!("设置下载文件失败：{e}"))?;
            }
            for f in &mut file_infos {
                f.selected = chosen.contains(&f.index);
            }
            applied_selection = Some(());
        }
        let (still_exists, needs_start) = {
            let mut s = lock(&shared);
            if let Some(pos) = s.tasks.iter().position(|t| t.id == id) {
                s.controls.insert(
                    id,
                    Control::Torrent {
                        handle: handle.clone(),
                        torrent_id,
                    },
                );
                let t = &mut s.tasks[pos];
                if let Some(n) = name {
                    let sn = sanitize_filename(&n);
                    t.name = sn.clone();
                    if t.output_path.is_empty() {
                        t.output_path = Path::new(&t.save_dir)
                            .join(&sn)
                            .to_string_lossy()
                            .to_string();
                    }
                } else if t.output_path.is_empty() {
                    t.output_path = Path::new(&t.save_dir)
                        .join(&t.name)
                        .to_string_lossy()
                        .to_string();
                }
                if !files.is_empty() {
                    t.files = files;
                }
                t.selecting = applied_selection.is_none() && file_infos.len() > 1;
                t.torrent_files = file_infos;
                let selecting = t.selecting;
                t.status = if selecting {
                    TaskStatus::Paused
                } else {
                    TaskStatus::Downloading
                };
                t.error = None;
                s.persist_version += 1;
                (true, !selecting)
            } else {
                (false, false)
            }
        };
        if !still_exists {
            let _ = session
                .delete(TorrentIdOrHash::Id(torrent_id), false)
                .await;
            return Ok(());
        }
        if needs_start {
            let _ = session.unpause(&handle).await;
        }
        let session_arc = session.clone();
        tokio::spawn(watch_torrent(shared.clone(), id, handle, session_arc));
        Ok(())
    }
    .await;
    if let Err(e) = result {
        let mut s = lock(&shared);
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
            if matches!(t.status, TaskStatus::Downloading | TaskStatus::Queued) {
                t.status = TaskStatus::Failed;
                t.error = Some(e);
                s.persist_version += 1;
            }
        }
        if matches!(s.controls.get(&id), Some(Control::Abort(_))) {
            s.controls.remove(&id);
        }
    }
}

pub(super) async fn watch_torrent(
    shared: Arc<Mutex<Shared>>,
    id: u64,
    handle: Arc<ManagedTorrent>,
    session: Arc<Session>,
) {
    let mut last_meta_name: Option<String> = None;
    let mut last_net: Option<(u64, u64)> = None;
    loop {
        tokio::time::sleep(Duration::from_millis(TORRENT_WATCH_INTERVAL_MS)).await;
        let exists = lock(&shared).tasks.iter().any(|t| t.id == id);
        if !exists {
            break;
        }
        let (name_opt, files) = torrent_meta(&handle);
        let stats = handle.stats();
        // LiveStats 在暂停/恢复时会重建，暂停期间清空基线避免恢复后重复计数。
        let cur_net = stats
            .live
            .as_ref()
            .map(|l| (l.snapshot.fetched_bytes, l.snapshot.uploaded_bytes));
        if let (Some((rx, tx)), Some((prev_rx, prev_tx))) = (cur_net, last_net) {
            crate::self_monitor::add_rx(rx.saturating_sub(prev_rx));
            crate::self_monitor::add_tx(tx.saturating_sub(prev_tx));
        }
        last_net = cur_net;
        let mut completed_now = false;
        {
            let mut s = lock(&shared);
            let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) else {
                break;
            };
            let mut changed = false;
            if let Some(n) = name_opt
                && last_meta_name.as_deref() != Some(n.as_str())
            {
                let sn = sanitize_filename(&n);
                last_meta_name = Some(n);
                if t.name != sn {
                    t.name = sn.clone();
                    changed = true;
                }
                if t.output_path.is_empty() {
                    t.output_path = Path::new(&t.save_dir)
                        .join(&sn)
                        .to_string_lossy()
                        .to_string();
                    changed = true;
                }
            }
            if !files.is_empty() && t.files != files {
                t.files = files;
                changed = true;
            }
            if stats.total_bytes > 0 {
                t.progress.set_total(stats.total_bytes);
                t.progress
                    .set_done(stats.progress_bytes.min(stats.total_bytes));
            } else {
                t.progress.set_done(stats.progress_bytes);
            }
            let live_peers = stats
                .live
                .as_ref()
                .map(|l| l.snapshot.peer_stats.live as u64)
                .unwrap_or(0);
            t.progress.set_connections(if t.status == TaskStatus::Downloading {
                live_peers
            } else {
                0
            });
            t.progress.set_units(0, 0);
            match t.status {
                TaskStatus::Paused | TaskStatus::Stopped | TaskStatus::Completed => {}
                _ => match stats.state {
                    TorrentStatsState::Error => {
                        let err = stats.error.unwrap_or_else(|| "BT 下载错误".into());
                        if t.status != TaskStatus::Failed || t.error.as_deref() != Some(err.as_str())
                        {
                            t.status = TaskStatus::Failed;
                            t.progress.set_connections(0);
                            t.error = Some(err);
                            changed = true;
                        }
                    }
                    _ if stats.finished => {
                        t.status = TaskStatus::Completed;
                        t.error = None;
                        t.progress.set_connections(0);
                        if stats.total_bytes > 0 {
                            t.progress.set_total(stats.total_bytes);
                            t.progress.set_done(stats.total_bytes);
                        }
                        changed = true;
                        completed_now = true;
                    }
                    _ => {
                        if t.status == TaskStatus::Failed {
                            t.status = TaskStatus::Downloading;
                            t.error = None;
                            changed = true;
                        }
                    }
                },
            }
            if changed {
                s.persist_version += 1;
            }
        }
        if completed_now {
            let _ = session.pause(&handle).await;
            break;
        }
    }
}

