//! 可删除目录规则（schema v2）：
//! 内置基线（`plugins/clean/rules.json`，随程序发布）→ 在线规则缓存
//! `%APPDATA%\omall\clean\rules.cache.json` → 用户覆盖 `rules.user.json`。
//! 每次读取都会比较文件修改时间与大小，变化即热重载；任何一层解析失败都保留上一份可用规则。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Safe,
    Low,
    Medium,
    High,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Confidence::Safe => crate::i18n::t("安全"),
            Confidence::Low => crate::i18n::t("低风险"),
            Confidence::Medium => crate::i18n::t("中等"),
            Confidence::High => crate::i18n::t("需谨慎"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Confidence::Safe => "safe",
            Confidence::Low => "low",
            Confidence::Medium => "medium",
            Confidence::High => "high",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        match key {
            "safe" => Some(Confidence::Safe),
            "low" => Some(Confidence::Low),
            "medium" => Some(Confidence::Medium),
            "high" => Some(Confidence::High),
            _ => None,
        }
    }

    pub fn default_selected(self) -> bool {
        matches!(self, Confidence::Safe | Confidence::Low)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Disposal {
    #[default]
    Delete,
    Recycle,
}

impl Disposal {
    pub fn key(self) -> &'static str {
        match self {
            Disposal::Delete => "delete",
            Disposal::Recycle => "recycle",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RuleSource {
    #[default]
    Builtin,
    Online,
    User,
}

impl RuleSource {
    pub fn label(self) -> &'static str {
        match self {
            RuleSource::Builtin => crate::i18n::t("内置"),
            RuleSource::Online => crate::i18n::t("在线"),
            RuleSource::User => crate::i18n::t("我的"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchKind {
    /// 清理根目录下的直接子项（文件或目录）。
    Contents,
    /// 在根目录下按目录名白名单匹配（大小写不敏感，命中即整体清理）。
    WhitelistDirs,
    /// 在根目录下按文件名 glob（仅支持 `*`）匹配文件。
    GlobFiles,
}

fn default_depth() -> usize {
    3
}

fn default_schema() -> u32 {
    2
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct RuleMatch {
    #[serde(rename = "type")]
    pub kind: MatchKind,
    pub roots: Vec<String>,
    #[serde(default)]
    pub dir_names: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default = "default_depth")]
    pub max_depth: usize,
    #[serde(default)]
    pub min_age_hours: Option<u64>,
    #[serde(default)]
    pub min_age_days: Option<u64>,
    #[serde(default)]
    pub min_size_mb: Option<u64>,
}

impl RuleMatch {
    pub fn min_age_hours(&self) -> Option<u64> {
        self.min_age_hours.or(self.min_age_days.map(|days| days * 24))
    }

    pub fn min_size_bytes(&self) -> u64 {
        self.min_size_mb.unwrap_or(0) * 1024 * 1024
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CleanRule {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub category: String,
    pub confidence: Confidence,
    #[serde(default)]
    pub description: String,
    #[serde(rename = "match")]
    pub matcher: RuleMatch,
    #[serde(default)]
    pub keep_names: Vec<String>,
    #[serde(default)]
    pub associated_apps: Vec<String>,
    #[serde(default)]
    pub default_selected: Option<bool>,
    #[serde(default)]
    pub disposal: Disposal,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub impact: String,
    #[serde(default)]
    pub updated_at: String,
    /// 由加载器写入，不来自 JSON。
    #[serde(skip)]
    pub source: RuleSource,
    /// 是否启用（由用户覆盖层的 disabled 列表决定）。
    #[serde(skip, default = "default_enabled")]
    pub enabled_flag: bool,
}

impl CleanRule {
    pub fn default_selected(&self) -> bool {
        self.default_selected
            .unwrap_or_else(|| self.confidence.default_selected())
    }

    pub fn min_age_label(&self) -> String {
        match self.matcher.min_age_hours() {
            Some(h) if h % 24 == 0 => {
                crate::i18n::tf("仅 {n} 天前修改的目录", &[("n", &(h / 24).to_string())])
            }
            Some(h) => crate::i18n::tf("仅 {n} 小时前修改的目录", &[("n", &h.to_string())]),
            None => crate::i18n::t("未限制时间").to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuleSet {
    pub version: String,
    pub updated_at: String,
    pub skip_names: Vec<String>,
    pub protected_paths: Vec<String>,
    pub rules: Vec<CleanRule>,
    /// 最近一次加载时被忽略的层（解析失败原因），仅用于界面提示。
    pub warnings: Vec<String>,
}

// `enabled` 由加载器按用户覆盖层写入：用一个内部包装避免给 CleanRule 加序列化字段。
impl CleanRule {
    pub fn enabled(&self) -> bool {
        self.enabled_flag
    }
}

fn expand_env(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('%')?;
        let name = &after[..end];
        let value = std::env::var(name)
            .or_else(|_| std::env::var(name.to_ascii_uppercase()))
            .ok()?;
        out.push_str(&value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    let trimmed = out.trim().trim_end_matches('\\').to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub fn expand_path(raw: &str) -> Option<PathBuf> {
    expand_env(raw).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
}

/// 解析内置 JSON（含 schema 1 → 2 兼容转换）。
#[derive(Deserialize)]
struct RulesFile {
    #[serde(default)]
    version: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    skip_names: Vec<String>,
    #[serde(default)]
    protected_paths: Vec<String>,
    #[serde(default)]
    rules: Vec<CleanRule>,
    // 旧版字段
    #[serde(default)]
    categories: Vec<LegacyCategory>,
}

#[derive(Deserialize)]
struct LegacyCategory {
    key: String,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    risk: u8,
    mode: String,
    #[serde(default)]
    max_depth: Option<usize>,
    #[serde(default)]
    whitelist: Vec<String>,
    roots: Vec<String>,
    #[serde(default)]
    min_age_hours: Option<u64>,
}

impl RulesFile {
    fn into_parts(self, source: RuleSource) -> (Vec<String>, Vec<String>, Vec<CleanRule>) {
        let protected = self.protected_paths;
        let mut rules = self.rules;
        if rules.is_empty() && !self.categories.is_empty() {
            for cat in self.categories {
                let (kind, dir_names) = if cat.mode == "contents" {
                    (MatchKind::Contents, Vec::new())
                } else {
                    (MatchKind::WhitelistDirs, cat.whitelist)
                };
                let confidence = match cat.risk {
                    0 | 1 => Confidence::Safe,
                    2 => Confidence::Medium,
                    _ => Confidence::High,
                };
                rules.push(CleanRule {
                    id: cat.key,
                    name: cat.name,
                    category: String::new(),
                    confidence,
                    description: cat.description,
                    matcher: RuleMatch {
                        kind,
                        roots: cat.roots,
                        dir_names,
                        files: Vec::new(),
                        max_depth: cat.max_depth.unwrap_or(3),
                        min_age_hours: cat.min_age_hours,
                        min_age_days: None,
                        min_size_mb: None,
                    },
                    keep_names: Vec::new(),
                    associated_apps: Vec::new(),
                    default_selected: None,
                    disposal: Disposal::Delete,
                    why: String::new(),
                    impact: String::new(),
                    updated_at: String::new(),
                    enabled_flag: true,
                    source,
                });
            }
        }
        for r in &mut rules {
            r.source = source;
            r.enabled_flag = true;
        }
        (self.skip_names, protected, rules)
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct UserFile {
    #[serde(default = "default_schema")]
    schema: u32,
    #[serde(default)]
    disabled: Vec<String>,
    #[serde(default)]
    rules: Vec<serde_json::Value>,
}

#[derive(Debug, Default, Deserialize)]
struct CacheFile {
    #[serde(default = "default_schema")]
    schema: u32,
    #[serde(default)]
    version: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    skip_names: Vec<String>,
    #[serde(default)]
    protected_paths: Vec<String>,
    #[serde(default)]
    rules: Vec<CleanRule>,
}

fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

pub fn app_clean_dir() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))?;
    Some(PathBuf::from(base).join("omall").join("clean"))
}

fn cache_path() -> Option<PathBuf> {
    app_clean_dir().map(|d| d.join("rules.cache.json"))
}

fn user_path() -> Option<PathBuf> {
    app_clean_dir().map(|d| d.join("rules.user.json"))
}

struct RulesState {
    builtin: Arc<RuleSet>,
    stamps: (Option<(SystemTime, u64)>, Option<(SystemTime, u64)>),
    current: Arc<RuleSet>,
}

static STATE: OnceLock<Mutex<RulesState>> = OnceLock::new();

fn parse_builtin() -> Arc<RuleSet> {
    let raw = include_str!("../../plugins/clean/rules.json");
    match serde_json::from_str::<RulesFile>(raw) {
        Ok(file) => {
            let version = file.version.clone();
            let updated_at = file.updated_at.clone();
            let (skip_names, protected_paths, rules) = file.into_parts(RuleSource::Builtin);
            Arc::new(RuleSet {
                version,
                updated_at,
                skip_names,
                protected_paths,
                rules,
                warnings: Vec::new(),
            })
        }
        Err(e) => {
            eprintln!("[clean] 内置 rules.json 解析失败：{e}");
            Arc::new(RuleSet {
                version: "0".into(),
                updated_at: String::new(),
                skip_names: Vec::new(),
                protected_paths: Vec::new(),
                rules: Vec::new(),
                warnings: vec![format!("内置规则解析失败：{e}")],
            })
        }
    }
}

fn load_layers(builtin: &RuleSet, cache_path: Option<&Path>, user_path: Option<&Path>) -> RuleSet {
    let mut base = builtin.clone();
    let mut warnings: Vec<String> = Vec::new();

    if let Some(path) = cache_path
        && let Ok(raw) = fs::read_to_string(path)
    {
        match serde_json::from_str::<CacheFile>(&raw) {
            Ok(cache) if cache.schema == 2 && !cache.rules.is_empty() => {
                let mut rules = cache.rules;
                for r in &mut rules {
                    r.source = RuleSource::Online;
                    r.enabled_flag = true;
                }
                base.version = cache.version;
                base.updated_at = cache.updated_at;
                if !cache.skip_names.is_empty() {
                    base.skip_names = cache.skip_names;
                }
                if !cache.protected_paths.is_empty() {
                    base.protected_paths = cache.protected_paths;
                }
                base.rules = rules;
            }
            Ok(_) => warnings.push("在线规则缓存 schema 不匹配，已忽略".into()),
            Err(e) => warnings.push(format!("在线规则缓存解析失败，已忽略：{e}")),
        }
    }

    let mut disabled: HashSet<String> = HashSet::new();
    let mut user_rules: Vec<CleanRule> = Vec::new();
    if let Some(path) = user_path
        && let Ok(raw) = fs::read_to_string(path)
    {
        match serde_json::from_str::<UserFile>(&raw) {
            Ok(user) if user.schema == 2 => {
                disabled = user.disabled.into_iter().collect();
                for value in user.rules {
                    match serde_json::from_value::<CleanRule>(value) {
                        Ok(mut r) if valid_rule_id(&r.id) => {
                            r.source = RuleSource::User;
                            r.enabled_flag = true;
                            user_rules.push(r);
                        }
                        Ok(r) => warnings.push(format!("用户规则 id 不合法，已忽略：{}", r.id)),
                        Err(e) => warnings.push(format!("用户规则解析失败，已忽略：{e}")),
                    }
                }
            }
            Ok(_) => warnings.push("用户规则覆盖层 schema 不匹配，已忽略".into()),
            Err(e) => warnings.push(format!("用户规则覆盖层解析失败，已忽略：{e}")),
        }
    }

    for r in &mut base.rules {
        r.enabled_flag = !disabled.contains(&r.id);
    }
    for mut r in user_rules {
        if let Some(existing) = base.rules.iter_mut().find(|x| x.id == r.id) {
            r.enabled_flag = !disabled.contains(&r.id);
            *existing = r;
        } else {
            r.enabled_flag = !disabled.contains(&r.id);
            base.rules.push(r);
        }
    }
    base.warnings = warnings;
    base
}

fn valid_rule_id(id: &str) -> bool {
    id.len() >= 3
        && id.len() <= 40
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn state() -> &'static Mutex<RulesState> {
    STATE.get_or_init(|| {
        let builtin = parse_builtin();
        let cache = cache_path();
        let user = user_path();
        let stamps = (
            cache.as_deref().and_then(file_stamp),
            user.as_deref().and_then(file_stamp),
        );
        let current = Arc::new(load_layers(&builtin, cache.as_deref(), user.as_deref()));
        Mutex::new(RulesState {
            builtin,
            stamps,
            current,
        })
    })
}

fn refresh_locked(state: &mut RulesState, force: bool) -> Arc<RuleSet> {
    let cache = cache_path();
    let user = user_path();
    let stamps = (
        cache.as_deref().and_then(file_stamp),
        user.as_deref().and_then(file_stamp),
    );
    if !force && stamps == state.stamps {
        return state.current.clone();
    }
    state.stamps = stamps;
    state.current = Arc::new(load_layers(
        &state.builtin,
        cache.as_deref(),
        user.as_deref(),
    ));
    state.current.clone()
}

/// 读取当前生效规则（按文件 mtime / size 自动热重载）。
pub fn load() -> Arc<RuleSet> {
    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    let next = refresh_locked(&mut guard, false);
    next
}

/// 强制重新解析规则文件。
pub fn reload() -> Arc<RuleSet> {
    let mut guard = state().lock().unwrap_or_else(|e| e.into_inner());
    let next = refresh_locked(&mut guard, true);
    next
}

/// 启用 / 停用一条规则：写入 `rules.user.json` 的 `disabled` 列表并立即热重载。
pub fn set_enabled(id: &str, enabled: bool) -> Result<Arc<RuleSet>, String> {
    let dir = app_clean_dir().ok_or_else(|| "无法定位 %APPDATA% 目录".to_string())?;
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建规则目录：{e}"))?;
    let path = dir.join("rules.user.json");
    let mut user: UserFile = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    user.schema = 2;
    if enabled {
        user.disabled.retain(|x| x != id);
    } else if !user.disabled.iter().any(|x| x == id) {
        user.disabled.push(id.to_string());
    }
    let text = serde_json::to_string_pretty(&user).map_err(|e| format!("序列化用户规则失败：{e}"))?;
    let tmp = dir.join("rules.user.json.tmp");
    fs::write(&tmp, text).map_err(|e| format!("写入用户规则失败：{e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("保存用户规则失败：{e}"))?;
    Ok(reload())
}

#[cfg(test)]
pub fn load_for_test() -> RuleSet {
    let builtin = parse_builtin();
    load_layers(&builtin, None, None)
}

#[cfg(test)]
pub fn load_layers_for_test(builtin_raw: &str, cache_raw: Option<&str>, user_raw: Option<&str>) -> RuleSet {
    let file: RulesFile = serde_json::from_str(builtin_raw).expect("valid rules");
    let version = file.version.clone();
    let updated_at = file.updated_at.clone();
    let (skip_names, protected_paths, rules) = file.into_parts(RuleSource::Builtin);
    let builtin = RuleSet {
        version,
        updated_at,
        skip_names,
        protected_paths,
        rules,
        warnings: Vec::new(),
    };
    let tmp = std::env::temp_dir().join(format!("omall_clean_rules_test_{}", std::process::id()));
    let _ = fs::create_dir_all(&tmp);
    let cache_path = cache_raw.map(|raw| {
        let p = tmp.join("rules.cache.json");
        fs::write(&p, raw).expect("write cache");
        p
    });
    let user_path = user_raw.map(|raw| {
        let p = tmp.join("rules.user.json");
        fs::write(&p, raw).expect("write user");
        p
    });
    let set = load_layers(&builtin, cache_path.as_deref(), user_path.as_deref());
    let _ = fs::remove_dir_all(&tmp);
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_merge_cache_and_user_overrides() {
        let builtin = fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/plugins/clean/rules.json"
        ))
        .expect("rules.json");
        let cache = r#"{"schema":2,"version":"2027.01.07","updated_at":"2027-01-07","skip_names":[],"protected_paths":[],"rules":[{"id":"cacheonly","name":"cache","confidence":"low","match":{"type":"contents","roots":["%TEMP%"]}}]}"#;
        let user = r#"{"schema":2,"disabled":["cacheonly"],"rules":[{"id":"myrule","name":"my","confidence":"medium","match":{"type":"contents","roots":["%TEMP%"]}}]}"#;
        let set = load_layers_for_test(&builtin, Some(cache), Some(user));
        assert_eq!(set.version, "2027.01.07");
        let mine = set.rules.iter().find(|r| r.id == "myrule").expect("user rule");
        assert_eq!(mine.source, RuleSource::User);
        assert!(mine.enabled());
        let cached = set.rules.iter().find(|r| r.id == "cacheonly").expect("cache rule");
        assert_eq!(cached.source, RuleSource::Online);
        assert!(!cached.enabled());

        let fallback = load_layers_for_test(&builtin, None, Some("{bad json"));
        assert!(fallback.rules.iter().any(|r| r.id == "temp"));
        assert!(!fallback.warnings.is_empty());
    }
}
