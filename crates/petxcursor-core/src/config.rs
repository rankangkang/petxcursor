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

/// User-selectable pointer appearance; `System` keeps the native cursor while custom styles
/// replace it with a rendered pointer that can morph back to semantic OS cursors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerStyle {
    #[default]
    System,
    SoftDot,
    LaserDot,
    YarnBall,
    Bone,
}

impl PointerStyle {
    pub const ALL: [PointerStyle; 5] = [
        Self::System,
        Self::SoftDot,
        Self::LaserDot,
        Self::YarnBall,
        Self::Bone,
    ];

    #[inline]
    pub const fn cursor_mode(self) -> CursorMode {
        match self {
            Self::System => CursorMode::Companion,
            Self::SoftDot | Self::LaserDot | Self::YarnBall | Self::Bone => CursorMode::Replace,
        }
    }

    #[inline]
    pub const fn is_custom(self) -> bool {
        !matches!(self, Self::System)
    }
}

/// How the companion yields visual space around the cursor and interactive surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcclusionMode {
    Off,
    Fade,
    Dodge,
    #[default]
    DodgeAndFade,
}

/// Visual treatment used when occlusion fading is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcclusionFadeStyle {
    #[default]
    Whole,
    Spotlight,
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

/// Concrete resolved UI language after evaluating `Language::Auto`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedLanguage {
    Zh,
    En,
}

impl ResolvedLanguage {
    #[inline]
    pub const fn is_zh(self) -> bool {
        matches!(self, Self::Zh)
    }

    #[inline]
    pub const fn t(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Zh => zh,
            Self::En => en,
        }
    }
}

impl Language {
    /// Resolves `self` using an optional OS-level locale hint (`system_is_zh`).
    /// Environment variables (`LC_ALL`, `LC_MESSAGES`, `LANG`) take precedence when set.
    pub fn resolve_with_system(self, system_is_zh: bool) -> ResolvedLanguage {
        match self {
            Self::ZhCn => ResolvedLanguage::Zh,
            Self::EnUs => ResolvedLanguage::En,
            Self::Auto => detect_env_language().unwrap_or(if system_is_zh {
                ResolvedLanguage::Zh
            } else {
                ResolvedLanguage::En
            }),
        }
    }
}

/// Checks POSIX locale environment variables (`LC_ALL`, `LC_MESSAGES`, `LANG`).
pub fn detect_env_language() -> Option<ResolvedLanguage> {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            let lower = val.trim().to_ascii_lowercase();
            if lower.starts_with("zh") {
                return Some(ResolvedLanguage::Zh);
            }
            if lower.starts_with("en") {
                return Some(ResolvedLanguage::En);
            }
        }
    }
    None
}

/// Persistent user configuration stored in TOML (`config.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    pub active_pack_id: String,
    /// Optional pet pack ID used for the app logo icon (Dock / window / Finder / tray badge).
    /// When `None`, the app logo follows `active_pack_id`.
    #[serde(default)]
    pub app_icon_pack_id: Option<String>,
    pub pointer_style: PointerStyle,
    #[serde(default = "default_pointer_scale")]
    pub pointer_scale: f32,
    #[serde(default = "default_true")]
    pub pointer_semantic_morph: bool,
    pub scale: f32,
    pub offset: [f32; 2],
    pub follow_distance: f32,
    pub follow_speed: f32,
    #[serde(default = "default_follow_responsiveness")]
    pub follow_responsiveness: f32,
    pub shadow_enabled: bool,
    pub effects_enabled: bool,
    pub low_power_idle: bool,
    pub sound_enabled: bool,
    pub sound_volume: f32,
    pub autostart: bool,
    pub pause_hotkey: String,
    #[serde(alias = "pause_in_fullscreen")]
    pub pause_on_fullscreen: bool,
    pub blacklist_apps: Vec<String>,
    pub language: Language,
    #[serde(default)]
    pub occlusion_mode: OcclusionMode,
    #[serde(default = "default_occlusion_opacity")]
    pub occlusion_opacity: f32,
    #[serde(default)]
    pub occlusion_fade_style: OcclusionFadeStyle,
    #[serde(default = "default_true")]
    pub occlusion_on_hover: bool,
    #[serde(default = "default_true")]
    pub occlusion_on_interactive_cursor: bool,
    #[serde(default)]
    pub occlusion_on_rest: bool,
    #[serde(default = "default_true")]
    pub text_auto_shrink: bool,
    #[serde(default = "default_text_shrink_scale")]
    pub text_shrink_scale: f32,
    /// When `true`, the resident process checks GitHub Releases shortly after launch
    /// and periodically thereafter. Manual checks remain available when disabled.
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
}

