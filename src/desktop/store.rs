//! 桌面配置存储：原子保存、每日备份、布局快照、导入导出与损坏回退。
//! 配置目录 `%APPDATA%\omall\desktop`（测试可传任意目录）。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::model::{DesktopConfig, Fence};

/// 每日备份保留份数。
const BACKUP_KEEP: usize = 14;

pub fn dir() -> PathBuf {
    crate::prefs::Prefs::dir().join("desktop")
}

pub fn config_path(dir: &Path) -> PathBuf {
    dir.join("config.json")
}

fn snapshots_dir(dir: &Path) -> PathBuf {
    dir.join("snapshots")
}

fn backups_dir(dir: &Path) -> PathBuf {
    dir.join("backups")
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn today_stamp() -> String {
    let secs = now_secs();
    let days = secs / 86_400;
    // 以本地日期命名，失败回退 Unix 日序号
    if let Ok(now) = time::OffsetDateTime::now_local() {
        return format!(
            "{:04}{:02}{:02}",
            now.year(),
            u8::from(now.month()),
            now.day()
        );
    }
    format!("day{days}")
}

/// 从目录读取配置；不存在或损坏时返回默认配置。
pub fn load_from(dir: &Path) -> DesktopConfig {
    let Ok(text) = fs::read_to_string(config_path(dir)) else {
        return DesktopConfig::default();
    };
    match serde_json::from_str::<DesktopConfig>(&text) {
        Ok(mut cfg) => {
            cfg.normalize();
            cfg
        }
        Err(_) => DesktopConfig::default(),
    }
}

pub fn load() -> DesktopConfig {
    load_from(&dir())
}

/// 原子保存配置（临时文件 + 重命名），失败时保留旧文件。
pub fn save_to(dir: &Path, config: &DesktopConfig) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("创建桌面配置目录失败：{e}"))?;
    let text =
        serde_json::to_string_pretty(config).map_err(|e| format!("序列化桌面配置失败：{e}"))?;
    let file = config_path(dir);
    let tmp = file.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|e| format!("写入桌面配置失败：{e}"))?;
    if fs::rename(&tmp, &file).is_err() {
        let _ = fs::remove_file(&tmp);
        return Err("保存桌面配置失败".into());
    }
    Ok(())
}

pub fn save(config: &DesktopConfig) -> Result<(), String> {
    save_to(&dir(), config)
}

/// 每日备份：同一天只写一份，按文件名日期清理超出保留份数的旧备份。
pub fn daily_backup_to(dir: &Path, config: &DesktopConfig) -> Result<Option<PathBuf>, String> {
    let bdir = backups_dir(dir);
    fs::create_dir_all(&bdir).map_err(|e| format!("创建备份目录失败：{e}"))?;
    let target = bdir.join(format!("{}.json", today_stamp()));
    if target.is_file() {
        return Ok(None);
    }
    let text = serde_json::to_string_pretty(config).map_err(|e| format!("序列化备份失败：{e}"))?;
    fs::write(&target, text).map_err(|e| format!("写入备份失败：{e}"))?;
    prune_backups(dir);
    Ok(Some(target))
}

pub fn daily_backup(config: &DesktopConfig) -> Result<Option<PathBuf>, String> {
    daily_backup_to(&dir(), config)
}

fn list_json(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf)> = read
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

fn prune_backups(dir: &Path) {
    let files = list_json(&backups_dir(dir));
    for (_, path) in files.into_iter().skip(BACKUP_KEEP) {
        let _ = fs::remove_file(path);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BackupInfo {
    pub name: String,
    pub path: String,
    pub size: u64,
}

pub fn list_backups_in(dir: &Path) -> Vec<BackupInfo> {
    list_json(&backups_dir(dir))
        .into_iter()
        .map(|(name, path)| BackupInfo {
            name,
            size: fs::metadata(&path).map(|m| m.len()).unwrap_or(0),
            path: path.to_string_lossy().to_string(),
        })
        .collect()
}

pub fn restore_backup_file(path: &Path) -> Result<DesktopConfig, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("读取备份失败：{e}"))?;
    let mut cfg: DesktopConfig =
        serde_json::from_str(&text).map_err(|e| format!("备份格式无效：{e}"))?;
    cfg.normalize();
    Ok(cfg)
}

