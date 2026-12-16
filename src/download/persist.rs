use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct PersistedTask {
    pub(super) id: u64,
    pub(super) kind: TaskKind,
    pub(super) source: String,
    pub(super) name: String,
    pub(super) save_dir: String,
    #[serde(default)]
    pub(super) output_path: String,
    pub(super) status: TaskStatus,
    #[serde(default)]
    pub(super) error: Option<String>,
    pub(super) created_at: u64,
    #[serde(default)]
    pub(super) total: u64,
    #[serde(default)]
    pub(super) done: u64,
    #[serde(default)]
    pub(super) files: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct PersistFile {
    #[serde(default)]
    pub(super) speed_limit: Option<u64>,
    #[serde(default)]
    pub(super) next_id: u64,
    #[serde(default)]
    pub(super) tasks: Vec<PersistedTask>,
}

pub(super) fn persist_paths() -> (Option<PathBuf>, PathBuf) {
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("downloads.json")));
    (sibling, Prefs::dir().join("downloads.json"))
}

pub(super) fn read_persist(sibling: &Option<PathBuf>, fallback: &Path) -> PersistFile {
    if let Some(p) = sibling
        && let Ok(text) = fs::read_to_string(p)
        && let Ok(f) = serde_json::from_str::<PersistFile>(&text)
    {
        return f;
    }
    if let Ok(text) = fs::read_to_string(fallback)
        && let Ok(f) = serde_json::from_str::<PersistFile>(&text)
    {
        return f;
    }
    PersistFile::default()
}

