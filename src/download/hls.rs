use super::*;

#[derive(Clone)]
pub(super) struct HlsKey {
    pub(super) uri: String,
    pub(super) iv: Option<[u8; 16]>,
}

pub(super) struct HlsSegment {
    pub(super) url: String,
    pub(super) key: Option<Arc<HlsKey>>,
    pub(super) seq: u64,
}

pub(super) struct HlsPlaylist {
    pub(super) segments: Vec<HlsSegment>,
    pub(super) init_url: Option<String>,
}

const FINGERPRINT_FILE: &str = "playlist.fingerprint";
/// 单个媒体分片/初始化分片的下载内存上限，防止超大响应拖垮进程。
const MAX_SEGMENT_BYTES: usize = 512 * 1024 * 1024;
const MAX_INIT_BYTES: usize = 64 * 1024 * 1024;

/// 播放列表指纹（FNV-1a）：覆盖初始化分片、分片地址/序号与密钥 URI/IV。
pub(super) fn playlist_fingerprint(playlist: &HlsPlaylist) -> String {
    fn feed(hash: &mut u64, bytes: &[u8]) {
        for &b in bytes {
            *hash ^= b as u64;
            *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if let Some(init) = &playlist.init_url {
        feed(&mut hash, b"init:");
        feed(&mut hash, init.as_bytes());
        feed(&mut hash, b"\n");
    }
    for seg in &playlist.segments {
        feed(&mut hash, &seg.seq.to_le_bytes());
        feed(&mut hash, seg.url.as_bytes());
        feed(&mut hash, b"\n");
        match &seg.key {
            Some(key) => {
                feed(&mut hash, b"key:");
                feed(&mut hash, key.uri.as_bytes());
                if let Some(iv) = key.iv {
                    feed(&mut hash, &iv);
                }
            }
            None => feed(&mut hash, b"nokey"),
        }
        feed(&mut hash, b"\n");
    }
    format!("{hash:016x}")
}

pub(super) fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut parts = Vec::new();
    for c in s.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                cur.push(c);
            }
            ',' if !in_quotes => {
                parts.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    for part in parts {
        if let Some((k, v)) = part.split_once('=') {
            out.push((
                k.trim().to_ascii_uppercase(),
                v.trim().trim_matches('"').to_string(),
            ));
        }
    }
    out
}

pub(super) fn parse_iv_hex(s: &str) -> Option<[u8; 16]> {
    let h = s.trim().trim_start_matches("0x").trim_start_matches("0X");
    if h.len() > 32 || h.is_empty() {
        return None;
    }
    let padded = format!("{h:0>32}");
    let mut iv = [0u8; 16];
    for i in 0..16 {
        iv[i] = u8::from_str_radix(&padded[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(iv)
}

pub(super) fn parse_media_playlist(text: &str, base: &Url) -> Result<HlsPlaylist, String> {
    let mut segments = Vec::new();
    let mut init_url: Option<String> = None;
    let mut current_key: Option<Arc<HlsKey>> = None;
    let mut media_sequence: u64 = 0;
    let mut next_seq: Option<u64> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            media_sequence = rest.trim().parse().unwrap_or(0);
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            let attrs = parse_attrs(rest);
            let method = attrs
                .iter()
                .find(|(k, _)| k == "METHOD")
                .map(|(_, v)| v.to_ascii_uppercase())
                .unwrap_or_default();
            if method == "NONE" {
                current_key = None;
            } else if method == "AES-128" {
                let uri = attrs
                    .iter()
                    .find(|(k, _)| k == "URI")
                    .map(|(_, v)| v.clone())
                    .ok_or_else(|| "AES-128 加密缺少密钥 URI".to_string())?;
                let abs = base
                    .join(&uri)
                    .map_err(|e| format!("密钥地址无效：{e}"))?
                    .to_string();
                let iv = attrs
                    .iter()
                    .find(|(k, _)| k == "IV")
                    .and_then(|(_, v)| parse_iv_hex(v));
                current_key = Some(Arc::new(HlsKey { uri: abs, iv }));
            } else {
                return Err(format!("不支持的 HLS 加密方式：{method}"));
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            let attrs = parse_attrs(rest);
            if let Some((_, uri)) = attrs.iter().find(|(k, _)| k == "URI") {
                init_url = Some(
                    base.join(uri)
                        .map_err(|e| format!("初始化分片地址无效：{e}"))?
                        .to_string(),
                );
            }
            continue;
        }
        if line.starts_with("#EXT-X-BYTERANGE") {
            return Err("暂不支持包含 EXT-X-BYTERANGE 的 m3u8 播放列表".into());
        }
        if line.starts_with('#') {
            continue;
        }
        let abs = base
            .join(line)
            .map_err(|e| format!("分片地址无效：{e}"))?
            .to_string();
        let seq = next_seq.unwrap_or(media_sequence + segments.len() as u64);
        next_seq = Some(seq + 1);
        segments.push(HlsSegment {
            url: abs,
            key: current_key.clone(),
            seq,
        });
    }
    Ok(HlsPlaylist { segments, init_url })
}

pub(super) fn parse_master_variants(text: &str, base: &Url) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let mut want = false;
    let mut bandwidth = 0u64;
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let attrs = parse_attrs(rest);
            bandwidth = attrs
                .iter()
                .find(|(k, _)| k == "BANDWIDTH")
                .and_then(|(_, v)| v.parse().ok())
                .unwrap_or(0);
            want = true;
        } else if want && !line.is_empty() && !line.starts_with('#') {
            if let Ok(abs) = base.join(line) {
                out.push((bandwidth, abs.to_string()));
            }
            want = false;
        }
    }
    out
}