/// 布局快照只保存栅栏布局与桌面项归属，不含全局设置与规则。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub fences: Vec<Fence>,
    pub assignments: std::collections::BTreeMap<String, u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub fence_count: usize,
}

impl Snapshot {
    pub fn info(&self) -> SnapshotInfo {
        SnapshotInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            created_at: self.created_at,
            fence_count: self.fences.len(),
        }
    }
}

fn snapshot_file(dir: &Path, id: &str) -> PathBuf {
    snapshots_dir(dir).join(format!("{id}.json"))
}

/// 生成快照 id（时间戳 + 进程内序号，避免同秒覆盖）。
fn new_snapshot_id(dir: &Path) -> String {
    let base = format!("s{}", now_secs());
    let mut id = base.clone();
    let mut n = 1;
    while snapshot_file(dir, &id).exists() {
        id = format!("{base}_{n}");
        n += 1;
    }
    id
}

pub fn save_snapshot_to(
    dir: &Path,
    config: &DesktopConfig,
    name: &str,
) -> Result<SnapshotInfo, String> {
    let sdir = snapshots_dir(dir);
    fs::create_dir_all(&sdir).map_err(|e| format!("创建快照目录失败：{e}"))?;
    let id = new_snapshot_id(dir);
    let snap = Snapshot {
        id: id.clone(),
        name: if name.trim().is_empty() {
            "快照".into()
        } else {
            name.trim().to_string()
        },
        created_at: now_secs(),
        fences: config.fences.clone(),
        assignments: config.assignments.clone(),
    };
    let text = serde_json::to_string_pretty(&snap).map_err(|e| format!("序列化快照失败：{e}"))?;
    fs::write(snapshot_file(dir, &id), text).map_err(|e| format!("写入快照失败：{e}"))?;
    Ok(snap.info())
}

pub fn list_snapshots_in(dir: &Path) -> Vec<SnapshotInfo> {
    let mut out: Vec<SnapshotInfo> = list_json(&snapshots_dir(dir))
        .into_iter()
        .filter_map(|(_, path)| {
            let text = fs::read_to_string(&path).ok()?;
            serde_json::from_str::<Snapshot>(&text)
                .ok()
                .map(|s| s.info())
        })
        .collect();
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    out
}

pub fn load_snapshot_from(dir: &Path, id: &str) -> Result<Snapshot, String> {
    let path = snapshot_file(dir, id);
    let text = fs::read_to_string(&path).map_err(|e| format!("读取快照失败：{e}"))?;
    serde_json::from_str::<Snapshot>(&text).map_err(|e| format!("快照格式无效：{e}"))
}

pub fn delete_snapshot_from(dir: &Path, id: &str) -> Result<(), String> {
    let path = snapshot_file(dir, id);
    if path.is_file() {
        fs::remove_file(&path).map_err(|e| format!("删除快照失败：{e}"))?;
    }
    Ok(())
}

/// 把快照恢复到配置（替换栅栏与归属，保留设置和规则；指向已不存在栅栏的规则被清理）。
pub fn restore_snapshot_to(dir: &Path, config: &mut DesktopConfig, id: &str) -> Result<(), String> {
    let snap = load_snapshot_from(dir, id)?;
    config.fences = snap.fences;
    config.assignments = snap.assignments;
    config.seeded = true;
    config.normalize();
    Ok(())
}

/// 导出完整配置 JSON（设置 + 规则 + 栅栏 + 归属）。
pub fn export_json(config: &DesktopConfig) -> Result<String, String> {
    serde_json::to_string_pretty(config).map_err(|e| format!("导出桌面配置失败：{e}"))
}

