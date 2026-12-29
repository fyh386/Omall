use super::*;

/// 断点侧车落盘最小间隔；完成全部分片时忽略节流立即落盘。
const SIDECAR_SAVE_INTERVAL_MS: u64 = 1000;

#[derive(Serialize, Deserialize)]
pub(super) struct HttpSidecar {
    total: u64,
    chunk_size: u64,
    done: Vec<u64>,
}

pub(super) fn adaptive_chunk_size(total: u64, connections: usize) -> u64 {
    let target = total / (connections as u64 * 4).max(1);
    target.clamp(HTTP_CHUNK_MIN, HTTP_CHUNK_MAX)
}

pub(super) fn parse_content_range_total(v: &str) -> Option<u64> {
    let slash = v.rfind('/')?;
    let tail = v[slash + 1..].trim();
    if tail == "*" {
        return None;
    }
    tail.parse().ok()
}

pub(super) fn filename_from_headers(headers: &HeaderMap, final_url: &str) -> Option<String> {
    if let Some(cd) = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
    {
        for part in cd.split(';') {
            let part = part.trim();
            if let Some(v) = part.strip_prefix("filename*=") {
                let v = v.trim_matches('"');
                let decoded = v.splitn(3, '\'').nth(2).unwrap_or(v);
                return Some(percent_decode(decoded));
            }
        }
        for part in cd.split(';') {
            if let Some(v) = part.trim().strip_prefix("filename=") {
                return Some(v.trim().trim_matches('"').trim_matches('\'').to_string());
            }
        }
    }
    Url::parse(final_url).ok().and_then(|u| url_basename(&u))
}

const MAX_HTTP_FILE_BYTES: u64 = 512 * 1024 * 1024 * 1024;

pub(super) async fn probe_http(
    client: &Client,
    url: &str,
) -> Result<(u64, bool, Option<String>), String> {
    let resp = client
        .get(url)
        .header(RANGE, "bytes=0-0")
        .send()
        .await
        .map_err(|e| format!("连接服务器失败：{e}"))?;
    let status = resp.status();
    let final_url = resp.url().to_string();
    let filename = filename_from_headers(resp.headers(), &final_url);
    if status == StatusCode::PARTIAL_CONTENT {
        let total = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_total)
            .unwrap_or(0);
        drop(resp);
        if total > MAX_HTTP_FILE_BYTES {
            return Err(format!("文件大小超过上限（{MAX_HTTP_FILE_BYTES} 字节）"));
        }
        Ok((total, total > 0, filename))
    } else if status.is_success() {
        let total = resp
            .content_length()
            .or_else(|| {
                resp.headers()
                    .get(reqwest::header::CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse().ok())
            })
            .unwrap_or(0);
        drop(resp);
        if total > MAX_HTTP_FILE_BYTES {
            return Err(format!("文件大小超过上限（{MAX_HTTP_FILE_BYTES} 字节）"));
        }
        Ok((total, false, filename))
    } else {
        Err(format!("服务器返回 HTTP {}", status.as_u16()))
    }
}

pub(super) struct HttpCtx {
    client: Client,
    limiter: Arc<SpeedLimiter>,
    url: String,
    total: u64,
    chunk_size: u64,
    n_chunks: usize,
    file: Arc<tokio::sync::Mutex<tokio::fs::File>>,
    done: Mutex<Vec<bool>>,
    next: AtomicUsize,
    sidecar: PathBuf,
    started: Instant,
    last_sidecar_ms: std::sync::atomic::AtomicU64,
    progress: Arc<Progress>,
}

pub(super) fn save_http_sidecar(
    path: &Path,
    total: u64,
    chunk_size: u64,
    done: &[u64],
) -> std::io::Result<()> {
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    let data = HttpSidecar {
        total,
        chunk_size,
        done: done.to_vec(),
    };
    let text = serde_json::to_string(&data).map_err(std::io::Error::other)?;
    fs::write(&tmp, text)?;
    let _ = fs::remove_file(path);
    fs::rename(&tmp, path)
}

pub(super) async fn write_at(
    file: &tokio::sync::Mutex<tokio::fs::File>,
    offset: u64,
    data: &[u8],
) -> Result<(), String> {
    let mut f = file.lock().await;
    f.seek(std::io::SeekFrom::Start(offset))
        .await
        .map_err(|e| format!("定位写入位置失败：{e}"))?;
    f.write_all(data)
        .await
        .map_err(|e| format!("写入文件失败：{e}"))
}

