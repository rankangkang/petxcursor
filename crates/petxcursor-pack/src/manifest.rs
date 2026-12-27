use petxcursor_core::state_machine::PetAction;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path};

pub const PACK_SCHEMA_VERSION: u32 = 1;
pub const MAX_SHEET_DIMENSION: u32 = 4096;
pub const MAX_PACK_PIXELS: u64 = 32_000_000;

/// Root `pack.toml` schema for PetPack v1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackManifest {
    pub schema_version: u32,
    pub meta: PackMeta,
    #[serde(default)]
    pub display: DisplayConfig,
    #[serde(default)]
    pub follow: FollowConfig,
    #[serde(default)]
    pub cursor: CursorConfig,
    #[serde(default)]
    pub sheets: BTreeMap<String, SheetSpec>,
    #[serde(default)]
    pub animations: BTreeMap<String, AnimationSpec>,
    #[serde(default)]
    pub sounds: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackMeta {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub name_zh: Option<String>,
    #[serde(default)]
    pub author: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub license: String,
}

fn default_version() -> String {
    "1.0.0".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterMode {
    Nearest,
    #[default]
    Bilinear,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShadowConfig {
    pub enabled: bool,
    pub radius_x: f32,
    pub radius_y: f32,
    pub offset_y: f32,
    pub alpha: f32,
}

impl Default for ShadowConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            radius_x: 26.0,
            radius_y: 8.0,
            offset_y: 4.0,
            alpha: 0.16,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    pub scale: f32,
    pub filter: FilterMode,
    pub anchor: [f32; 2],
    pub shadow: ShadowConfig,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            scale: 1.0,
            filter: FilterMode::Bilinear,
            anchor: [0.5, 0.78],
            shadow: ShadowConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FollowConfig {
    pub paw_reach: f32,
    pub walk_speed_threshold: f32,
    pub run_speed_threshold: f32,
    pub sit_after_secs: f32,
    pub sleep_after_secs: f32,
}

impl Default for FollowConfig {
    fn default() -> Self {
        Self {
            paw_reach: 24.0,
            walk_speed_threshold: 24.0,
            run_speed_threshold: 220.0,
            sit_after_secs: 6.0,
            sleep_after_secs: 40.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CursorConfig {
    pub dot_radius: f32,
    pub dot_rim: f32,
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            dot_radius: 5.0,
            dot_rim: 2.5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DirectionMode {
    #[default]
    #[serde(rename = "1_flip")]
    OneFlip,
    #[serde(rename = "2_lr")]
    TwoLR,
    #[serde(rename = "4_dir")]
    FourDir,
    #[serde(rename = "8_dir")]
    EightDir,
}

impl DirectionMode {
    #[inline]
    pub const fn row_count(self) -> u32 {
        match self {
            Self::OneFlip => 1,
            Self::TwoLR => 2,
            Self::FourDir => 4,
            Self::EightDir => 8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetSpec {
    pub file: String,
    pub frame_width: u32,
    pub frame_height: u32,
    #[serde(default)]
    pub directions: DirectionMode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimationSpec {
    pub sheet: String,
    pub row: u32,
    pub frames: u32,
    pub fps: f32,
    #[serde(rename = "loop", default = "default_loop")]
    pub loop_anim: bool,
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub sound: Option<String>,
}

fn default_loop() -> bool {
    true
}

/// Structured validation diagnostic carrying both English and Chinese messages for UI/CLI reporting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub field: String,
    pub message: String,
    pub message_zh: String,
}

impl ValidationIssue {
    pub fn new(
        field: impl Into<String>,
        message: impl Into<String>,
        message_zh: impl Into<String>,
    ) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
            message_zh: message_zh.into(),
        }
    }
}

impl fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {} ({})", self.field, self.message, self.message_zh)
    }
}

/// Validates that a relative path inside a pet pack cannot traverse above root or point to an absolute path.
pub fn validate_relative_asset_path(raw: &str) -> Result<(), ValidationIssue> {
    if raw.trim().is_empty() {
        return Err(ValidationIssue::new(
            "path",
            "asset path must not be empty",
            "资源路径不能为空",
        ));
    }
    if raw.contains('\0') {
        return Err(ValidationIssue::new(
            "path",
            "asset path contains NUL byte",
            "资源路径包含非法空字节",
        ));
    }
    if raw.contains('\\') {
        return Err(ValidationIssue::new(
            "path",
            format!("asset path '{raw}' must use '/' separators"),
            format!("资源路径 '{raw}' 必须使用 '/' 分隔符"),
        ));
    }
    if raw.starts_with('/') || (raw.len() >= 2 && raw.as_bytes()[1] == b':') {
        return Err(ValidationIssue::new(
            "path",
            format!("asset path '{raw}' must be relative, not absolute"),
            format!("资源路径 '{raw}' 必须为相对路径，禁止绝对路径"),
        ));
    }

    let path = Path::new(raw);
    let mut normal_count = 0usize;
    for comp in path.components() {
        match comp {
            Component::Normal(_) => normal_count += 1,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ValidationIssue::new(
                    "path",
                    format!("asset path '{raw}' escapes pack root"),
                    format!("资源路径 '{raw}' 存在路径穿越风险"),
                ));
            }
        }
    }
    if normal_count == 0 {
        return Err(ValidationIssue::new(
            "path",
            format!("asset path '{raw}' does not reference a file"),
            format!("资源路径 '{raw}' 未指向具体文件"),
        ));
    }
    Ok(())
}

/// Validates the logical structure and fields of a `PackManifest` (before image dimensions are checked).
pub fn validate_manifest(manifest: &PackManifest) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    if manifest.schema_version != PACK_SCHEMA_VERSION {
        issues.push(ValidationIssue::new(
            "schema_version",
            format!(
                "unsupported schema_version {} (expected {})",
                manifest.schema_version, PACK_SCHEMA_VERSION
            ),
            format!(
                "不支持的 schema_version {}（仅支持 {}）",
                manifest.schema_version, PACK_SCHEMA_VERSION
            ),
        ));
    }

    // meta.id validation: non-empty, <= 64 chars, only [a-z0-9-_].
    let id = &manifest.meta.id;
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
    {
        issues.push(ValidationIssue::new(
            "meta.id",
            format!("invalid pack id '{id}': must be 1..=64 chars matching [a-z0-9-_]"),
            format!("非法的宠物包 ID '{id}'：仅允许 1–64 位小写字母、数字、'-' 或 '_'"),
        ));
    }

    if manifest.meta.name.trim().is_empty() {
        issues.push(ValidationIssue::new(
            "meta.name",
            "meta.name must not be empty",
            "meta.name 不能为空",
        ));
    }

    // Display parameters.
    if !manifest.display.scale.is_finite()
        || manifest.display.scale <= 0.1
        || manifest.display.scale > 8.0
    {
        issues.push(ValidationIssue::new(
            "display.scale",
            "display.scale must be within (0.1, 8.0]",
            "display.scale 必须在 (0.1, 8.0] 范围内",
        ));
    }
    for (idx, a) in manifest.display.anchor.iter().enumerate() {
        if !a.is_finite() || *a < 0.0 || *a > 1.0 {
            issues.push(ValidationIssue::new(
                format!("display.anchor[{idx}]"),
                "anchor coordinates must be in [0.0, 1.0]",
                "锚点坐标必须在 [0.0, 1.0] 范围内",
            ));
        }
    }
    let sh = &manifest.display.shadow;
    if !sh.radius_x.is_finite()
        || sh.radius_x < 0.0
        || !sh.radius_y.is_finite()
        || sh.radius_y < 0.0
        || !sh.offset_y.is_finite()
        || !sh.alpha.is_finite()
        || !(0.0..=1.0).contains(&sh.alpha)
    {
        issues.push(ValidationIssue::new(
            "display.shadow",
            "invalid shadow parameters",
            "阴影参数无效（半径需非负、透明度需在 [0, 1] 内）",
        ));
    }

    // Follow parameters.
    let f = &manifest.follow;
    if !f.paw_reach.is_finite() || f.paw_reach < 0.0 {
        issues.push(ValidationIssue::new(
            "follow.paw_reach",
            "paw_reach must be non-negative",
            "follow.paw_reach 必须为非负数",
        ));
    }
    if !f.walk_speed_threshold.is_finite()
        || f.walk_speed_threshold < 0.0
        || !f.run_speed_threshold.is_finite()
        || f.run_speed_threshold < f.walk_speed_threshold
    {
        issues.push(ValidationIssue::new(
            "follow.speed_threshold",
            "run_speed_threshold must be >= walk_speed_threshold >= 0",
            "奔跑速度阈值必须大于等于行走速度阈值且非负",
        ));
    }
    if !f.sit_after_secs.is_finite()
        || f.sit_after_secs <= 0.0
        || !f.sleep_after_secs.is_finite()
        || f.sleep_after_secs < f.sit_after_secs
    {
        issues.push(ValidationIssue::new(
            "follow.idle_timers",
            "sleep_after_secs must be >= sit_after_secs > 0",
            "入睡静置时间必须大于等于坐下静置时间且为正数",
        ));
    }

    // Cursor parameters.
    if !manifest.cursor.dot_radius.is_finite() || manifest.cursor.dot_radius <= 0.0 {
        issues.push(ValidationIssue::new(
            "cursor.dot_radius",
            "dot_radius must be positive",
            "cursor.dot_radius 必须为正数",
        ));
    }
    if !manifest.cursor.dot_rim.is_finite() || manifest.cursor.dot_rim < 0.0 {
        issues.push(ValidationIssue::new(
            "cursor.dot_rim",
            "dot_rim must be non-negative",
            "cursor.dot_rim 必须为非负数",
        ));
    }

    // Sheets.
    if manifest.sheets.is_empty() {
        issues.push(ValidationIssue::new(
            "sheets",
            "at least one sprite sheet must be declared",
            "至少需要声明一张精灵图（[sheets.*]）",
        ));
    }
    for (name, spec) in &manifest.sheets {
        if let Err(mut issue) = validate_relative_asset_path(&spec.file) {
            issue.field = format!("sheets.{name}.file");
            issues.push(issue);
        }
        if spec.frame_width == 0 || spec.frame_width > MAX_SHEET_DIMENSION {
            issues.push(ValidationIssue::new(
                format!("sheets.{name}.frame_width"),
                format!("frame_width must be in 1..={MAX_SHEET_DIMENSION}"),
                format!("frame_width 必须在 1..={MAX_SHEET_DIMENSION} 范围内"),
            ));
        }
        if spec.frame_height == 0 || spec.frame_height > MAX_SHEET_DIMENSION {
            issues.push(ValidationIssue::new(
                format!("sheets.{name}.frame_height"),
                format!("frame_height must be in 1..={MAX_SHEET_DIMENSION}"),
                format!("frame_height 必须在 1..={MAX_SHEET_DIMENSION} 范围内"),
            ));
        }
    }

    // Sounds.
    for (name, file) in &manifest.sounds {
        if let Err(mut issue) = validate_relative_asset_path(file) {
            issue.field = format!("sounds.{name}");
            issues.push(issue);
        }
    }

    // Mandatory animations: only `idle` and `walk` are required.
    for required in ["idle", "walk"] {
        if !manifest.animations.contains_key(required) {
            issues.push(ValidationIssue::new(
                format!("animations.{required}"),
                format!("required animation '{required}' is missing"),
                format!("缺少必填动作 '{required}'"),
            ));
        }
    }

    // Per-animation validation.
    for (anim_name, anim) in &manifest.animations {
        if anim_name.parse::<PetAction>().is_err() {
            issues.push(ValidationIssue::new(
                format!("animations.{anim_name}"),
                format!("unknown animation action '{anim_name}'"),
                format!("未知动作名称 '{anim_name}'"),
            ));
        }
        if !manifest.sheets.contains_key(&anim.sheet) {
            issues.push(ValidationIssue::new(
                format!("animations.{anim_name}.sheet"),
                format!("references undeclared sheet '{}'", anim.sheet),
                format!("引用了未声明的精灵图 '{}'", anim.sheet),
            ));
        }
        if anim.frames == 0 {
            issues.push(ValidationIssue::new(
                format!("animations.{anim_name}.frames"),
                "frames must be >= 1",
                "帧数 frames 必须 >= 1",
            ));
        }
        if !anim.fps.is_finite() || anim.fps <= 0.0 || anim.fps > 120.0 {
            issues.push(ValidationIssue::new(
                format!("animations.{anim_name}.fps"),
                "fps must be within (0, 120]",
                "帧率 fps 必须在 (0, 120] 范围内",
            ));
        }
        if let Some(next) = &anim.next {
            if next.parse::<PetAction>().is_err() {
                issues.push(ValidationIssue::new(
                    format!("animations.{anim_name}.next"),
                    format!("unknown next action '{next}'"),
                    format!("next 指向未知动作 '{next}'"),
                ));
            }
        }
        if let Some(sound) = &anim.sound {
            if !manifest.sounds.contains_key(sound) {
                issues.push(ValidationIssue::new(
                    format!("animations.{anim_name}.sound"),
                    format!("references undeclared sound '{sound}'"),
                    format!("引用了未声明的音效 '{sound}'"),
                ));
            }
        }
    }

    issues
}

/// Validates decoded sheet pixel dimensions, total pack pixel budget, and animation row/frame bounds.
pub fn validate_sheet_bounds(
    manifest: &PackManifest,
    sheet_dims: &BTreeMap<String, (u32, u32)>,
) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    let mut total_pixels: u64 = 0;

    for (name, &(w, h)) in sheet_dims {
        if w == 0 || h == 0 || w > MAX_SHEET_DIMENSION || h > MAX_SHEET_DIMENSION {
            issues.push(ValidationIssue::new(
                format!("sheets.{name}"),
                format!(
                    "sheet dimensions {w}x{h} exceed maximum {MAX_SHEET_DIMENSION}x{MAX_SHEET_DIMENSION}"
                ),
                format!(
                    "精灵图尺寸 {w}x{h} 超出上限 {MAX_SHEET_DIMENSION}x{MAX_SHEET_DIMENSION}"
                ),
            ));
        }
        total_pixels = total_pixels.saturating_add((w as u64).saturating_mul(h as u64));
    }

    if total_pixels > MAX_PACK_PIXELS {
        issues.push(ValidationIssue::new(
            "sheets",
            format!("total pack pixels {total_pixels} exceeds budget {MAX_PACK_PIXELS}"),
            format!("宠物包总像素数 {total_pixels} 超出内存预算上限 {MAX_PACK_PIXELS}"),
        ));
    }

    for (anim_name, anim) in &manifest.animations {
        let Some(sheet) = manifest.sheets.get(&anim.sheet) else {
            continue;
        };
        let Some(&(img_w, img_h)) = sheet_dims.get(&anim.sheet) else {
            continue;
        };

        let required_w = (anim.frames as u64).saturating_mul(sheet.frame_width as u64);
        let required_rows = (anim.row as u64).saturating_add(sheet.directions.row_count() as u64);
        let required_h = required_rows.saturating_mul(sheet.frame_height as u64);

        if required_w > img_w as u64 {
            issues.push(ValidationIssue::new(
                format!("animations.{anim_name}.frames"),
                format!(
                    "animation needs width {required_w}px ({} frames * {}px) but sheet '{}' is {img_w}px wide",
                    anim.frames, sheet.frame_width, anim.sheet
                ),
                format!(
                    "动作 '{anim_name}' 所需宽度 {required_w}px 超出精灵图 '{}' 宽度 {img_w}px",
                    anim.sheet
                ),
            ));
        }
        if required_h > img_h as u64 {
            issues.push(ValidationIssue::new(
                format!("animations.{anim_name}.row"),
                format!(
                    "animation rows {}..{} need height {required_h}px but sheet '{}' is {img_h}px tall",
                    anim.row, required_rows, anim.sheet
                ),
                format!(
                    "动作 '{anim_name}' 所需行范围 {}..{}（{required_h}px）超出精灵图 '{}' 高度 {img_h}px",
                    anim.row, required_rows, anim.sheet
                ),
            ));
        }
    }

    issues
}
