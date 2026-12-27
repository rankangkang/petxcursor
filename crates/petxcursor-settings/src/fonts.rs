use egui::{FontData, FontDefinitions, FontFamily};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{info, warn};

/// Candidate crisp system sans-serif UI fonts (inserted ahead of egui's fallback Latin font).
fn system_ui_latin_candidates() -> Vec<(&'static str, u32)> {
    #[cfg(target_os = "macos")]
    {
        vec![
            ("/System/Library/Fonts/SFNS.ttf", 0),
            ("/System/Library/Fonts/HelveticaNeue.ttc", 0),
            ("/System/Library/Fonts/Avenir Next.ttc", 0),
        ]
    }
    #[cfg(target_os = "windows")]
    {
        vec![(r"C:\Windows\Fonts\segoeui.ttf", 0)]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        vec![
            ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
            (
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                0,
            ),
        ]
    }
}

/// Candidate system CJK font files ordered by rendering quality per operating system.
pub fn system_cjk_font_candidates() -> Vec<(&'static str, u32)> {
    #[cfg(target_os = "macos")]
    {
        vec![
            ("/System/Library/Fonts/PingFang.ttc", 0),
            ("/System/Library/Fonts/Hiragino Sans GB.ttc", 0),
            ("/System/Library/Fonts/STHeiti Medium.ttc", 0),
            ("/System/Library/Fonts/STHeiti Light.ttc", 0),
            ("/System/Library/Fonts/Supplemental/Arial Unicode.ttf", 0),
            ("/System/Library/Fonts/Supplemental/Songti.ttc", 0),
        ]
    }
    #[cfg(target_os = "windows")]
    {
        vec![
            (r"C:\Windows\Fonts\msyh.ttc", 0),
            (r"C:\Windows\Fonts\msyh.ttf", 0),
            (r"C:\Windows\Fonts\simhei.ttf", 0),
            (r"C:\Windows\Fonts\simsun.ttc", 0),
            (r"C:\Windows\Fonts\segoeui.ttf", 0),
        ]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        vec![
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
            ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0),
            ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
            (
                "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
                0,
            ),
        ]
    }
}

/// Discovers the first readable system CJK font file on the current OS.
pub fn find_system_cjk_font() -> Option<(PathBuf, u32)> {
    for (raw_path, index) in system_cjk_font_candidates() {
        let path = Path::new(raw_path);
        if path.is_file() {
            return Some((path.to_path_buf(), index));
        }
    }
    None
}

/// Loads clean native UI & CJK fonts on demand into `egui` inside the `--settings` subprocess
/// while keeping zero font weight in the resident desktop pet process.
pub fn install_system_cjk_fonts(ctx: &egui::Context) -> Option<PathBuf> {
    let mut fonts = FontDefinitions::default();
    let mut modified = false;

    // 1. Prefer crisp native sans-serif (SF Pro / Segoe UI) at the front of Proportional.
    for (raw_path, index) in system_ui_latin_candidates() {
        let path = Path::new(raw_path);
        if !path.is_file() {
            continue;
        }
        if let Ok(bytes) = fs::read(path) {
            if !bytes.is_empty() {
                let mut font_data = FontData::from_owned(bytes);
                font_data.index = index;
                fonts
                    .font_data
                    .insert("petxcursor_system_ui".to_owned(), Arc::new(font_data));
                if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                    family.insert(0, "petxcursor_system_ui".to_owned());
                }
                modified = true;
                info!(path = %path.display(), index, "loaded native UI sans-serif font for settings studio");
                break;
            }
        }
    }

    // 2. Append system CJK fallback so Simplified Chinese renders crisply alongside Latin.
    let mut loaded_cjk = None;
    for (raw_path, index) in system_cjk_font_candidates() {
        let path = Path::new(raw_path);
        if !path.is_file() {
            continue;
        }
        match fs::read(path) {
            Ok(bytes) if !bytes.is_empty() => {
                let mut font_data = FontData::from_owned(bytes);
                font_data.index = index;
                fonts
                    .font_data
                    .insert("petxcursor_system_cjk".to_owned(), Arc::new(font_data));

                if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                    // Place right after native Latin UI font (or at index 1) so CJK glyphs resolve cleanly.
                    let insert_at = usize::from(modified).min(family.len());
                    family.insert(insert_at, "petxcursor_system_cjk".to_owned());
                }
                if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
                    family.push("petxcursor_system_cjk".to_owned());
                }
                modified = true;
                info!(path = %path.display(), index, "loaded on-demand system CJK font for settings UI");
                loaded_cjk = Some(path.to_path_buf());
                break;
            }
            Ok(_) => continue,
            Err(err) => {
                warn!(path = %path.display(), error = %err, "failed to read candidate system CJK font");
            }
        }
    }

    if modified {
        ctx.set_fonts(fonts);
    } else {
        warn!("no system CJK font found; falling back to default egui Latin fonts");
    }

    loaded_cjk
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_cjk_candidates_are_non_empty() {
        assert!(!system_cjk_font_candidates().is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_host_has_readable_cjk_font() {
        let found = find_system_cjk_font();
        assert!(
            found.is_some(),
            "expected at least one macOS system CJK font (PingFang/Hiragino/STHeiti)"
        );
    }
}
