use crate::atlas::{AnimationClip, LoadedPetPack, PackSummary, SpriteFrame};
use crate::builtin::{
    builtin_icon_png, builtin_manifest, builtin_pack, builtin_pack_ids, builtin_sheet_png,
    builtin_summaries, BUILTIN_BLACK_CAT_ID,
};
use crate::manifest::{
    is_valid_pack_id, validate_manifest, validate_relative_asset_path, validate_sheet_bounds,
    PackManifest, ValidationIssue, MAX_PACK_PIXELS, MAX_SHEET_DIMENSION,
};
use image::ImageReader;
use petxcursor_core::state_machine::PetAction;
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
        rig: manifest.rig,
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
    let manifest_path = dest_dir.join("pack.toml");
    let sprites_dir = dest_dir.join("sprites");
    let sheet_path = sprites_dir.join("sheet.png");
    let icon_path = dest_dir.join("icon.png");

    if manifest.rig.is_some() && manifest.animations.is_empty() {
        fs::create_dir_all(dest_dir).map_err(|source| PackError::Io {
            path: dest_dir.to_path_buf(),
            source,
        })?;
        let manifest_toml = match crate::builtin::builtin_v2_manifest_raw(pack_id) {
            Some(raw) => raw.to_string(),
            None => {
                toml::to_string_pretty(&manifest).map_err(|e| PackError::Archive(e.to_string()))?
            }
        };
        fs::write(&manifest_path, manifest_toml).map_err(|source| PackError::Io {
            path: manifest_path.clone(),
            source,
        })?;
        return Ok(ExportedTemplate {
            root_dir: dest_dir.to_path_buf(),
            manifest_path,
            sheet_path,
            icon_path,
        });
    }

    let sheet_png =
        builtin_sheet_png(pack_id).ok_or_else(|| PackError::UnknownBuiltin(pack_id.to_string()))?;
    let icon_png =
        builtin_icon_png(pack_id).ok_or_else(|| PackError::UnknownBuiltin(pack_id.to_string()))?;

    fs::create_dir_all(&sprites_dir).map_err(|source| PackError::Io {
        path: sprites_dir.clone(),
        source,
    })?;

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

/// Lists all built-in pet packs followed by valid custom packs discovered in `packs_dir`.
pub fn list_all_pack_summaries(packs_dir: Option<&Path>) -> Vec<PackSummary> {
    let mut list = builtin_summaries();
    let Some(dir) = packs_dir else {
        return list;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return list;
    };

    let mut custom = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let summary = if path.is_dir() && path.join("pack.toml").is_file() {
            scan_pack_summary(&path).ok()
        } else if path.is_file() && is_archive_extension(&path) {
            scan_archive_summary(&path).ok()
        } else {
            None
        };

        if let Some(summary) = summary {
            if !list
                .iter()
                .any(|existing| existing.meta.id == summary.meta.id)
                && !custom
                    .iter()
                    .any(|existing: &PackSummary| existing.meta.id == summary.meta.id)
            {
                custom.push(summary);
            }
        }
    }

    custom.sort_by(|a, b| a.meta.id.cmp(&b.meta.id));
    list.extend(custom);
    list
}

