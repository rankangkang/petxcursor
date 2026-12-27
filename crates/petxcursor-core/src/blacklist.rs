use serde::{Deserialize, Serialize};

/// Snapshot of the OS foreground application used for blacklist & fullscreen auto-pause checks.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ForegroundApp {
    /// macOS bundle identifier (e.g. `com.apple.TextEdit`).
    pub bundle_id: Option<String>,
    /// Human-readable application display name (e.g. `TextEdit`, `Blender`).
    pub app_name: Option<String>,
    /// Process executable file name (e.g. `TextEdit`, `blender.exe`, `VALORANT-Win64-Shipping.exe`).
    pub executable_name: Option<String>,
    /// `true` when the foreground window occupies the full monitor bounds (exclusive/native fullscreen).
    pub is_fullscreen: bool,
    /// Foreground process ID when available.
    pub pid: Option<u32>,
}

impl ForegroundApp {
    /// Returns the best user-facing label describing this foreground application.
    pub fn display_label(&self) -> String {
        for s in [
            self.app_name.as_deref(),
            self.executable_name.as_deref(),
            self.bundle_id.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        "Unknown App".to_string()
    }

    /// Returns `true` when the foreground window belongs to petxcursor itself so the user
    /// can always preview changes in `--settings` without self-suppression.
    pub fn is_self_app(&self) -> bool {
        if let Some(bid) = self.bundle_id.as_deref() {
            if bid.eq_ignore_ascii_case("io.petxcursor.petxcursor") {
                return true;
            }
        }
        for name in [self.app_name.as_deref(), self.executable_name.as_deref()]
            .into_iter()
            .flatten()
        {
            let norm = normalize_identifier(name);
            if norm == "petxcursor" || norm == "petxcursor-app" {
                return true;
            }
        }
        false
    }
}

/// Reason why the pet overlay and cursor replacement were automatically paused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "app", rename_all = "snake_case")]
pub enum AutoPauseReason {
    BlacklistedApp(String),
    FullscreenApp(String),
}

impl AutoPauseReason {
    pub fn app_label(&self) -> &str {
        match self {
            Self::BlacklistedApp(app) | Self::FullscreenApp(app) => app,
        }
    }

    pub fn format_localized(&self, zh: bool) -> String {
        match (self, zh) {
            (Self::BlacklistedApp(app), true) => format!("黑名单应用：{app}"),
            (Self::BlacklistedApp(app), false) => format!("Blacklisted: {app}"),
            (Self::FullscreenApp(app), true) => format!("全屏应用：{app}"),
            (Self::FullscreenApp(app), false) => format!("Fullscreen: {app}"),
        }
    }
}

/// Common creative/design/3D/video applications for one-click blacklist setup.
pub const COMMON_CREATIVE_APPS: &[&str] = &[
    "Blender",
    "Adobe Photoshop",
    "Adobe Illustrator",
    "Adobe After Effects",
    "Adobe Premiere Pro",
    "DaVinci Resolve",
    "Final Cut Pro",
    "Logic Pro",
    "Figma",
    "Cinema 4D",
    "Maya",
    "Unity",
    "Unreal Editor",
    "OBS Studio",
];

/// Common games and game launchers for one-click blacklist setup.
pub const COMMON_GAME_APPS: &[&str] = &[
    "Steam",
    "Valorant",
    "League of Legends",
    "Counter-Strike 2",
    "Minecraft",
    "Genshin Impact",
    "Cyberpunk 2077",
    "Dota 2",
    "Apex Legends",
    "Overwatch",
];

/// Normalizes an identifier or blacklist entry by trimming, lowercasing, and stripping
/// common `.exe` / `.app` filename extensions.
pub fn normalize_identifier(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if let Some(stem) = trimmed.strip_suffix(".exe") {
        stem.to_string()
    } else if let Some(stem) = trimmed.strip_suffix(".app") {
        stem.to_string()
    } else {
        trimmed
    }
}

/// Returns `true` when `entry` matches `app` case-insensitively across bundle ID,
/// application display name, or executable filename.
pub fn blacklist_entry_matches(entry: &str, app: &ForegroundApp) -> bool {
    let pattern = normalize_identifier(entry);
    if pattern.is_empty() {
        return false;
    }

    if let Some(bid) = app.bundle_id.as_deref() {
        let bid_norm = normalize_identifier(bid);
        if bid_norm == pattern {
            return true;
        }
        if let Some(last_seg) = bid_norm.rsplit('.').next() {
            if !last_seg.is_empty() && last_seg == pattern {
                return true;
            }
        }
    }

    for field in [app.app_name.as_deref(), app.executable_name.as_deref()]
        .into_iter()
        .flatten()
    {
        if identifier_matches_pattern(field, &pattern) {
            return true;
        }
    }

    false
}

fn identifier_matches_pattern(raw_field: &str, pattern: &str) -> bool {
    let field = normalize_identifier(raw_field);
    if field.is_empty() {
        return false;
    }
    if field == pattern {
        return true;
    }

    // Multi-word or dotted pattern (e.g. "adobe photoshop" vs "adobe photoshop 2025"):
    // match on word/separator boundaries.
    if pattern.contains(' ') || pattern.contains('.') || pattern.contains('-') {
        return contains_on_boundaries(&field, pattern);
    }

    // Single-token pattern (e.g. "valorant" vs "valorant-win64-shipping", "photoshop" vs "adobe photoshop 2025").
    if field
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| !tok.is_empty() && tok == pattern)
    {
        return true;
    }