pub(super) async fn fetch_bytes_once(
    client: &Client,
    limiter: &SpeedLimiter,
    url: &str,
    max_bytes: Option<usize>,
    progress: Option<&Arc<Progress>>,
) -> Result<Vec<u8>, String> {
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("连接失败：{e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    let _conn = progress.map(ConnGuard::new);
    let mut out = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取数据失败：{e}"))?
    {
        limiter.acquire(chunk.len() as u64).await;
        crate::self_monitor::add_rx(chunk.len() as u64);
        out.extend_from_slice(&chunk);
        if let Some(max) = max_bytes
            && out.len() > max
        {
            return Err("响应内容过大".into());
        }
    }
    Ok(out)
}

pub(super) async fn fetch_bytes_with_retry(
    client: &Client,
    limiter: &SpeedLimiter,
    url: &str,
    max_bytes: Option<usize>,
    progress: Option<&Arc<Progress>>,
) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for attempt in 0..=RETRIES {
        match fetch_bytes_once(client, limiter, url, max_bytes, progress).await {
            Ok(b) => return Ok(b),
            Err(e) => {
                last = e;
                if attempt < RETRIES {
                    tokio::time::sleep(retry_delay(attempt)).await;
                }
            }
        }
    }
    Err(last)
}

pub(super) async fn fetch_hls_playlist(
    client: &Client,
    limiter: &SpeedLimiter,
    url: &str,
    progress: &Arc<Progress>,
) -> Result<(HlsPlaylist, String), String> {
    let mut cur = url.to_string();
    for _ in 0..4 {
        let bytes = fetch_bytes_with_retry(
            client,
            limiter,
            &cur,
            Some(MAX_PLAYLIST_BYTES),
            Some(progress),
        )
        .await?;
        let text = String::from_utf8_lossy(&bytes).to_string();
        if text.contains("#EXT-X-STREAM-INF") {
            let base = Url::parse(&cur).map_err(|e| format!("播放列表地址无效：{e}"))?;
            let variants = parse_master_variants(&text, &base);
            let Some((_, best)) = variants.into_iter().max_by_key(|(bw, _)| *bw) else {
                return Err("主播放列表中没有可用的清晰度".into());
            };
            cur = best;
            continue;
        }
        let base = Url::parse(&cur).map_err(|e| format!("播放列表地址无效：{e}"))?;
        let playlist = parse_media_playlist(&text, &base)?;
        if playlist.segments.is_empty() {
            return Err("播放列表中没有分片".into());
        }
        return Ok((playlist, cur));
    }
    Err("播放列表嵌套层级过多".into())
}

pub(super) fn default_iv(seq: u64) -> [u8; 16] {
    let mut iv = [0u8; 16];
    iv[8..16].copy_from_slice(&seq.to_be_bytes());
    iv
}

pub(super) fn decrypt_hls_segment(
    data: Vec<u8>,
    key: &[u8],
    iv: &[u8; 16],
) -> Result<Vec<u8>, String> {
    let cipher = Decryptor::<Aes128>::new_from_slices(key, iv)
        .map_err(|_| "AES-128 密钥长度错误".to_string())?;
    let mut buf = data;
    let len = {
        let pt = cipher
            .decrypt_padded::<Pkcs7>(&mut buf)
            .map_err(|_| "AES-128 解密失败（密钥/IV 或填充无效）".to_string())?;
        pt.len()
    };
    buf.truncate(len);
    Ok(buf)
}

pub(super) struct HlsCtx {
    client: Client,
    limiter: Arc<SpeedLimiter>,
    segments: Vec<HlsSegment>,
    pending: Vec<usize>,
    next: AtomicUsize,
    keys: Mutex<HashMap<String, Arc<Vec<u8>>>>,
    temp_dir: PathBuf,
    progress: Arc<Progress>,
}