/// Quickly reads only `pack.toml` metadata from a `.petpack`/`.zip` archive without decoding sheets.
pub fn scan_archive_summary(path: &Path) -> Result<PackSummary, PackError> {
    let file = fs::File::open(path).map_err(|source| PackError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut archive = ZipArchive::new(file).map_err(|e| PackError::Archive(e.to_string()))?;

    let mut manifest_candidates: Vec<(String, Vec<u8>)> = Vec::new();
    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| PackError::Archive(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let normalized = validate_archive_entry_path(entry.name(), false)?;
        if normalized == "pack.toml"
            || (normalized.ends_with("/pack.toml") && normalized.matches('/').count() == 1)
        {
            let mut limited = (&mut entry).take(MAX_ENTRY_BYTES + 1);
            let mut buf = Vec::new();
            limited
                .read_to_end(&mut buf)
                .map_err(|e| PackError::Archive(e.to_string()))?;
            if (buf.len() as u64) > MAX_ENTRY_BYTES {
                return Err(PackError::Security(format!(
                    "archive entry '{normalized}' exceeds single-file uncompressed limit"
                )));
            }
            manifest_candidates.push((normalized, buf));
        }
    }

    let manifest_bytes = manifest_candidates
        .iter()
        .find(|(name, _)| name == "pack.toml")
        .map(|(_, b)| b)
        .or_else(|| {
            if manifest_candidates.len() == 1 {
                Some(&manifest_candidates[0].1)
            } else {
                None
            }
        })
        .ok_or_else(|| PackError::MissingAsset("pack.toml".to_string()))?;

    let manifest_str = std::str::from_utf8(manifest_bytes)
        .map_err(|e| PackError::Archive(format!("pack.toml is not valid UTF-8: {e}")))?;
    let manifest: PackManifest = toml::from_str(manifest_str)?;
    let issues = validate_manifest(&manifest);
    if !issues.is_empty() {
        return Err(PackError::Validation(issues));
    }

    Ok(PackSummary {
        meta: manifest.meta,
        builtin: false,
        source_path: Some(path.to_path_buf()),
        animation_count: manifest.animations.len(),
        rig: manifest.rig,
    })
}

/// Strictly validates a user-selected directory or `.petpack`/`.zip` archive and installs it
/// into `packs_dir/<meta.id>/`, atomically replacing any prior custom pack with the same ID.
pub fn import_pack_to_dir(source: &Path, packs_dir: &Path) -> Result<PackSummary, PackError> {
    let loaded = load_pack(source)?;
    let pack_id = loaded.id().to_string();

    if builtin_pack_ids().contains(&pack_id.as_str()) {
        return Err(PackError::Validation(vec![ValidationIssue::new(
            "meta.id",
            format!(
                "cannot overwrite built-in pack ID '{pack_id}'; change meta.id in pack.toml before importing"
            ),
            format!(
                "不能覆盖内置宠物包 ID '{pack_id}'，请先在 pack.toml 中修改 meta.id 后再导入"
            ),
        )]));
    }

    fs::create_dir_all(packs_dir).map_err(|err| PackError::Io {
        path: packs_dir.to_path_buf(),
        source: err,
    })?;

    let staging_name = format!(".import-{pack_id}-{}", std::process::id());
    let staging_dir = packs_dir.join(staging_name);
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir).map_err(|err| PackError::Io {
        path: staging_dir.clone(),
        source: err,
    })?;

    let install_result = if source.is_dir() {
        copy_validated_pack_dir(source, &loaded.manifest, &staging_dir)
    } else {
        extract_validated_pack_archive(source, &staging_dir)
    };

    if let Err(err) = install_result {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    let final_dir = packs_dir.join(&pack_id);
    if final_dir.exists() {
        fs::remove_dir_all(&final_dir).map_err(|err| {
            let _ = fs::remove_dir_all(&staging_dir);
            PackError::Io {
                path: final_dir.clone(),
                source: err,
            }
        })?;
    }

    fs::rename(&staging_dir, &final_dir).map_err(|err| {
        let _ = fs::remove_dir_all(&staging_dir);
        PackError::Io {
            path: final_dir.clone(),
            source: err,
        }
    })?;

    scan_pack_summary(&final_dir)
}

/// Removes an installed custom pack (unpacked directory or matching archive) from `packs_dir`.
/// Built-in pack IDs are protected and cannot be deleted.
pub fn delete_pack_from_dir(pack_id: &str, packs_dir: &Path) -> Result<(), PackError> {
    if builtin_pack_ids().contains(&pack_id) {
        return Err(PackError::Validation(vec![ValidationIssue::new(
            "meta.id",
            format!("cannot delete built-in pack '{pack_id}'"),
            format!("不能删除内置宠物包 '{pack_id}'"),
        )]));
    }
    if !is_valid_pack_id(pack_id) {
        return Err(PackError::Validation(vec![ValidationIssue::new(
            "meta.id",
            format!("invalid pack id '{pack_id}'"),
            format!("非法的宠物包 ID '{pack_id}'"),
        )]));
    }

    let entries = fs::read_dir(packs_dir).map_err(|source| PackError::Io {
        path: packs_dir.to_path_buf(),
        source,
    })?;
    let mut removed = false;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let matches = if file_type.is_dir() {
            path.file_name().and_then(|name| name.to_str()) == Some(pack_id)
                || scan_pack_summary(&path).is_ok_and(|summary| summary.meta.id == pack_id)
        } else if file_type.is_file() && is_archive_extension(&path) {
            scan_archive_summary(&path).is_ok_and(|summary| summary.meta.id == pack_id)
        } else {
            false
        };
        if !matches {
            continue;
        }
        let result = if file_type.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        result.map_err(|source| PackError::Io {
            path: path.clone(),
            source,
        })?;
        removed = true;
    }

    if !removed {
        return Err(PackError::Io {
            path: packs_dir.join(pack_id),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "custom pet pack not found"),
        });
    }
    Ok(())
}

