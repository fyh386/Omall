//! 检查 GitHub Release 更新、后台下载校验并在退出时替换执行文件。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

const DEFAULT_API: &str = "https://api.github.com/repos/fyh386/Omall/releases/latest";
const DEFAULT_FEED: &str = "https://github.com/fyh386/Omall/releases.atom";
const RELEASES_URL: &str = "https://github.com/fyh386/Omall/releases";
const RELEASE_LINK_PREFIX: &str = "https://github.com/fyh386/Omall/";
const ASSET_URL_PREFIX: &str = "https://github.com/fyh386/Omall/releases/download/";
const PENDING_FILE: &str = "pending.json";
const HELPER_SCRIPT: &str = "apply-update.ps1";
const LAST_CHECK_FILE: &str = "last_check.txt";

const API_ENV: &str = "OMALL_UPDATE_API_URL";
const FEED_ENV: &str = "OMALL_UPDATE_FEED_URL";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAsset {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub version: String,
    pub html_url: String,
    pub body: String,
    pub published_at: String,
    #[serde(default)]
    pub asset: Option<UpdateAsset>,
}

/// 更新下载与安装阶段，供主窗口轮询与设置页展示。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatePhase {
    Idle,
    Checking,
    Latest(UpdateInfo),
    Available(UpdateInfo),
    Downloading {
        info: UpdateInfo,
        done: u64,
        total: u64,
    },
    Ready {
        info: UpdateInfo,
        path: PathBuf,
    },
    Error(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PendingUpdate {
    info: UpdateInfo,
    path: PathBuf,
}

struct DriveState {
    initialized: bool,
    last_drive: Instant,
}

static PHASE: OnceLock<Mutex<UpdatePhase>> = OnceLock::new();
static GEN: AtomicU64 = AtomicU64::new(0);
static DRIVE: OnceLock<Mutex<DriveState>> = OnceLock::new();

fn phase_lock() -> MutexGuard<'static, UpdatePhase> {
    PHASE
        .get_or_init(|| Mutex::new(UpdatePhase::Idle))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub fn phase() -> UpdatePhase {
    phase_lock().clone()
}

fn set_phase(phase: UpdatePhase) {
    let mut guard = phase_lock();
    if *guard != phase {
        *guard = phase;
        GEN.fetch_add(1, Ordering::SeqCst);
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn updates_dir() -> PathBuf {
    match std::env::var_os("LOCALAPPDATA") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("omall").join("updates"),
        _ => crate::prefs::Prefs::dir().join("updates"),
    }
}

fn exe_old_path(exe: &Path) -> PathBuf {
    let mut name = exe.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

fn read_last_check() -> i64 {
    std::fs::read_to_string(updates_dir().join(LAST_CHECK_FILE))
        .ok()
        .and_then(|t| t.trim().parse::<i64>().ok())
        .unwrap_or(0)
}

fn write_last_check(ts: i64) {
    let dir = updates_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(LAST_CHECK_FILE), ts.to_string());
}

fn init_runtime(pref_last_check: i64) {
    let mut guard = DRIVE
        .get_or_init(|| {
            Mutex::new(DriveState {
                initialized: false,
                last_drive: Instant::now(),
            })
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if guard.initialized {
        return;
    }
    guard.initialized = true;
    drop(guard);

    if let Ok(exe) = std::env::current_exe() {
        let old = exe_old_path(&exe);
        if old.is_file() {
            let _ = std::fs::remove_file(old);
        }
    }
    let dir = updates_dir();
    let pending_path = dir.join(PENDING_FILE);
    if let Ok(text) = std::fs::read_to_string(&pending_path)
        && let Ok(pending) = serde_json::from_str::<PendingUpdate>(&text)
    {
        // pending.json 位于用户可写目录，只信任 updates 目录内的已下载文件路径。
        let path_ok = std::fs::canonicalize(&dir)
            .ok()
            .is_some_and(|d| std::fs::canonicalize(&pending.path).is_ok_and(|p| p.starts_with(&d)));
        if path_ok && is_newer(&pending.info.version, current_version()) && pending.path.is_file() {
            let path = pending.path.clone();
            set_phase(UpdatePhase::Ready {
                info: pending.info,
                path,
            });
            return;
        }
        let _ = std::fs::remove_file(&pending_path);
        if path_ok {
            let _ = std::fs::remove_file(&pending.path);
        }
    }
    if pref_last_check > 0 && read_last_check() == 0 {
        write_last_check(pref_last_check);
    }
}

/// 后台驱动：到间隔自动检查，开启自动更新时自动下载；阶段变化返回 true。
pub fn drive_background(
    auto_check: bool,
    auto_update: bool,
    interval_hours: u32,
    pref_last_check: i64,
) -> bool {
    init_runtime(pref_last_check);
    {
        let mut guard = DRIVE
            .get_or_init(|| {
                Mutex::new(DriveState {
                    initialized: true,
                    last_drive: Instant::now(),
                })
            })
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if guard.last_drive.elapsed() < Duration::from_secs(2) {
            return false;
        }
        guard.last_drive = Instant::now();
    }
    let before = GEN.load(Ordering::SeqCst);
    let interval = (interval_hours.max(1) as i64) * 3600;
    let last = read_last_check().max(pref_last_check);
    let now = now_unix();
    match phase() {
        UpdatePhase::Idle | UpdatePhase::Latest(_) => {
            if auto_check && (last == 0 || now - last >= interval) {
                request_check(auto_update);
            }
        }
        UpdatePhase::Available(info) if auto_update && info.asset.is_some() => {
            request_download();
        }
        _ => {}
    }
    GEN.load(Ordering::SeqCst) != before
}

/// 手动触发检查；`auto_update` 为 true 时发现带摘要的更新会自动下载。
pub fn request_check(auto_update: bool) -> bool {
    init_runtime(0);
    {
        let mut guard = phase_lock();
        if matches!(
            &*guard,
            UpdatePhase::Checking | UpdatePhase::Downloading { .. }
        ) {
            return false;
        }
        *guard = UpdatePhase::Checking;
        GEN.fetch_add(1, Ordering::SeqCst);
    }
    write_last_check(now_unix());
    let _ = std::thread::Builder::new()
        .name("omall-update-check".into())
        .spawn(move || match fetch_latest() {
            Ok(info) => {
                if is_newer(&info.version, current_version()) {
                    set_phase(UpdatePhase::Available(info.clone()));
                    if auto_update && info.asset.is_some() {
                        request_download();
                    }
                } else {
                    set_phase(UpdatePhase::Latest(info));
                }
            }
            Err(err) => set_phase(UpdatePhase::Error(err)),
        });
    true
}

/// 下载当前可用更新到 `%LOCALAPPDATA%\omall\updates`，校验 SHA-256 后标记 Ready。
pub fn request_download() -> bool {
    let info = match phase() {
        UpdatePhase::Available(info) if info.asset.is_some() => info,
        _ => return false,
    };
    let total = info.asset.as_ref().map(|a| a.size).unwrap_or(0);
    set_phase(UpdatePhase::Downloading {
        info: info.clone(),
        done: 0,
        total,
    });
    let _ = std::thread::Builder::new()
        .name("omall-update-download".into())
        .spawn(move || {
            let mut last_push = Instant::now();
            let result = download_update_file(&info, &mut |done, total| {
                if last_push.elapsed() >= Duration::from_millis(150) || done == total {
                    set_phase(UpdatePhase::Downloading {
                        info: info.clone(),
                        done,
                        total,
                    });
                    last_push = Instant::now();
                }
            });
            match result {
                Ok(path) => {
                    let pending = PendingUpdate {
                        info: info.clone(),
                        path: path.clone(),
                    };
                    let dir = updates_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    if let Ok(text) = serde_json::to_string_pretty(&pending) {
                        let _ = std::fs::write(dir.join(PENDING_FILE), text);
                    }
                    set_phase(UpdatePhase::Ready { info, path });
                }
                Err(err) => set_phase(UpdatePhase::Error(format!("下载更新失败：{err}"))),
            }
        });
    true
}

fn download_update_file(
    info: &UpdateInfo,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let asset = info
        .asset
        .as_ref()
        .ok_or_else(|| "该发布没有可校验的 omall.exe 资产".to_string())?;
    let dir = updates_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建更新目录失败：{e}"))?;
    let safe_version: String = info
        .version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let final_path = dir.join(format!("omall-{safe_version}.exe"));
    let part_path = dir.join(format!("omall-{safe_version}.exe.part"));
    let _ = std::fs::remove_file(&part_path);
    let total = asset.size;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("创建下载运行时失败：{e}"))?;
    let result: Result<(), String> = rt.block_on(async {
        let client = reqwest::Client::builder()
            .user_agent(format!("omall/{}", current_version()))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|e| format!("创建网络客户端失败：{e}"))?;
        let mut resp = client
            .get(&asset.url)
            .send()
            .await
            .map_err(|e| format!("下载更新失败：{e}"))?;
        if !resp.status().is_success() {
            return Err(format!("下载更新失败：HTTP {}", resp.status()));
        }
        let mut file =
            std::fs::File::create(&part_path).map_err(|e| format!("创建更新文件失败：{e}"))?;
        let mut hasher = Sha256::new();
        let mut done = 0u64;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("下载更新中断：{e}"))?
        {
            let bytes: &[u8] = chunk.as_ref();
            if done + bytes.len() as u64 > asset.size {
                return Err(format!(
                    "更新文件超出声明大小（{} 字节），已中止",
                    asset.size
                ));
            }
            hasher.update(bytes);
            file.write_all(bytes)
                .map_err(|e| format!("写入更新文件失败：{e}"))?;
            done += bytes.len() as u64;
            progress(done, total.max(done));
            crate::self_monitor::add_rx(bytes.len() as u64);
        }
        file.flush().map_err(|e| format!("写入更新文件失败：{e}"))?;
        if done != asset.size {
            return Err(format!(
                "更新文件大小不符（期望 {} 字节，实际 {done} 字节）",
                asset.size
            ));
        }
        let digest = hasher.finalize();
        let actual = hex_lower(digest.as_slice());
        if !actual.eq_ignore_ascii_case(&asset.sha256) {
            return Err(format!(
                "更新文件 SHA-256 校验失败（期望 {}，实际 {actual}）",
                asset.sha256
            ));
        }
        Ok(())
    });
    if let Err(err) = result {
        let _ = std::fs::remove_file(&part_path);
        return Err(err);
    }
    let _ = std::fs::remove_file(&final_path);
    std::fs::rename(&part_path, &final_path).map_err(|e| format!("保存更新文件失败：{e}"))?;
    Ok(final_path)
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn verify_file_sha256(path: &Path, expected: &str) -> Result<(), String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| format!("读取更新文件失败：{e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("读取更新文件失败：{e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hex_lower(hasher.finalize().as_slice());
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!("更新文件校验失败：期望 {expected}，实际 {actual}"))
    }
}

/// 用系统目录下的绝对路径启动 PowerShell，避免从当前目录/程序目录解析到被替换的同名程序。
fn powershell_exe() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

const HELPER_SCRIPT_TEXT: &str = r#"param([int]$OldPid, [string]$Exe, [string]$Staged, [string]$Backup)
$deadline = (Get-Date).AddSeconds(30)
while (Get-Process -Id $OldPid -ErrorAction SilentlyContinue) {
  if ((Get-Date) -ge $deadline) { exit 3 }
  Start-Sleep -Milliseconds 150
}
try {
  if (Test-Path -LiteralPath $Backup) { Remove-Item -LiteralPath $Backup -Force }
  Move-Item -LiteralPath $Exe -Destination $Backup -Force
  Move-Item -LiteralPath $Staged -Destination $Exe -Force
  $proc = Start-Process -FilePath $Exe -PassThru
  Start-Sleep -Seconds 2
  if ($proc.HasExited) { throw "new process exited" }
} catch {
  if (Test-Path -LiteralPath $Backup) {
    if (Test-Path -LiteralPath $Exe) { Remove-Item -LiteralPath $Exe -Force }
    Move-Item -LiteralPath $Backup -Destination $Exe -Force
    Start-Process -FilePath $Exe
  }
  exit 1
}
"#;

/// 校验已下载文件与程序目录可写性，并启动退出后替换执行文件的 helper。
pub fn install_ready() -> Result<(), String> {
    let (info, downloaded) = match phase() {
        UpdatePhase::Ready { info, path } => (info, path),
        _ => return Err("没有已下载的更新".into()),
    };
    let Some(asset) = info.asset.as_ref() else {
        return Err("更新缺少校验信息，已拒绝安装".into());
    };
    verify_file_sha256(&downloaded, &asset.sha256)?;
    let actual_len = std::fs::metadata(&downloaded)
        .map_err(|e| format!("读取更新文件失败：{e}"))?
        .len();
    if actual_len != asset.size {
        return Err(format!(
            "更新文件大小校验失败：期望 {}，实际 {actual_len}",
            asset.size
        ));
    }
    let exe = std::env::current_exe().map_err(|e| format!("读取程序路径失败：{e}"))?;
    let exe_dir = exe
        .parent()
        .ok_or_else(|| "无法定位程序所在目录".to_string())?;
    let staged = exe_dir.join("omall.exe.update");
    std::fs::copy(&downloaded, &staged)
        .map_err(|e| format!("程序目录不可写，无法自动更新，请手动下载：{e}"))?;
    let dir = updates_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建更新目录失败：{e}"))?;
    let script = dir.join(HELPER_SCRIPT);
    std::fs::write(&script, HELPER_SCRIPT_TEXT)
        .map_err(|e| format!("写入更新 helper 失败：{e}"))?;
    let backup = exe_old_path(&exe);
    let mut cmd = std::process::Command::new(powershell_exe());
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(&script)
    .arg("-OldPid")
    .arg(std::process::id().to_string())
    .arg("-Exe")
    .arg(&exe)
    .arg("-Staged")
    .arg(&staged)
    .arg("-Backup")
    .arg(&backup);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.spawn()
        .map_err(|e| format!("启动更新 helper 失败：{e}"))?;
    crate::logging::info(format!("已启动更新替换 helper，准备安装 v{}", info.version));
    Ok(())
}

/// 应用正常退出时调用：自动更新开启且更新已就绪则启动替换 helper。
pub fn install_on_exit_if_ready(auto_update: bool) -> bool {
    if !auto_update || !matches!(phase(), UpdatePhase::Ready { .. }) {
        return false;
    }
    match install_ready() {
        Ok(()) => true,
        Err(err) => {
            crate::logging::info(format!("退出时安装更新失败：{err}"));
            false
        }
    }
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn normalize_version(raw: &str) -> String {
    raw.trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or("")
        .to_string()
}

fn parse_version(raw: &str) -> Vec<u64> {
    normalize_version(raw)
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    let a = parse_version(latest);
    let b = parse_version(current);
    let len = a.len().max(b.len());
    for i in 0..len {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        if av != bv {
            return av > bv;
        }
    }
    false
}

pub fn fetch_latest() -> Result<UpdateInfo, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("创建更新检查运行时失败：{e}"))?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .user_agent(format!("omall/{}", current_version()))
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| format!("创建网络客户端失败：{e}"))?;
        let api_url = env_or(API_ENV, DEFAULT_API);
        match fetch_from_api(&client, &api_url).await {
            Ok(info) => Ok(info),
            Err(api_err) => {
                // GitHub API 匿名请求有速率限制（403），失败时回退到 Releases Atom 源。
                let feed_url = env_or(FEED_ENV, DEFAULT_FEED);
                fetch_from_feed(&client, &feed_url)
                    .await
                    .map_err(|feed_err| format!("{api_err}；备用源失败：{feed_err}"))
            }
        }
    })
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