    false
}

fn contains_on_boundaries(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(needle) {
        let idx = start + rel;
        let end = idx + needle.len();
        let left_ok = idx == 0
            || !haystack[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric());
        let right_ok = end == haystack.len()
            || !haystack[end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric());
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Evaluates whether the pet should automatically pause for the current foreground app.
pub fn evaluate_auto_pause(
    app: &ForegroundApp,
    blacklist: &[String],
    pause_on_fullscreen: bool,
) -> Option<AutoPauseReason> {
    if app.is_self_app() {
        return None;
    }

    for entry in blacklist {
        if blacklist_entry_matches(entry, app) {
            return Some(AutoPauseReason::BlacklistedApp(app.display_label()));
        }
    }

    if pause_on_fullscreen && app.is_fullscreen {
        return Some(AutoPauseReason::FullscreenApp(app.display_label()));
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_bundle_id_app_name_and_executable_case_insensitively() {
        let textedit = ForegroundApp {
            bundle_id: Some("com.apple.TextEdit".to_string()),
            app_name: Some("TextEdit".to_string()),
            executable_name: Some("TextEdit".to_string()),
            is_fullscreen: false,
            pid: Some(101),
        };
        assert!(blacklist_entry_matches("textedit", &textedit));
        assert!(blacklist_entry_matches("TEXTEDIT.app", &textedit));
        assert!(blacklist_entry_matches("com.apple.textedit", &textedit));
        assert!(!blacklist_entry_matches("Finder", &textedit));

        let valorant = ForegroundApp {
            bundle_id: None,
            app_name: Some("VALORANT".to_string()),
            executable_name: Some("VALORANT-Win64-Shipping.exe".to_string()),
            is_fullscreen: true,
            pid: Some(202),
        };
        assert!(blacklist_entry_matches("valorant", &valorant));
        assert!(blacklist_entry_matches(
            "VALORANT-Win64-Shipping.exe",
            &valorant
        ));
        assert!(blacklist_entry_matches(
            "valorant-win64-shipping",
            &valorant
        ));

        let photoshop = ForegroundApp {
            bundle_id: Some("com.adobe.Photoshop".to_string()),
            app_name: Some("Adobe Photoshop 2025".to_string()),
            executable_name: Some("Photoshop.exe".to_string()),
            is_fullscreen: false,
            pid: Some(303),
        };
        assert!(blacklist_entry_matches("Adobe Photoshop", &photoshop));
        assert!(blacklist_entry_matches("photoshop.exe", &photoshop));
        assert!(blacklist_entry_matches("com.adobe.photoshop", &photoshop));
        assert!(!blacklist_entry_matches("photo", &photoshop));
    }

    #[test]
    fn evaluate_auto_pause_respects_blacklist_fullscreen_and_self_exemption() {
        let blacklist = vec!["TextEdit".to_string(), "Blender".to_string()];

        let textedit = ForegroundApp {
            bundle_id: Some("com.apple.TextEdit".to_string()),
            app_name: Some("TextEdit".to_string()),
            executable_name: Some("TextEdit".to_string()),
            is_fullscreen: false,
            pid: Some(1),
        };
        assert_eq!(
            evaluate_auto_pause(&textedit, &blacklist, false),
            Some(AutoPauseReason::BlacklistedApp("TextEdit".to_string()))
        );

        let game = ForegroundApp {
            bundle_id: None,
            app_name: Some("Hades".to_string()),
            executable_name: Some("Hades.exe".to_string()),
            is_fullscreen: true,
            pid: Some(2),
        };
        assert_eq!(
            evaluate_auto_pause(&game, &blacklist, true),
            Some(AutoPauseReason::FullscreenApp("Hades".to_string()))
        );
        assert_eq!(evaluate_auto_pause(&game, &blacklist, false), None);

        // Self app is never auto-paused.
        let self_app = ForegroundApp {
            bundle_id: Some("io.petxcursor.petxcursor".to_string()),
            app_name: Some("petxcursor".to_string()),
            executable_name: Some("petxcursor".to_string()),
            is_fullscreen: true,
            pid: Some(3),
        };
        assert_eq!(
            evaluate_auto_pause(&self_app, &["petxcursor".to_string()], true),
            None
        );
    }
}