pub(super) async fn hls_key(ctx: &HlsCtx, key: &HlsKey) -> Result<Arc<Vec<u8>>, String> {
    if let Some(k) = lock(&ctx.keys).get(&key.uri).cloned() {
        return Ok(k);
    }
    let bytes = fetch_bytes_with_retry(
        &ctx.client,
        &ctx.limiter,
        &key.uri,
        Some(1024),
        Some(&ctx.progress),
    )
    .await?;
    if bytes.len() != 16 {
        return Err(format!("AES-128 密钥长度异常（{} 字节）", bytes.len()));
    }
    let k = Arc::new(bytes);
    lock(&ctx.keys).insert(key.uri.clone(), k.clone());
    Ok(k)
}

pub(super) async fn hls_worker(ctx: Arc<HlsCtx>) -> Result<(), String> {
    loop {
        let p = ctx.next.fetch_add(1, Ordering::Relaxed);
        let Some(&idx) = ctx.pending.get(p) else {
            return Ok(());
        };
        let seg = &ctx.segments[idx];
        let mut last_err = String::new();
        let mut data_opt = None;
        for attempt in 0..=RETRIES {
            match fetch_bytes_once(
                &ctx.client,
                &ctx.limiter,
                &seg.url,
                Some(MAX_SEGMENT_BYTES),
                Some(&ctx.progress),
            )
            .await
            {
                Ok(data) => {
                    let decrypted = if let Some(key) = &seg.key {
                        let key_bytes = hls_key(&ctx, key).await?;
                        let iv = key.iv.unwrap_or_else(|| default_iv(seg.seq));
                        decrypt_hls_segment(data, &key_bytes, &iv)
                    } else {
                        Ok(data)
                    };
                    match decrypted {
                        Ok(d) => {
                            data_opt = Some(d);
                            break;
                        }
                        Err(e) => {
                            last_err = e;
                            if attempt < RETRIES {
                                tokio::time::sleep(retry_delay(attempt)).await;
                            }
                        }
                    }
                }
                Err(e) => {
                    last_err = e;
                    if attempt < RETRIES {
                        tokio::time::sleep(retry_delay(attempt)).await;
                    }
                }
            }
        }
        let Some(data) = data_opt else {
            return Err(format!("分片 {} 下载失败：{last_err}", idx + 1));
        };
        let final_path = ctx.temp_dir.join(format!("seg_{idx:06}.bin"));
        let part_path = ctx.temp_dir.join(format!("seg_{idx:06}.part"));
        tokio::fs::write(&part_path, &data)
            .await
            .map_err(|e| format!("写入分片失败：{e}"))?;
        tokio::fs::rename(&part_path, &final_path)
            .await
            .map_err(|e| format!("保存分片失败：{e}"))?;
        ctx.progress.add_done(data.len() as u64);
        ctx.progress.add_unit();
    }
}