/// 更新链接只接受本项目 GitHub 仓库前缀，防止响应/覆盖源返回任意站点链接。
fn safe_release_url(raw: &str) -> String {
    let url = raw.trim();
    if url.starts_with(RELEASE_LINK_PREFIX) {
        url.to_string()
    } else {
        RELEASES_URL.to_string()
    }
}

async fn fetch_from_api(client: &reqwest::Client, url: &str) -> Result<UpdateInfo, String> {
    let resp = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("检查更新失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    crate::self_monitor::add_rx(text.len() as u64);
    if !status.is_success() {
        let detail = text.chars().take(300).collect::<String>();
        return Err(format!("检查更新失败（{status}）：{detail}"));
    }
    parse_api_release(&text)
}

fn parse_api_release(text: &str) -> Result<UpdateInfo, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("解析更新信息失败：{e}"))?;
    let tag = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if tag.is_empty() {
        return Err("更新信息缺少版本号".into());
    }
    let asset = value
        .get("assets")
        .and_then(|v| v.as_array())
        .and_then(|assets| {
            assets
                .iter()
                .find(|a| a.get("name").and_then(|v| v.as_str()) == Some("omall.exe"))
        })
        .and_then(parse_asset);
    Ok(UpdateInfo {
        version: normalize_version(&tag),
        html_url: safe_release_url(
            value
                .get("html_url")
                .and_then(|v| v.as_str())
                .unwrap_or(RELEASES_URL),
        ),
        body: value
            .get("body")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        published_at: value
            .get("published_at")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        asset,
    })
}

