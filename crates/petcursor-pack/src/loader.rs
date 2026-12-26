use crate::atlas::{AnimationClip, LoadedPetPack, PackSummary, SpriteFrame};
use crate::builtin::{
    builtin_icon_png, builtin_manifest, builtin_pack, builtin_sheet_png, BUILTIN_BLACK_CAT_ID,
};
use crate::manifest::{
    validate_manifest, validate_relative_asset_path, validate_sheet_bounds, PackManifest,
    ValidationIssue, MAX_PACK_PIXELS, MAX_SHEET_DIMENSION,
};
use image::ImageReader;
use petcursor_core::state_machine::PetAction;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use thiserror::Error;
use zip::ZipArchive;

/// Maximum uncompressed bytes allowed for any single file inside a `.petpack`/`.zip` archive (16 MiB).
pub const MAX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum total uncompressed bytes allowed across an entire `.petpack`/`.zip` archive (64 MiB).
pub const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum PackError {
    #[error("pack I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse pack.toml: {0}")]
    ManifestParse(#[from] toml::de::Error),
    #[error("manifest validation failed with {} issue(s)", .0.len())]
    Validation(Vec<ValidationIssue>),
    #[error("archive error: {0}")]
    Archive(String),
    #[error("security violation: {0}")]
    Security(String),
    #[error("image decode error for '{asset}': {detail}")]
    ImageDecode { asset: String, detail: String },
    #[error("missing asset '{0}' in pet pack")]
    MissingAsset(String),
    #[error("unknown built-in pack id '{0}'")]
    UnknownBuiltin(String),
}

/// Result returned when exporting a built-in pet pack template to disk.
#[derive(Debug, Clone)]
pub struct ExportedTemplate {
    pub root_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub sheet_path: PathBuf,
    pub icon_path: PathBuf,
}

/// Loads a pet pack from either an unpacked directory or a `.petpack`/`.zip` archive.
pub fn load_pack(path: &Path) -> Result<LoadedPetPack, PackError> {
    if path.is_dir() {
        load_pack_from_dir(path)
    } else {
        load_pack_from_archive(path)
    }
}

/// Loads a pet pack with automatic resilience fallback to a built-in pack if loading fails.
pub fn load_with_fallback(
    preferred: Option<&Path>,
    fallback_builtin_id: &str,
) -> (LoadedPetPack, Option<PackError>) {
    if let Some(path) = preferred {
        match load_pack(path) {
            Ok(pack) => return (pack, None),
            Err(err) => {
                let fallback = builtin_pack(fallback_builtin_id)
                    .or_else(|| builtin_pack(BUILTIN_BLACK_CAT_ID))
                    .expect("builtin black cat pack is always available");
                return (fallback, Some(err));
            }
        }
    }

    let pack = builtin_pack(fallback_builtin_id)
        .or_else(|| builtin_pack(BUILTIN_BLACK_CAT_ID))
        .expect("builtin black cat pack is always available");
    (pack, None)
}

/// Quickly reads only `pack.toml` metadata from a directory pack without decoding sprite sheets.
pub fn scan_pack_summary(dir: &Path) -> Result<PackSummary, PackError> {
    let root = fs::canonicalize(dir).map_err(|source| PackError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let manifest_path = resolve_safe_child(&root, "pack.toml")?;
    let manifest_text = fs::read_to_string(&manifest_path).map_err(|source| PackError::Io {
        path: manifest_path,
        source,
    })?;
    let manifest: PackManifest = toml::from_str(&manifest_text)?;
    let issues = validate_manifest(&manifest);
    if !issues.is_empty() {
        return Err(PackError::Validation(issues));
    }

    Ok(PackSummary {
        meta: manifest.meta,
        builtin: false,
        source_path: Some(root),
        animation_count: manifest.animations.len(),
    })
}

/// Loads and strictly validates an unpacked directory pet pack.
pub fn load_pack_from_dir(dir: &Path) -> Result<LoadedPetPack, PackError> {
    let root = fs::canonicalize(dir).map_err(|source| PackError::Io {
        path: dir.to_path_buf(),
        source,
    })?;

    let manifest_path = resolve_safe_child(&root, "pack.toml")?;
    let manifest_text = fs::read_to_string(&manifest_path).map_err(|source| PackError::Io {
        path: manifest_path,
        source,
    })?;
    let manifest: PackManifest = toml::from_str(&manifest_text)?;
    let issues = validate_manifest(&manifest);
    if !issues.is_empty() {
        return Err(PackError::Validation(issues));
    }

    // Verify sound files exist safely inside root (do not decode audio during pack load).
    for sound_rel in manifest.sounds.values() {
        let _ = resolve_safe_child(&root, sound_rel)?;
    }

    // Read sheet bytes safely with strict per-file size limit.
    let mut sheet_bytes = BTreeMap::new();
    for (sheet_name, spec) in &manifest.sheets {
        let file_path = resolve_safe_child(&root, &spec.file)?;
        let bytes = read_bounded_file(&file_path, MAX_ENTRY_BYTES)?;
        sheet_bytes.insert(sheet_name.clone(), bytes);
    }

    // Optional icon.png.
    let icon_bytes = match resolve_safe_child(&root, "icon.png") {
        Ok(p) => Some(read_bounded_file(&p, MAX_ENTRY_BYTES)?),
        Err(PackError::MissingAsset(_)) => None,
        Err(other) => return Err(other),
    };

    build_loaded_pack(manifest, &sheet_bytes, icon_bytes.as_deref(), Some(root))
}

/// Loads and strictly validates a `.petpack` / `.zip` archive with zip-bomb and path-traversal guards.
pub fn load_pack_from_archive(path: &Path) -> Result<LoadedPetPack, PackError> {
    let file = fs::File::open(path).map_err(|source| PackError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut archive = ZipArchive::new(file).map_err(|e| PackError::Archive(e.to_string()))?;

    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut total_uncompressed: u64 = 0;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| PackError::Archive(e.to_string()))?;

        // Reject Unix symlinks inside ZIP archives.
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                return Err(PackError::Security(format!(
                    "archive entry '{}' is a symbolic link, which is forbidden",
                    entry.name()
                )));
            }
        }

        let raw_name = entry.name().to_string();
        if entry.is_dir() {
            validate_archive_entry_path(&raw_name, true)?;
            continue;
        }
        let normalized = validate_archive_entry_path(&raw_name, false)?;

        // Defend against Zip Bombs by counting actual decompressed bytes, never trusting ZIP headers alone.
        let mut limited = (&mut entry).take(MAX_ENTRY_BYTES + 1);
        let mut buf = Vec::new();
        limited
            .read_to_end(&mut buf)
            .map_err(|e| PackError::Archive(format!("failed decompressing '{normalized}': {e}")))?;

        if (buf.len() as u64) > MAX_ENTRY_BYTES {
            return Err(PackError::Security(format!(
                "archive entry '{normalized}' exceeds single-file uncompressed limit of {MAX_ENTRY_BYTES} bytes"
            )));
        }

        total_uncompressed = total_uncompressed.saturating_add(buf.len() as u64);
        if total_uncompressed > MAX_ARCHIVE_BYTES {
            return Err(PackError::Security(format!(
                "archive total uncompressed size exceeds limit of {MAX_ARCHIVE_BYTES} bytes"
            )));
        }

        entries.insert(normalized, buf);
    }

    // Locate `pack.toml` either at archive root or inside a single top-level directory.
    let prefix = find_archive_root_prefix(&entries)?;
    let strip_prefix = |rel: &str| -> String {
        if prefix.is_empty() {
            rel.to_string()
        } else {
            format!("{prefix}{rel}")
        }
    };

    let manifest_key = strip_prefix("pack.toml");
    let manifest_bytes = entries
        .get(&manifest_key)
        .ok_or_else(|| PackError::MissingAsset("pack.toml".to_string()))?;
    let manifest_str = std::str::from_utf8(manifest_bytes)
        .map_err(|e| PackError::Archive(format!("pack.toml is not valid UTF-8: {e}")))?;
    let manifest: PackManifest = toml::from_str(manifest_str)?;

    let issues = validate_manifest(&manifest);
    if !issues.is_empty() {
        return Err(PackError::Validation(issues));
    }

    for sound_rel in manifest.sounds.values() {
        let key = strip_prefix(&normalize_rel_path(sound_rel));
        if !entries.contains_key(&key) {
            return Err(PackError::MissingAsset(sound_rel.clone()));
        }
    }

    let mut sheet_bytes = BTreeMap::new();
    for (sheet_name, spec) in &manifest.sheets {
        let key = strip_prefix(&normalize_rel_path(&spec.file));
        let bytes = entries
            .get(&key)
            .ok_or_else(|| PackError::MissingAsset(spec.file.clone()))?;
        sheet_bytes.insert(sheet_name.clone(), bytes.clone());
    }

    let icon_key = strip_prefix("icon.png");
    let icon_bytes = entries.get(&icon_key).map(Vec::as_slice);

    build_loaded_pack(manifest, &sheet_bytes, icon_bytes, Some(path.to_path_buf()))
}