pub(super) async fn fetch_chunk_once(
    ctx: &HttpCtx,
    start: u64,
    end_ex: u64,
) -> Result<(), (String, u64)> {
    let len = end_ex - start;
    let resp = ctx
        .client
        .get(&ctx.url)
        .header(RANGE, format!("bytes={}-{}", start, end_ex - 1))
        .send()
        .await
        .map_err(|e| (format!("连接失败：{e}"), 0))?;
    let status = resp.status();
    if !(status == StatusCode::PARTIAL_CONTENT || status.is_success()) {
        return Err((format!("HTTP {}", status.as_u16()), 0));
    }
    if status == StatusCode::OK && len != ctx.total {
        return Err(("服务器不支持 Range 分块下载".to_string(), 0));
    }
    let _conn = ConnGuard::new(&ctx.progress);
    let mut resp = resp;
    let mut written = 0u64;
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if written >= len {
                    break;
                }
                let take = ((len - written) as usize).min(chunk.len());
                let slice = &chunk[..take];
                write_at(&ctx.file, start + written, slice)
                    .await
                    .map_err(|e| (e, written))?;
                ctx.limiter.acquire(slice.len() as u64).await;
                crate::self_monitor::add_rx(slice.len() as u64);
                ctx.progress.add_done(slice.len() as u64);
                written += take as u64;
                if written >= len {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => return Err((format!("读取数据失败：{e}"), written)),
        }
    }
    if written < len {
        Err((format!("数据不完整（{written}/{len} 字节）"), written))
    } else {
        Ok(())
    }
}

pub(super) async fn http_worker(ctx: Arc<HttpCtx>) -> Result<(), String> {
    loop {
        let idx = {
            let done = lock(&ctx.done);
            let mut found = None;
            loop {
                let i = ctx.next.fetch_add(1, Ordering::Relaxed);
                if i >= ctx.n_chunks {
                    break;
                }
                if !done[i] {
                    found = Some(i);
                    break;
                }
            }
            found
        };
        let Some(idx) = idx else {
            return Ok(());
        };
        let start = idx as u64 * ctx.chunk_size;
        let end_ex = (start + ctx.chunk_size).min(ctx.total);
        let mut last_err = String::new();
        let mut ok = false;
        for attempt in 0..=RETRIES {
            match fetch_chunk_once(&ctx, start, end_ex).await {
                Ok(()) => {
                    ok = true;
                    break;
                }
                Err((e, written)) => {
                    if written > 0 {
                        ctx.progress.sub_done(written);
                    }
                    last_err = e;
                    if attempt < RETRIES {
                        tokio::time::sleep(retry_delay(attempt)).await;
                    }
                }
            }
        }
        if !ok {
            return Err(format!("分片 {} 下载失败：{last_err}", idx + 1));
        }
        // 在持有 done 锁时原子更新；侧车按节流间隔落盘（全部分片完成时立即落盘），
        // 避免每个分片都同步写盘和 O(n) 序列化阻塞工作线程。
        let mut d = lock(&ctx.done);
        d[idx] = true;
        let all_done = d.iter().all(|&b| b);
        let now_ms = ctx.started.elapsed().as_millis() as u64;
        let last = ctx.last_sidecar_ms.load(Ordering::Relaxed);
        if all_done || now_ms.saturating_sub(last) >= SIDECAR_SAVE_INTERVAL_MS {
            ctx.last_sidecar_ms.store(now_ms, Ordering::Relaxed);
            let done_list: Vec<u64> = d
                .iter()
                .enumerate()
                .filter_map(|(i, &b)| b.then_some(i as u64))
                .collect();
            save_http_sidecar(&ctx.sidecar, ctx.total, ctx.chunk_size, &done_list)
                .map_err(|e| format!("写入断点信息失败：{e}"))?;
        }
    }
}

pub(super) async fn run_chunked_http(
    client: &Client,
    limiter: &Arc<SpeedLimiter>,
    url: &str,
    output: &Path,
    total: u64,
    progress: Arc<Progress>,
    connections: usize,
) -> Result<(), String> {
    let connections = connections.max(1);
    let chunk_size = adaptive_chunk_size(total, connections);
    let n_chunks = total.div_ceil(chunk_size) as usize;
    let sidecar = sidecar_path(output);
    let trust_existing = tokio::fs::metadata(output)
        .await
        .map(|m| m.len() == total)
        .unwrap_or(false);
    let mut done = vec![false; n_chunks];
    let mut existing_done = 0u64;
    if trust_existing
        && let Ok(text) = fs::read_to_string(&sidecar)
        && let Ok(sc) = serde_json::from_str::<HttpSidecar>(&text)
        && sc.total == total
        && sc.chunk_size == chunk_size
    {
        for idx in sc.done {
            let i = idx as usize;
            if i < n_chunks && !done[i] {
                done[i] = true;
                existing_done += total.min((idx + 1) * chunk_size) - idx * chunk_size;
            }
        }
    }
    let file = tokio::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(output)
        .await
        .map_err(|e| format!("创建目标文件失败：{e}"))?;
    file.set_len(total)
        .await
        .map_err(|e| format!("预分配文件失败：{e}"))?;
    progress.set_total(total);
    progress.set_units(0, 0);
    progress.set_done(existing_done);
    let ctx = Arc::new(HttpCtx {
        client: client.clone(),
        limiter: limiter.clone(),
        url: url.to_string(),
        total,
        chunk_size,
        n_chunks,
        file: Arc::new(tokio::sync::Mutex::new(file)),
        done: Mutex::new(done),
        next: AtomicUsize::new(0),
        sidecar: sidecar.clone(),
        started: Instant::now(),
        last_sidecar_ms: std::sync::atomic::AtomicU64::new(0),
        progress: progress.clone(),
    });
    let workers = connections.min(n_chunks).max(1);
    let mut set = JoinSet::new();
    for _ in 0..workers {
        let ctx = ctx.clone();
        set.spawn(http_worker(ctx));
    }
    let mut first_err: Option<String> = None;
    while let Some(res) = set.join_next().await {
        match res {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
                set.abort_all();
            }
            Err(e) if e.is_cancelled() => {}
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(format!("下载线程异常：{e}"));
                }
                set.abort_all();
            }
        }
    }
    if let Some(e) = first_err {
        return Err(e);
    }
    let _ = tokio::fs::remove_file(&sidecar).await;
    progress.set_done(total);
    Ok(())
}

