//! 真实 Windows 桌面图标排版：通过 Explorer 桌面 ListView 读取图标并设置坐标。
//! 兼容 Win10/Win11 的 Progman / WorkerW 两种桌面宿主结构；标准权限，不注入进程。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::model::Rect;
use super::win::monitors;

const BACKUP_FILE: &str = "icon_layout_backup.json";
const HISTORY_DIR: &str = "icon_layout_history";
const HISTORY_KEEP: usize = 50;
const DEFAULT_GAP_X: i32 = 16;
const DEFAULT_GAP_Y: i32 = 18;
const DEFAULT_MARGIN: i32 = 24;
const DEFAULT_ICON_W: i32 = 76;
const DEFAULT_ICON_H: i32 = 88;
const MAX_NAME_LEN: usize = 260;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DesktopIcon {
    #[serde(skip_deserializing)]
    pub index: usize,
    pub name: String,
    pub screen_x: i32,
    pub screen_y: i32,
    pub work_x: i32,
    pub work_y: i32,
    pub width: i32,
    pub height: i32,
    pub monitor: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: String,
    pub primary: bool,
    pub work: Rect,
    pub bounds: Rect,
}

#[derive(Clone, Debug, Serialize)]
pub struct IconTarget {
    pub name: String,
    pub screen_x: i32,
    pub screen_y: i32,
    pub work_x: i32,
    pub work_y: i32,
}

