use egui::{FontData, FontDefinitions, FontFamily};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{info, warn};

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

/// Loads a system CJK font on demand into `egui` inside the `--settings` subprocess so
/// Chinese and English labels render crisply without tofu squares, while keeping zero
/// font weight in the resident process.
pub fn install_system_cjk_fonts(ctx: &egui::Context) -> Option<PathBuf> {
    let mut fonts = FontDefinitions::default();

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
                    .insert("petcursor_system_cjk".to_owned(), Arc::new(font_data));

                if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
                    family.push("petcursor_system_cjk".to_owned());
                }
                if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
                    family.push("petcursor_system_cjk".to_owned());
                }

                ctx.set_fonts(fonts);
                info!(path = %path.display(), index, "loaded on-demand system CJK font for settings UI");
                return Some(path.to_path_buf());
            }
            Ok(_) => continue,
            Err(err) => {
                warn!(path = %path.display(), error = %err, "failed to read candidate system CJK font");
            }
        }
    }

    warn!("no system CJK font found; falling back to default egui Latin fonts");
    None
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
