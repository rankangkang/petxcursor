use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const CONFIG_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_PACK_ID: &str = "builtin-black-cat";

/// Cursor interaction mode: safe companion mode by default, or opt-in replace mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorMode {
    #[default]
    Companion,
    Replace,
}

/// UI localization preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    Auto,
    ZhCn,
    EnUs,
}

/// Persistent user configuration stored in TOML (`config.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    pub active_pack_id: String,
    pub cursor_mode: CursorMode,
    pub scale: f32,
    pub offset: [f32; 2],
    pub follow_distance: f32,
    pub follow_speed: f32,
    pub shadow_enabled: bool,
    pub effects_enabled: bool,
    pub low_power_idle: bool,
    pub sound_enabled: bool,
    pub sound_volume: f32,
    pub autostart: bool,
    pub pause_hotkey: String,
    pub pause_in_fullscreen: bool,
    pub blacklist_apps: Vec<String>,
    pub language: Language,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            active_pack_id: DEFAULT_PACK_ID.to_string(),
            cursor_mode: CursorMode::Companion,
            scale: 1.0,
            offset: [0.0, 0.0],
            follow_distance: 1.0,
            follow_speed: 1.0,
            shadow_enabled: true,
            effects_enabled: true,
            low_power_idle: true,
            sound_enabled: true,
            sound_volume: 0.7,
            autostart: false,
            pause_hotkey: "Ctrl+Alt+Shift+P".to_string(),
            pause_in_fullscreen: true,
            blacklist_apps: Vec::new(),
            language: Language::Auto,
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config file {path}: {source}")]
    ReadIo {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to write config file {path}: {source}")]
    WriteIo {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse TOML config: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("failed to serialize TOML config: {0}")]
    Serialize(#[from] toml::ser::Error),
}

impl AppConfig {
    /// Clamps numerical settings and normalizes schema version/defaults after deserialization.
    pub fn sanitize(&mut self) {
        if self.schema_version == 0 || self.schema_version > CONFIG_SCHEMA_VERSION {
            self.schema_version = CONFIG_SCHEMA_VERSION;
        }
        if self.active_pack_id.trim().is_empty() {
            self.active_pack_id = DEFAULT_PACK_ID.to_string();
        }
        self.scale = sanitize_finite(self.scale, 1.0, 0.4, 3.0);
        self.offset[0] = sanitize_finite(self.offset[0], 0.0, -256.0, 256.0);
        self.offset[1] = sanitize_finite(self.offset[1], 0.0, -256.0, 256.0);
        self.follow_distance = sanitize_finite(self.follow_distance, 1.0, 0.3, 3.0);
        self.follow_speed = sanitize_finite(self.follow_speed, 1.0, 0.25, 3.0);
        self.sound_volume = sanitize_finite(self.sound_volume, 0.7, 0.0, 1.0);
        if self.pause_hotkey.trim().is_empty() {
            self.pause_hotkey = "Ctrl+Alt+Shift+P".to_string();
        }
    }

    /// Loads `AppConfig` from `path`. Returns defaults if the file does not yet exist.
    pub fn load_from_path(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path).map_err(|source| ConfigError::ReadIo {
            path: path.to_path_buf(),
            source,
        })?;
        let mut cfg: Self = toml::from_str(&text)?;
        cfg.sanitize();
        Ok(cfg)
    }

    /// Atomically persists `AppConfig` via write-to-temp-file + sync + rename in the same directory.
    pub fn save_atomic(&self, path: &Path) -> Result<(), ConfigError> {
        let mut sanitized = self.clone();
        sanitized.sanitize();
        let body = toml::to_string_pretty(&sanitized)?;

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|source| ConfigError::WriteIo {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
        }

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.toml");
        let tmp_name = format!(".{file_name}.tmp.{}", std::process::id());
        let tmp_path = path.with_file_name(tmp_name);

        {
            let mut file = fs::File::create(&tmp_path).map_err(|source| ConfigError::WriteIo {
                path: tmp_path.clone(),
                source,
            })?;
            file.write_all(body.as_bytes())
                .map_err(|source| ConfigError::WriteIo {
                    path: tmp_path.clone(),
                    source,
                })?;
            file.sync_all().map_err(|source| ConfigError::WriteIo {
                path: tmp_path.clone(),
                source,
            })?;
        }

        fs::rename(&tmp_path, path).map_err(|source| {
            let _ = fs::remove_file(&tmp_path);
            ConfigError::WriteIo {
                path: path.to_path_buf(),
                source,
            }
        })?;

        Ok(())
    }

    /// Returns the standard OS-specific config file path (`config.toml`).
    pub fn default_config_path() -> Option<PathBuf> {
        ProjectDirs::from("io", "petcursor", "PetCursor")
            .map(|dirs| dirs.config_dir().join("config.toml"))
    }

    /// Returns the standard OS-specific user packs directory (`packs/`).
    pub fn default_packs_dir() -> Option<PathBuf> {
        ProjectDirs::from("io", "petcursor", "PetCursor")
            .map(|dirs| dirs.data_local_dir().join("packs"))
    }
}

#[inline]
fn sanitize_finite(val: f32, default: f32, min: f32, max: f32) -> f32 {
    if val.is_finite() {
        val.clamp(min, max)
    } else {
        default
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn missing_config_returns_defaults() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        let cfg = AppConfig::load_from_path(&path).expect("load default");
        assert_eq!(cfg, AppConfig::default());
        assert_eq!(cfg.cursor_mode, CursorMode::Companion);
    }

    #[test]
    fn atomic_save_and_reload_round_trips_and_sanitizes() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("config.toml");

        let cfg = AppConfig {
            active_pack_id: "builtin-orange-cat".to_string(),
            cursor_mode: CursorMode::Replace,
            scale: 99.0,        // out of range -> should clamp to 3.0
            sound_volume: -1.5, // should clamp to 0.0
            blacklist_apps: vec!["Blender".to_string(), "Valorant".to_string()],
            ..Default::default()
        };

        cfg.save_atomic(&path).expect("atomic save");
        let loaded = AppConfig::load_from_path(&path).expect("reload");

        assert_eq!(loaded.active_pack_id, "builtin-orange-cat");
        assert_eq!(loaded.cursor_mode, CursorMode::Replace);
        assert_eq!(loaded.scale, 3.0);
        assert_eq!(loaded.sound_volume, 0.0);
        assert_eq!(loaded.blacklist_apps, vec!["Blender", "Valorant"]);
    }

    #[test]
    fn legacy_toml_without_m3_fields_defaults_cleanly_and_sanitizes() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("legacy.toml");
        std::fs::write(
            &path,
            "schema_version = 1\nactive_pack_id = \"builtin-calico-cat\"\nscale = 1.5\n",
        )
        .expect("write");

        let loaded = AppConfig::load_from_path(&path).expect("load legacy");
        assert_eq!(loaded.active_pack_id, "builtin-calico-cat");
        assert_eq!(loaded.follow_distance, 1.0);
        assert!(loaded.effects_enabled);

        let mut cfg = AppConfig {
            follow_distance: 99.0,
            effects_enabled: false,
            ..Default::default()
        };
        cfg.sanitize();
        assert_eq!(cfg.follow_distance, 3.0);
        assert!(!cfg.effects_enabled);
    }
}