pub(super) fn merge_hls_files(
    temp_dir: &Path,
    output: &Path,
    seg_count: usize,
    has_init: bool,
) -> Result<(), String> {
    if let Some(parent) = output.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(output)
        .map_err(|e| format!("创建输出文件失败：{e}"))?;
    let mut writer = std::io::BufWriter::new(file);
    let mut buf = vec![0u8; 1024 * 1024];
    let mut copy_file =
        |path: &Path, writer: &mut std::io::BufWriter<fs::File>| -> Result<(), String> {
            let mut f = fs::File::open(path).map_err(|e| format!("读取分片失败：{e}"))?;
            loop {
                let n = f.read(&mut buf).map_err(|e| format!("读取分片失败：{e}"))?;
                if n == 0 {
                    break;
                }
                writer
                    .write_all(&buf[..n])
                    .map_err(|e| format!("合并写盘失败：{e}"))?;
            }
            Ok(())
        };
    if has_init {
        copy_file(&temp_dir.join("init.bin"), &mut writer)?;
    }
    for i in 0..seg_count {
        copy_file(&temp_dir.join(format!("seg_{i:06}.bin")), &mut writer)?;
    }
    writer.flush().map_err(|e| format!("合并写盘失败：{e}"))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_hls_task(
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
        let (playlist, _final_url) =
            fetch_hls_playlist(&client, &limiter, &source, &progress).await?;
        let save_dir_path = PathBuf::from(&save_dir);
        tokio::fs::create_dir_all(&save_dir_path)
            .await
            .map_err(|e| format!("创建保存目录失败：{e}"))?;
        let has_init = playlist.init_url.is_some();
        let output = if existing_output.is_empty() {
            let base = Url::parse(&source)
                .ok()
                .and_then(|u| url_basename(&u))
                .map(|n| {
                    let lower = n.to_ascii_lowercase();
                    if lower.ends_with(".m3u8") {
                        n[..n.len() - 5].to_string()
                    } else {
                        n
                    }
                })
                .unwrap_or_else(|| "hls_video".into());
            let base = sanitize_filename(&base);
            let ext = if has_init
                || playlist
                    .segments
                    .first()
                    .map(|s| {
                        let l = s.url.to_ascii_lowercase();
                        l.ends_with(".m4s") || l.ends_with(".mp4") || l.ends_with(".m4a")
                    })
                    .unwrap_or(false)
            {
                ".mp4"
            } else {
                ".ts"
            };
            unique_path(&save_dir_path, &format!("{base}{ext}"))
        } else {
            let path = PathBuf::from(&existing_output);
            ensure_in_save_dir(&path, &save_dir_path)?;
            path
        };
        let name = output
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "视频文件".into());
        progress.set_total(0);
        progress.set_units(0, playlist.segments.len() as u64);
        {
            let mut s = lock(&shared);
            if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id)
                && (t.output_path != output.to_string_lossy() || t.name != name)
            {
                t.name = name;
                t.output_path = output.to_string_lossy().to_string();
                t.files = vec![output.to_string_lossy().to_string()];
                s.persist_version += 1;
            }
        }
        let temp_dir = hls_temp_dir(&save_dir_path, id);
        tokio::fs::create_dir_all(&temp_dir)
            .await
            .map_err(|e| format!("创建分片目录失败：{e}"))?;

        // 播放列表指纹变化（分片/密钥/初始化分片任一不同）时清空旧分片，避免拼接错误内容。
        let fingerprint = playlist_fingerprint(&playlist);
        let fp_path = temp_dir.join(FINGERPRINT_FILE);
        let same_playlist = tokio::fs::read_to_string(&fp_path)
            .await
            .map(|s| s.trim() == fingerprint)
            .unwrap_or(false);
        if !same_playlist {
            let mut entries = tokio::fs::read_dir(&temp_dir)
                .await
                .map_err(|e| format!("读取分片目录失败：{e}"))?;
            while let Some(entry) = entries
                .next_entry()
                .await
                .map_err(|e| format!("读取分片目录失败：{e}"))?
            {
                let path = entry.path();
                if entry.file_type().await.map(|t| t.is_dir()).unwrap_or(false) {
                    let _ = tokio::fs::remove_dir_all(&path).await;
                } else {
                    let _ = tokio::fs::remove_file(&path).await;
                }
            }
            tokio::fs::write(&fp_path, &fingerprint)
                .await
                .map_err(|e| format!("写入播放列表指纹失败：{e}"))?;
        }

        if let Some(init_url) = &playlist.init_url {
            let init_path = temp_dir.join("init.bin");
            if !init_path.exists() {
                let bytes = fetch_bytes_with_retry(
                    &client,
                    &limiter,
                    init_url,
                    Some(MAX_INIT_BYTES),
                    Some(&progress),
                )
                .await?;
                let part = temp_dir.join("init.part");
                tokio::fs::write(&part, &bytes)
                    .await
                    .map_err(|e| format!("写入初始化分片失败：{e}"))?;
                tokio::fs::rename(&part, &init_path)
                    .await
                    .map_err(|e| format!("保存初始化分片失败：{e}"))?;
            }
        }

        let mut pending = Vec::new();
        let mut existing_units = 0u64;
        let mut existing_bytes = 0u64;
        for (i, _) in playlist.segments.iter().enumerate() {
            let p = temp_dir.join(format!("seg_{i:06}.bin"));
            match tokio::fs::metadata(&p).await {
                Ok(m) => {
                    existing_units += 1;
                    existing_bytes += m.len();
                }
                Err(_) => pending.push(i),
            }
        }
        progress.set_done(existing_bytes);
        progress.set_units(existing_units, playlist.segments.len() as u64);

        if !pending.is_empty() {
            let ctx = Arc::new(HlsCtx {
                client: client.clone(),
                limiter: limiter.clone(),
                segments: playlist.segments,
                pending,
                next: AtomicUsize::new(0),
                keys: Mutex::new(HashMap::new()),
                temp_dir: temp_dir.clone(),
                progress: progress.clone(),
            });
            let workers = connections.max(1).min(ctx.pending.len()).max(1);
            let mut set = JoinSet::new();
            for _ in 0..workers {
                let ctx = ctx.clone();
                set.spawn(hls_worker(ctx));
            }
            let mut first_err = None;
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
                            first_err = Some(format!("分片下载线程异常：{e}"));
                        }
                        set.abort_all();
                    }
                }
            }
            if let Some(e) = first_err {
                return Err(e);
            }
        }
        let total_segs = progress.total_units() as usize;
        let temp_clone = temp_dir.clone();
        let output_clone = output.clone();
        tokio::task::spawn_blocking(move || {
            merge_hls_files(&temp_clone, &output_clone, total_segs, has_init)
        })
        .await
        .map_err(|e| format!("合并线程异常：{e}"))??;
        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
        Ok::<(), String>(())
    }
    .await;
    finish_download(&shared, id, result);
}