/// Formats a `PackError` into user-readable localized diagnostic lines for the settings UI.
pub fn format_pack_error(err: &PackError, zh: bool) -> Vec<String> {
    match err {
        PackError::Validation(issues) => issues
            .iter()
            .map(|issue| {
                let msg = if zh {
                    &issue.message_zh
                } else {
                    &issue.message
                };
                format!("[{}] {}", issue.field, msg)
            })
            .collect(),
        PackError::ManifestParse(e) => {
            if zh {
                vec![format!("pack.toml 语法解析失败：{e}")]
            } else {
                vec![format!("Failed to parse pack.toml: {e}")]
            }
        }
        PackError::Security(msg) => {
            if zh {
                vec![format!("安全校验未通过：{msg}")]
            } else {
                vec![format!("Security validation failed: {msg}")]
            }
        }
        PackError::MissingAsset(asset) => {
            if zh {
                vec![format!("缺少必要资源文件：{asset}")]
            } else {
                vec![format!("Missing required asset: {asset}")]
            }
        }
        PackError::ImageDecode { asset, detail } => {
            if zh {
                vec![format!("图片 '{asset}' 解码失败：{detail}")]
            } else {
                vec![format!("Failed to decode image '{asset}': {detail}")]
            }
        }
        PackError::Archive(detail) => {
            if zh {
                vec![format!("压缩包读取失败：{detail}")]
            } else {
                vec![format!("Archive error: {detail}")]
            }
        }
        PackError::Io { path, source } => {
            if zh {
                vec![format!("文件读写错误（{}）：{source}", path.display())]
            } else {
                vec![format!("File I/O error ({}): {source}", path.display())]
            }
        }
        PackError::UnknownBuiltin(id) => {
            if zh {
                vec![format!("未知的内置宠物 ID：{id}")]
            } else {
                vec![format!("Unknown built-in pack ID: {id}")]
            }
        }
    }
}

fn is_archive_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("petpack") || ext.eq_ignore_ascii_case("zip"))
}

fn copy_validated_pack_dir(
    source: &Path,
    manifest: &PackManifest,
    dest_root: &Path,
) -> Result<(), PackError> {
    let canonical_root = fs::canonicalize(source).map_err(|err| PackError::Io {
        path: source.to_path_buf(),
        source: err,
    })?;

    let mut rel_files: Vec<String> = vec!["pack.toml".to_string()];
    for spec in manifest.sheets.values() {
        rel_files.push(normalize_rel_path(&spec.file));
    }
    for sound in manifest.sounds.values() {
        rel_files.push(normalize_rel_path(sound));
    }
    if resolve_safe_child(&canonical_root, "icon.png").is_ok() {
        rel_files.push("icon.png".to_string());
    }

    for rel in rel_files {
        let src_file = resolve_safe_child(&canonical_root, &rel)?;
        let bytes = read_bounded_file(&src_file, MAX_ENTRY_BYTES)?;
        let dst_file = dest_root.join(&rel);
        if let Some(parent) = dst_file.parent() {
            fs::create_dir_all(parent).map_err(|err| PackError::Io {
                path: parent.to_path_buf(),
                source: err,
            })?;
        }
        fs::write(&dst_file, bytes).map_err(|err| PackError::Io {
            path: dst_file,
            source: err,
        })?;
    }

    Ok(())
}

