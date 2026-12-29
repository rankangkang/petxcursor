use egui::epaint::text::{Blob, FontTweak, VariationCoords};
use egui::{FontData, FontDefinitions, FontFamily, FontId};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{info, warn};

/// Named font family for true Medium weight (used on active pills & tabs).
pub const FONT_FAMILY_MEDIUM: &str = "petxcursor_medium";
/// Named font family for true Semibold weight (used on titles & brand wordmark).
pub const FONT_FAMILY_SEMIBOLD: &str = "petxcursor_semibold";

/// Returns a true Medium proportional font (falls back cleanly if unavailable).
#[inline]
pub fn medium_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_FAMILY_MEDIUM.into()))
}

/// Returns a true Semibold proportional font (falls back cleanly if unavailable).
#[inline]
pub fn semibold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_FAMILY_SEMIBOLD.into()))
}

/// Specifies a font face file and preferred PostScript name inside a `.ttc` / `.ttf` / `.otf`.
#[derive(Debug, Clone)]
pub struct FontFaceSpec {
    pub path: PathBuf,
    pub postscript_name: Option<&'static str>,
    pub fallback_index: u32,
}

impl FontFaceSpec {
    fn new(
        path: impl Into<PathBuf>,
        postscript_name: Option<&'static str>,
        fallback_index: u32,
    ) -> Self {
        Self {
            path: path.into(),
            postscript_name,
            fallback_index,
        }
    }
}

#[derive(Debug, Clone)]
struct FontFamilySpec {
    regular: FontFaceSpec,
    medium: FontFaceSpec,
    semibold: FontFaceSpec,
    is_variable_sfns: bool,
}

