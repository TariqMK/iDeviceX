// Finds the portable data folder next to the app and loads or saves settings.json in it.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const DATA_FOLDER: &str = "iDeviceX-data";

/// The data folder: next to the executable (beside the .app on macOS).
/// When run from source it is the project root, which is git-ignored.
pub fn data_dir() -> PathBuf {
    if cfg!(debug_assertions) {
        return Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap_or(Path::new("."))
            .join(DATA_FOLDER);
    }
    // An AppImage runs from a temporary mount; $APPIMAGE is the real file the user started.
    let exe = std::env::var_os("APPIMAGE")
        .filter(|_| cfg!(target_os = "linux"))
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let mut dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    // Inside "X.app/Contents/MacOS": go up to the folder that holds X.app.
    if let Some(app) = dir
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
    {
        dir = app.parent().map(Path::to_path_buf).unwrap_or(dir);
    }
    dir.join(DATA_FOLDER)
}

/// Creates the folder and proves it can be written to.
pub fn check_writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join(".write-test");
    std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(&probe, b"ok"))
        .and_then(|_| std::fs::remove_file(&probe))
        .map_err(|e| {
            format!(
                "iDeviceX cannot write to its data folder at {}. Move iDeviceX to a folder you can write to, such as Documents, then open it again. ({e})",
                dir.display()
            )
        })
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Where new backups are saved. Empty means "Backups" inside the data folder.
    pub backup_folder: String,
    /// Backup folders chosen for single devices, by UDID. These win over `backup_folder`.
    pub device_folders: BTreeMap<String, String>,
    /// Folders that were used for backups before and may still hold some. They stay in the list.
    pub past_folders: Vec<String>,
    /// Which older versions to keep. Off unless the user turns it on.
    pub keep_rules: KeepRules,
}

/// Keep every version for `days`, then one a week for `weeks`, then one a month for `months`,
/// then (if `yearly`) one a year. The latest backup is always kept.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct KeepRules {
    pub enabled: bool,
    pub days: u32,
    pub weeks: u32,
    pub months: u32,
    pub yearly: bool,
}

impl Default for KeepRules {
    fn default() -> Self {
        KeepRules { enabled: false, days: 14, weeks: 12, months: 24, yearly: true }
    }
}

impl Settings {
    pub fn backup_root(&self, data: &Path) -> PathBuf {
        if self.backup_folder.trim().is_empty() {
            data.join("Backups")
        } else {
            PathBuf::from(&self.backup_folder)
        }
    }

    /// Where backups of one device go.
    pub fn root_for(&self, data: &Path, udid: &str) -> PathBuf {
        match self.device_folders.get(&udid.to_uppercase()) {
            Some(f) if !f.trim().is_empty() => PathBuf::from(f),
            _ => self.backup_root(data),
        }
    }

    /// Every folder that may hold iDeviceX backups: the main one, each device's, and earlier ones.
    pub fn all_roots(&self, data: &Path) -> Vec<PathBuf> {
        let mut out = vec![self.backup_root(data)];
        let more = self.device_folders.values().chain(self.past_folders.iter());
        for f in more.filter(|f| !f.trim().is_empty()).map(PathBuf::from) {
            if !out.contains(&f) {
                out.push(f);
            }
        }
        out
    }

    /// Remembers a folder that is no longer used for new backups, so its backups stay listed.
    pub fn remember(&mut self, old: PathBuf) {
        let s = old.to_string_lossy().to_string();
        if !self.past_folders.contains(&s) {
            self.past_folders.push(s);
        }
    }
}

/// Result of loading settings: the settings, plus a message if the file was broken.
pub struct Loaded {
    pub settings: Settings,
    pub warning: Option<String>,
}

/// Loads settings.json. A broken file is kept beside the original and defaults are used.
pub fn load_settings(data: &Path) -> Loaded {
    let path = data.join("settings.json");
    let Ok(bytes) = std::fs::read(&path) else {
        return Loaded {
            settings: Settings::default(),
            warning: None,
        };
    };
    // Skip a UTF-8 BOM so a file edited by hand still loads.
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}');
    match serde_json::from_str::<Settings>(text) {
        Ok(settings) => Loaded {
            settings,
            warning: None,
        },
        Err(e) => {
            let stamp = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
            let copy = data.join(format!("settings.broken-{stamp}.json"));
            let kept = std::fs::copy(&path, &copy).is_ok();
            let warning = if kept {
                format!(
                    "Your settings file could not be read ({e}). iDeviceX started with default settings. A copy of the old file is at {}.",
                    copy.display()
                )
            } else {
                format!(
                    "Your settings file could not be read ({e}). iDeviceX started with default settings."
                )
            };
            Loaded {
                settings: Settings::default(),
                warning: Some(warning),
            }
        }
    }
}

/// Saves settings.json through a temporary file, so a crash never leaves half a file.
pub fn save_settings(data: &Path, settings: &Settings) -> Result<(), String> {
    let path = data.join("settings.json");
    let tmp = data.join("settings.json.tmp");
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, json)
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("Could not save settings: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_settings_are_kept_and_defaults_used() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("settings.json"), "{ not json").unwrap();
        let loaded = load_settings(dir.path());
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.warning.is_some());
        let kept: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("settings.broken-")
            })
            .collect();
        assert_eq!(kept.len(), 1);
        // The original is left in place, untouched.
        assert_eq!(
            std::fs::read_to_string(dir.path().join("settings.json")).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn settings_round_trip_and_bom() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings {
            backup_folder: "/tmp/x".into(),
            ..Default::default()
        };
        save_settings(dir.path(), &s).unwrap();
        assert_eq!(load_settings(dir.path()).settings, s);
        std::fs::write(
            dir.path().join("settings.json"),
            "\u{feff}{\"backup_folder\":\"/b\"}",
        )
        .unwrap();
        assert_eq!(load_settings(dir.path()).settings.backup_folder, "/b");
    }

    #[test]
    fn device_folders_and_past_folders() {
        let data = Path::new("/data");
        let mut s = Settings::default();
        s.device_folders.insert("ABC".into(), "/ext/abc".into());
        assert_eq!(s.root_for(data, "abc"), PathBuf::from("/ext/abc"));
        assert_eq!(s.root_for(data, "other"), data.join("Backups"));
        s.remember(PathBuf::from("/old"));
        s.remember(PathBuf::from("/old"));
        s.remember(data.join("Backups"));
        assert_eq!(
            s.all_roots(data),
            [
                data.join("Backups"),
                PathBuf::from("/ext/abc"),
                PathBuf::from("/old")
            ]
        );
    }
}
