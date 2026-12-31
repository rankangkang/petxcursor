use petxcursor_core::state_machine::PetAction;
pub use petxcursor_core::{RigArchetype, TorsoShape, WalkStance};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path};

pub const PACK_SCHEMA_VERSION: u32 = 1;
pub const PACK_SCHEMA_VERSION_V2: u32 = 2;
pub const MAX_SHEET_DIMENSION: u32 = 4096;
pub const MAX_PACK_PIXELS: u64 = 32_000_000;
#[allow(clippy::approx_constant)]
const PART_MOTION_PHASE_LIMIT: f32 = 6.2832;

pub(crate) fn is_valid_pack_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigPreset {
    #[default]
    Cat,
    Shiba,
    Mameshiba,
    Hamster,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EarShape {
    Pointed,
    Shiba,
    Round,
    Long,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TailShape {
    Cat,
    Shiba,
    Pom,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoatPattern {
    Solid,
    Tabby,
    Tuxedo,
    Calico,
    Urajiro,
    ShibaBlack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigVoice {
    Cat,
    Dog,
    Squeak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoseStyle {
    #[default]
    Default,
    None,
    Button,
    Beak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EyeStyle {
    #[default]
    Default,
    Cartoon,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RigFaceSpec {
    #[serde(default)]
    pub eye_az: Option<f32>,
    #[serde(default)]
    pub eye_el: Option<f32>,
    #[serde(default)]
    pub eye_style: Option<EyeStyle>,
    #[serde(default)]
    pub eye_aspect: Option<f32>,
    #[serde(default)]
    pub nose_style: Option<NoseStyle>,
    #[serde(default)]
    pub nose_scale: Option<f32>,
    #[serde(default)]
    pub mouth_el: Option<f32>,
    #[serde(default)]
    pub whiskers: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigBone {
    Head,
    Chest,
    Pelvis,
    Tail,
    LegFl,
    LegFr,
    LegBl,
    LegBr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartBlendMode {
    #[default]
    Fused,
    Solid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartShape {
    #[default]
    Ellipsoid,
    CapsuleChain,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct PartMotionSpec {
    /// Oscillation frequency multiplier (`0.25..=6.0`, default `1.0`).
    #[serde(default)]
    pub freq: Option<f32>,
    /// Phase offset in radians (`-6.2832..=6.2832`, default `0.0`).
    #[serde(default)]
    pub phase_offset: Option<f32>,
    /// Sinusoidal bone-local translation sway `[dx, dy, dz]` (`|v| <= 8.0`).
    #[serde(default)]
    pub sway: Option<[f32; 3]>,
    /// Sinusoidal tip flap/swing `[dx, dy, dz]` (`|v| <= 12.0`, applied to `end` of `CapsuleChain`, or shifts `Ellipsoid`).
    #[serde(default)]
    pub flap: Option<[f32; 3]>,
    /// Extra amplitude multiplier scaled by movement speed (`0.0..=3.0`, default `1.0`).
    #[serde(default)]
    pub speed_gain: Option<f32>,
    /// Invert phase on mirrored X copy (`false` = symmetric wing flap; `true` = alternating wiggle).
    #[serde(default)]
    pub anti_phase: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigPartSpec {
    pub bone: RigBone,
    #[serde(default)]
    pub mode: PartBlendMode,
    #[serde(default)]
    pub shape: PartShape,
    pub pos: [f32; 3],
    pub radii: [f32; 3],
    #[serde(default)]
    pub end: Option<[f32; 3]>,
    #[serde(default)]
    pub end_scale: Option<f32>,
    #[serde(default)]
    pub segments: Option<u8>,
    #[serde(default)]
    pub melt: Option<f32>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub rim: Option<String>,
    #[serde(default)]
    pub motion: Option<PartMotionSpec>,
    #[serde(default)]
    pub mirror_x: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkingTarget {
    Head,
    Body,
    Tail,
    Legs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkingShape {
    #[default]
    Ellipsoid,
    Band,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkingAxis {
    X,
    #[default]
    Y,
    Z,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigMarkingSpec {
    pub target: MarkingTarget,
    #[serde(default)]
    pub shape: MarkingShape,
    pub color: String,
    #[serde(default)]
    pub pos: [f32; 3],
    #[serde(default)]
    pub radii: [f32; 3],
    #[serde(default)]
    pub axis: Option<MarkingAxis>,
    #[serde(default)]
    pub min: Option<f32>,
    #[serde(default)]
    pub max: Option<f32>,
    #[serde(default)]
    pub softness: Option<f32>,
    #[serde(default)]
    pub mirror_x: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RigSpec {
    #[serde(default)]
    pub preset: RigPreset,
    #[serde(default)]
    pub voice: Option<RigVoice>,
    #[serde(default)]
    pub skull_radii: Option<[f32; 3]>,
    #[serde(default)]
    pub head_scale: Option<f32>,
    #[serde(default)]
    pub body_chub: Option<f32>,
    #[serde(default)]
    pub leg_plump: Option<f32>,
    #[serde(default)]
    pub ear_shape: Option<EarShape>,
    #[serde(default)]
    pub ear_height: Option<f32>,
    #[serde(default)]
    pub tail_shape: Option<TailShape>,
    #[serde(default)]
    pub tail_len: Option<f32>,
    #[serde(default)]
    pub tail_r0: Option<f32>,
    #[serde(default)]
    pub tail_r1: Option<f32>,
    #[serde(default)]
    pub has_muzzle: Option<bool>,
    #[serde(default)]
    pub pattern: Option<CoatPattern>,
    #[serde(default)]
    pub fur: Option<String>,
    #[serde(default)]
    pub rim: Option<String>,
    #[serde(default)]
    pub eye: Option<String>,
    #[serde(default)]
    pub lid: Option<String>,
    #[serde(default)]
    pub pupil: Option<String>,
    #[serde(default)]
    pub eye_r: Option<f32>,
    #[serde(default)]
    pub eye_w: Option<f32>,
    #[serde(default)]
    pub nose: Option<String>,
    #[serde(default)]
    pub inner_ear: Option<String>,
    #[serde(default)]
    pub stripe: Option<String>,
    #[serde(default)]
    pub secondary: Option<String>,
    #[serde(default)]
    pub tertiary: Option<String>,
    #[serde(default)]
    pub mouth: Option<String>,
    #[serde(default)]
    pub maro_dots: Option<bool>,
    #[serde(default)]
    pub cheek_blush: Option<String>,
    #[serde(default)]
    pub archetype: Option<RigArchetype>,
    #[serde(default)]
    pub walk_stance: Option<WalkStance>,
    #[serde(default)]
    pub cheek_puff: Option<f32>,
    #[serde(default)]
    pub torso_pear: Option<f32>,
    #[serde(default)]
    pub torso_shape: Option<TorsoShape>,
    #[serde(default)]
    pub leg_scale: Option<f32>,
    #[serde(default)]
    pub hide_front_limbs: Option<bool>,
    #[serde(default)]
    pub face: Option<RigFaceSpec>,
    #[serde(default)]
    pub parts: Vec<RigPartSpec>,
    #[serde(default)]
    pub markings: Vec<RigMarkingSpec>,
}

/// Parses `#RRGGBB` (opaque) or `#RRGGBBAA` hex colors with case-insensitive digits.
pub fn parse_hex_rgba(raw: &str) -> Option<[u8; 4]> {
    let hex = raw.strip_prefix('#')?;
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |start: usize| u8::from_str_radix(&hex[start..start + 2], 16).ok();
    Some([
        channel(0)?,
        channel(2)?,
        channel(4)?,
        if hex.len() == 8 { channel(6)? } else { 255 },
    ])
}

/// Root `pack.toml` schema for PetPack v1 and v2.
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<RigSpec>,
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

fn validate_rig_number(
    issues: &mut Vec<ValidationIssue>,
    field: &str,
    value: Option<f32>,
    min: f32,
    max: f32,
) {
    let Some(value) = value else {
        return;
    };
    if !value.is_finite() || !(min..=max).contains(&value) {
        issues.push(ValidationIssue::new(
            field,
            format!("{field} must be finite and within [{min}, {max}]"),
            format!("{field} 必须为有限数且在 [{min}, {max}] 范围内"),
        ));
    }
}

fn validate_rig_color(issues: &mut Vec<ValidationIssue>, field: &str, value: Option<&str>) {
    let Some(value) = value else {
        return;
    };
    if parse_hex_rgba(value).is_none() {
        issues.push(ValidationIssue::new(
            field,
            format!("{field} must be a #RRGGBB or #RRGGBBAA hex color"),
            format!("{field} 必须为 #RRGGBB 或 #RRGGBBAA 十六进制颜色"),
        ));
    }
}

fn validate_v2_rig_face(issues: &mut Vec<ValidationIssue>, rig: &RigSpec) {
    let Some(face) = &rig.face else {
        return;
    };
    for (field, value, min, max) in [
        ("rig.face.eye_az", face.eye_az, 0.15, 0.90),
        ("rig.face.eye_el", face.eye_el, -0.35, 0.55),
        ("rig.face.eye_aspect", face.eye_aspect, 0.5, 2.0),
        ("rig.face.nose_scale", face.nose_scale, 0.4, 2.2),
        ("rig.face.mouth_el", face.mouth_el, -0.55, 0.15),
    ] {
        validate_rig_number(issues, field, value, min, max);
    }
}

fn validate_v2_rig_parts(issues: &mut Vec<ValidationIssue>, rig: &RigSpec) {
    if rig.parts.len() > 16 {
        issues.push(ValidationIssue::new(
            "rig.parts",
            format!(
                "rig.parts supports at most 16 entries (got {})",
                rig.parts.len()
            ),
            format!("rig.parts 最多支持 16 项（当前 {} 项）", rig.parts.len()),
        ));
    }

    let mut expanded_parts = 0usize;
    let mut expanded_ellipsoids = 0usize;
    for (idx, part) in rig.parts.iter().enumerate() {
        let copies = if part.mirror_x { 2 } else { 1 };
        expanded_parts = expanded_parts.saturating_add(copies);
        let part_ellipsoids = if part.shape == PartShape::CapsuleChain {
            usize::from(part.segments.unwrap_or(4))
        } else {
            1
        };
        expanded_ellipsoids =
            expanded_ellipsoids.saturating_add(copies.saturating_mul(part_ellipsoids));

        for (axis, value) in part.pos.iter().enumerate() {
            validate_rig_number(
                issues,
                &format!("rig.parts[{idx}].pos[{axis}]"),
                Some(*value),
                -45.0,
                45.0,
            );
        }
        for (axis, value) in part.radii.iter().enumerate() {
            validate_rig_number(
                issues,
                &format!("rig.parts[{idx}].radii[{axis}]"),
                Some(*value),
                0.5,
                28.0,
            );
        }
        if let Some(end) = part.end {
            for (axis, value) in end.iter().enumerate() {
                validate_rig_number(
                    issues,
                    &format!("rig.parts[{idx}].end[{axis}]"),
                    Some(*value),
                    -45.0,
                    45.0,
                );
            }
        } else if part.shape == PartShape::CapsuleChain {
            issues.push(ValidationIssue::new(
                format!("rig.parts[{idx}].end"),
                "CapsuleChain parts require end coordinates",
                "CapsuleChain 部件必须提供 end 终点坐标",
            ));
        }
        if let Some(segments) = part.segments {
            if !(2..=6).contains(&segments) {
                issues.push(ValidationIssue::new(
                    format!("rig.parts[{idx}].segments"),
                    "segments must be within [2, 6]",
                    "segments 必须在 [2, 6] 范围内",
                ));
            }
        }
        validate_rig_number(
            issues,
            &format!("rig.parts[{idx}].end_scale"),
            part.end_scale,
            0.15,
            2.0,
        );
        validate_rig_number(
            issues,
            &format!("rig.parts[{idx}].melt"),
            part.melt,
            0.0,
            10.0,
        );
        match (&part.mode, part.color.as_deref()) {
            (PartBlendMode::Solid, None) => {
                issues.push(ValidationIssue::new(
                    format!("rig.parts[{idx}].color"),
                    "Solid parts require a #RRGGBB or #RRGGBBAA color",
                    "Solid 部件必须提供 #RRGGBB 或 #RRGGBBAA 颜色",
                ));
            }
            (_, Some(color)) => {
                validate_rig_color(issues, &format!("rig.parts[{idx}].color"), Some(color))
            }
            _ => {}
        }
        validate_rig_color(
            issues,
            &format!("rig.parts[{idx}].rim"),
            part.rim.as_deref(),
        );
        if let Some(motion) = part.motion {
            let motion_field = format!("rig.parts[{idx}].motion");
            validate_rig_number(
                issues,
                &format!("{motion_field}.freq"),
                motion.freq,
                0.25,
                6.0,
            );
            validate_rig_number(
                issues,
                &format!("{motion_field}.phase_offset"),
                motion.phase_offset,
                -PART_MOTION_PHASE_LIMIT,
                PART_MOTION_PHASE_LIMIT,
            );
            if let Some(sway) = motion.sway {
                for (axis, value) in sway.into_iter().enumerate() {
                    validate_rig_number(
                        issues,
                        &format!("{motion_field}.sway[{axis}]"),
                        Some(value),
                        -8.0,
                        8.0,
                    );
                }
            }
            if let Some(flap) = motion.flap {
                for (axis, value) in flap.into_iter().enumerate() {
                    validate_rig_number(
                        issues,
                        &format!("{motion_field}.flap[{axis}]"),
                        Some(value),
                        -12.0,
                        12.0,
                    );
                }
            }
            validate_rig_number(
                issues,
                &format!("{motion_field}.speed_gain"),
                motion.speed_gain,
                0.0,
                3.0,
            );
        }
    }

    if expanded_parts > 24 {
        issues.push(ValidationIssue::new(
            "rig.parts",
            format!("expanded part count {expanded_parts} exceeds limit 24"),
            format!("镜像展开后的部件数量 {expanded_parts} 超出上限 24"),
        ));
    }
    if expanded_ellipsoids > 64 {
        issues.push(ValidationIssue::new(
            "rig.parts",
            format!("expanded extra ellipsoid count {expanded_ellipsoids} exceeds limit 64"),
            format!("镜像展开后的附加椭球数量 {expanded_ellipsoids} 超出上限 64"),
        ));
    }
}

fn validate_v2_rig_markings(issues: &mut Vec<ValidationIssue>, rig: &RigSpec) {
    if rig.markings.len() > 16 {
        issues.push(ValidationIssue::new(
            "rig.markings",
            format!(
                "rig.markings supports at most 16 entries (got {})",
                rig.markings.len()
            ),
            format!(
                "rig.markings 最多支持 16 项（当前 {} 项）",
                rig.markings.len()
            ),
        ));
    }
    let expanded: usize = rig
        .markings
        .iter()
        .map(|marking| if marking.mirror_x { 2 } else { 1 })
        .fold(0usize, usize::saturating_add);
    if expanded > 24 {
        issues.push(ValidationIssue::new(
            "rig.markings",
            format!("expanded marking count {expanded} exceeds limit 24"),
            format!("镜像展开后的纹饰数量 {expanded} 超出上限 24"),
        ));
    }

    for (idx, marking) in rig.markings.iter().enumerate() {
        validate_rig_color(
            issues,
            &format!("rig.markings[{idx}].color"),
            Some(marking.color.as_str()),
        );
        validate_rig_number(
            issues,
            &format!("rig.markings[{idx}].softness"),
            marking.softness,
            0.02,
            0.6,
        );
        match marking.shape {
            MarkingShape::Ellipsoid => {
                for (axis, value) in marking.pos.iter().enumerate() {
                    validate_rig_number(
                        issues,
                        &format!("rig.markings[{idx}].pos[{axis}]"),
                        Some(*value),
                        -2.5,
                        2.5,
                    );
                }
                for (axis, value) in marking.radii.iter().enumerate() {
                    validate_rig_number(
                        issues,
                        &format!("rig.markings[{idx}].radii[{axis}]"),
                        Some(*value),
                        0.05,
                        3.0,
                    );
                }
            }
            MarkingShape::Band => {
                if marking.min.is_none() {
                    issues.push(ValidationIssue::new(
                        format!("rig.markings[{idx}].min"),
                        "Band markings require min",
                        "Band 纹饰必须提供 min",
                    ));
                }
                if marking.max.is_none() {
                    issues.push(ValidationIssue::new(
                        format!("rig.markings[{idx}].max"),
                        "Band markings require max",
                        "Band 纹饰必须提供 max",
                    ));
                }
                validate_rig_number(
                    issues,
                    &format!("rig.markings[{idx}].min"),
                    marking.min,
                    -2.0,
                    2.0,
                );
                validate_rig_number(
                    issues,
                    &format!("rig.markings[{idx}].max"),
                    marking.max,
                    -2.0,
                    2.0,
                );
                if let (Some(min), Some(max)) = (marking.min, marking.max) {
                    if min.is_finite() && max.is_finite() && min >= max {
                        issues.push(ValidationIssue::new(
                            format!("rig.markings[{idx}].min"),
                            "Band markings require min < max",
                            "Band 纹饰必须满足 min < max",
                        ));
                    }
                }
            }
        }
    }
}

/// Validates the logical structure and fields of a `PackManifest` (before image dimensions are checked).
pub fn validate_manifest(manifest: &PackManifest) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    if manifest.schema_version != PACK_SCHEMA_VERSION
        && manifest.schema_version != PACK_SCHEMA_VERSION_V2
    {
        issues.push(ValidationIssue::new(
            "schema_version",
            format!(
                "unsupported schema_version {} (expected {} or {})",
                manifest.schema_version, PACK_SCHEMA_VERSION, PACK_SCHEMA_VERSION_V2
            ),
            format!(
                "不支持的 schema_version {}（仅支持 {} 或 {}）",
                manifest.schema_version, PACK_SCHEMA_VERSION, PACK_SCHEMA_VERSION_V2
            ),
        ));
    }

    // meta.id validation: non-empty, <= 64 chars, only [a-z0-9-_].
    let id = &manifest.meta.id;
    if !is_valid_pack_id(id) {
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

    if let Some(rig) = &manifest.rig {
        if manifest.schema_version == PACK_SCHEMA_VERSION {
            for (field, present) in [
                ("rig.cheek_puff", rig.cheek_puff.is_some()),
                ("rig.torso_pear", rig.torso_pear.is_some()),
                ("rig.torso_shape", rig.torso_shape.is_some()),
                ("rig.leg_scale", rig.leg_scale.is_some()),
                ("rig.hide_front_limbs", rig.hide_front_limbs.is_some()),
                ("rig.ear_shape", rig.ear_shape == Some(EarShape::None)),
                ("rig.face", rig.face.is_some()),
                ("rig.parts", !rig.parts.is_empty()),
                ("rig.markings", !rig.markings.is_empty()),
            ] {
                if present {
                    issues.push(ValidationIssue::new(
                        field,
                        format!("{field} requires schema_version = {PACK_SCHEMA_VERSION_V2}"),
                        format!("{field} 需要设置 schema_version = {PACK_SCHEMA_VERSION_V2}"),
                    ));
                }
            }
            if let Some(archetype) = rig.archetype {
                let label = if archetype == RigArchetype::Floater {
                    "rig.archetype = \"floater\""
                } else {
                    "rig.archetype"
                };
                issues.push(ValidationIssue::new(
                    "rig.archetype",
                    format!("{label} requires schema_version = {PACK_SCHEMA_VERSION_V2}"),
                    format!("{label} 需要设置 schema_version = {PACK_SCHEMA_VERSION_V2}"),
                ));
            }
            if let Some(stance) = rig.walk_stance {
                let label = match stance {
                    WalkStance::Float => "rig.walk_stance = \"float\"",
                    WalkStance::Bounce => "rig.walk_stance = \"bounce\"",
                    WalkStance::Scurry | WalkStance::Biped => "rig.walk_stance",
                };
                issues.push(ValidationIssue::new(
                    "rig.walk_stance",
                    format!("{label} requires schema_version = {PACK_SCHEMA_VERSION_V2}"),
                    format!("{label} 需要设置 schema_version = {PACK_SCHEMA_VERSION_V2}"),
                ));
            }
            for (idx, part) in rig.parts.iter().enumerate() {
                if part.motion.is_some() {
                    let field = format!("rig.parts[{idx}].motion");
                    issues.push(ValidationIssue::new(
                        field.clone(),
                        format!("{field} requires schema_version = {PACK_SCHEMA_VERSION_V2}"),
                        format!("{field} 需要设置 schema_version = {PACK_SCHEMA_VERSION_V2}"),
                    ));
                }
            }
        }
        if let Some(radii) = rig.skull_radii {
            for (idx, value) in radii.into_iter().enumerate() {
                validate_rig_number(
                    &mut issues,
                    &format!("rig.skull_radii[{idx}]"),
                    Some(value),
                    14.0,
                    36.0,
                );
            }
        }
        for (field, value, min, max) in [
            ("rig.head_scale", rig.head_scale, 0.55, 1.25),
            ("rig.body_chub", rig.body_chub, 0.75, 1.40),
            ("rig.leg_plump", rig.leg_plump, 0.0, 2.5),
            ("rig.ear_height", rig.ear_height, 5.0, 34.0),
            ("rig.tail_len", rig.tail_len, 0.0, 64.0),
            ("rig.tail_r0", rig.tail_r0, 1.0, 10.0),
            ("rig.tail_r1", rig.tail_r1, 0.5, 10.0),
            ("rig.eye_r", rig.eye_r, 2.5, 8.5),
            ("rig.eye_w", rig.eye_w, 0.8, 3.5),
        ] {
            validate_rig_number(&mut issues, field, value, min, max);
        }
        if manifest.schema_version == PACK_SCHEMA_VERSION_V2 {
            for (field, value, min, max) in [
                ("rig.cheek_puff", rig.cheek_puff, 0.0, 1.5),
                ("rig.torso_pear", rig.torso_pear, 0.0, 1.5),
                ("rig.leg_scale", rig.leg_scale, 0.35, 1.4),
            ] {
                validate_rig_number(&mut issues, field, value, min, max);
            }
            validate_v2_rig_face(&mut issues, rig);
            validate_v2_rig_parts(&mut issues, rig);
            validate_v2_rig_markings(&mut issues, rig);
        }
        for (field, value) in [
            ("rig.fur", rig.fur.as_deref()),
            ("rig.rim", rig.rim.as_deref()),
            ("rig.eye", rig.eye.as_deref()),
            ("rig.lid", rig.lid.as_deref()),
            ("rig.pupil", rig.pupil.as_deref()),
            ("rig.nose", rig.nose.as_deref()),
            ("rig.inner_ear", rig.inner_ear.as_deref()),
            ("rig.stripe", rig.stripe.as_deref()),
            ("rig.secondary", rig.secondary.as_deref()),
            ("rig.tertiary", rig.tertiary.as_deref()),
            ("rig.mouth", rig.mouth.as_deref()),
            ("rig.cheek_blush", rig.cheek_blush.as_deref()),
        ] {
            validate_rig_color(&mut issues, field, value);
        }
    }

    // Sheets.
    if manifest.sheets.is_empty() && manifest.rig.is_none() {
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

    // Sprite packs require `idle` and `walk`; procedural `[rig]` packs do not.
    if manifest.rig.is_none() {
        for required in ["idle", "walk"] {
            if !manifest.animations.contains_key(required) {
                issues.push(ValidationIssue::new(
                    format!("animations.{required}"),
                    format!("required animation '{required}' is missing"),
                    format!("缺少必填动作 '{required}'"),
                ));
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::{builtin_manifest, BUILTIN_BLACK_CAT_ID};

    #[test]
    fn parse_hex_rgba_supports_rgb_rgba_and_rejects_malformed() {
        assert_eq!(parse_hex_rgba("#D99242"), Some([0xD9, 0x92, 0x42, 0xFF]));
        assert_eq!(parse_hex_rgba("#d99242a6"), Some([0xD9, 0x92, 0x42, 0xA6]));
        for invalid in ["", "#fff", "D99242", "#GG0000", "#1234567", "#123456789"] {
            assert_eq!(parse_hex_rgba(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn rig_only_manifest_validates_and_declared_sheets_still_validate() {
        let mut manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        manifest.rig = Some(RigSpec {
            preset: RigPreset::Hamster,
            fur: Some("#D99242".to_string()),
            cheek_blush: Some("#F2A6A0FF".to_string()),
            ..RigSpec::default()
        });
        manifest.sheets.clear();
        manifest.animations.clear();
        assert!(validate_manifest(&manifest).is_empty());

        manifest.animations.insert(
            "idle".to_string(),
            AnimationSpec {
                sheet: "main".to_string(),
                row: 0,
                frames: 1,
                fps: 6.0,
                loop_anim: true,
                next: None,
                sound: None,
            },
        );
        let issues = validate_manifest(&manifest);
        assert!(issues
            .iter()
            .any(|issue| issue.field == "animations.idle.sheet"));
    }

    #[test]
    fn invalid_rig_numbers_and_colors_produce_bilingual_issues() {
        let mut manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        manifest.rig = Some(RigSpec {
            skull_radii: Some([13.9, 36.1, 20.0]),
            head_scale: Some(1.26),
            body_chub: Some(0.74),
            leg_plump: Some(-0.01),
            ear_height: Some(34.1),
            tail_len: Some(64.1),
            tail_r0: Some(0.99),
            tail_r1: Some(10.1),
            eye_r: Some(8.6),
            eye_w: Some(3.6),
            fur: Some("#GG0000".to_string()),
            rim: Some("#12345".to_string()),
            eye: Some("D99242".to_string()),
            lid: Some("#".to_string()),
            pupil: Some("#1234567".to_string()),
            nose: Some("#123456789".to_string()),
            inner_ear: Some("#12345G".to_string()),
            stripe: Some("#-12345".to_string()),
            secondary: Some(" #D99242".to_string()),
            tertiary: Some("#D9924".to_string()),
            mouth: Some(String::new()),
            cheek_blush: Some("#F2A6A0II".to_string()),
            ..RigSpec::default()
        });

        let issues = validate_manifest(&manifest);
        let fields: Vec<&str> = issues.iter().map(|issue| issue.field.as_str()).collect();
        for expected in [
            "rig.skull_radii[0]",
            "rig.skull_radii[1]",
            "rig.head_scale",
            "rig.body_chub",
            "rig.leg_plump",
            "rig.ear_height",
            "rig.tail_len",
            "rig.tail_r0",
            "rig.tail_r1",
            "rig.eye_r",
            "rig.eye_w",
            "rig.fur",
            "rig.rim",
            "rig.eye",
            "rig.lid",
            "rig.pupil",
            "rig.nose",
            "rig.inner_ear",
            "rig.stripe",
            "rig.secondary",
            "rig.tertiary",
            "rig.mouth",
            "rig.cheek_blush",
        ] {
            assert!(fields.contains(&expected), "missing issue for {expected}");
        }
        assert!(!fields.contains(&"rig.skull_radii[2]"));
        assert!(issues.iter().all(|issue| {
            !issue.message.is_empty()
                && !issue.message_zh.is_empty()
                && issue.message != issue.message_zh
        }));

        manifest.rig.as_mut().expect("rig").head_scale = Some(f32::NAN);
        let nonfinite = validate_manifest(&manifest);
        assert!(nonfinite
            .iter()
            .any(|issue| issue.field == "rig.head_scale"));
    }

    #[test]
    fn v1_rejects_v2_rig_fields_with_schema_upgrade_hint() {
        let mut manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        manifest.rig = Some(RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            walk_stance: Some(WalkStance::Biped),
            cheek_puff: Some(0.8),
            torso_pear: Some(0.6),
            leg_scale: Some(0.75),
            ..RigSpec::default()
        });

        let issues = validate_manifest(&manifest);
        let fields: Vec<&str> = issues.iter().map(|issue| issue.field.as_str()).collect();
        for expected in [
            "rig.archetype",
            "rig.walk_stance",
            "rig.cheek_puff",
            "rig.torso_pear",
            "rig.leg_scale",
        ] {
            assert!(fields.contains(&expected), "missing issue for {expected}");
        }
        assert!(issues.iter().all(|issue| {
            issue.message.contains("schema_version = 2")
                && issue.message_zh.contains("schema_version = 2")
        }));
    }

    #[test]
    fn v2_accepts_v2_rig_fields_and_validates_their_ranges() {
        let mut manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        manifest.schema_version = PACK_SCHEMA_VERSION_V2;
        manifest.rig = Some(RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            walk_stance: Some(WalkStance::Scurry),
            cheek_puff: Some(1.5),
            torso_pear: Some(0.0),
            leg_scale: Some(1.4),
            ..RigSpec::default()
        });
        assert!(validate_manifest(&manifest).is_empty());

        let rig = manifest.rig.as_mut().expect("rig");
        rig.cheek_puff = Some(-0.01);
        rig.torso_pear = Some(1.51);
        rig.leg_scale = Some(0.34);
        let issues = validate_manifest(&manifest);
        let fields: Vec<&str> = issues.iter().map(|issue| issue.field.as_str()).collect();
        for expected in ["rig.cheek_puff", "rig.torso_pear", "rig.leg_scale"] {
            assert!(fields.contains(&expected), "missing issue for {expected}");
        }
        assert!(issues.iter().all(|issue| {
            !issue.message.is_empty()
                && !issue.message_zh.is_empty()
                && issue.message != issue.message_zh
        }));

        let rig = manifest.rig.as_mut().expect("rig");
        rig.cheek_puff = Some(1.5);
        rig.torso_pear = Some(0.0);
        rig.leg_scale = Some(1.4);
        manifest.schema_version = PACK_SCHEMA_VERSION_V2 + 1;
        let unsupported = validate_manifest(&manifest);
        let schema_issue = unsupported
            .iter()
            .find(|issue| issue.field == "schema_version")
            .expect("unsupported schema issue");
        assert!(schema_issue.message.contains("1 or 2"));
        assert!(schema_issue.message_zh.contains("1 或 2"));
    }

    #[test]
    fn hide_front_limbs_is_v2_only_and_roundtrips() {
        let mut manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        manifest.rig = Some(RigSpec {
            hide_front_limbs: Some(true),
            ..RigSpec::default()
        });

        let issues = validate_manifest(&manifest);
        let issue = issues
            .iter()
            .find(|issue| issue.field == "rig.hide_front_limbs")
            .expect("v1 should reject hide_front_limbs");
        assert!(issue.message.contains("schema_version = 2"));
        assert!(issue.message_zh.contains("schema_version = 2"));

        manifest.schema_version = PACK_SCHEMA_VERSION_V2;
        assert!(validate_manifest(&manifest).is_empty());

        let parsed: PackManifest = toml::from_str(
            r##"
schema_version = 2

[meta]
id = "test-hide-front-limbs"
name = "Hide Front Limbs"

[rig]
hide_front_limbs = true
"##,
        )
        .expect("parse hide_front_limbs");
        assert_eq!(parsed.rig.expect("rig").hide_front_limbs, Some(true));
    }

    fn valid_v2_phase2_rig() -> RigSpec {
        RigSpec {
            ear_shape: Some(EarShape::None),
            face: Some(RigFaceSpec {
                eye_az: Some(0.5),
                eye_el: Some(0.1),
                eye_style: None,
                eye_aspect: None,
                nose_style: Some(NoseStyle::Beak),
                nose_scale: Some(1.2),
                mouth_el: Some(-0.2),
                whiskers: Some(true),
            }),
            parts: vec![
                RigPartSpec {
                    bone: RigBone::Head,
                    mode: PartBlendMode::Fused,
                    shape: PartShape::Ellipsoid,
                    pos: [4.0, 6.0, 2.0],
                    radii: [3.0, 4.0, 2.5],
                    end: None,
                    end_scale: None,
                    segments: None,
                    melt: Some(2.5),
                    color: None,
                    rim: None,
                    motion: None,
                    mirror_x: true,
                },
                RigPartSpec {
                    bone: RigBone::LegFl,
                    mode: PartBlendMode::Solid,
                    shape: PartShape::CapsuleChain,
                    pos: [0.0, 0.0, 0.0],
                    radii: [2.0, 2.0, 2.0],
                    end: Some([0.0, 0.0, 12.0]),
                    end_scale: Some(0.7),
                    segments: Some(4),
                    melt: None,
                    color: Some("#D94A3A".to_string()),
                    rim: Some("#7A1F1A".to_string()),
                    motion: None,
                    mirror_x: true,
                },
            ],
            markings: vec![
                RigMarkingSpec {
                    target: MarkingTarget::Head,
                    shape: MarkingShape::Ellipsoid,
                    color: "#202020".to_string(),
                    pos: [0.5, 0.2, 0.8],
                    radii: [0.3, 0.25, 0.2],
                    axis: None,
                    min: None,
                    max: None,
                    softness: Some(0.1),
                    mirror_x: true,
                },
                RigMarkingSpec {
                    target: MarkingTarget::Body,
                    shape: MarkingShape::Band,
                    color: "#202020AA".to_string(),
                    pos: [0.0, 0.0, 0.0],
                    radii: [0.0, 0.0, 0.0],
                    axis: Some(MarkingAxis::Z),
                    min: Some(0.2),
                    max: Some(0.8),
                    softness: Some(0.12),
                    mirror_x: false,
                },
            ],
            ..RigSpec::default()
        }
    }

    #[test]
    fn v1_rejects_phase2_rig_fields_with_schema_upgrade_hint() {
        let mut manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        manifest.rig = Some(valid_v2_phase2_rig());

        let issues = validate_manifest(&manifest);
        let fields: Vec<&str> = issues.iter().map(|issue| issue.field.as_str()).collect();
        for expected in ["rig.ear_shape", "rig.face", "rig.parts", "rig.markings"] {
            assert!(fields.contains(&expected), "missing issue for {expected}");
        }
        assert!(issues.iter().all(|issue| {
            issue.message.contains("schema_version = 2")
                && issue.message_zh.contains("schema_version = 2")
        }));
    }

    #[test]
    fn v2_accepts_valid_face_parts_and_markings() {
        let mut manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        manifest.schema_version = PACK_SCHEMA_VERSION_V2;
        manifest.rig = Some(valid_v2_phase2_rig());
        assert_eq!(validate_manifest(&manifest), Vec::new());
    }

    #[test]
    fn v2_phase2_toml_roundtrip_uses_snake_case() {
        let manifest: PackManifest = toml::from_str(
            r##"
schema_version = 2

[meta]
id = "test-phase2"
name = "Phase 2"

[rig]
ear_shape = "none"

[rig.face]
nose_style = "beak"
nose_scale = 1.25
whiskers = true

[[rig.parts]]
bone = "leg_fl"
mode = "solid"
shape = "capsule_chain"
pos = [0.0, 0.0, 0.0]
radii = [2.0, 2.0, 2.0]
end = [0.0, 0.0, 10.0]
segments = 4
end_scale = 0.7
color = "#D94A3A"
mirror_x = true

[[rig.markings]]
target = "body"
shape = "band"
color = "#202020"
axis = "z"
min = 0.25
max = 0.75
"##,
        )
        .expect("parse phase2 manifest");
        assert_eq!(validate_manifest(&manifest), Vec::new());
        let rig = manifest.rig.clone().expect("rig");
        assert_eq!(rig.ear_shape, Some(EarShape::None));
        let face = rig.face.expect("face");
        assert_eq!(face.nose_style, Some(NoseStyle::Beak));
        assert_eq!(face.nose_scale, Some(1.25));
        assert_eq!(face.whiskers, Some(true));
        assert_eq!(rig.parts[0].bone, RigBone::LegFl);
        assert_eq!(rig.parts[0].mode, PartBlendMode::Solid);
        assert_eq!(rig.parts[0].shape, PartShape::CapsuleChain);
        assert_eq!(rig.parts[0].end_scale, Some(0.7));
        assert!(rig.parts[0].mirror_x);
        assert_eq!(rig.markings[0].target, MarkingTarget::Body);
        assert_eq!(rig.markings[0].shape, MarkingShape::Band);
        assert_eq!(rig.markings[0].axis, Some(MarkingAxis::Z));
        assert_eq!(rig.markings[0].min, Some(0.25));
        assert_eq!(rig.markings[0].max, Some(0.75));
    }

    #[test]
    fn v2_rejects_invalid_phase2_face_parts_and_markings() {
        let mut manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        manifest.schema_version = PACK_SCHEMA_VERSION_V2;
        let mut rig = valid_v2_phase2_rig();
        let face = rig.face.as_mut().expect("face");
        face.eye_az = Some(0.14);
        face.eye_el = Some(0.56);
        face.nose_scale = Some(0.39);
        face.mouth_el = Some(0.16);

        let part = &mut rig.parts[0];
        part.pos = [46.0, -46.0, 0.0];
        part.radii = [0.49, 28.1, 2.0];
        part.segments = Some(1);
        part.end_scale = Some(0.14);
        part.melt = Some(10.1);

        let part = &mut rig.parts[1];
        part.end = None;
        part.color = None;
        part.rim = Some("#XYZ".to_string());

        rig.markings[0].color = "#GG0000".to_string();
        rig.markings[0].pos = [2.6, -2.6, 0.0];
        rig.markings[0].radii = [0.04, 3.1, 0.2];
        rig.markings[0].softness = Some(0.61);

        rig.markings[1].min = Some(0.8);
        rig.markings[1].max = Some(0.2);
        rig.markings[1].softness = Some(0.01);

        manifest.rig = Some(rig);
        let issues = validate_manifest(&manifest);
        let fields: Vec<&str> = issues.iter().map(|issue| issue.field.as_str()).collect();
        for expected in [
            "rig.face.eye_az",
            "rig.face.eye_el",
            "rig.face.nose_scale",
            "rig.face.mouth_el",
            "rig.parts[0].pos[0]",
            "rig.parts[0].pos[1]",
            "rig.parts[0].radii[0]",
            "rig.parts[0].radii[1]",
            "rig.parts[0].segments",
            "rig.parts[0].end_scale",
            "rig.parts[0].melt",
            "rig.parts[1].end",
            "rig.parts[1].color",
            "rig.parts[1].rim",
            "rig.markings[0].color",
            "rig.markings[0].pos[0]",
            "rig.markings[0].pos[1]",
            "rig.markings[0].radii[0]",
            "rig.markings[0].radii[1]",
            "rig.markings[0].softness",
            "rig.markings[1].min",
            "rig.markings[1].softness",
        ] {
            assert!(fields.contains(&expected), "missing issue for {expected}");
        }
        assert!(issues.iter().any(
            |issue| issue.field == "rig.markings[1].min" && issue.message.contains("min < max")
        ));
        assert!(issues.iter().all(|issue| {
            !issue.message.is_empty()
                && !issue.message_zh.is_empty()
                && issue.message != issue.message_zh
        }));
    }

    #[test]
    fn v2_enforces_phase2_part_and_marking_count_limits() {
        let mut manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        manifest.schema_version = PACK_SCHEMA_VERSION_V2;
        let mut rig = valid_v2_phase2_rig();

        let mut fused = rig.parts[0].clone();
        fused.shape = PartShape::Ellipsoid;
        fused.mirror_x = false;
        rig.parts = vec![fused.clone(); 17];
        manifest.rig = Some(rig.clone());
        let issues = validate_manifest(&manifest);
        assert!(issues
            .iter()
            .any(|issue| issue.field == "rig.parts" && issue.message.contains("16")));

        rig.parts = vec![fused.clone(); 13];
        for part in &mut rig.parts {
            part.mirror_x = true;
        }
        manifest.rig = Some(rig.clone());
        let issues = validate_manifest(&manifest);
        assert!(issues.iter().any(
            |issue| issue.field == "rig.parts" && issue.message.contains("expanded part count")
        ));

        rig.parts = vec![
            RigPartSpec {
                shape: PartShape::CapsuleChain,
                end: Some([0.0, 0.0, 10.0]),
                segments: Some(6),
                mirror_x: true,
                ..fused.clone()
            };
            6
        ];
        manifest.rig = Some(rig.clone());
        let issues = validate_manifest(&manifest);
        assert!(issues
            .iter()
            .any(|issue| issue.field == "rig.parts" && issue.message.contains("ellipsoid count")));

        let mut marking = rig.markings[0].clone();
        marking.mirror_x = false;
        rig.markings = vec![marking.clone(); 17];
        manifest.rig = Some(rig.clone());
        let issues = validate_manifest(&manifest);
        assert!(issues
            .iter()
            .any(|issue| issue.field == "rig.markings" && issue.message.contains("16")));

        rig.markings = vec![marking; 13];
        for marking in &mut rig.markings {
            marking.mirror_x = true;
        }
        manifest.rig = Some(rig);
        let issues = validate_manifest(&manifest);
        assert!(issues.iter().any(|issue| issue.field == "rig.markings"
            && issue.message.contains("expanded marking count")));
    }

    #[test]
    fn v1_rejects_floater_stances_and_part_motion_with_upgrade_hints() {
        let mut manifest = builtin_manifest(BUILTIN_BLACK_CAT_ID).expect("builtin manifest");
        manifest.rig = Some(RigSpec {
            archetype: Some(RigArchetype::Floater),
            walk_stance: Some(WalkStance::Float),
            parts: vec![RigPartSpec {
                bone: RigBone::Head,
                mode: PartBlendMode::Fused,
                shape: PartShape::Ellipsoid,
                pos: [0.0, 5.0, 0.0],
                radii: [2.0, 3.0, 2.0],
                end: None,
                end_scale: None,
                segments: None,
                melt: None,
                color: None,
                rim: None,
                motion: Some(PartMotionSpec::default()),
                mirror_x: false,
            }],
            ..RigSpec::default()
        });
        let issues = validate_manifest(&manifest);
        let fields: Vec<&str> = issues.iter().map(|issue| issue.field.as_str()).collect();
        for expected in [
            "rig.archetype",
            "rig.walk_stance",
            "rig.parts",
            "rig.parts[0].motion",
        ] {
            assert!(fields.contains(&expected), "missing issue for {expected}");
        }
        assert!(issues.iter().any(|issue| {
            issue.field == "rig.archetype"
                && issue.message.contains("floater")
                && issue.message_zh.contains("schema_version = 2")
        }));
        assert!(issues.iter().any(|issue| {
            issue.field == "rig.walk_stance"
                && issue.message.contains("float")
                && issue.message_zh.contains("schema_version = 2")
        }));
        assert!(issues.iter().all(|issue| {
            !issue.message.is_empty()
                && !issue.message_zh.is_empty()
                && (issue.field == "rig.parts"
                    || (issue.message.contains("schema_version = 2")
                        && issue.message_zh.contains("schema_version = 2")))
        }));

        manifest.schema_version = PACK_SCHEMA_VERSION_V2;
        manifest.rig.as_mut().expect("rig").walk_stance = Some(WalkStance::Bounce);
        assert_eq!(validate_manifest(&manifest), Vec::new());
    }

    #[test]
    fn v2_roundtrips_part_motion_and_validates_numeric_ranges() {
        let manifest: PackManifest = toml::from_str(
            r##"
schema_version = 2

[meta]
id = "test-phase3-floater"
name = "Phase 3 Floater"

[rig]
preset = "hamster"
archetype = "floater"
walk_stance = "bounce"

[[rig.parts]]
bone = "head"
mode = "solid"
shape = "capsule_chain"
pos = [0.0, 20.0, 0.0]
radii = [2.5, 2.5, 2.5]
end = [0.0, 31.0, 0.0]
segments = 3
color = "#4AAE60"

[rig.parts.motion]
freq = 2.5
phase_offset = -0.5
sway = [1.0, -2.0, 0.5]
flap = [3.0, 4.0, -5.0]
speed_gain = 2.0
anti_phase = true
"##,
        )
        .expect("parse phase3 manifest");
        assert_eq!(validate_manifest(&manifest), Vec::new());
        let rig = manifest.rig.clone().expect("rig");
        assert_eq!(rig.archetype, Some(RigArchetype::Floater));
        assert_eq!(rig.walk_stance, Some(WalkStance::Bounce));
        let motion = rig.parts[0].motion.expect("part motion");
        assert_eq!(motion.freq, Some(2.5));
        assert_eq!(motion.phase_offset, Some(-0.5));
        assert_eq!(motion.sway, Some([1.0, -2.0, 0.5]));
        assert_eq!(motion.flap, Some([3.0, 4.0, -5.0]));
        assert_eq!(motion.speed_gain, Some(2.0));
        assert!(motion.anti_phase);

        let mut invalid = manifest.clone();
        let rig = invalid.rig.as_mut().expect("rig");
        rig.walk_stance = Some(WalkStance::Float);
        rig.parts[0].motion = Some(PartMotionSpec {
            freq: Some(0.24),
            phase_offset: Some(6.3),
            sway: Some([8.1, -8.1, 0.0]),
            flap: Some([12.1, 0.0, -12.1]),
            speed_gain: Some(3.1),
            anti_phase: false,
        });
        let issues = validate_manifest(&invalid);
        let fields: Vec<&str> = issues.iter().map(|issue| issue.field.as_str()).collect();
        for expected in [
            "rig.parts[0].motion.freq",
            "rig.parts[0].motion.phase_offset",
            "rig.parts[0].motion.sway[0]",
            "rig.parts[0].motion.sway[1]",
            "rig.parts[0].motion.flap[0]",
            "rig.parts[0].motion.flap[2]",
            "rig.parts[0].motion.speed_gain",
        ] {
            assert!(fields.contains(&expected), "missing issue for {expected}");
        }
        assert!(issues.iter().all(|issue| {
            !issue.message.is_empty()
                && !issue.message_zh.is_empty()
                && issue.message != issue.message_zh
        }));
        let rig = invalid.rig.as_mut().expect("rig");
        rig.parts[0].motion.as_mut().expect("motion").freq = Some(f32::NAN);
        assert!(validate_manifest(&invalid)
            .iter()
            .any(|issue| issue.field == "rig.parts[0].motion.freq"));
    }

    #[test]
    fn torso_shape_eye_style_and_eye_aspect_validate_strictly() {
        let v1: PackManifest = toml::from_str(
            r##"
schema_version = 1

[meta]
id = "egg-v1-reject"
name = "Egg v1 Reject"

[rig]
torso_shape = "egg"
"##,
        )
        .expect("parse v1 torso_shape manifest");
        assert!(validate_manifest(&v1)
            .iter()
            .any(|issue| issue.field == "rig.torso_shape"));

        let parsed: PackManifest = toml::from_str(
            r##"
schema_version = 2

[meta]
id = "egg-cartoon-test"
name = "Egg Cartoon"

[rig]
preset = "hamster"
archetype = "critter"
walk_stance = "biped"
torso_shape = "egg"

[rig.face]
eye_style = "cartoon"
eye_aspect = 1.48
"##,
        )
        .expect("parse egg cartoon manifest");
        assert_eq!(validate_manifest(&parsed), Vec::new());
        let rig = parsed.rig.clone().expect("rig");
        assert_eq!(rig.torso_shape, Some(TorsoShape::Egg));
        let face = rig.face.expect("face");
        assert_eq!(face.eye_style, Some(EyeStyle::Cartoon));
        assert_eq!(face.eye_aspect, Some(1.48));

        for bad in [0.49, 2.01, f32::NAN, f32::INFINITY] {
            let mut invalid = parsed.clone();
            invalid
                .rig
                .as_mut()
                .expect("rig")
                .face
                .as_mut()
                .expect("face")
                .eye_aspect = Some(bad);
            assert!(
                validate_manifest(&invalid)
                    .iter()
                    .any(|issue| issue.field == "rig.face.eye_aspect"),
                "expected eye_aspect rejection for {bad}"
            );
        }
    }
}