/// Discovers macOS `PingFang.ttc`, including MobileAsset locations used by macOS Sequoia/Tahoe+.
#[cfg(target_os = "macos")]
fn find_macos_pingfang_ttc() -> Option<PathBuf> {
    let legacy = Path::new("/System/Library/Fonts/PingFang.ttc");
    if legacy.is_file() {
        return Some(legacy.to_path_buf());
    }
    let assets_root = Path::new("/System/Library/AssetsV2");
    let entries = fs::read_dir(assets_root).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with("com_apple_MobileAsset_Font") {
            continue;
        }
        let Ok(sub_entries) = fs::read_dir(entry.path()) else {
            continue;
        };
        for sub in sub_entries.flatten() {
            let candidate = sub.path().join("AssetData/PingFang.ttc");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Candidate crisp system sans-serif UI font families.
fn system_ui_latin_candidates() -> Vec<FontFamilySpec> {
    #[cfg(target_os = "macos")]
    {
        vec![
            FontFamilySpec {
                regular: FontFaceSpec::new("/System/Library/Fonts/SFNS.ttf", None, 0),
                medium: FontFaceSpec::new("/System/Library/Fonts/SFNS.ttf", None, 0),
                semibold: FontFaceSpec::new("/System/Library/Fonts/SFNS.ttf", None, 0),
                is_variable_sfns: true,
            },
            FontFamilySpec {
                regular: FontFaceSpec::new(
                    "/System/Library/Fonts/HelveticaNeue.ttc",
                    Some("HelveticaNeue"),
                    0,
                ),
                medium: FontFaceSpec::new(
                    "/System/Library/Fonts/HelveticaNeue.ttc",
                    Some("HelveticaNeue-Medium"),
                    10,
                ),
                semibold: FontFaceSpec::new(
                    "/System/Library/Fonts/HelveticaNeue.ttc",
                    Some("HelveticaNeue-Bold"),
                    1,
                ),
                is_variable_sfns: false,
            },
        ]
    }
    #[cfg(target_os = "windows")]
    {
        vec![FontFamilySpec {
            regular: FontFaceSpec::new(r"C:\Windows\Fonts\segoeui.ttf", None, 0),
            medium: FontFaceSpec::new(r"C:\Windows\Fonts\seguisb.ttf", None, 0),
            semibold: FontFaceSpec::new(r"C:\Windows\Fonts\segoeuib.ttf", None, 0),
            is_variable_sfns: false,
        }]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        vec![
            FontFamilySpec {
                regular: FontFaceSpec::new(
                    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                    None,
                    0,
                ),
                medium: FontFaceSpec::new(
                    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                    None,
                    0,
                ),
                semibold: FontFaceSpec::new(
                    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                    None,
                    0,
                ),
                is_variable_sfns: false,
            },
            FontFamilySpec {
                regular: FontFaceSpec::new(
                    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                    None,
                    0,
                ),
                medium: FontFaceSpec::new(
                    "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
                    None,
                    0,
                ),
                semibold: FontFaceSpec::new(
                    "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
                    None,
                    0,
                ),
                is_variable_sfns: false,
            },
        ]
    }
}

/// Candidate system CJK font families with exact Simplified Chinese face matching.
fn system_cjk_family_candidates() -> Vec<FontFamilySpec> {
    #[cfg(target_os = "macos")]
    {
        let mut out = Vec::new();
        if let Some(pingfang) = find_macos_pingfang_ttc() {
            out.push(FontFamilySpec {
                regular: FontFaceSpec::new(&pingfang, Some("PingFangSC-Regular"), 3),
                medium: FontFaceSpec::new(&pingfang, Some("PingFangSC-Medium"), 7),
                semibold: FontFaceSpec::new(&pingfang, Some("PingFangSC-Semibold"), 11),
                is_variable_sfns: false,
            });
        }
        out.push(FontFamilySpec {
            regular: FontFaceSpec::new(
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                Some("HiraginoSansGB-W3"),
                0,
            ),
            medium: FontFaceSpec::new(
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                Some("HiraginoSansGB-W6"),
                2,
            ),
            semibold: FontFaceSpec::new(
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                Some("HiraginoSansGB-W6"),
                2,
            ),
            is_variable_sfns: false,
        });
        out.push(FontFamilySpec {
            regular: FontFaceSpec::new(
                "/System/Library/Fonts/STHeiti Medium.ttc",
                Some("STHeitiSC-Medium"),
                1,
            ),
            medium: FontFaceSpec::new(
                "/System/Library/Fonts/STHeiti Medium.ttc",
                Some("STHeitiSC-Medium"),
                1,
            ),
            semibold: FontFaceSpec::new(
                "/System/Library/Fonts/STHeiti Medium.ttc",
                Some("STHeitiSC-Medium"),
                1,
            ),
            is_variable_sfns: false,
        });
        out.push(FontFamilySpec {
            regular: FontFaceSpec::new(
                "/System/Library/Fonts/STHeiti Light.ttc",
                Some("STHeitiSC-Light"),
                1,
            ),
            medium: FontFaceSpec::new(
                "/System/Library/Fonts/STHeiti Light.ttc",
                Some("STHeitiSC-Light"),
                1,
            ),
            semibold: FontFaceSpec::new(
                "/System/Library/Fonts/STHeiti Light.ttc",
                Some("STHeitiSC-Light"),
                1,
            ),
            is_variable_sfns: false,
        });
        out.push(FontFamilySpec {
            regular: FontFaceSpec::new(
                "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
                None,
                0,
            ),
            medium: FontFaceSpec::new(
                "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
                None,
                0,
            ),
            semibold: FontFaceSpec::new(
                "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
                None,
                0,
            ),
            is_variable_sfns: false,
        });
        out
    }
    #[cfg(target_os = "windows")]
    {
        // Prefer Microsoft YaHei UI (index 1 in msyh.ttc / msyhbd.ttc) for tighter UI vertical metrics.
        vec![
            FontFamilySpec {
                regular: FontFaceSpec::new(
                    r"C:\Windows\Fonts\msyh.ttc",
                    Some("MicrosoftYaHeiUI"),
                    1,
                ),
                medium: FontFaceSpec::new(
                    r"C:\Windows\Fonts\msyhbd.ttc",
                    Some("MicrosoftYaHeiUI-Bold"),
                    1,
                ),
                semibold: FontFaceSpec::new(
                    r"C:\Windows\Fonts\msyhbd.ttc",
                    Some("MicrosoftYaHeiUI-Bold"),
                    1,
                ),
                is_variable_sfns: false,
            },
            FontFamilySpec {
                regular: FontFaceSpec::new(r"C:\Windows\Fonts\msyh.ttf", None, 0),
                medium: FontFaceSpec::new(r"C:\Windows\Fonts\msyhbd.ttf", None, 0),
                semibold: FontFaceSpec::new(r"C:\Windows\Fonts\msyhbd.ttf", None, 0),
                is_variable_sfns: false,
            },
            FontFamilySpec {
                regular: FontFaceSpec::new(r"C:\Windows\Fonts\simhei.ttf", None, 0),
                medium: FontFaceSpec::new(r"C:\Windows\Fonts\simhei.ttf", None, 0),
                semibold: FontFaceSpec::new(r"C:\Windows\Fonts\simhei.ttf", None, 0),
                is_variable_sfns: false,
            },
        ]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        vec![
            FontFamilySpec {
                regular: FontFaceSpec::new(
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                    Some("NotoSansCJKsc-Regular"),
                    0,
                ),
                medium: FontFaceSpec::new(
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
                    Some("NotoSansCJKsc-Bold"),
                    0,
                ),
                semibold: FontFaceSpec::new(
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
                    Some("NotoSansCJKsc-Bold"),
                    0,
                ),
                is_variable_sfns: false,
            },
            FontFamilySpec {
                regular: FontFaceSpec::new(
                    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
                    None,
                    0,
                ),
                medium: FontFaceSpec::new(
                    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
                    None,
                    0,
                ),
                semibold: FontFaceSpec::new(
                    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
                    None,
                    0,
                ),
                is_variable_sfns: false,
            },
        ]
    }
}

/// Discovers the first readable system CJK font file on the current OS.
pub fn find_system_cjk_font() -> Option<(PathBuf, u32)> {
    for spec in system_cjk_family_candidates() {
        if spec.regular.path.is_file() {
            return Some((spec.regular.path, spec.regular.fallback_index));
        }
    }
    None
}

fn read_u16_be(bytes: &[u8], off: usize) -> Option<u16> {
    let slice = bytes.get(off..off + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32_be(bytes: &[u8], off: usize) -> Option<u32> {
    let slice = bytes.get(off..off + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn ttc_face_count(bytes: &[u8]) -> u32 {
    if bytes.get(0..4) == Some(b"ttcf") {
        read_u32_be(bytes, 8).unwrap_or(1)
    } else {
        1
    }
}

/// Reads the PostScript name (`nameID = 6`) for a single face inside a `.ttc` / `.ttf` / `.otf`.
fn read_postscript_name(bytes: &[u8], face_idx: u32) -> Option<String> {
    let font_off = if bytes.get(0..4) == Some(b"ttcf") {
        read_u32_be(bytes, 12 + (face_idx as usize) * 4)? as usize
    } else if face_idx == 0 {
        0
    } else {
        return None;
    };

    let num_tables = read_u16_be(bytes, font_off + 4)? as usize;
    let mut name_table_off = None;
    for i in 0..num_tables {
        let rec = font_off + 12 + i * 16;
        if bytes.get(rec..rec + 4)? == b"name" {
            name_table_off = Some(read_u32_be(bytes, rec + 8)? as usize);
            break;
        }
    }
    let name_off = name_table_off?;
    let count = read_u16_be(bytes, name_off + 2)? as usize;
    let storage_off = name_off + read_u16_be(bytes, name_off + 4)? as usize;

    for i in 0..count {
        let rec = name_off + 6 + i * 12;
        let platform_id = read_u16_be(bytes, rec)?;
        let encoding_id = read_u16_be(bytes, rec + 2)?;
        let name_id = read_u16_be(bytes, rec + 6)?;
        if name_id != 6 {
            continue;
        }
        let len = read_u16_be(bytes, rec + 8)? as usize;
        let str_off = storage_off + read_u16_be(bytes, rec + 10)? as usize;
        let raw = bytes.get(str_off..str_off + len)?;

        if platform_id == 1 && encoding_id == 0 {
            return Some(String::from_utf8_lossy(raw).into_owned());
        }
        if platform_id == 3 && (encoding_id == 1 || encoding_id == 10) && len.is_multiple_of(2) {
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
    }
    None
}

fn resolve_face_index(bytes: &[u8], spec: &FontFaceSpec) -> u32 {
    let count = ttc_face_count(bytes).max(1);
    if let Some(target) = spec.postscript_name {
        for idx in 0..count {
            if read_postscript_name(bytes, idx).as_deref() == Some(target) {
                return idx;
            }
        }
    }
    if spec.fallback_index < count {
        spec.fallback_index
    } else {
        0
    }
}

fn load_font_blob(cache: &mut HashMap<PathBuf, Blob>, path: &Path) -> Option<Blob> {
    if let Some(existing) = cache.get(path) {
        return Some(Arc::clone(existing));
    }
    let bytes = match fs::read(path) {
        Ok(b) if !b.is_empty() => b,
        Ok(_) => return None,
        Err(err) => {
            warn!(path = %path.display(), error = %err, "failed to read system font file");
            return None;
        }
    };
    let blob: Blob = Arc::new(bytes);
    cache.insert(path.to_path_buf(), Arc::clone(&blob));
    Some(blob)
}

fn build_font_data(
    cache: &mut HashMap<PathBuf, Blob>,
    spec: &FontFaceSpec,
    tweak: FontTweak,
) -> Option<(Arc<FontData>, u32)> {
    if !spec.path.is_file() {
        return None;
    }
    let blob = load_font_blob(cache, &spec.path)?;
    let bytes = (*blob).as_ref();
    let idx = resolve_face_index(bytes, spec);
    Some((Arc::new(FontData::from_blob(blob, idx).tweak(tweak)), idx))
}

fn sfns_tweak(weight: f32) -> FontTweak {
    FontTweak {
        // Use SF Pro Text optical size (17pt) instead of SFNS's default Display (28pt),
        // and disable aggressive vertical hinting on macOS Retina displays.
        coords: VariationCoords::new([(b"opsz", 17.0), (b"wght", weight)]),
        hinting: if cfg!(target_os = "macos") {
            Some(false)
        } else {
            None
        },
        ..Default::default()
    }
}

fn native_tweak() -> FontTweak {
    FontTweak {
        hinting: if cfg!(target_os = "macos") {
            Some(false)
        } else {
            None
        },
        ..Default::default()
    }
}

/// Loads clean native UI & CJK fonts (Regular, Medium, Semibold) on demand inside the `--settings`
/// subprocess while keeping zero font weight in the resident desktop pet process.
pub fn install_system_cjk_fonts(ctx: &egui::Context) -> Option<PathBuf> {
    let mut fonts = FontDefinitions::default();
    let fallback_prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let mut blob_cache: HashMap<PathBuf, Blob> = HashMap::new();
    let mut reg_stack: Vec<String> = Vec::new();
    let mut med_stack: Vec<String> = Vec::new();
    let mut semi_stack: Vec<String> = Vec::new();
    let mut modified = false;

    // 1. Native sans-serif UI font family (SF Pro Text on macOS, Segoe UI family on Windows).
    for spec in system_ui_latin_candidates() {
        let (t_reg, t_med, t_semi) = if spec.is_variable_sfns {
            (sfns_tweak(400.0), sfns_tweak(520.0), sfns_tweak(620.0))
        } else {
            (native_tweak(), native_tweak(), native_tweak())
        };

        let Some((reg_data, reg_idx)) = build_font_data(&mut blob_cache, &spec.regular, t_reg)
        else {
            continue;
        };
        let (med_data, med_idx) = build_font_data(&mut blob_cache, &spec.medium, t_med)
            .unwrap_or_else(|| (Arc::clone(&reg_data), reg_idx));
        let (semi_data, semi_idx) = build_font_data(&mut blob_cache, &spec.semibold, t_semi)
            .unwrap_or_else(|| (Arc::clone(&med_data), med_idx));

        fonts
            .font_data
            .insert("petxcursor_ui_regular".to_owned(), reg_data);
        fonts
            .font_data
            .insert("petxcursor_ui_medium".to_owned(), med_data);
        fonts
            .font_data
            .insert("petxcursor_ui_semibold".to_owned(), semi_data);

        reg_stack.push("petxcursor_ui_regular".to_owned());
        med_stack.push("petxcursor_ui_medium".to_owned());
        semi_stack.push("petxcursor_ui_semibold".to_owned());
        modified = true;
        info!(
            path = %spec.regular.path.display(),
            reg_idx,
            med_idx,
            semi_idx,
            "loaded native UI sans-serif font family"
        );
        break;
    }

    // 2. Native Simplified Chinese CJK font family (PingFang SC on macOS, YaHei UI on Windows).
    let mut loaded_cjk = None;
    for spec in system_cjk_family_candidates() {
        let cjk_tweak = native_tweak();
        let Some((reg_data, reg_idx)) =
            build_font_data(&mut blob_cache, &spec.regular, cjk_tweak.clone())
        else {
            continue;
        };
        let (med_data, med_idx) =
            build_font_data(&mut blob_cache, &spec.medium, cjk_tweak.clone())
                .unwrap_or_else(|| (Arc::clone(&reg_data), reg_idx));
        let (semi_data, semi_idx) = build_font_data(&mut blob_cache, &spec.semibold, cjk_tweak)
            .unwrap_or_else(|| (Arc::clone(&med_data), med_idx));

        fonts
            .font_data
            .insert("petxcursor_cjk_regular".to_owned(), reg_data);
        fonts
            .font_data
            .insert("petxcursor_cjk_medium".to_owned(), med_data);
        fonts
            .font_data
            .insert("petxcursor_cjk_semibold".to_owned(), semi_data);

        reg_stack.push("petxcursor_cjk_regular".to_owned());
        med_stack.push("petxcursor_cjk_medium".to_owned());
        semi_stack.push("petxcursor_cjk_semibold".to_owned());

        if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
            mono.push("petxcursor_cjk_regular".to_owned());
        }

        modified = true;
        info!(
            path = %spec.regular.path.display(),
            reg_idx,
            med_idx,
            semi_idx,
            "loaded native CJK font family"
        );
        loaded_cjk = Some(spec.regular.path);
        break;
    }

    reg_stack.extend(fallback_prop.iter().cloned());
    med_stack.extend(fallback_prop.iter().cloned());
    semi_stack.extend(fallback_prop);

    fonts.families.insert(FontFamily::Proportional, reg_stack);
    fonts
        .families
        .insert(FontFamily::Name(FONT_FAMILY_MEDIUM.into()), med_stack);
    fonts
        .families
        .insert(FontFamily::Name(FONT_FAMILY_SEMIBOLD.into()), semi_stack);

    ctx.set_fonts(fonts);
    if !modified {
        warn!("no system UI/CJK font found; using default egui fonts");
    }

    loaded_cjk
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_cjk_candidates_are_non_empty() {
        assert!(!system_cjk_family_candidates().is_empty());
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

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_resolves_pingfang_sc_by_postscript_name() {
        let Some(pf) = find_macos_pingfang_ttc() else {
            return;
        };
        let bytes = fs::read(&pf).expect("read PingFang.ttc");
        for (ps_name, expected_idx) in [
            ("PingFangSC-Regular", 3),
            ("PingFangSC-Medium", 7),
            ("PingFangSC-Semibold", 11),
        ] {
            let spec = FontFaceSpec::new(&pf, Some(ps_name), 0);
            assert_eq!(resolve_face_index(&bytes, &spec), expected_idx);
        }
    }
}