/// Exports a built-in procedural cat pack (`pack.toml`, `icon.png`, `sprites/sheet.png`) to `dest_dir`
/// as an editable creator template.
pub fn export_pack_template(pack_id: &str, dest_dir: &Path) -> Result<ExportedTemplate, PackError> {
    let manifest =
        builtin_manifest(pack_id).ok_or_else(|| PackError::UnknownBuiltin(pack_id.to_string()))?;
    let sheet_png =
        builtin_sheet_png(pack_id).ok_or_else(|| PackError::UnknownBuiltin(pack_id.to_string()))?;
    let icon_png =
        builtin_icon_png(pack_id).ok_or_else(|| PackError::UnknownBuiltin(pack_id.to_string()))?;

    let sprites_dir = dest_dir.join("sprites");
    fs::create_dir_all(&sprites_dir).map_err(|source| PackError::Io {
        path: sprites_dir.clone(),
        source,
    })?;

    let manifest_path = dest_dir.join("pack.toml");
    let sheet_path = sprites_dir.join("sheet.png");
    let icon_path = dest_dir.join("icon.png");

    let manifest_toml =
        toml::to_string_pretty(&manifest).map_err(|e| PackError::Archive(e.to_string()))?;
    fs::write(&manifest_path, manifest_toml).map_err(|source| PackError::Io {
        path: manifest_path.clone(),
        source,
    })?;
    fs::write(&sheet_path, sheet_png).map_err(|source| PackError::Io {
        path: sheet_path.clone(),
        source,
    })?;
    fs::write(&icon_path, icon_png).map_err(|source| PackError::Io {
        path: icon_path.clone(),
        source,
    })?;

    Ok(ExportedTemplate {
        root_dir: dest_dir.to_path_buf(),
        manifest_path,
        sheet_path,
        icon_path,
    })
}