fn safe_asset_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    if url.starts_with(ASSET_URL_PREFIX) {
        Some(url.to_string())
    } else {
        None
    }
}

fn parse_asset(value: &Value) -> Option<UpdateAsset> {
    let url = safe_asset_url(value.get("browser_download_url")?.as_str()?)?;
    let size = value.get("size")?.as_u64()?;
    if size == 0 {
        return None;
    }
    let digest = value.get("digest")?.as_str()?;
    let sha256 = digest.strip_prefix("sha256:")?.to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(UpdateAsset { url, size, sha256 })
}

async fn fetch_from_feed(client: &reqwest::Client, url: &str) -> Result<UpdateInfo, String> {
    let resp = client
        .get(url)
        .header(
            reqwest::header::ACCEPT,
            "application/atom+xml, application/xml;q=0.9, */*;q=0.8",
        )
        .send()
        .await
        .map_err(|e| format!("检查更新失败：{e}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    crate::self_monitor::add_rx(text.len() as u64);
    if !status.is_success() {
        let detail = text.chars().take(300).collect::<String>();
        return Err(format!("检查更新失败（{status}）：{detail}"));
    }
    parse_feed_latest(&text)
}

fn tag_content<'a>(block: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = block.find(&open)?;
    let after = &block[start + open.len()..];
    let gt = after.find('>')?;
    let content_start = start + open.len() + gt + 1;
    let end = block[content_start..].find(&close)?;
    Some(&block[content_start..content_start + end])
}

fn link_alternate(block: &str) -> String {
    for part in block.split("<link") {
        if !part.contains("rel=\"alternate\"") {
            continue;
        }
        let Some(href_pos) = part.find("href=\"") else {
            continue;
        };
        let rest = &part[href_pos + 6..];
        if let Some(end) = rest.find('"') {
            return crate::docx::decode_entities(&rest[..end]);
        }
    }
    String::new()
}

fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after = &rest[lt..];
        let Some(gt) = after.find('>') else {
            out.push_str(after);
            rest = "";
            break;
        };
        let tag = after[1..gt].trim().to_ascii_lowercase();
        let tag_name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        match tag_name {
            "br" => out.push('\n'),
            "li" => {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("• ");
            }
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr" | "ul" | "ol"
                if !out.ends_with('\n') && (tag.starts_with('/') || !out.is_empty()) =>
            {
                out.push('\n');
            }
            _ => {}
        }
        rest = &after[gt + 1..];
    }
    out.push_str(rest);
    let text = crate::docx::decode_entities(&out);
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end().to_string();
        if line.trim().is_empty() {
            if lines.last().is_some_and(|l: &String| !l.is_empty()) {
                lines.push(String::new());
            }
        } else {
            lines.push(line);
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn parse_feed_latest(xml: &str) -> Result<UpdateInfo, String> {
    let entry_start = xml
        .find("<entry")
        .ok_or_else(|| "更新源没有发布记录".to_string())?;
    let entry_rest = &xml[entry_start..];
    let entry_end = entry_rest
        .find("</entry>")
        .map(|i| i + "</entry>".len())
        .unwrap_or(entry_rest.len());
    let entry = &entry_rest[..entry_end];
    let title = tag_content(entry, "title")
        .map(crate::docx::decode_entities)
        .unwrap_or_default();
    if title.trim().is_empty() {
        return Err("更新源缺少版本号".into());
    }
    let content = tag_content(entry, "content")
        .map(crate::docx::decode_entities)
        .unwrap_or_default();
    let published_at = tag_content(entry, "updated")
        .map(crate::docx::decode_entities)
        .unwrap_or_default();
    let href = link_alternate(entry);
    Ok(UpdateInfo {
        version: normalize_version(&title),
        html_url: safe_release_url(&href),
        body: html_to_text(&content),
        published_at,
        asset: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_atom_feed_release() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1/v0.22.0</id>
    <updated>2026-12-18T06:55:49Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/fyh386/Omall/releases/tag/v0.22.0"/>
    <title>v0.22.0</title>
    <content type="html">&lt;h2&gt;omall v0.22.0&lt;/h2&gt;
&lt;ul&gt;
&lt;li&gt;&lt;strong&gt;主题系统升级&lt;/strong&gt;：9 套主题 &amp;amp; 自定义样式&lt;/li&gt;
&lt;/ul&gt;</content>
  </entry>
  <entry><title>v0.21.0</title></entry>
</feed>"#;
        let info = parse_feed_latest(xml).unwrap();
        assert_eq!(info.version, "0.22.0");
        assert_eq!(
            info.html_url,
            "https://github.com/fyh386/Omall/releases/tag/v0.22.0"
        );
        assert_eq!(info.published_at, "2026-12-18T06:55:49Z");
        assert!(info.body.contains("omall v0.22.0"), "body={}", info.body);
        assert!(info.body.contains("• 主题系统升级"), "body={}", info.body);
        assert!(
            info.body.contains("9 套主题 & 自定义样式"),
            "body={}",
            info.body
        );
        assert!(!info.body.contains("<"), "body={}", info.body);
    }

    #[test]
    fn compares_semver_tags() {
        assert!(is_newer("v0.23.0", "0.22.0"));
        assert!(is_newer("0.22.1", "v0.22.0"));
        assert!(!is_newer("v0.22.0", "0.22.0"));
        assert!(!is_newer("v0.21.9", "0.22.0"));
        assert_eq!(normalize_version("V1.2.3-beta"), "1.2.3");
    }

    #[test]
    fn rejects_untrusted_release_links() {
        let good = "https://github.com/fyh386/Omall/releases/tag/v0.22.0";
        assert_eq!(safe_release_url(good), good);
        assert_eq!(
            safe_release_url("https://evil.example/fyh386/Omall/"),
            RELEASES_URL
        );
        assert_eq!(
            safe_release_url("https://github.com/fyh386/Omall-evil/x"),
            RELEASES_URL
        );
        assert_eq!(
            safe_release_url("http://github.com/fyh386/Omall/releases"),
            RELEASES_URL
        );
        assert_eq!(safe_release_url("javascript:alert(1)"), RELEASES_URL);
        assert_eq!(safe_release_url(""), RELEASES_URL);

        let xml = r#"<feed><entry><title>v0.23.0</title><link rel="alternate" href="https://evil.example/release"/></entry></feed>"#;
        let info = parse_feed_latest(xml).unwrap();
        assert_eq!(info.html_url, RELEASES_URL);
    }

    #[test]
    fn parses_release_asset_digest_and_rejects_untrusted() {
        let sha = "9eaf2c2fd919638f527c128e830c380211fae7b838569012301ac8144f2c00fd";
        let json = format!(
            r#"{{"tag_name":"v0.34.0","html_url":"https://github.com/fyh386/Omall/releases/tag/v0.34.0","assets":[{{"name":"omall.exe","size":12345,"digest":"sha256:{sha}","browser_download_url":"https://github.com/fyh386/Omall/releases/download/v0.34.0/omall.exe"}}]}}"#
        );
        let info = parse_api_release(&json).unwrap();
        let asset = info.asset.expect("asset");
        assert_eq!(asset.size, 12345);
        assert_eq!(asset.sha256, sha);

        let bad_url = json.replace(
            "https://github.com/fyh386/Omall/releases/download/v0.34.0/omall.exe",
            "https://evil.example/omall.exe",
        );
        assert!(parse_api_release(&bad_url).unwrap().asset.is_none());
        let bad_digest = json.replace(&format!("sha256:{sha}"), "md5:abc");
        assert!(parse_api_release(&bad_digest).unwrap().asset.is_none());
        let missing = r#"{"tag_name":"v0.34.0","assets":[{"name":"omall.exe","size":1,"browser_download_url":"https://github.com/fyh386/Omall/releases/download/v0.34.0/omall.exe"}]}"#;
        assert!(parse_api_release(missing).unwrap().asset.is_none());
    }

    #[test]
    fn verifies_downloaded_sha256_and_helper_has_rollback() {
        let root = std::env::temp_dir().join(format!("omall_update_hash_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("omall.exe");
        std::fs::write(&path, b"new omall binary").unwrap();
        let sha = hex_lower(&Sha256::digest(b"new omall binary"));
        assert!(verify_file_sha256(&path, &sha).is_ok());
        let wrong = hex_lower(&Sha256::digest(b"other"));
        assert!(verify_file_sha256(&path, &wrong).is_err());
        assert!(HELPER_SCRIPT_TEXT.contains("Move-Item -LiteralPath $Exe -Destination $Backup"));
        assert!(HELPER_SCRIPT_TEXT.contains("Move-Item -LiteralPath $Backup -Destination $Exe"));
        assert!(HELPER_SCRIPT_TEXT.contains("Start-Process -FilePath $Exe"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