/// 导入配置 JSON：校验并规范化，失败时返回错误且不修改调用方数据。
pub fn import_json(text: &str) -> Result<DesktopConfig, String> {
    if text.trim().is_empty() {
        return Err("配置文件为空".into());
    }
    let mut cfg: DesktopConfig =
        serde_json::from_str(text).map_err(|e| format!("配置格式无效：{e}"))?;
    cfg.normalize();
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::model::{Fence, FenceKind, Rect, Rule};

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("omall_desktop_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_config() -> DesktopConfig {
        let mut cfg = DesktopConfig::default();
        cfg.seed_defaults(Rect::new(0.0, 0.0, 1920.0, 1080.0));
        cfg
    }

    #[test]
    fn seed_defaults_creates_four_fences_and_rules() {
        let mut cfg = DesktopConfig::default();
        cfg.seed_defaults(Rect::new(0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(cfg.fences.len(), 4);
        assert_eq!(cfg.rules.len(), 3);
        assert!(cfg.fences.iter().all(|f| f.id > 0));
        assert!(
            cfg.rules
                .iter()
                .all(|r| cfg.fence(r.target_fence).is_some())
        );
        assert_eq!(cfg.fences[0].kind, FenceKind::Desktop);
        // 再次 seed 不会重复创建
        cfg.seed_defaults(Rect::new(0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(cfg.fences.len(), 4);
    }

    #[test]
    fn save_load_roundtrip_and_corrupt_fallback() {
        let dir = tmp_dir("roundtrip");
        let cfg = sample_config();
        save_to(&dir, &cfg).unwrap();
        assert_eq!(load_from(&dir), cfg);
        fs::write(config_path(&dir), "{ not json").unwrap();
        assert_eq!(load_from(&dir), DesktopConfig::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshots_save_restore_delete_and_keep_rules() {
        let dir = tmp_dir("snap");
        let mut cfg = sample_config();
        let rule_count = cfg.rules.len();
        let info1 = save_snapshot_to(&dir, &cfg, "布局 A").unwrap();
        assert_eq!(info1.fence_count, 4);
        cfg.fences[0].title = "改过的标题".into();
        let info2 = save_snapshot_to(&dir, &cfg, "").unwrap();
        assert_ne!(info1.id, info2.id);
        assert_eq!(list_snapshots_in(&dir).len(), 2);
        restore_snapshot_to(&dir, &mut cfg, &info1.id).unwrap();
        assert_eq!(cfg.fences[0].title, "桌面");
        assert_eq!(cfg.rules.len(), rule_count);
        delete_snapshot_from(&dir, &info1.id).unwrap();
        assert_eq!(list_snapshots_in(&dir).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn daily_backup_is_once_per_day_and_export_import_roundtrip() {
        let dir = tmp_dir("backup");
        let mut cfg = sample_config();
        assert!(daily_backup_to(&dir, &cfg).unwrap().is_some());
        assert!(daily_backup_to(&dir, &cfg).unwrap().is_none());
        cfg.add_fence(Fence {
            title: "新栅栏".into(),
            ..Default::default()
        });
        let text = export_json(&cfg).unwrap();
        let imported = import_json(&text).unwrap();
        assert_eq!(imported.fences.len(), 5);
        assert!(import_json("{}").is_ok());
        assert!(import_json("not json").is_err());
        let backups = list_backups_in(&dir);
        assert_eq!(backups.len(), 1);
        let restored = restore_backup_file(Path::new(&backups[0].path)).unwrap();
        assert_eq!(restored.fences.len(), 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_drops_dangling_refs_and_clamps_values() {
        let mut cfg = DesktopConfig::default();
        let id = cfg.add_fence(Fence {
            opacity: 5.0,
            icon_size: 999,
            w: 10.0,
            ..Default::default()
        });
        cfg.rules.push(Rule {
            id: 0,
            target_fence: 9999,
            ..Default::default()
        });
        cfg.assignments.insert("c:\\x".into(), 9999);
        cfg.assignments.insert("c:\\y".into(), id);
        cfg.normalize();
        assert_eq!(cfg.fences[0].opacity, 1.0);
        assert_eq!(cfg.fences[0].icon_size, 128);
        assert!(cfg.fences[0].w >= 200.0);
        assert!(cfg.rules.is_empty());
        assert_eq!(cfg.assignments.len(), 1);
        assert!(cfg.assignments.contains_key("c:\\y"));
    }
}