#[derive(Clone, Debug, Serialize)]
pub struct LayoutResult {
    pub applied: usize,
    pub failed: Vec<String>,
    pub moved: Vec<IconTarget>,
    pub dry_run: bool,
    pub backup: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct GridOptions {
    pub columns: Option<u32>,
    pub spacing_x: Option<i32>,
    pub spacing_y: Option<i32>,
    pub margin: Option<i32>,
    pub monitor: Option<String>,
    pub sort: Option<String>,
    pub dry_run: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PatternOptions {
    pub pattern: String,
    pub text: Option<String>,
    pub spacing_x: Option<i32>,
    pub spacing_y: Option<i32>,
    pub margin: Option<i32>,
    pub monitor: Option<String>,
    pub dry_run: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct BackupEntry {
    name: String,
    x: i32,
    y: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LayoutSnapshotInfo {
    pub id: String,
    pub created: u64,
    pub label: String,
    pub count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LayoutSnapshotFile {
    id: String,
    created: u64,
    label: String,
    entries: Vec<BackupEntry>,
}

fn backup_path() -> PathBuf {
    super::store::dir().join(BACKUP_FILE)
}

fn history_dir() -> PathBuf {
    super::store::dir().join(HISTORY_DIR)
}

fn snapshot_entries(icons: &[DesktopIcon]) -> Vec<BackupEntry> {
    icons
        .iter()
        .map(|i| BackupEntry {
            name: i.name.clone(),
            x: i.screen_x,
            y: i.screen_y,
        })
        .collect()
}

fn prune_history(dir: &Path) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(u64, PathBuf)> = read
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                return None;
            }
            let id = path.file_stem()?.to_str()?.parse::<u64>().ok()?;
            Some((id, path))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in files.into_iter().skip(HISTORY_KEEP) {
        let _ = std::fs::remove_file(path);
    }
}

fn seed_legacy_history(dir: &Path) {
    let has_history = std::fs::read_dir(dir)
        .map(|mut it| {
            it.any(|e| {
                e.ok()
                    .and_then(|e| e.path().extension().map(|s| s == "json"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);
    if has_history {
        return;
    }
    let path = backup_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(entries) = serde_json::from_str::<Vec<BackupEntry>>(&text) else {
        return;
    };
    let created = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or_else(super::store::now_secs);
    let id = format!("{:013}0", created as u128 * 1000);
    let snapshot = LayoutSnapshotFile {
        id: id.clone(),
        created,
        label: "历史备份（升级前）".into(),
        entries,
    };
    if let Ok(text) = serde_json::to_string_pretty(&snapshot) {
        let _ = std::fs::write(dir.join(format!("{id}.json")), text);
    }
}

fn save_history_snapshot(icons: &[DesktopIcon], label: &str) -> Option<String> {
    let dir = history_dir();
    std::fs::create_dir_all(&dir).ok()?;
    seed_legacy_history(&dir);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    let id = millis.to_string();
    let snapshot = LayoutSnapshotFile {
        id: id.clone(),
        created: millis / 1000,
        label: label.to_string(),
        entries: snapshot_entries(icons),
    };
    let text = serde_json::to_string_pretty(&snapshot).ok()?;
    std::fs::write(dir.join(format!("{id}.json")), text).ok()?;
    prune_history(&dir);
    Some(id)
}

/// 列出历史布局快照（新到旧）。
pub fn list_history() -> Vec<LayoutSnapshotInfo> {
    let dir = history_dir();
    if dir.is_dir() {
        seed_legacy_history(&dir);
    }
    let Ok(read) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(snapshot) = serde_json::from_str::<LayoutSnapshotFile>(&text) else {
            continue;
        };
        out.push(LayoutSnapshotInfo {
            id: snapshot.id,
            created: snapshot.created,
            label: snapshot.label,
            count: snapshot.entries.len(),
        });
    }
    out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
    out.truncate(HISTORY_KEEP);
    out
}

fn monitor_list() -> Vec<MonitorInfo> {
    monitors()
        .into_iter()
        .map(|m| MonitorInfo {
            id: m.id,
            primary: m.primary,
            work: m.work,
            bounds: m.bounds,
        })
        .collect()
}

fn monitor_for_point(list: &[MonitorInfo], x: f32, y: f32) -> String {
    list.iter()
        .find(|m| {
            x >= m.bounds.x
                && x <= m.bounds.x + m.bounds.w
                && y >= m.bounds.y
                && y <= m.bounds.y + m.bounds.h
        })
        .or_else(|| list.iter().find(|m| m.primary))
        .or_else(|| list.first())
        .map(|m| m.id.clone())
        .unwrap_or_default()
}

const DESKTOP_OVERLAY_PROCESSES: &[(&str, &str)] = &[
    ("360desktoplite64.exe", "360桌面助手"),
    ("360desktoplite.exe", "360桌面助手"),
];

/// 检测当前是否有第三方桌面整理/桌面助手接管真实桌面图标显示层。
#[cfg(windows)]
pub fn desktop_overlay_layer() -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{EnumProcesses, GetModuleBaseNameW};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    let mut pids = vec![0u32; 2048];
    let mut needed = 0u32;
    let ok = unsafe {
        EnumProcesses(
            pids.as_mut_ptr(),
            (pids.len() * std::mem::size_of::<u32>()) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return None;
    }
    let count = (needed as usize / std::mem::size_of::<u32>()).min(pids.len());
    for &pid in &pids[..count] {
        if pid == 0 {
            continue;
        }
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            continue;
        }
        let mut buf = [0u16; 260];
        let len = unsafe {
            GetModuleBaseNameW(
                handle,
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
            )
        };
        unsafe { CloseHandle(handle) };
        if len == 0 {
            continue;
        }
        let exe = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        if let Some((_, label)) = DESKTOP_OVERLAY_PROCESSES
            .iter()
            .find(|(name, _)| *name == exe)
        {
            return Some(format!("{label}（{exe}）"));
        }
    }
    None
}

#[cfg(not(windows))]
pub fn desktop_overlay_layer() -> Option<String> {
    None
}

/// 读取真实桌面图标（只读）。同时返回显示器工作区，便于 AI 生成坐标。
pub fn list_icons() -> Result<(Vec<DesktopIcon>, Vec<MonitorInfo>), String> {
    #[cfg(windows)]
    {
        let lv = win::DesktopListView::open()?;
        let icons = lv.read_icons()?;
        Ok((icons, monitor_list()))
    }
    #[cfg(not(windows))]
    {
        let _ = BACKUP_FILE;
        Err("仅支持 Windows 桌面".into())
    }
}

/// 按网格整理桌面图标；可按显示器分组，默认自动适配可用列数。
pub fn apply_grid(opts: &GridOptions) -> Result<LayoutResult, String> {
    #[cfg(windows)]
    {
        let (icons, mons) = list_icons()?;
        if icons.is_empty() {
            return Err("桌面上没有可排版的图标".into());
        }
        let targets = plan_grid(&icons, &mons, opts)?;
        apply_targets(&targets, opts.dry_run, true, "网格整理")
    }
    #[cfg(not(windows))]
    {
        let _ = opts;
        Err("仅支持 Windows 桌面".into())
    }
}

/// 按图案排版：heart / star / circle / spiral / text（text 需提供大写字母或数字）。
pub fn apply_pattern(opts: &PatternOptions) -> Result<LayoutResult, String> {
    #[cfg(windows)]
    {
        let (icons, mons) = list_icons()?;
        if icons.is_empty() {
            return Err("桌面上没有可排版的图标".into());
        }
        let targets = plan_pattern(&icons, &mons, opts)?;
        let label = if opts.pattern.trim().eq_ignore_ascii_case("text") {
            format!(
                "文字图案：{}",
                opts.text.as_deref().unwrap_or_default().trim()
            )
        } else {
            format!("图案排版：{}", opts.pattern.trim())
        };
        apply_targets(&targets, opts.dry_run, true, &label)
    }
    #[cfg(not(windows))]
    {
        let _ = opts;
        Err("仅支持 Windows 桌面".into())
    }
}

/// 自定义坐标：坐标为屏幕像素坐标（与 desktop.icons.list 的 screen_x/screen_y 一致）。
pub fn apply_positions(
    entries: &[(String, i32, i32)],
    dry_run: bool,
) -> Result<LayoutResult, String> {
    apply_positions_inner(entries, dry_run, true, "按坐标排版")
}

fn apply_positions_inner(
    entries: &[(String, i32, i32)],
    dry_run: bool,
    save_backup: bool,
    label: &str,
) -> Result<LayoutResult, String> {
    #[cfg(windows)]
    {
        let (icons, mons) = list_icons()?;
        let mut targets = Vec::new();
        for (name, sx, sy) in entries {
            let Some(icon) = find_icon(&icons, name) else {
                return Err(format!("未找到桌面图标：{name}"));
            };
            let contained = mons
                .iter()
                .find(|m| {
                    *sx >= m.bounds.x as i32
                        && *sx < (m.bounds.x + m.bounds.w) as i32
                        && *sy >= m.bounds.y as i32
                        && *sy < (m.bounds.y + m.bounds.h) as i32
                })
                .or_else(|| mons.iter().find(|m| m.primary));
            let Some(work) = contained else {
                return Err("没有检测到显示器".into());
            };
            if *sx < work.bounds.x as i32
                || *sx >= (work.bounds.x + work.bounds.w) as i32
                || *sy < work.bounds.y as i32
                || *sy >= (work.bounds.y + work.bounds.h) as i32
            {
                return Err(format!("图标 {name} 的坐标 ({sx}, {sy}) 超出桌面范围"));
            }
            targets.push(IconTarget {
                name: icon.name.clone(),
                screen_x: *sx,
                screen_y: *sy,
                work_x: *sx - work.work.x as i32,
                work_y: *sy - work.work.y as i32,
            });
        }
        apply_targets(&targets, dry_run, save_backup, label)
    }
    #[cfg(not(windows))]
    {
        let _ = (entries, dry_run, save_backup, label);
        Err("仅支持 Windows 桌面".into())
    }
}

/// 恢复最近一次排版前保存的布局；也可指定历史快照 id 恢复任意历史版本。
pub fn restore_layout(snapshot_id: Option<&str>) -> Result<LayoutResult, String> {
    let entries = load_restore_entries(snapshot_id)?;
    apply_positions_inner(&entries, false, false, "恢复前自动保存")
}

fn load_restore_entries(snapshot_id: Option<&str>) -> Result<Vec<(String, i32, i32)>, String> {
    let entries: Vec<BackupEntry> =
        if let Some(id) = snapshot_id.map(str::trim).filter(|s| !s.is_empty()) {
            let path = history_dir().join(format!("{id}.json"));
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("未找到历史布局快照 {id}：{e}"))?;
            let snapshot: LayoutSnapshotFile =
                serde_json::from_str(&text).map_err(|e| format!("历史布局快照损坏：{e}"))?;
            snapshot.entries
        } else {
            let path = backup_path();
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("还没有桌面布局备份：{e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("桌面布局备份损坏：{e}"))?
        };
    Ok(entries.into_iter().map(|e| (e.name, e.x, e.y)).collect())
}

/// 应用最近一次排版前自动保存的桌面布局。
pub fn restore_last_layout() -> Result<LayoutResult, String> {
    restore_layout(None)
}

/// 恢复到指定历史快照。
pub fn restore_snapshot(id: &str) -> Result<LayoutResult, String> {
    restore_layout(Some(id))
}

fn find_icon<'a>(icons: &'a [DesktopIcon], name: &str) -> Option<&'a DesktopIcon> {
    let key = name.trim().to_lowercase();
    if key.is_empty() {
        return None;
    }
    if let Some(icon) = icons.iter().find(|i| i.name.trim().to_lowercase() == key) {
        return Some(icon);
    }
    let mut fuzzy = icons
        .iter()
        .filter(|i| i.name.to_lowercase().contains(&key));
    let first = fuzzy.next()?;
    fuzzy.next().is_none().then_some(first)
}

fn icon_cell(icons: &[DesktopIcon]) -> (i32, i32) {
    let w = icons
        .iter()
        .map(|i| i.width)
        .max()
        .unwrap_or(DEFAULT_ICON_W);
    let h = icons
        .iter()
        .map(|i| i.height)
        .max()
        .unwrap_or(DEFAULT_ICON_H);
    (w.max(48), h.max(48))
}

fn sort_icons(icons: &mut [DesktopIcon], sort: Option<&str>) {
    match sort.unwrap_or("name").to_ascii_lowercase().as_str() {
        "current" => icons.sort_by_key(|i| (i.screen_y, i.screen_x)),
        "kind" | "type" => icons.sort_by(|a, b| {
            let ea = ext_of(&a.name);
            let eb = ext_of(&b.name);
            ea.cmp(&eb)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        }),
        _ => icons.sort_by_key(|a| a.name.to_lowercase()),
    }
}

fn ext_of(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

fn select_monitor<'a>(
    mons: &'a [MonitorInfo],
    filter: Option<&str>,
) -> Result<&'a MonitorInfo, String> {
    let Some(sel) = filter.map(str::trim).filter(|s| !s.is_empty()) else {
        return mons
            .iter()
            .find(|m| m.primary)
            .or_else(|| mons.first())
            .ok_or_else(|| "没有检测到显示器".to_string());
    };
    let low = sel.to_lowercase();
    if low == "primary" || low == "主屏" || low == "主显示器" {
        return mons
            .iter()
            .find(|m| m.primary)
            .or_else(|| mons.first())
            .ok_or_else(|| "没有检测到显示器".to_string());
    }
    mons.iter()
        .find(|m| m.id.to_lowercase() == low)
        .ok_or_else(|| {
            format!(
                "未找到显示器：{sel}（可用：{}）",
                mons.iter()
                    .map(|m| m.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
}

fn plan_grid(
    icons: &[DesktopIcon],
    mons: &[MonitorInfo],
    opts: &GridOptions,
) -> Result<Vec<IconTarget>, String> {
    let margin = opts.margin.unwrap_or(DEFAULT_MARGIN).max(0);
    let gap_x = opts.spacing_x.unwrap_or(DEFAULT_GAP_X).max(0);
    let gap_y = opts.spacing_y.unwrap_or(DEFAULT_GAP_Y).max(0);
    let (iw, ih) = icon_cell(icons);
    let cell_w = iw + gap_x;
    let cell_h = ih + gap_y;
    let mut targets = Vec::new();
    let monitor_filter = opts
        .monitor
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let ids: Vec<String> = if monitor_filter.is_some() {
        vec![select_monitor(mons, monitor_filter)?.id.clone()]
    } else {
        mons.iter().map(|m| m.id.clone()).collect()
    };
    for mid in ids {
        let mut group: Vec<DesktopIcon> =
            icons.iter().filter(|i| i.monitor == mid).cloned().collect();
        if group.is_empty() {
            continue;
        }
        sort_icons(&mut group, opts.sort.as_deref());
        let Some(m) = mons.iter().find(|m| m.id == mid) else {
            continue;
        };
        let avail_w = (m.work.w as i32 - margin * 2).max(cell_w);
        let avail_h = (m.work.h as i32 - margin * 2).max(cell_h);
        let max_cols = (avail_w / cell_w).max(1);
        let mut cols = opts
            .columns
            .map(|c| c as i32)
            .filter(|c| *c > 0)
            .unwrap_or(max_cols);
        if opts.columns.is_none() {
            let max_rows = (avail_h / cell_h).max(1);
            let need_cols = ((group.len() as i32) + max_rows - 1) / max_rows;
            cols = cols.min(max_cols).max(need_cols).clamp(1, max_cols);
        }
        let rows = ((group.len() as i32) + cols - 1) / cols;
        if cols > max_cols || rows > (avail_h / cell_h).max(1) {
            return Err(format!(
                "显示器 {mid} 空间不足：{} 个图标，当前间距下最多 {} 列 × {} 行",
                group.len(),
                max_cols,
                (avail_h / cell_h).max(1)
            ));
        }
        let total_w = cols * cell_w - gap_x;
        let start_x = m.work.x as i32 + margin + ((avail_w - total_w) / 2).max(0);
        let start_y = m.work.y as i32 + margin;
        for (n, icon) in group.iter().enumerate() {
            let col = n as i32 % cols;
            let row = n as i32 / cols;
            let sx = start_x + col * cell_w;
            let sy = start_y + row * cell_h;
            targets.push(IconTarget {
                name: icon.name.clone(),
                screen_x: sx,
                screen_y: sy,
                work_x: sx - m.work.x as i32,
                work_y: sy - m.work.y as i32,
            });
        }
    }
    Ok(targets)
}

fn sample_polyline(points: &[(f32, f32)], n: usize) -> Vec<(f32, f32)> {
    if n == 0 || points.is_empty() {
        return Vec::new();
    }
    if points.len() == 1 {
        return vec![points[0]; n];
    }
    let mut seg = Vec::new();
    let mut total = 0.0f32;
    for w in points.windows(2) {
        let d = ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt();
        seg.push(d);
        total += d;
    }
    if total <= f32::EPSILON {
        return vec![points[0]; n];
    }
    let mut out = Vec::with_capacity(n);
    for k in 0..n {
        let target = total * (k as f32) / (n as f32);
        let mut acc = 0.0f32;
        for (idx, d) in seg.iter().enumerate() {
            if acc + d >= target || idx + 1 == seg.len() {
                let t = if *d > 0.0 {
                    ((target - acc) / d).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let a = points[idx];
                let b = points[idx + 1];
                out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
                break;
            }
            acc += d;
        }
    }
    out
}

fn normalized_shape(pattern: &str, n: usize) -> Result<Vec<(f32, f32)>, String> {
    let pts: Vec<(f32, f32)> = match pattern {
        "heart" => {
            let raw: Vec<(f32, f32)> = (0..720)
                .map(|i| {
                    let t = std::f32::consts::TAU * i as f32 / 720.0;
                    let x = 16.0 * t.sin().powi(3);
                    let y = -(13.0 * t.cos()
                        - 5.0 * (2.0 * t).cos()
                        - 2.0 * (3.0 * t).cos()
                        - (4.0 * t).cos());
                    (x, y)
                })
                .collect();
            let sampled = sample_polyline(&raw, n);
            normalize_points(sampled)
        }
        "star" => {
            let mut raw = Vec::new();
            for i in 0..=10 {
                let r = if i % 2 == 0 { 1.0 } else { 0.42 };
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                raw.push((a.cos() * r, a.sin() * r));
            }
            normalize_points(sample_polyline(&raw, n))
        }
        "circle" | "ring" => {
            let raw: Vec<(f32, f32)> = (0..360)
                .map(|i| {
                    let t = std::f32::consts::TAU * i as f32 / 360.0;
                    (t.cos(), t.sin())
                })
                .collect();
            normalize_points(sample_polyline(&raw, n))
        }
        "spiral" => {
            let raw: Vec<(f32, f32)> = (0..360)
                .map(|i| {
                    let k = i as f32 / 360.0;
                    let t = k * 3.25 * std::f32::consts::TAU;
                    (t.cos() * k, t.sin() * k)
                })
                .collect();
            normalize_points(sample_polyline(&raw, n))
        }
        "wave" => {
            let raw: Vec<(f32, f32)> = (0..240)
                .map(|i| {
                    let k = i as f32 / 240.0;
                    (k, (k * 2.5 * std::f32::consts::TAU).sin() * 0.5)
                })
                .collect();
            normalize_points(sample_polyline(&raw, n))
        }
        other => {
            return Err(format!(
                "不支持的图案：{other}（支持 heart / star / circle / spiral / wave / text）"
            ));
        }
    };
    Ok(pts)
}

fn normalize_points(points: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    let min_x = points.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
    let max_x = points.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
    let min_y = points.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
    let max_y = points.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
    let w = (max_x - min_x).max(f32::EPSILON);
    let h = (max_y - min_y).max(f32::EPSILON);
    points
        .into_iter()
        .map(|(x, y)| ((x - min_x) / w, (y - min_y) / h))
        .collect()
}

fn glyph_rows(ch: char) -> Option<[&'static str; 7]> {
    let s = match ch {
        'A' => "01110/10001/10001/11111/10001/10001/10001",
        'B' => "11110/10001/10001/11110/10001/10001/11110",
        'C' => "01111/10000/10000/10000/10000/10000/01111",
        'D' => "11110/10001/10001/10001/10001/10001/11110",
        'E' => "11111/10000/10000/11110/10000/10000/11111",
        'F' => "11111/10000/10000/11110/10000/10000/10000",
        'G' => "01111/10000/10000/10111/10001/10001/01111",
        'H' => "10001/10001/10001/11111/10001/10001/10001",
        'I' => "11111/00100/00100/00100/00100/00100/11111",
        'J' => "00111/00010/00010/00010/00010/10010/01100",
        'K' => "10001/10010/10100/11000/10100/10010/10001",
        'L' => "10000/10000/10000/10000/10000/10000/11111",
        'M' => "10001/11011/10101/10101/10001/10001/10001",
        'N' => "10001/11001/10101/10011/10001/10001/10001",
        'O' => "01110/10001/10001/10001/10001/10001/01110",
        'P' => "11110/10001/10001/11110/10000/10000/10000",
        'Q' => "01110/10001/10001/10001/10101/10010/01101",
        'R' => "11110/10001/10001/11110/10100/10010/10001",
        'S' => "01111/10000/10000/01110/00001/00001/11110",
        'T' => "11111/00100/00100/00100/00100/00100/00100",
        'U' => "10001/10001/10001/10001/10001/10001/01110",
        'V' => "10001/10001/10001/10001/10001/01010/00100",
        'W' => "10001/10001/10001/10101/10101/10101/01010",
        'X' => "10001/10001/01010/00100/01010/10001/10001",
        'Y' => "10001/10001/01010/00100/00100/00100/00100",
        'Z' => "11111/00001/00010/00100/01000/10000/11111",
        '0' => "01110/10001/10011/10101/11001/10001/01110",
        '1' => "00100/01100/00100/00100/00100/00100/01110",
        '2' => "01110/10001/00001/00010/00100/01000/11111",
        '3' => "11110/00001/00001/01110/00001/00001/11110",
        '4' => "00010/00110/01010/10010/11111/00010/00010",
        '5' => "11111/10000/11110/00001/00001/10001/01110",
        '6' => "00110/01000/10000/11110/10001/10001/01110",
        '7' => "11111/00001/00010/00100/01000/01000/01000",
        '8' => "01110/10001/10001/01110/10001/10001/01110",
        '9' => "01110/10001/10001/01111/00001/00010/01100",
        _ => return None,
    };
    let mut out = [""; 7];
    for (i, row) in s.split('/').enumerate().take(7) {
        out[i] = row;
    }
    Some(out)
}

fn text_mask(text: &str) -> Result<Vec<(usize, usize)>, String> {
    let upper = text.trim().to_uppercase();
    if upper.is_empty() {
        return Err("text 图案需要提供非空字符（A-Z、0-9、空格）".into());
    }
    let mut cols = Vec::new();
    for (ci, ch) in upper.chars().enumerate() {
        if ch == ' ' {
            cols.push([""; 7]);
            continue;
        }
        let Some(rows) = glyph_rows(ch) else {
            return Err(format!("text 图案仅支持 A-Z、0-9 和空格，不支持字符：{ch}"));
        };
        cols.push(rows);
        if ci + 1 < upper.chars().count() {
            cols.push(["0"; 7]);
        }
    }
    let mut mask = Vec::new();
    for (ci, glyph) in cols.iter().enumerate() {
        for (row, bits) in glyph.iter().enumerate() {
            for (col, b) in bits.chars().enumerate() {
                if b == '1' {
                    mask.push((ci * 5 + col, row));
                }
            }
        }
    }
    Ok(mask)
}

fn plan_pattern(
    icons: &[DesktopIcon],
    mons: &[MonitorInfo],
    opts: &PatternOptions,
) -> Result<Vec<IconTarget>, String> {
    let m = select_monitor(mons, opts.monitor.as_deref())?;
    let mut group: Vec<DesktopIcon> = icons
        .iter()
        .filter(|i| i.monitor == m.id)
        .cloned()
        .collect();
    if group.is_empty() {
        return Err(format!("显示器 {} 上没有图标", m.id));
    }
    sort_icons(&mut group, Some("current"));
    let pattern = opts.pattern.trim().to_ascii_lowercase();
    let margin = opts.margin.unwrap_or(DEFAULT_MARGIN).max(0);
    let (iw, ih) = icon_cell(&group);
    let gap_x = opts.spacing_x.unwrap_or(4).max(0);
    let gap_y = opts.spacing_y.unwrap_or(4).max(0);
    let cell_w = iw + gap_x;
    let cell_h = ih + gap_y;
    let work = m.work;
    let avail_w = (work.w as i32 - margin * 2).max(cell_w);
    let avail_h = (work.h as i32 - margin * 2).max(cell_h);
    let mut targets = Vec::new();
    if pattern == "text" {
        let text = opts.text.as_deref().unwrap_or_default();
        let mask = text_mask(text)?;
        let n = group.len();
        if mask.is_empty() {
            return Err("text 图案内容为空".into());
        }
        let cols = mask.iter().map(|p| p.0).max().unwrap_or(0) + 1;
        let rows = mask.iter().map(|p| p.1).max().unwrap_or(0) + 1;
        let scale_x = (avail_w / (cols as i32 * cell_w).max(1)).max(1);
        let scale_y = (avail_h / (rows as i32 * cell_h).max(1)).max(1);
        let scale = scale_x.min(scale_y).max(1);
        let glyph_w = cols as i32 * cell_w * scale;
        let glyph_h = rows as i32 * cell_h * scale;
        let start_x = work.x as i32 + margin + ((avail_w - glyph_w) / 2).max(0);
        let start_y = work.y as i32 + margin + ((avail_h - glyph_h) / 2).max(0);
        let mut coords: Vec<(i32, i32)> = mask
            .iter()
            .map(|(cx, cy)| {
                (
                    start_x + *cx as i32 * cell_w * scale,
                    start_y + *cy as i32 * cell_h * scale,
                )
            })
            .collect();
        if n < coords.len() {
            return Err(format!(
                "图案「{}」需要至少 {} 个图标，当前显示器上只有 {} 个",
                text.trim(),
                coords.len(),
                n
            ));
        }
        // 多余图标放在图案下方网格中；空间不够时直接拒绝，避免落到工作区外
        let extras = n - coords.len();
        if extras > 0 {
            let cols_extra = (avail_w / cell_w).max(1);
            let rows_extra = (extras as i32 + cols_extra - 1) / cols_extra;
            let extra_top = start_y + glyph_h + cell_h;
            let extra_bottom = extra_top + (rows_extra - 1) * cell_h + ih;
            if extra_top < work.y as i32 || extra_bottom > work.y as i32 + work.h as i32 {
                return Err(format!(
                    "图案「{}」下方剩余空间不足，无法放置其余 {extras} 个图标；请缩短文字或减少桌面图标",
                    text.trim()
                ));
            }
            for k in 0..extras {
                let row = k as i32 / cols_extra;
                let col = k as i32 % cols_extra;
                coords.push((
                    work.x as i32 + margin + col * cell_w,
                    extra_top + row * cell_h,
                ));
            }
        }
        for (icon, (sx, sy)) in group.iter().zip(coords) {
            targets.push(IconTarget {
                name: icon.name.clone(),
                screen_x: sx,
                screen_y: sy,
                work_x: sx - work.x as i32,
                work_y: sy - work.y as i32,
            });
        }
    } else {
        let norm = normalized_shape(&pattern, group.len())?;
        let shape_w = avail_w.min((group.len() as i32 + 2) * cell_w / 2);
        let shape_h = avail_h.min((group.len() as i32 / 2 + 1) * cell_h);
        let shape_w = if pattern == "circle" || pattern == "spiral" {
            shape_h.min(shape_w)
        } else {
            shape_w
        };
        let shape_h = if pattern == "circle" || pattern == "spiral" {
            shape_w
        } else {
            shape_h
        };
        let start_x = work.x as i32 + margin + ((avail_w - shape_w) / 2).max(0);
        let start_y = work.y as i32 + margin + ((avail_h - shape_h) / 2).max(0);
        for (icon, (nx, ny)) in group.iter().zip(norm) {
            let sx = start_x + (nx * shape_w as f32).round() as i32;
            let sy = start_y + (ny * shape_h as f32).round() as i32;
            targets.push(IconTarget {
                name: icon.name.clone(),
                screen_x: sx,
                screen_y: sy,
                work_x: sx - work.x as i32,
                work_y: sy - work.y as i32,
            });
        }
    }
    Ok(targets)
}

#[cfg(windows)]
fn apply_targets(
    targets: &[IconTarget],
    dry_run: bool,
    save_backup: bool,
    label: &str,
) -> Result<LayoutResult, String> {
    use win::{DesktopListView, LVS_AUTOARRANGE, LVS_EX_SNAPTOGRID};

    if dry_run {
        if let Some(layer) = desktop_overlay_layer() {
            return Err(format!(
                "检测到 {layer} 正在接管桌面图标：当前显示和拖动的图标由它管理，直接修改 Windows 原生桌面图标不会生效。请先退出该桌面整理工具（或关闭其桌面图标管理）后重试。"
            ));
        }
        return Ok(LayoutResult {
            applied: 0,
            failed: Vec::new(),
            moved: targets.to_vec(),
            dry_run: true,
            backup: None,
        });
    }
    if let Some(layer) = desktop_overlay_layer() {
        return Err(format!(
            "检测到 {layer} 正在接管桌面图标：当前显示和拖动的图标由它管理，直接修改 Windows 原生桌面图标不会生效。请先退出该桌面整理工具（或关闭其桌面图标管理）后重试。"
        ));
    }
    let lv = DesktopListView::open()?;
    let icons = lv.read_icons()?;
    let style = lv.window_style();
    if style & LVS_AUTOARRANGE != 0 {
        return Err(
            "桌面已开启“自动排列图标”：请右键桌面 → 查看 → 取消勾选“自动排列图标”后重试".into(),
        );
    }
    let _ = save_history_snapshot(&icons, label);
    let mut backup = None;
    if save_backup {
        let path = backup_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let entries = snapshot_entries(&icons);
        if let Ok(text) = serde_json::to_string_pretty(&entries)
            && std::fs::write(&path, text).is_ok()
        {
            backup = Some(path.to_string_lossy().to_string());
        }
    }
    let ext = lv.extended_style();
    let had_snap = ext & LVS_EX_SNAPTOGRID != 0;
    if had_snap {
        lv.set_extended_style(ext & !LVS_EX_SNAPTOGRID);
    }
    let mut failed = Vec::new();
    let mut applied = 0usize;
    for t in targets {
        let Some(icon) = find_icon(&icons, &t.name) else {
            failed.push(format!("未找到图标：{}", t.name));
            continue;
        };
        let lx = t.screen_x - lv.origin().0;
        let ly = t.screen_y - lv.origin().1;
        if lv.set_position(icon.index, lx, ly) {
            applied += 1;
        } else {
            failed.push(format!("设置坐标失败：{}", t.name));
        }
    }
    // 校验实际落点，捕捉桌面网格吸附或外部刷新导致的偏移，并返回真实坐标
    let mut observed = targets.to_vec();
    if let Ok(after) = lv.read_icons() {
        for (idx, t) in targets.iter().enumerate() {
            if let Some(icon) = find_icon(&after, &t.name) {
                observed[idx].screen_x = icon.screen_x;
                observed[idx].screen_y = icon.screen_y;
                observed[idx].work_x = icon.work_x;
                observed[idx].work_y = icon.work_y;
                if ((icon.screen_x - t.screen_x).abs() > 4
                    || (icon.screen_y - t.screen_y).abs() > 4)
                    && !failed.iter().any(|f| f.contains(&t.name))
                {
                    failed.push(format!(
                        "{} 未精确到位（可能被桌面网格或自动排列调整）",
                        t.name
                    ));
                }
            } else if !failed.iter().any(|f| f.contains(&t.name)) {
                failed.push(format!("{} 移动后未找到图标", t.name));
            }
        }
    }
    if had_snap {
        lv.set_extended_style(ext);
    }
    Ok(LayoutResult {
        applied,
        failed,
        moved: observed,
        dry_run: false,
        backup,
    })
}

#[cfg(not(windows))]
fn apply_targets(
    _targets: &[IconTarget],
    dry_run: bool,
    _save_backup: bool,
    _label: &str,
) -> Result<LayoutResult, String> {
    let _ = dry_run;
    Err("仅支持 Windows 桌面".into())
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, HWND, LPARAM, POINT, RECT, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ,
        PROCESS_VM_WRITE,
    };
    use windows_sys::Win32::UI::Controls::{
        LVIF_TEXT, LVITEMW, LVM_GETEXTENDEDLISTVIEWSTYLE, LVM_GETITEMCOUNT, LVM_GETITEMPOSITION,
        LVM_GETITEMRECT, LVM_GETITEMTEXTW, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMPOSITION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, FindWindowW, GWL_STYLE, GetClassNameW, GetWindowLongPtrW,
        GetWindowThreadProcessId, IsWindow, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    };

    pub use windows_sys::Win32::UI::Controls::{LVS_AUTOARRANGE, LVS_EX_SNAPTOGRID};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub struct DesktopListView {
        hwnd: HWND,
        pid: u32,
        origin: (i32, i32),
        proc: *mut c_void,
        remote: *mut c_void,
    }

    unsafe impl Send for DesktopListView {}
    unsafe impl Sync for DesktopListView {}

    impl DesktopListView {
        pub fn open() -> Result<Self, String> {
            if let Some(layer) = super::desktop_overlay_layer() {
                return Err(format!(
                    "检测到 {layer} 正在接管桌面图标：当前显示和拖动的图标由它管理，直接修改 Windows 原生桌面图标不会生效。请先退出该桌面整理工具（或关闭其桌面图标管理）后重试。"
                ));
            }
            let hwnd = find_desktop_listview()?;
            let mut pt = POINT { x: 0, y: 0 };
            unsafe {
                ClientToScreen(hwnd, &mut pt);
            }
            let mut pid: u32 = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut pid);
            }
            if pid == 0 {
                return Err("无法获取桌面进程 PID".into());
            }
            let proc = unsafe {
                OpenProcess(
                    PROCESS_VM_OPERATION
                        | PROCESS_VM_READ
                        | PROCESS_VM_WRITE
                        | PROCESS_QUERY_INFORMATION,
                    0,
                    pid,
                )
            };
            if proc.is_null() {
                return Err(format!("无法访问桌面进程（错误 {}）", unsafe {
                    GetLastError()
                }));
            }
            let remote = unsafe {
                VirtualAllocEx(
                    proc,
                    std::ptr::null(),
                    4096,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            if remote.is_null() {
                unsafe { CloseHandle(proc) };
                return Err("无法在桌面进程分配通信缓冲区".into());
            }
            Ok(Self {
                hwnd,
                pid,
                origin: (pt.x, pt.y),
                proc,
                remote,
            })
        }

        pub fn origin(&self) -> (i32, i32) {
            self.origin
        }

        /// 句柄可能被系统复用：消息与跨进程内存操作前确认窗口仍属于打开时的桌面进程。
        fn still_valid(&self) -> bool {
            if unsafe { IsWindow(self.hwnd) } == 0 {
                return false;
            }
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(self.hwnd, &mut pid) };
            pid == self.pid
        }

        pub fn msg(&self, msg: u32, wparam: usize, lparam: isize) -> isize {
            let mut out: usize = 0;
            let r = unsafe {
                SendMessageTimeoutW(
                    self.hwnd,
                    msg,
                    wparam as WPARAM,
                    lparam as LPARAM,
                    SMTO_ABORTIFHUNG,
                    2500,
                    &mut out,
                )
            };
            if r == 0 {
                return 0;
            }
            out as isize
        }

        pub fn window_style(&self) -> u32 {
            if !self.still_valid() {
                return 0;
            }
            unsafe { GetWindowLongPtrW(self.hwnd, GWL_STYLE) as u32 }
        }

        pub fn extended_style(&self) -> u32 {
            if !self.still_valid() {
                return 0;
            }
            self.msg(LVM_GETEXTENDEDLISTVIEWSTYLE, 0, 0) as u32
        }

        pub fn set_extended_style(&self, style: u32) {
            if !self.still_valid() {
                return;
            }
            self.msg(
                LVM_SETEXTENDEDLISTVIEWSTYLE,
                LVS_EX_SNAPTOGRID as usize,
                style as isize,
            );
        }

        pub fn read_icons(&self) -> Result<Vec<DesktopIcon>, String> {
            if !self.still_valid() {
                return Err("桌面窗口已失效".into());
            }
            let count = self.msg(LVM_GETITEMCOUNT, 0, 0).max(0) as usize;
            let mut icons = Vec::with_capacity(count);
            let mons = monitor_list();
            for idx in 0..count {
                let name = self.read_name(idx)?;
                let (lx, ly) = self.read_position(idx)?;
                let (w, h) = self
                    .read_rect(idx)
                    .unwrap_or((DEFAULT_ICON_W, DEFAULT_ICON_H));
                let sx = self.origin.0 + lx;
                let sy = self.origin.1 + ly;
                let mid = monitor_for_point(
                    &mons,
                    sx as f32 + w as f32 / 2.0,
                    sy as f32 + h as f32 / 2.0,
                );
                let (wx, wy) = mons
                    .iter()
                    .find(|m| m.id == mid)
                    .or_else(|| mons.iter().find(|m| m.primary))
                    .map(|m| (sx - m.work.x as i32, sy - m.work.y as i32))
                    .unwrap_or((sx, sy));
                icons.push(DesktopIcon {
                    index: idx,
                    name,
                    screen_x: sx,
                    screen_y: sy,
                    work_x: wx,
                    work_y: wy,
                    width: w.max(1),
                    height: h.max(1),
                    monitor: mid,
                });
            }
            Ok(icons)
        }

        pub fn read_position(&self, idx: usize) -> Result<(i32, i32), String> {
            if !self.still_valid() {
                return Err("桌面窗口已失效".into());
            }
            let remote_pt = self.remote as *mut POINT;
            let ok = self.msg(LVM_GETITEMPOSITION, idx, remote_pt as isize);
            if ok == 0 {
                return Err(format!("读取图标 #{idx} 坐标失败"));
            }
            let mut pt = POINT { x: 0, y: 0 };
            let mut read = 0usize;
            let r = unsafe {
                ReadProcessMemory(
                    self.proc,
                    remote_pt as *const c_void,
                    &mut pt as *mut POINT as *mut c_void,
                    std::mem::size_of::<POINT>(),
                    &mut read,
                )
            };
            if r == 0 {
                return Err("读取桌面图标坐标失败".into());
            }
            Ok((pt.x, pt.y))
        }

        pub fn set_position(&self, idx: usize, lx: i32, ly: i32) -> bool {
            if !self.still_valid() {
                return false;
            }
            if !(-32768..=32767).contains(&lx) || !(-32768..=32767).contains(&ly) {
                return false;
            }
            let packed = (((ly as i16 as u16) as usize) << 16) | ((lx as i16 as u16) as usize);
            let ok = self.msg(LVM_SETITEMPOSITION, idx, packed as isize);
            ok != 0
        }

        fn read_rect(&self, idx: usize) -> Option<(i32, i32)> {
            if !self.still_valid() {
                return None;
            }
            let remote_rect = self.remote as *mut RECT;
            // LVM_GETITEMRECT 要求 RECT.left 先写入 LVIR_BOUNDS(0)，否则复用的远程缓冲区会带上旧值
            let bounds = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let mut written = 0usize;
            let wr = unsafe {
                WriteProcessMemory(
                    self.proc,
                    remote_rect as *mut c_void,
                    &bounds as *const RECT as *const c_void,
                    std::mem::size_of::<RECT>(),
                    &mut written,
                )
            };
            if wr == 0 {
                return None;
            }
            let ok = self.msg(LVM_GETITEMRECT, idx, remote_rect as isize);
            if ok == 0 {
                return None;
            }
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let mut read = 0usize;
            let res = unsafe {
                ReadProcessMemory(
                    self.proc,
                    remote_rect as *const c_void,
                    &mut r as *mut RECT as *mut c_void,
                    std::mem::size_of::<RECT>(),
                    &mut read,
                )
            };
            if res == 0 {
                return None;
            }
            let w = r.right - r.left;
            let h = r.bottom - r.top;
            if w > 0 && h > 0 { Some((w, h)) } else { None }
        }

        fn read_name(&self, idx: usize) -> Result<String, String> {
            if !self.still_valid() {
                return Ok(format!("#{idx}"));
            }
            let item_size = std::mem::size_of::<LVITEMW>();
            let remote_item = self.remote as *mut LVITEMW;
            let remote_text = unsafe { (self.remote as *mut u8).add(item_size) as *mut u16 };
            let mut item = LVITEMW::default();
            item.mask = LVIF_TEXT;
            item.iItem = idx as i32;
            item.iSubItem = 0;
            item.pszText = remote_text;
            item.cchTextMax = MAX_NAME_LEN as i32;
            let mut written = 0usize;
            let wr = unsafe {
                WriteProcessMemory(
                    self.proc,
                    remote_item as *const c_void,
                    &item as *const LVITEMW as *const c_void,
                    item_size,
                    &mut written,
                )
            };
            if wr == 0 {
                return Err("写入桌面进程通信结构失败".into());
            }
            let n = self.msg(LVM_GETITEMTEXTW, idx, remote_item as isize);
            if n <= 0 {
                return Ok(format!("#{idx}"));
            }
            let mut buf = vec![0u16; (n as usize + 1).min(MAX_NAME_LEN)];
            let mut read = 0usize;
            let rr = unsafe {
                ReadProcessMemory(
                    self.proc,
                    remote_text as *const c_void,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len() * 2,
                    &mut read,
                )
            };
            if rr == 0 {
                return Ok(format!("#{idx}"));
            }
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Ok(String::from_utf16_lossy(&buf[..end]))
        }
    }

    impl Drop for DesktopListView {
        fn drop(&mut self) {
            unsafe {
                VirtualFreeEx(self.proc, self.remote, 0, MEM_RELEASE);
                CloseHandle(self.proc);
            }
        }
    }

    fn find_desktop_listview() -> Result<HWND, String> {
        let progman = unsafe { FindWindowW(wide("Progman").as_ptr(), std::ptr::null()) };
        if !progman.is_null()
            && let Some(lv) = defview_listview(progman)
        {
            return Ok(lv);
        }
        let mut found: isize = 0;
        unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> i32 {
            unsafe {
                let mut class = [0u16; 64];
                let n = GetClassNameW(hwnd, class.as_mut_ptr(), 63);
                let name = String::from_utf16_lossy(&class[..n.max(0) as usize]);
                if (name.eq_ignore_ascii_case("WorkerW") || name.eq_ignore_ascii_case("Progman"))
                    && let Some(lv) = defview_listview(hwnd)
                {
                    *(lparam as *mut isize) = lv as isize;
                    return 0;
                }
                1
            }
        }
        unsafe {
            EnumWindows(Some(cb), &mut found as *mut isize as LPARAM);
        }
        if found != 0 {
            Ok(found as HWND)
        } else {
            Err("未找到 Windows 桌面图标列表（请确认 Explorer 桌面正常显示）".into())
        }
    }

    fn defview_listview(parent: HWND) -> Option<HWND> {
        let def = unsafe {
            FindWindowExW(
                parent,
                std::ptr::null_mut(),
                wide("SHELLDLL_DefView").as_ptr(),
                std::ptr::null(),
            )
        };
        if def.is_null() {
            return None;
        }
        let lv = unsafe {
            FindWindowExW(
                def,
                std::ptr::null_mut(),
                wide("SysListView32").as_ptr(),
                std::ptr::null(),
            )
        };
        (!lv.is_null()).then_some(lv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_monitor() -> MonitorInfo {
        MonitorInfo {
            id: "display1".into(),
            primary: true,
            work: Rect::new(0.0, 0.0, 1920.0, 1040.0),
            bounds: Rect::new(0.0, 0.0, 1920.0, 1080.0),
        }
    }

    fn demo_icons(n: usize) -> Vec<DesktopIcon> {
        (0..n)
            .map(|i| DesktopIcon {
                index: i,
                name: format!("file_{i:02}.txt"),
                screen_x: 10 + i as i32 * 10,
                screen_y: 10,
                work_x: 10 + i as i32 * 10,
                work_y: 10,
                width: 76,
                height: 88,
                monitor: "display1".into(),
            })
            .collect()
    }

    #[test]
    fn grid_layout_fits_work_area() {
        let icons = demo_icons(12);
        let mons = vec![demo_monitor()];
        let targets = plan_grid(
            &icons,
            &mons,
            &GridOptions {
                columns: Some(4),
                dry_run: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(targets.len(), 12);
        for t in &targets {
            assert!(t.screen_x >= 0 && t.screen_x < 1920, "{t:?}");
            assert!(t.screen_y >= 0 && t.screen_y < 1040, "{t:?}");
        }
        // 同一行坐标单调递增，不同行 y 递增
        let mut ys: Vec<i32> = targets.iter().map(|t| t.screen_y).collect();
        ys.sort();
        ys.dedup();
        assert_eq!(ys.len(), 3);
    }

    #[test]
    fn pattern_shapes_keep_points_in_work_area() {
        let icons = demo_icons(16);
        let mons = vec![demo_monitor()];
        for shape in ["heart", "star", "circle", "spiral", "wave"] {
            let targets = plan_pattern(
                &icons,
                &mons,
                &PatternOptions {
                    pattern: shape.into(),
                    dry_run: true,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(targets.len(), 16, "{shape}");
            for t in &targets {
                assert!(t.screen_x >= 0 && t.screen_x < 1920, "{shape} {t:?}");
                assert!(t.screen_y >= 0 && t.screen_y < 1040, "{shape} {t:?}");
            }
        }
    }

    #[test]
    fn text_pattern_uses_glyph_mask() {
        let mask = text_mask("A").unwrap();
        assert!(!mask.is_empty());
        assert!(mask.iter().all(|(c, r)| *c < 5 && *r < 7));
        assert!(text_mask("? ").is_err());
        let icons = demo_icons(40);
        let mons = vec![demo_monitor()];
        let targets = plan_pattern(
            &icons,
            &mons,
            &PatternOptions {
                pattern: "text".into(),
                text: Some("HI".into()),
                dry_run: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(targets.len(), 40);
        assert!(text_mask("A").unwrap().len() > 5);
    }

    #[test]
    fn text_pattern_rejects_extras_without_space() {
        let icons = demo_icons(100);
        let mons = vec![demo_monitor()];
        let err = plan_pattern(
            &icons,
            &mons,
            &PatternOptions {
                pattern: "text".into(),
                text: Some("A".into()),
                dry_run: true,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(err.contains("下方剩余空间不足"), "{err}");
    }

    #[test]
    fn grid_rejects_overflowing_columns() {
        let icons = demo_icons(200);
        let mons = vec![demo_monitor()];
        let err = plan_grid(
            &icons,
            &mons,
            &GridOptions {
                columns: Some(1),
                dry_run: true,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(err.contains("空间不足"), "{err}");
    }
}
