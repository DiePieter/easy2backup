use crate::models::AppStateData;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

#[derive(Clone)]
pub struct StateStore {
    pub file_path: PathBuf,
    pub inner: Arc<RwLock<AppStateData>>,
}

impl StateStore {
    pub fn load_default() -> Self {
        let base_dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Easy2Backup");
        let _ = fs::create_dir_all(&base_dir);
        let file_path = base_dir.join("state.json");
        Self::load_from(file_path)
    }

    pub fn load_from(file_path: PathBuf) -> Self {
        let data = if file_path.exists() {
            match fs::read_to_string(&file_path) {
                Ok(raw) => serde_json::from_str::<AppStateData>(&raw).unwrap_or_default(),
                Err(_) => AppStateData::default(),
            }
        } else {
            AppStateData::default()
        };

        Self {
            file_path,
            inner: Arc::new(RwLock::new(data)),
        }
    }

    pub fn read(&self) -> AppStateData {
        self.inner.read().expect("state lock poisoned").clone()
    }

    pub fn app_lock_enabled(&self) -> bool {
        self.inner.read().expect("state lock poisoned").settings.app_lock_enabled
    }

    /// How long the PC may be unused before the app locks, or `None` without App Lock.
    pub fn auto_lock_after(&self) -> Option<Duration> {
        let state = self.inner.read().expect("state lock poisoned");
        let settings = &state.settings;
        settings
            .app_lock_enabled
            .then(|| Duration::from_secs(u64::from(settings.auto_lock_minutes.max(1)) * 60))
    }

    pub fn update<F, R>(&self, f: F) -> Result<R, String>
    where
        F: FnOnce(&mut AppStateData) -> R,
    {
        let mut guard = self.inner.write().map_err(|_| "State lock poisoned".to_string())?;
        let result = f(&mut guard);
        self.persist_locked(&guard)?;
        Ok(result)
    }

    fn persist_locked(&self, data: &AppStateData) -> Result<(), String> {
        if let Some(parent) = self.file_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(data)
            .map_err(|e| format!("Failed to serialize state: {e}"))?;
        let tmp_path = self.file_path.with_extension("json.tmp");
        fs::write(&tmp_path, json).map_err(|e| format!("Failed to write state: {e}"))?;
        fs::rename(&tmp_path, &self.file_path)
            .map_err(|e| format!("Failed to commit state file: {e}"))?;
        Ok(())
    }
}
