//! Local JSON settings persistence under `%LOCALAPPDATA%\RustyPhotos`.

use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use rp_core::AppSettings;

/// Resolve the local application data root (`%LOCALAPPDATA%\RustyPhotos` on Windows).
pub fn app_data_dir() -> PathBuf {
    if let Some(dirs) = ProjectDirs::from("com", "RustyPhotos", "RustyPhotos") {
        dirs.data_local_dir().to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(".rustyphotos")
    }
}

pub fn settings_path(base_dir: &Path) -> PathBuf {
    base_dir.join("settings.json")
}

/// Load persisted settings or return sensible defaults.
pub fn load_settings(base_dir: &Path) -> AppSettings {
    let path = settings_path(base_dir);
    let Ok(text) = fs::read_to_string(&path) else {
        return AppSettings::with_base_dir(base_dir.to_path_buf());
    };
    serde_json::from_str::<AppSettings>(&text)
        .unwrap_or_else(|_| AppSettings::with_base_dir(base_dir.to_path_buf()))
}

/// Persist settings atomically to `settings.json`.
pub fn save_settings(base_dir: &Path, settings: &AppSettings) -> std::io::Result<()> {
    fs::create_dir_all(base_dir)?;
    let path = settings_path(base_dir);
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(&tmp, json)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}