fn extract_validated_pack_archive(source: &Path, dest_root: &Path) -> Result<(), PackError> {
    let file = fs::File::open(source).map_err(|err| PackError::Io {
        path: source.to_path_buf(),
        source: err,
    })?;
    let mut archive = ZipArchive::new(file).map_err(|e| PackError::Archive(e.to_string()))?;

    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut total_uncompressed: u64 = 0;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| PackError::Archive(e.to_string()))?;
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

    let prefix = find_archive_root_prefix(&entries)?;
    for (key, bytes) in entries {
        let rel = if prefix.is_empty() {
            key.as_str()
        } else {
            let Some(stripped) = key.strip_prefix(&prefix) else {
                continue;
            };
            stripped
        };
        if rel.is_empty() {
            continue;
        }
        if let Err(issue) = validate_relative_asset_path(rel) {
            return Err(PackError::Security(issue.message));
        }
        let dst_file = dest_root.join(rel);
        if let Some(parent) = dst_file.parent() {
            fs::create_dir_all(parent).map_err(|err| PackError::Io {
                path: parent.to_path_buf(),
                source: err,
            })?;
        }
        fs::write(&dst_file, bytes).map_err(|err| PackError::Io {
            path: dst_file,
            source: err,
        })?;
    }

    Ok(())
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
    use petxcursor_core::Direction8;
    use std::io::Write;
    use tempfile::tempdir;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn write_rig_only_pack(root: &Path, id: &str) {
        fs::create_dir_all(root.join("sounds")).expect("mkdir sounds");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([217, 146, 66, 255]))
            .save(root.join("icon.png"))
            .expect("save icon");
        fs::write(root.join("sounds/squeak.wav"), b"RIFFdemo").expect("write sound");
        fs::write(
            root.join("pack.toml"),
            format!(
                r##"
schema_version = 1

[meta]
id = "{id}"
name = "Golden Hamster"
name_zh = "金丝熊"

[rig]
preset = "hamster"
fur = "#D99242"
rim = "#9A5B22"
eye = "#1B130D"
nose = "#E9969D"
secondary = "#FAF1E2"
inner_ear = "#F0C4BE"
cheek_blush = "#F2A6A0"
tail_shape = "pom"
voice = "squeak"

[sounds]
squeak = "sounds/squeak.wav"
"##
            ),
        )
        .expect("write manifest");
    }

    #[test]
    fn bundled_orange_cat_3d_example_loads() {
        let example = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.agents/skills/create-petpack/examples/orange-cat-3d");
        let pack = load_pack_from_dir(&example).expect("bundled orange cat 3d example loads");
        assert_eq!(pack.id(), "orange-cat-3d");
        assert_eq!(pack.manifest.meta.name, "Marmalade Cat (3D Example)");
        assert_eq!(
            pack.manifest.meta.name_zh.as_deref(),
            Some("小橘猫（3D 示例）")
        );
        assert!(pack.is_procedural());
        assert!(pack.clips.is_empty());
        let rig = pack.manifest.rig.as_ref().expect("rig spec");
        assert_eq!(rig.preset, crate::manifest::RigPreset::Cat);
        assert_eq!(rig.voice, Some(crate::manifest::RigVoice::Cat));
        assert_eq!(rig.pattern, Some(crate::manifest::CoatPattern::Tabby));
    }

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

        let v2_dir = tempdir().expect("tempdir");
        let v2_exported =
            export_pack_template(crate::builtin::BUILTIN_SCARF_PENGUIN_ID, v2_dir.path())
                .expect("export v2 builtin");
        assert!(v2_exported.manifest_path.is_file());
        assert!(!v2_exported.sheet_path.exists());
        let v2_reloaded = load_pack_from_dir(v2_dir.path()).expect("reload exported v2 builtin");
        assert_eq!(v2_reloaded.id(), crate::builtin::BUILTIN_SCARF_PENGUIN_ID);
        assert!(v2_reloaded.is_procedural());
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
        let missing = PathBuf::from("/nonexistent/petxcursor/missing-pack");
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

    #[test]
    fn import_pack_to_dir_validates_installs_and_lists_custom_packs() {
        let dir = tempdir().expect("tempdir");
        let packs_dir = dir.path().join("packs");

        // Built-in ID collision must be rejected with clear bilingual diagnostic.
        let builtin_export = dir.path().join("exported-black");
        export_pack_template(BUILTIN_BLACK_CAT_ID, &builtin_export).expect("export");
        let collision = import_pack_to_dir(&builtin_export, &packs_dir)
            .expect_err("builtin id overwrite must fail");
        let zh_lines = format_pack_error(&collision, true);
        let en_lines = format_pack_error(&collision, false);
        assert!(zh_lines.iter().any(|l| l.contains("meta.id")));
        assert!(en_lines.iter().any(|l| l.contains("meta.id")));

        // Rename meta.id -> custom-mochi-cat and import from directory.
        let toml_path = builtin_export.join("pack.toml");
        let updated = fs::read_to_string(&toml_path)
            .expect("read manifest")
            .replace(BUILTIN_BLACK_CAT_ID, "custom-mochi-cat");
        fs::write(&toml_path, updated).expect("rewrite manifest");

        let imported = import_pack_to_dir(&builtin_export, &packs_dir).expect("import dir pack");
        assert_eq!(imported.meta.id, "custom-mochi-cat");
        assert!(!imported.builtin);

        let all = list_all_pack_summaries(Some(&packs_dir));
        assert_eq!(all.len(), 11, "10 built-in pets + 1 custom imported pack");
        assert!(all.iter().any(|s| s.meta.id == "custom-mochi-cat"));

        // Also package into .petpack zip and re-import over existing custom pack cleanly.
        let archive_path = dir.path().join("mochi.petpack");
        {
            let file = fs::File::create(&archive_path).expect("create archive");
            let mut zw = ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zw.start_file("pack.toml", opts).expect("entry");
            zw.write_all(&fs::read(&toml_path).expect("read"))
                .expect("write");
            zw.start_file("sprites/sheet.png", opts).expect("entry");
            zw.write_all(&fs::read(builtin_export.join("sprites/sheet.png")).expect("read"))
                .expect("write");
            zw.start_file("icon.png", opts).expect("entry");
            zw.write_all(&fs::read(builtin_export.join("icon.png")).expect("read"))
                .expect("write");
            zw.finish().expect("finish");
        }
        let reimported = import_pack_to_dir(&archive_path, &packs_dir).expect("reimport archive");
        assert_eq!(reimported.meta.id, "custom-mochi-cat");
    }

    #[test]
    fn delete_pack_from_dir_removes_only_matching_custom_packs() {
        let dir = tempdir().expect("tempdir");
        let packs_dir = dir.path().join("packs");

        let builtin_export = dir.path().join("exported-black");
        export_pack_template(BUILTIN_BLACK_CAT_ID, &builtin_export).expect("export");
        let toml_path = builtin_export.join("pack.toml");
        let updated = fs::read_to_string(&toml_path)
            .expect("read manifest")
            .replace(BUILTIN_BLACK_CAT_ID, "custom-removable-cat");
        fs::write(&toml_path, updated).expect("rewrite manifest");
        import_pack_to_dir(&builtin_export, &packs_dir).expect("import dir pack");

        let installed_dir = packs_dir.join("custom-removable-cat");
        assert!(installed_dir.is_dir());

        let archive_path = packs_dir.join("custom-removable-cat.petpack");
        {
            let file = fs::File::create(&archive_path).expect("create archive");
            let mut zw = ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zw.start_file("pack.toml", opts).expect("entry");
            zw.write_all(&fs::read(&toml_path).expect("read"))
                .expect("write");
            zw.start_file("sprites/sheet.png", opts).expect("entry");
            zw.write_all(&fs::read(builtin_export.join("sprites/sheet.png")).expect("read"))
                .expect("write");
            zw.start_file("icon.png", opts).expect("entry");
            zw.write_all(&fs::read(builtin_export.join("icon.png")).expect("read"))
                .expect("write");
            zw.finish().expect("finish");
        }
        assert!(archive_path.is_file());

        assert!(matches!(
            delete_pack_from_dir(BUILTIN_BLACK_CAT_ID, &packs_dir),
            Err(PackError::Validation(_))
        ));
        assert!(matches!(
            delete_pack_from_dir("../escape", &packs_dir),
            Err(PackError::Validation(_))
        ));
        assert!(matches!(
            delete_pack_from_dir("missing-custom-pack", &packs_dir),
            Err(PackError::Io { .. })
        ));

        delete_pack_from_dir("custom-removable-cat", &packs_dir).expect("delete custom pack");
        assert!(!installed_dir.exists());
        assert!(!archive_path.exists());
        assert!(!list_all_pack_summaries(Some(&packs_dir))
            .iter()
            .any(|summary| summary.meta.id == "custom-removable-cat"));
    }

    #[test]
    fn rig_only_pack_loads_imports_lists_and_deletes() {
        let dir = tempdir().expect("tempdir");
        let source = dir.path().join("golden-hamster");
        write_rig_only_pack(&source, "custom-golden-hamster");

        let loaded = load_pack_from_dir(&source).expect("load rig-only dir");
        assert!(loaded.is_procedural());
        assert!(loaded.clips.is_empty());
        assert_eq!(loaded.total_pixels, 0);
        assert!(loaded.icon.is_some());
        assert_eq!(
            loaded.manifest.rig.as_ref().map(|rig| rig.preset),
            Some(crate::manifest::RigPreset::Hamster)
        );

        let summary = scan_pack_summary(&source).expect("scan rig-only dir");
        assert!(summary.is_procedural());
        assert!(summary.rig.is_some());

        let packs_dir = dir.path().join("packs");
        let imported = import_pack_to_dir(&source, &packs_dir).expect("import rig-only dir");
        assert_eq!(imported.meta.id, "custom-golden-hamster");
        assert!(imported.is_procedural());
        assert!(packs_dir.join("custom-golden-hamster/icon.png").is_file());
        assert!(packs_dir
            .join("custom-golden-hamster/sounds/squeak.wav")
            .is_file());

        let listed = list_all_pack_summaries(Some(&packs_dir));
        let listed_rig = listed
            .iter()
            .find(|summary| summary.meta.id == "custom-golden-hamster")
            .expect("listed rig-only pack");
        assert!(listed_rig.is_procedural());
        assert!(listed_rig.rig.is_some());

        delete_pack_from_dir("custom-golden-hamster", &packs_dir).expect("delete rig-only pack");
        assert!(!packs_dir.join("custom-golden-hamster").exists());
        assert!(!list_all_pack_summaries(Some(&packs_dir))
            .iter()
            .any(|summary| summary.meta.id == "custom-golden-hamster"));
    }

    #[test]
    fn rig_only_archive_loads_imports_and_lists() {
        let dir = tempdir().expect("tempdir");
        let source = dir.path().join("golden-hamster");
        write_rig_only_pack(&source, "custom-archive-hamster");
        let archive_path = dir.path().join("golden-hamster.petpack");
        {
            let file = fs::File::create(&archive_path).expect("create archive");
            let mut zw = ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            for rel in ["pack.toml", "icon.png", "sounds/squeak.wav"] {
                zw.start_file(rel, opts).expect("archive entry");
                zw.write_all(&fs::read(source.join(rel)).expect("read source"))
                    .expect("write archive entry");
            }
            zw.finish().expect("finish archive");
        }

        let loaded = load_pack_from_archive(&archive_path).expect("load rig-only archive");
        assert!(loaded.is_procedural());
        assert!(loaded.clips.is_empty());
        assert_eq!(loaded.total_pixels, 0);
        assert!(loaded.icon.is_some());

        let summary = scan_archive_summary(&archive_path).expect("scan rig-only archive");
        assert!(summary.is_procedural());

        let packs_dir = dir.path().join("packs");
        let imported =
            import_pack_to_dir(&archive_path, &packs_dir).expect("import rig-only archive");
        assert!(imported.is_procedural());
        assert!(packs_dir.join("custom-archive-hamster/icon.png").is_file());
        assert!(packs_dir
            .join("custom-archive-hamster/sounds/squeak.wav")
            .is_file());
        assert!(list_all_pack_summaries(Some(&packs_dir))
            .iter()
            .any(|summary| {
                summary.meta.id == "custom-archive-hamster" && summary.is_procedural()
            }));
        let installed_archive = packs_dir.join("custom-archive-hamster.petpack");
        fs::copy(&archive_path, &installed_archive).expect("install archive copy");
        delete_pack_from_dir("custom-archive-hamster", &packs_dir)
            .expect("delete rig-only directory and archive");
        assert!(!packs_dir.join("custom-archive-hamster").exists());
        assert!(!installed_archive.exists());
    }
}