fn build_loaded_pack(
    manifest: PackManifest,
    sheet_bytes: &BTreeMap<String, Vec<u8>>,
    icon_bytes: Option<&[u8]>,
    source_path: Option<PathBuf>,
) -> Result<LoadedPetPack, PackError> {
    // Pass 1: inspect image header dimensions BEFORE decoding full pixel buffers to enforce pixel budget.
    let mut sheet_dims: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    for (sheet_name, bytes) in sheet_bytes {
        let reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| PackError::ImageDecode {
                asset: sheet_name.clone(),
                detail: e.to_string(),
            })?;
        let dims = reader
            .into_dimensions()
            .map_err(|e| PackError::ImageDecode {
                asset: sheet_name.clone(),
                detail: e.to_string(),
            })?;
        sheet_dims.insert(sheet_name.clone(), dims);
    }

    let bound_issues = validate_sheet_bounds(&manifest, &sheet_dims);
    if !bound_issues.is_empty() {
        return Err(PackError::Validation(bound_issues));
    }

    // Pass 2: decode validated sheets into straight RGBA8.
    let mut decoded_sheets: BTreeMap<String, (u32, u32, Vec<u8>)> = BTreeMap::new();
    let mut total_pixels: u64 = 0;
    for (sheet_name, bytes) in sheet_bytes {
        let img = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| PackError::ImageDecode {
                asset: sheet_name.clone(),
                detail: e.to_string(),
            })?
            .decode()
            .map_err(|e| PackError::ImageDecode {
                asset: sheet_name.clone(),
                detail: e.to_string(),
            })?
            .to_rgba8();

        let (w, h) = img.dimensions();
        if w > MAX_SHEET_DIMENSION || h > MAX_SHEET_DIMENSION {
            return Err(PackError::Validation(vec![ValidationIssue::new(
                format!("sheets.{sheet_name}"),
                format!("sheet dimensions {w}x{h} exceed limit {MAX_SHEET_DIMENSION}"),
                format!("精灵图尺寸 {w}x{h} 超出上限 {MAX_SHEET_DIMENSION}"),
            )]));
        }
        total_pixels = total_pixels.saturating_add((w as u64) * (h as u64));
        if total_pixels > MAX_PACK_PIXELS {
            return Err(PackError::Validation(vec![ValidationIssue::new(
                "sheets",
                format!("total pack pixels {total_pixels} exceeds budget {MAX_PACK_PIXELS}"),
                format!("宠物包总像素 {total_pixels} 超出内存预算 {MAX_PACK_PIXELS}"),
            )]));
        }
        decoded_sheets.insert(sheet_name.clone(), (w, h, img.into_raw()));
    }

    // Slice every declared animation clip into premultiplied RGBA8 SpriteFrames.
    let mut clips = BTreeMap::new();
    for (anim_name, anim) in &manifest.animations {
        let action: PetAction = anim_name.parse().expect("validated action name");
        let sheet_spec = &manifest.sheets[&anim.sheet];
        let (sheet_w, _sheet_h, raw_rgba) = &decoded_sheets[&anim.sheet];

        let dir_rows = sheet_spec.directions.row_count();
        let mut rows = Vec::with_capacity(dir_rows as usize);
        for d in 0..dir_rows {
            let mut frames = Vec::with_capacity(anim.frames as usize);
            let y = (anim.row + d) * sheet_spec.frame_height;
            for f in 0..anim.frames {
                let x = f * sheet_spec.frame_width;
                frames.push(SpriteFrame::slice_from_straight_sheet(
                    raw_rgba,
                    *sheet_w,
                    x,
                    y,
                    sheet_spec.frame_width,
                    sheet_spec.frame_height,
                ));
            }
            rows.push(frames);
        }

        clips.insert(
            action,
            AnimationClip {
                action,
                directions: sheet_spec.directions,
                fps: anim.fps,
                looping: anim.loop_anim,
                next: anim.next.as_deref().and_then(|s| s.parse().ok()),
                sound: anim.sound.clone(),
                rows,
            },
        );
    }

    // Optional icon decode (capped at 512x512 to keep thumbnail memory tiny).
    let icon = if let Some(bytes) = icon_bytes {
        let reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| PackError::ImageDecode {
                asset: "icon.png".to_string(),
                detail: e.to_string(),
            })?;
        let (iw, ih) = reader
            .into_dimensions()
            .map_err(|e| PackError::ImageDecode {
                asset: "icon.png".to_string(),
                detail: e.to_string(),
            })?;
        if iw > 1024 || ih > 1024 {
            return Err(PackError::Validation(vec![ValidationIssue::new(
                "icon.png",
                format!("icon dimensions {iw}x{ih} exceed 1024x1024"),
                format!("图标尺寸 {iw}x{ih} 超出 1024x1024 上限"),
            )]));
        }
        let img = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| PackError::ImageDecode {
                asset: "icon.png".to_string(),
                detail: e.to_string(),
            })?
            .decode()
            .map_err(|e| PackError::ImageDecode {
                asset: "icon.png".to_string(),
                detail: e.to_string(),
            })?
            .to_rgba8();
        let (w, h) = img.dimensions();
        Some(SpriteFrame::from_straight_rgba(w, h, &img.into_raw()))
    } else {
        None
    };

    Ok(LoadedPetPack {
        manifest,
        clips,
        icon,
        total_pixels,
        source_path,
    })
}