pub(super) async fn run_single_http(
    client: &Client,
    limiter: &Arc<SpeedLimiter>,
    url: &str,
    output: &Path,
    total: u64,
    progress: Arc<Progress>,
) -> Result<(), String> {
    let mut last_err = String::new();
    for attempt in 0..=RETRIES {
        let existing = tokio::fs::metadata(output)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if total > 0 && existing >= total {
            progress.set_total(total);
            progress.set_done(total);
            return Ok(());
        }
        let start = if total > 0 {
            existing.min(total)
        } else {
            existing
        };
        let mut req = client.get(url);
        if start > 0 {
            req = req.header(RANGE, format!("bytes={start}-"));
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("连接失败：{e}");
                if attempt < RETRIES {
                    tokio::time::sleep(retry_delay(attempt)).await;
                }
                continue;
            }
        };
        let status = resp.status();
        if !(status == StatusCode::PARTIAL_CONTENT || status.is_success()) {
            last_err = format!("HTTP {}", status.as_u16());
            if attempt < RETRIES && retryable_status(status) {
                tokio::time::sleep(retry_delay(attempt)).await;
                continue;
            }
            return Err(last_err);
        }
        let mut file_start = start;
        if status == StatusCode::OK && start > 0 {
            // 服务器忽略 Range，只能从头开始
            file_start = 0;
        }
        let mut opts = tokio::fs::OpenOptions::new();
        opts.create(true).write(true);
        if file_start == 0 {
            opts.truncate(true);
        } else {
            opts.append(true);
        }
        let mut file = match opts.open(output).await {
            Ok(f) => f,
            Err(e) => return Err(format!("打开目标文件失败：{e}")),
        };
        progress.set_total(total);
        progress.set_done(file_start);
        let _conn = ConnGuard::new(&progress);
        let mut resp = resp;
        let mut failed: Option<String> = None;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = file.write_all(&chunk).await {
                        failed = Some(format!("写入文件失败：{e}"));
                        break;
                    }
                    limiter.acquire(chunk.len() as u64).await;
                    crate::self_monitor::add_rx(chunk.len() as u64);
                    progress.add_done(chunk.len() as u64);
                }
                Ok(None) => break,
                Err(e) => {
                    failed = Some(format!("读取数据失败：{e}"));
                    break;
                }
            }
        }
        let _ = file.flush().await;
        match failed {
            None => {
                let done = progress.done();
                if total == 0 {
                    progress.set_total(done);
                }
                return Ok(());
            }
            Some(e) => {
                last_err = e;
                if attempt < RETRIES {
                    tokio::time::sleep(retry_delay(attempt)).await;
                }
            }
        }
    }
    Err(format!("下载失败：{last_err}"))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_http_task(
    shared: Arc<Mutex<Shared>>,
    limiter: Arc<SpeedLimiter>,
    client: Client,
    id: u64,
    source: String,
    save_dir: String,
    existing_output: String,
    progress: Arc<Progress>,
    connections: usize,
) {
    let result = async {
        let (total, accept_ranges, header_name) = probe_http(&client, &source).await?;
        let save_dir_path = PathBuf::from(&save_dir);
        tokio::fs::create_dir_all(&save_dir_path)
            .await
            .map_err(|e| format!("创建保存目录失败：{e}"))?;
        let output = if existing_output.is_empty() {
            let base = sanitize_filename(&header_name.unwrap_or_else(|| "download.bin".into()));
            unique_path(&save_dir_path, &base)
        } else {
            let path = PathBuf::from(&existing_output);
            ensure_in_save_dir(&path, &save_dir_path)?;
            path
        };
        let name = output
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "下载文件".into());
        {
            let mut s = lock(&shared);
            if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id)
                && (t.output_path != output.to_string_lossy()
                    || t.name != name
                    || t.progress.total() != total)
            {
                t.name = name;
                t.output_path = output.to_string_lossy().to_string();
                t.files = vec![output.to_string_lossy().to_string()];
                t.progress.set_total(total);
                s.persist_version += 1;
            }
        }
        if accept_ranges && total > 0 {
            run_chunked_http(
                &client,
                &limiter,
                &source,
                &output,
                total,
                progress.clone(),
                connections,
            )
            .await
        } else {
            run_single_http(&client, &limiter, &source, &output, total, progress.clone()).await
        }
    }
    .await;
    finish_download(&shared, id, result);
}