#[inline]
fn default_true() -> bool {
    true
}

#[inline]
fn default_pointer_scale() -> f32 {
    1.0
}

#[inline]
fn default_occlusion_opacity() -> f32 {
    0.30
}

#[inline]
fn default_text_shrink_scale() -> f32 {
    0.62
}

#[inline]
fn default_follow_responsiveness() -> f32 {
    0.85
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            active_pack_id: DEFAULT_PACK_ID.to_string(),
            app_icon_pack_id: None,
            pointer_style: PointerStyle::System,
            pointer_scale: default_pointer_scale(),
            pointer_semantic_morph: true,
            scale: 1.0,
            offset: [0.0, 0.0],
            follow_distance: 1.0,
            follow_speed: 1.0,
            follow_responsiveness: default_follow_responsiveness(),
            shadow_enabled: true,
            effects_enabled: true,
            low_power_idle: true,
            sound_enabled: true,
            sound_volume: 0.7,
            autostart: false,
            pause_hotkey: "Ctrl+Alt+Shift+P".to_string(),
            pause_on_fullscreen: true,
            blacklist_apps: Vec::new(),
            language: Language::Auto,
            occlusion_mode: OcclusionMode::DodgeAndFade,
            occlusion_opacity: 0.30,
            occlusion_fade_style: OcclusionFadeStyle::Whole,
            occlusion_on_hover: true,
            occlusion_on_interactive_cursor: true,
            occlusion_on_rest: false,
            text_auto_shrink: true,
            text_shrink_scale: 0.62,
            auto_check_updates: true,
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
    #[inline]
    pub const fn cursor_mode(&self) -> CursorMode {
        self.pointer_style.cursor_mode()
    }

    /// Returns the effective pet pack ID to render as the app logo icon.
    /// Falls back to `active_pack_id` when `app_icon_pack_id` is unset or empty.
    #[inline]
    pub fn effective_app_icon_pack_id(&self) -> &str {
        self.app_icon_pack_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(self.active_pack_id.as_str())
    }

    /// Clamps numerical settings and normalizes schema version/defaults after deserialization.
    pub fn sanitize(&mut self) {
        if self.schema_version == 0 || self.schema_version > CONFIG_SCHEMA_VERSION {
            self.schema_version = CONFIG_SCHEMA_VERSION;
        }
        if self.active_pack_id.trim().is_empty() {
            self.active_pack_id = DEFAULT_PACK_ID.to_string();
        }
        self.app_icon_pack_id = self
            .app_icon_pack_id
            .take()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.pointer_scale = sanitize_finite(self.pointer_scale, 1.0, 0.70, 1.60);
        self.scale = sanitize_finite(self.scale, 1.0, 0.4, 3.0);
        self.offset[0] = sanitize_finite(self.offset[0], 0.0, -256.0, 256.0);
        self.offset[1] = sanitize_finite(self.offset[1], 0.0, -256.0, 256.0);
        self.follow_distance = sanitize_finite(self.follow_distance, 1.0, 0.3, 3.0);
        self.follow_speed = sanitize_finite(self.follow_speed, 1.0, 0.25, 3.0);
        self.follow_responsiveness = sanitize_finite(
            self.follow_responsiveness,
            default_follow_responsiveness(),
            0.0,
            1.0,
        );
        self.sound_volume = sanitize_finite(self.sound_volume, 0.7, 0.0, 1.0);
        self.occlusion_opacity = sanitize_finite(self.occlusion_opacity, 0.30, 0.10, 0.85);
        self.text_shrink_scale = sanitize_finite(self.text_shrink_scale, 0.62, 0.40, 0.95);
        if self.pause_hotkey.trim().is_empty() {
            self.pause_hotkey = "Ctrl+Alt+Shift+P".to_string();
        }
        // Trim whitespace, drop empty entries, and deduplicate blacklist entries case-insensitively.
        let mut seen = std::collections::HashSet::new();
        let mut cleaned = Vec::with_capacity(self.blacklist_apps.len());
        for raw in self.blacklist_apps.drain(..) {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let key = trimmed.to_ascii_lowercase();
            if seen.insert(key) {
                cleaned.push(trimmed.to_string());
            }
        }
        self.blacklist_apps = cleaned;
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
        ProjectDirs::from("io", "petxcursor", "petxcursor")
            .map(|dirs| dirs.config_dir().join("config.toml"))
    }

    /// Returns the standard OS-specific user packs directory (`packs/`).
    pub fn default_packs_dir() -> Option<PathBuf> {
        ProjectDirs::from("io", "petxcursor", "petxcursor")
            .map(|dirs| dirs.data_local_dir().join("packs"))
    }

    /// Returns the directory used to store downloaded GitHub Release archives.
    pub fn default_updates_dir() -> Option<PathBuf> {
        ProjectDirs::from("io", "petxcursor", "petxcursor")
            .map(|dirs| dirs.data_local_dir().join("updates"))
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
        assert_eq!(cfg.pointer_style, PointerStyle::System);
        assert_eq!(cfg.cursor_mode(), CursorMode::Companion);
        assert_eq!(cfg.pointer_scale, 1.0);
        assert!(cfg.pointer_semantic_morph);
    }

    #[test]
    fn atomic_save_and_reload_round_trips_and_sanitizes() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("config.toml");

        let cfg = AppConfig {
            active_pack_id: "builtin-orange-cat".to_string(),
            pointer_style: PointerStyle::YarnBall,
            pointer_scale: 9.0, // out of range -> should clamp to 1.60
            scale: 99.0,        // out of range -> should clamp to 3.0
            sound_volume: -1.5, // should clamp to 0.0
            blacklist_apps: vec!["Blender".to_string(), "Valorant".to_string()],
            ..Default::default()
        };

        cfg.save_atomic(&path).expect("atomic save");
        let loaded = AppConfig::load_from_path(&path).expect("reload");

        assert_eq!(loaded.active_pack_id, "builtin-orange-cat");
        assert_eq!(loaded.pointer_style, PointerStyle::YarnBall);
        assert_eq!(loaded.cursor_mode(), CursorMode::Replace);
        assert_eq!(loaded.pointer_scale, 1.60);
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
        assert_eq!(loaded.follow_responsiveness, 0.85);
        assert!(loaded.effects_enabled);
        assert_eq!(loaded.occlusion_mode, OcclusionMode::DodgeAndFade);
        assert_eq!(loaded.occlusion_opacity, 0.30);
        assert_eq!(loaded.occlusion_fade_style, OcclusionFadeStyle::Whole);
        assert!(loaded.occlusion_on_hover);
        assert!(loaded.occlusion_on_interactive_cursor);
        assert!(!loaded.occlusion_on_rest);
        assert!(loaded.text_auto_shrink);
        assert_eq!(loaded.text_shrink_scale, 0.62);
        assert_eq!(loaded.pointer_style, PointerStyle::System);
        assert_eq!(loaded.pointer_scale, 1.0);
        assert!(loaded.pointer_semantic_morph);
        assert!(loaded.auto_check_updates);

        let mut cfg = AppConfig {
            follow_distance: 99.0,
            effects_enabled: false,
            blacklist_apps: vec![
                "  TextEdit ".to_string(),
                "".to_string(),
                "textedit".to_string(),
                "Blender".to_string(),
            ],
            ..Default::default()
        };
        cfg.sanitize();
        assert_eq!(cfg.follow_distance, 3.0);
        assert!(!cfg.effects_enabled);
        assert_eq!(cfg.blacklist_apps, vec!["TextEdit", "Blender"]);

        // Legacy `pause_in_fullscreen` key deserializes cleanly into `pause_on_fullscreen`.
        let legacy_path = dir.path().join("legacy_fullscreen.toml");
        std::fs::write(&legacy_path, "pause_in_fullscreen = false\n").expect("write");
        let loaded_legacy = AppConfig::load_from_path(&legacy_path).expect("load");
        assert!(!loaded_legacy.pause_on_fullscreen);
    }

    #[test]
    fn occlusion_and_text_fields_clamp_and_default_non_finite_values() {
        let mut low = AppConfig {
            occlusion_opacity: 0.01,
            text_shrink_scale: 0.1,
            ..Default::default()
        };
        low.sanitize();
        assert_eq!(low.occlusion_opacity, 0.10);
        assert_eq!(low.text_shrink_scale, 0.40);

        let mut high = AppConfig {
            occlusion_opacity: 4.0,
            text_shrink_scale: 9.0,
            ..Default::default()
        };
        high.sanitize();
        assert_eq!(high.occlusion_opacity, 0.85);
        assert_eq!(high.text_shrink_scale, 0.95);

        let mut non_finite = AppConfig {
            occlusion_opacity: f32::NAN,
            text_shrink_scale: f32::INFINITY,
            ..Default::default()
        };
        non_finite.sanitize();
        assert_eq!(non_finite.occlusion_opacity, 0.30);
        assert_eq!(non_finite.text_shrink_scale, 0.62);
    }

    #[test]
    fn pointer_scale_clamps_out_of_range_and_non_finite_values() {
        let mut low = AppConfig {
            pointer_scale: 0.1,
            ..Default::default()
        };
        low.sanitize();
        assert_eq!(low.pointer_scale, 0.70);

        let mut high = AppConfig {
            pointer_scale: 4.0,
            ..Default::default()
        };
        high.sanitize();
        assert_eq!(high.pointer_scale, 1.60);

        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut cfg = AppConfig {
                pointer_scale: bad,
                ..Default::default()
            };
            cfg.sanitize();
            assert_eq!(cfg.pointer_scale, 1.0);
        }
    }

    #[test]
    fn pointer_style_maps_to_runtime_cursor_mode() {
        assert_eq!(PointerStyle::ALL.len(), 5);
        assert_eq!(PointerStyle::System.cursor_mode(), CursorMode::Companion);
        assert!(!PointerStyle::System.is_custom());
        for style in [
            PointerStyle::SoftDot,
            PointerStyle::LaserDot,
            PointerStyle::YarnBall,
            PointerStyle::Bone,
        ] {
            assert_eq!(style.cursor_mode(), CursorMode::Replace);
            assert!(style.is_custom());
        }
    }

    #[test]
    fn follow_responsiveness_clamps_and_defaults_non_finite_values() {
        let mut low = AppConfig {
            follow_responsiveness: -0.5,
            ..Default::default()
        };
        low.sanitize();
        assert_eq!(low.follow_responsiveness, 0.0);

        let mut high = AppConfig {
            follow_responsiveness: 2.5,
            ..Default::default()
        };
        high.sanitize();
        assert_eq!(high.follow_responsiveness, 1.0);

        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut cfg = AppConfig {
                follow_responsiveness: invalid,
                ..Default::default()
            };
            cfg.sanitize();
            assert_eq!(cfg.follow_responsiveness, 0.85);
        }
    }

    #[test]
    fn app_icon_pack_id_follows_active_when_unset_and_sanitizes_blank() {
        let mut cfg = AppConfig {
            active_pack_id: "builtin-orange-cat".to_string(),
            app_icon_pack_id: None,
            ..Default::default()
        };
        assert_eq!(cfg.effective_app_icon_pack_id(), "builtin-orange-cat");

        cfg.app_icon_pack_id = Some("   ".to_string());
        cfg.sanitize();
        assert_eq!(cfg.app_icon_pack_id, None);
        assert_eq!(cfg.effective_app_icon_pack_id(), "builtin-orange-cat");

        cfg.app_icon_pack_id = Some("  builtin-shiba-yellow  ".to_string());
        cfg.sanitize();
        assert_eq!(
            cfg.app_icon_pack_id.as_deref(),
            Some("builtin-shiba-yellow")
        );
        assert_eq!(cfg.effective_app_icon_pack_id(), "builtin-shiba-yellow");

        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("icon_cfg.toml");
        cfg.save_atomic(&path).expect("save");
        let loaded = AppConfig::load_from_path(&path).expect("reload");
        assert_eq!(
            loaded.app_icon_pack_id.as_deref(),
            Some("builtin-shiba-yellow")
        );
    }
}