fn resolve_safe_child(canonical_root: &Path, rel: &str) -> Result<PathBuf, PackError> {
    if let Err(issue) = validate_relative_asset_path(rel) {
        return Err(PackError::Security(issue.message));
    }
    let candidate = canonical_root.join(rel);
    if !candidate.exists() {
        return Err(PackError::MissingAsset(rel.to_string()));
    }
    let canonical = fs::canonicalize(&candidate).map_err(|source| PackError::Io {
        path: candidate,
        source,
    })?;
    if !canonical.starts_with(canonical_root) {
        return Err(PackError::Security(format!(
            "asset '{rel}' resolves outside pack root via symlink or traversal"
        )));
    }
    Ok(canonical)
}

fn read_bounded_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>, PackError> {
    let file = fs::File::open(path).map_err(|source| PackError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut limited = file.take(max_bytes + 1);
    let mut buf = Vec::new();
    limited
        .read_to_end(&mut buf)
        .map_err(|source| PackError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    if (buf.len() as u64) > max_bytes {
        return Err(PackError::Security(format!(
            "file {} exceeds maximum size of {max_bytes} bytes",
            path.display()
        )));
    }
    Ok(buf)
}

fn validate_archive_entry_path(raw: &str, allow_dir: bool) -> Result<String, PackError> {
    let trimmed = raw.trim_end_matches('/');
    if allow_dir && trimmed.is_empty() {
        return Ok(String::new());
    }
    if let Err(issue) = validate_relative_asset_path(trimmed) {
        return Err(PackError::Security(issue.message));
    }
    Ok(normalize_rel_path(trimmed))
}

fn normalize_rel_path(rel: &str) -> String {
    rel.split('/')
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .collect::<Vec<_>>()
        .join("/")
}

fn find_archive_root_prefix(entries: &BTreeMap<String, Vec<u8>>) -> Result<String, PackError> {
    if entries.contains_key("pack.toml") {
        return Ok(String::new());
    }
    let mut candidates = Vec::new();
    for key in entries.keys() {
        if let Some(prefix) = key.strip_suffix("pack.toml") {
            if prefix.ends_with('/') && prefix.matches('/').count() == 1 {
                candidates.push(prefix.to_string());
            }
        }
    }
    if candidates.len() == 1 {
        Ok(candidates.remove(0))
    } else {
        Err(PackError::MissingAsset("pack.toml".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::PackCache;
    use crate::builtin::{BUILTIN_BLACK_CAT_ID, BUILTIN_ORANGE_CAT_ID};
    use petcursor_core::Direction8;
    use std::io::Write;
    use tempfile::tempdir;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    #[test]
    fn builtin_cats_load_and_export_round_trip() {
        for id in [BUILTIN_BLACK_CAT_ID, BUILTIN_ORANGE_CAT_ID] {
            let pack = builtin_pack(id).expect("builtin pack");
            assert!(pack.has_action(PetAction::Idle));
            assert!(pack.has_action(PetAction::Walk));
            assert!(pack.has_action(PetAction::Sleep));
            assert!(pack.icon.is_some());

            // Verify fallback for optional action (`Drag` -> `Walk`, `Meow` -> `Idle`).
            let (drag_clip, mult) = pack.resolve_clip(PetAction::Drag);
            assert_eq!(drag_clip.action, PetAction::Walk);
            assert!((mult - 1.0).abs() < 1e-6);

            // Export template to disk and reload via strict directory loader.
            let dir = tempdir().expect("tempdir");
            let exported = export_pack_template(id, dir.path()).expect("export");
            assert!(exported.manifest_path.exists());
            assert!(exported.sheet_path.exists());
            assert!(exported.icon_path.exists());

            let reloaded = load_pack_from_dir(dir.path()).expect("reload exported template");
            assert_eq!(reloaded.id(), id);
            assert_eq!(reloaded.clips.len(), pack.clips.len());

            // Verify PackCache drops old pack and caches active pack cleanly.
            let mut cache = PackCache::new();
            cache.set_active(reloaded);
            assert_eq!(cache.active_id(), Some(id));
        }
    }

    #[test]
    fn minimal_pack_with_only_idle_and_walk_passes_and_degrades_run() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join("sprites")).expect("mkdir");

        // Create a tiny 64x64 (2 cols x 2 rows of 32x32) PNG.
        let mut img = image::RgbaImage::new(64, 64);
        for p in img.pixels_mut() {
            *p = image::Rgba([200, 100, 50, 128]);
        }
        img.save(dir.path().join("sprites/mini.png"))
            .expect("save png");

        let toml_str = r#"
schema_version = 1

[meta]
id = "mini-pet"
name = "Mini Pet"

[sheets.main]
file = "sprites/mini.png"
frame_width = 32
frame_height = 32
directions = "1_flip"

[animations.idle]
sheet = "main"
row = 0
frames = 2
fps = 6.0

[animations.walk]
sheet = "main"
row = 1
frames = 2
fps = 10.0
"#;
        fs::write(dir.path().join("pack.toml"), toml_str).expect("write manifest");

        let pack = load_pack_from_dir(dir.path()).expect("load minimal pack");
        let (run_clip, speed_mult) = pack.resolve_clip(PetAction::Run);
        assert_eq!(run_clip.action, PetAction::Walk);
        assert!((speed_mult - 1.4).abs() < 1e-6);

        let sampled = pack.sample_frame(PetAction::Sleep, Direction8::West, true, 0.5);
        assert_eq!(sampled.resolved_action, PetAction::Idle);
        assert!(sampled.flip_x);

        // Verify premultiplied alpha invariant (rgb <= a for every pixel).
        for px in sampled.frame.premul_rgba.as_chunks::<4>().0 {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
        }
    }

    #[test]
    fn rejects_path_traversal_out_of_bounds_and_missing_required_animations() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join("sprites")).expect("mkdir");
        image::RgbaImage::new(32, 32)
            .save(dir.path().join("sprites/small.png"))
            .expect("save png");

        // 1. Path traversal in sheet file.
        let traversal = r#"
schema_version = 1
[meta]
id = "bad-path"
name = "Bad Path"
[sheets.main]
file = "../escape.png"
frame_width = 32
frame_height = 32
[animations.idle]
sheet = "main"
row = 0
frames = 1
fps = 6.0
[animations.walk]
sheet = "main"
row = 0
frames = 1
fps = 6.0
"#;
        fs::write(dir.path().join("pack.toml"), traversal).expect("write");
        assert!(matches!(
            load_pack_from_dir(dir.path()),
            Err(PackError::Validation(_))
        ));

        // 2. Out-of-bounds row on 32x32 sheet.
        let oob = r#"
schema_version = 1
[meta]
id = "bad-row"
name = "Bad Row"
[sheets.main]
file = "sprites/small.png"
frame_width = 32
frame_height = 32
[animations.idle]
sheet = "main"
row = 0
frames = 1
fps = 6.0
[animations.walk]
sheet = "main"
row = 5
frames = 1
fps = 6.0
"#;
        fs::write(dir.path().join("pack.toml"), oob).expect("write");
        assert!(matches!(
            load_pack_from_dir(dir.path()),
            Err(PackError::Validation(_))
        ));

        // 3. Missing mandatory `walk` animation.
        let missing_walk = r#"
schema_version = 1
[meta]
id = "no-walk"
name = "No Walk"
[sheets.main]
file = "sprites/small.png"
frame_width = 32
frame_height = 32
[animations.idle]
sheet = "main"
row = 0
frames = 1
fps = 6.0
"#;
        fs::write(dir.path().join("pack.toml"), missing_walk).expect("write");
        assert!(matches!(
            load_pack_from_dir(dir.path()),
            Err(PackError::Validation(_))
        ));
    }

    #[test]
    fn loads_valid_petpack_zip_and_blocks_zip_traversal_and_oversized_entry() {
        let dir = tempdir().expect("tempdir");

        // Export black cat to temp dir, then pack it into a .petpack zip archive.
        let src_dir = dir.path().join("src_cat");
        let exported = export_pack_template(BUILTIN_BLACK_CAT_ID, &src_dir).expect("export");
        let zip_path = dir.path().join("midnight.petpack");
        {
            let file = fs::File::create(&zip_path).expect("create zip");
            let mut zw = ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zw.start_file("midnight/pack.toml", opts).expect("entry");
            zw.write_all(&fs::read(&exported.manifest_path).expect("read"))
                .expect("write");
            zw.start_file("midnight/sprites/sheet.png", opts)
                .expect("entry");
            zw.write_all(&fs::read(&exported.sheet_path).expect("read"))
                .expect("write");
            zw.start_file("midnight/icon.png", opts).expect("entry");
            zw.write_all(&fs::read(&exported.icon_path).expect("read"))
                .expect("write");
            zw.finish().expect("finish");
        }

        let loaded = load_pack(&zip_path).expect("load .petpack archive");
        assert_eq!(loaded.id(), BUILTIN_BLACK_CAT_ID);
        assert!(loaded.icon.is_some());

        // Malicious zip with `../evil.txt` path traversal.
        let bad_zip = dir.path().join("evil.petpack");
        {
            let file = fs::File::create(&bad_zip).expect("create bad zip");
            let mut zw = ZipWriter::new(file);
            zw.start_file("../evil.txt", SimpleFileOptions::default())
                .expect("entry");
            zw.write_all(b"nope").expect("write");
            zw.finish().expect("finish");
        }
        assert!(matches!(
            load_pack_from_archive(&bad_zip),
            Err(PackError::Security(_))
        ));

        // Zip bomb guard: highly compressible zeros exceeding MAX_ENTRY_BYTES.
        let bomb_zip = dir.path().join("bomb.petpack");
        {
            let file = fs::File::create(&bomb_zip).expect("create bomb zip");
            let mut zw = ZipWriter::new(file);
            zw.start_file("huge.bin", SimpleFileOptions::default())
                .expect("entry");
            let chunk = vec![0u8; 1024 * 1024];
            for _ in 0..17 {
                zw.write_all(&chunk).expect("write zeros");
            }
            zw.finish().expect("finish");
        }
        assert!(matches!(
            load_pack_from_archive(&bomb_zip),
            Err(PackError::Security(_))
        ));
    }

    #[test]
    fn fallback_recovers_gracefully_when_external_pack_is_missing() {
        let missing = PathBuf::from("/nonexistent/petcursor/missing-pack");
        let (pack, err) = load_with_fallback(Some(&missing), BUILTIN_ORANGE_CAT_ID);
        assert!(err.is_some());
        assert_eq!(pack.id(), BUILTIN_ORANGE_CAT_ID);
    }

    #[test]
    fn validates_pixel_budget_and_multidir_sheet_bounds() {
        let manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("manifest");
        let mut dims = BTreeMap::new();
        // Single sheet exceeding 4096x4096 limit.
        dims.insert("main".to_string(), (5000, 5000));
        let issues = validate_sheet_bounds(&manifest, &dims);
        assert!(!issues.is_empty());

        // Three 4096x4096 sheets exceed MAX_PACK_PIXELS (32M px).
        let mut multi_dims = BTreeMap::new();
        multi_dims.insert("a".to_string(), (4096, 4096));
        multi_dims.insert("b".to_string(), (4096, 4096));
        let multi_issues = validate_sheet_bounds(&manifest, &multi_dims);
        assert!(multi_issues
            .iter()
            .any(|i| i.message.contains("exceeds budget")));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escaping_pack_root() {
        use std::os::unix::fs::symlink;

        let outside = tempdir().expect("outside dir");
        let secret_png = outside.path().join("outside.png");
        image::RgbaImage::new(32, 32)
            .save(&secret_png)
            .expect("save outside png");

        let pack_dir = tempdir().expect("pack dir");
        fs::create_dir_all(pack_dir.path().join("sprites")).expect("mkdir");
        symlink(&secret_png, pack_dir.path().join("sprites/sheet.png")).expect("symlink");

        let manifest = r#"
schema_version = 1
[meta]
id = "symlink-escape"
name = "Symlink Escape"
[sheets.main]
file = "sprites/sheet.png"
frame_width = 32
frame_height = 32
[animations.idle]
sheet = "main"
row = 0
frames = 1
fps = 6.0
[animations.walk]
sheet = "main"
row = 0
frames = 1
fps = 6.0
"#;
        fs::write(pack_dir.path().join("pack.toml"), manifest).expect("write manifest");
        assert!(matches!(
            load_pack_from_dir(pack_dir.path()),
            Err(PackError::Security(_))
        ));
    }
}
