//! Real-time 60 FPS procedural 3D cat vector renderer (`JA.CatRig` in `app.js`):
//! 3D ellipsoid covariance projection, floor contact flattening, analytical depth
//! occlusion (`depth_at`), 8-11 layer analytical ground shadow, 48-dir support-function
//! 2D SDF with smooth-min fusion & ear-tip-masked binomial blur, dual Marching Squares +
//! quadratic Bézier sticker border & fur silhouette, depth-tested tapered internal creases,
//! and 3D surface-projected tabby stripes / tuxedo bib / calico patches.

use std::f64::consts::FRAC_1_SQRT_2;
use std::sync::Arc;

use petxcursor_core::controller::{COS_ELEV, SIN_ELEV};
use petxcursor_core::pose::{clamp_f64, mix_f64, smoothstep_f64, CatPose};
use petxcursor_core::{RigArchetype, TorsoShape, WalkStance};
use petxcursor_pack::{
    parse_hex_rgba, CoatPattern, EarShape, EyeStyle, MarkingAxis, MarkingShape, MarkingTarget,
    NoseStyle, PackSummary, PartBlendMode, PartMotionSpec, PartShape, RigBone, RigFaceSpec,
    RigMarkingSpec, RigPartSpec, RigPreset, RigSpec, RigVoice, TailShape,
};
use tiny_skia::{Color, FillRule, Mask, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::rig3d_fx::{draw_face_decals, draw_fx_layer, draw_skeleton_debug, FxLayer};
use crate::skeleton3d::{
    eval_ear_slice_for_profile, project_22, solve_skeleton_for_profile, tail_radius_for_profile,
    RigProfile, SkeletonDebug, SolvedSkeleton, SpeciesRig, Vec3, CRITTER_BODY_SCALE, TAIL_SEGMENTS,
    TWO_PI,
};
use petxcursor_pack::LoadedPetPack;

pub const PART_BODY: u8 = 0;
pub const PART_TAIL: u8 = 5;
pub const PART_SKULL: u8 = 6;
pub const PART_EAR_L: u8 = 7;
pub const PART_EAR_R: u8 = 8;
pub const PART_MUZZLE: u8 = 9;
const PART_SOLID_BASE: u8 = 10;
const MAX_SOLID_PARTS: usize = 24;
const PART_COUNT: usize = PART_SOLID_BASE as usize + MAX_SOLID_PARTS;

fn bone_parent_part(bone: RigBone) -> u8 {
    match bone {
        RigBone::Head => PART_SKULL,
        RigBone::Chest | RigBone::Pelvis => PART_BODY,
        RigBone::Tail => PART_TAIL,
        RigBone::LegFl => 1,
        RigBone::LegFr => 2,
        RigBone::LegBl => 3,
        RigBone::LegBr => 4,
    }
}

pub const OUTLINE_OFFSET: f64 = 3.1;
pub const STICKER_RGBA: [u8; 4] = [0xF6, 0xF6, 0xF3, 0xFF];
pub const INK_RGBA: [u8; 4] = [0x05, 0x05, 0x05, 0xFF];
pub const AMBER_RGBA: [u8; 4] = [0xEA, 0xB7, 0x3C, 0xFF];

pub const MAX_ELLIPSOIDS: usize = 224;
pub const MAX_SPANS: usize = 48;
const SUPPORT_DIRS: usize = 48;
const SDF_PAD: f64 = 7.0;
const SDF_INF: f32 = 30.0;
const SHADOW_LX: f64 = 0.34;
const SHADOW_LZ: f64 = 0.13;
const SHADOW_H: f64 = 34.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RigBudget {
    pub normal_ellipsoids: usize,
    pub hi_detail_ellipsoids: usize,
    pub normal_spans: usize,
    pub hi_detail_spans: usize,
}

fn lod_assembly_counts(
    profile: &RigProfile,
    extras: Option<&CompiledRigExtras>,
    hi_detail: bool,
) -> (usize, usize) {
    let spine_steps = if hi_detail { 10 } else { 5 };
    let neck_steps = if hi_detail { 8 } else { 3 };
    let leg_steps = if hi_detail { 8 } else { 4 };
    let ear_steps = if hi_detail { 12 } else { 6 };
    let has_ears = profile.ear_shape != EarShape::None;
    let tail_ellipsoids = if profile.tail_shape == TailShape::None {
        0
    } else {
        TAIL_SEGMENTS + 1 + if hi_detail { TAIL_SEGMENTS } else { 0 }
    };
    let muzzle_ellipsoids = if profile.has_muzzle {
        if hi_detail {
            6
        } else {
            4
        }
    } else {
        0
    };
    let cheek_ellipsoids = if profile.cheek_puff > 0.01 { 2 } else { 0 };
    let leg_chains = if profile.archetype == RigArchetype::Floater {
        0
    } else if profile.hide_front_limbs {
        2
    } else {
        4
    };
    let ellipsoids = spine_steps
        + 1
        + neck_steps
        + leg_chains * (leg_steps + 2)
        + tail_ellipsoids
        + 1
        + muzzle_ellipsoids
        + cheek_ellipsoids
        + if has_ears { 2 * (ear_steps + 1) } else { 0 };
    let extra_ellipsoids = extras.map_or(0, |extras| {
        extras
            .fused_parts
            .iter()
            .map(CompiledPart::ellipsoid_count)
            .chain(
                extras
                    .solid_parts
                    .iter()
                    .map(CompiledSolidPart::ellipsoid_count),
            )
            .fold(0usize, usize::saturating_add)
    });
    let ellipsoids = ellipsoids.saturating_add(extra_ellipsoids);
    let cheek_spans = if profile.cheek_puff > 0.01 { 1 } else { 0 };
    let ear_spans = if has_ears { 4 } else { 0 };
    let spans = 2
        + leg_chains
        + ear_spans
        + if profile.tail_shape == TailShape::None {
            0
        } else {
            1
        }
        + if profile.has_muzzle { 1 } else { 0 }
        + cheek_spans
        + extras.map_or(0, |extras| {
            extras.fused_parts.len() + extras.solid_parts.len()
        });
    (ellipsoids, spans)
}

/// Counts the actual normal and hi-detail ellipsoid/span assembly for a profile and optional extras.
pub fn estimate_rig_budget_for_extras(
    profile: &RigProfile,
    extras: Option<&CompiledRigExtras>,
) -> RigBudget {
    let (normal_ellipsoids, normal_spans) = lod_assembly_counts(profile, extras, false);
    let (hi_detail_ellipsoids, hi_detail_spans) = lod_assembly_counts(profile, extras, true);
    RigBudget {
        normal_ellipsoids,
        hi_detail_ellipsoids,
        normal_spans,
        hi_detail_spans,
    }
}

/// Counts the actual normal and hi-detail ellipsoid/span assembly for a procedural style.
pub fn estimate_rig_budget_for_style(style: &ProceduralStyle) -> RigBudget {
    estimate_rig_budget_for_extras(&style.profile, style.extras.as_deref())
}

/// A rig or style that can report its renderer assembly budget.
pub trait RigBudgetSource {
    fn rig_budget(&self) -> RigBudget;
}

impl RigBudgetSource for RigProfile {
    fn rig_budget(&self) -> RigBudget {
        estimate_rig_budget_for_extras(self, None)
    }
}

impl RigBudgetSource for ProceduralStyle {
    fn rig_budget(&self) -> RigBudget {
        estimate_rig_budget_for_style(self)
    }
}

pub fn estimate_rig_budget<S: RigBudgetSource + ?Sized>(source: &S) -> RigBudget {
    source.rig_budget()
}

pub fn validate_rig_budget(budget: RigBudget) -> Result<(), String> {
    let mut issues = Vec::new();
    for (lod, ellipsoids, spans) in [
        ("normal", budget.normal_ellipsoids, budget.normal_spans),
        (
            "hi-detail",
            budget.hi_detail_ellipsoids,
            budget.hi_detail_spans,
        ),
    ] {
        if ellipsoids > MAX_ELLIPSOIDS {
            issues.push(format!(
                "{lod} LOD uses {ellipsoids} ellipsoids (max {MAX_ELLIPSOIDS})"
            ));
        }
        if spans > MAX_SPANS {
            issues.push(format!("{lod} LOD uses {spans} spans (max {MAX_SPANS})"));
        }
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(issues.join("; "))
    }
}

#[inline]
pub fn rgba(c: [u8; 4]) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], c[3])
}

#[inline]
pub fn rgba_alpha(c: [u8; 4], alpha: f32) -> Color {
    let a = (alpha.clamp(0.0, 1.0) * (c[3] as f32 / 255.0) * 255.0).round() as u8;
    Color::from_rgba8(c[0], c[1], c[2], a)
}

/// Built-in procedural 3D pet coat styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProceduralCoat {
    Black,
    Orange,
    Tuxedo,
    Calico,
    ShibaYellow,
    ShibaBlack,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoatPalette {
    pub species: SpeciesRig,
    pub fur: [u8; 4],
    pub rim: [u8; 4],
    pub eye: [u8; 4],
    pub lid: [u8; 4],
    pub pupil: Option<[u8; 4]>,
    pub eye_r: f64,
    pub eye_w: f64,
    pub nose: Option<[u8; 4]>,
    pub spin_hi: [u8; 3],
    pub spin_lo: [u8; 3],
    pub stripe: Option<[u8; 4]>,
    pub secondary: Option<[u8; 4]>,
    pub tertiary: Option<[u8; 4]>,
    pub inner_ear: Option<[u8; 4]>,
    pub mouth: [u8; 4],
}

impl ProceduralCoat {
    /// Maps a built-in pack ID to its procedural 3D coat.
    /// Returns `None` for custom user-imported `PetPack v1` sprite packs so they
    /// stay on the sprite-sheet compositor path.
    pub fn from_pack_id(pack_id: &str) -> Option<Self> {
        match pack_id {
            "builtin-black-cat" => Some(Self::Black),
            "builtin-orange-cat" => Some(Self::Orange),
            "builtin-tuxedo-cat" => Some(Self::Tuxedo),
            "builtin-calico-cat" => Some(Self::Calico),
            "builtin-shiba-yellow" => Some(Self::ShibaYellow),
            "builtin-shiba-black" => Some(Self::ShibaBlack),
            _ => None,
        }
    }

    pub const fn species(self) -> SpeciesRig {
        match self {
            Self::ShibaYellow => SpeciesRig::Shiba,
            Self::ShibaBlack => SpeciesRig::Mameshiba,
            _ => SpeciesRig::Cat,
        }
    }

    pub const fn palette(self) -> CoatPalette {
        match self {
            Self::Black => CoatPalette {
                species: SpeciesRig::Cat,
                fur: [0x05, 0x05, 0x05, 0xFF],
                rim: [0x41, 0x41, 0x41, 0xFF],
                eye: [0xEA, 0xB7, 0x3C, 0xFF],
                lid: [0xEA, 0xB7, 0x3C, 0xFF],
                pupil: None,
                eye_r: 5.6,
                eye_w: 1.5,
                nose: None,
                spin_hi: [255, 255, 255],
                spin_lo: [62, 62, 62],
                stripe: None,
                secondary: None,
                tertiary: None,
                inner_ear: None,
                mouth: [0xA3, 0x2A, 0x38, 0xFF],
            },
            Self::Orange => CoatPalette {
                species: SpeciesRig::Cat,
                fur: [0xEE, 0x8E, 0x35, 0xFF],
                rim: [0xB4, 0x52, 0x0F, 0xFF],
                eye: [0xFF, 0xF3, 0xD6, 0xFF],
                lid: [0x4A, 0x1F, 0x06, 0xFF],
                pupil: Some([0x1D, 0x0D, 0x04, 0xFF]),
                eye_r: 5.6,
                eye_w: 1.5,
                nose: None,
                spin_hi: [255, 255, 255],
                spin_lo: [190, 92, 20],
                stripe: Some([0xC5, 0x5F, 0x14, 0xFF]),
                secondary: None,
                tertiary: None,
                inner_ear: None,
                mouth: [0x6B, 0x14, 0x20, 0xFF],
            },
            // Sleek warm-charcoal tuxedo cat in clean catcursor style: snowy inverted-V blaze,
            // smooth chest bib, white paw socks, subtle white tail tip, crisp cream-sage eyes, tiny pink nose.
            Self::Tuxedo => CoatPalette {
                species: SpeciesRig::Cat,
                fur: [0x1C, 0x1B, 0x1E, 0xFF],
                rim: [0x3A, 0x38, 0x36, 0xFF],
                eye: [0xF3, 0xF1, 0xE6, 0xFF],
                lid: [0xE6, 0xD8, 0xA8, 0xFF],
                pupil: Some([0x16, 0x14, 0x12, 0xFF]),
                eye_r: 5.8,
                eye_w: 2.0,
                nose: Some([0xE9, 0x9C, 0xA2, 0xFF]),
                spin_hi: [255, 255, 255],
                spin_lo: [82, 80, 78],
                stripe: None,
                secondary: Some([0xF5, 0xF1, 0xE8, 0xFF]),
                tertiary: None,
                inner_ear: Some([0x8C, 0x62, 0x68, 0xFF]),
                mouth: [0xA3, 0x2A, 0x38, 0xFF],
            },
            // Warm cream Japanese calico (Mi-ke) with organic sculpted ginger & espresso patches.
            Self::Calico => CoatPalette {
                species: SpeciesRig::Cat,
                fur: [0xF6, 0xEE, 0xDF, 0xFF],
                rim: [0xC4, 0xB2, 0x9B, 0xFF],
                eye: [0xFA, 0xF6, 0xEE, 0xFF],
                lid: [0x36, 0x24, 0x1A, 0xFF],
                pupil: Some([0x1E, 0x15, 0x10, 0xFF]),
                eye_r: 5.8,
                eye_w: 1.9,
                nose: Some([0xE7, 0x95, 0x9B, 0xFF]),
                spin_hi: [255, 255, 255],
                spin_lo: [168, 134, 96],
                stripe: None,
                secondary: Some([0xDF, 0x85, 0x32, 0xFF]),
                tertiary: Some([0x2B, 0x23, 0x20, 0xFF]),
                inner_ear: Some([0xE9, 0xBC, 0xB4, 0xFF]),
                mouth: [0xA3, 0x3B, 0x48, 0xFF],
            },
            // Classic warm red-gold Shiba Inu (赤柴) with creamy Urajiro, cute dark nose & curled donut tail.
            Self::ShibaYellow => CoatPalette {
                species: SpeciesRig::Shiba,
                fur: [0xDD, 0x8A, 0x3B, 0xFF],
                rim: [0x9A, 0x5B, 0x22, 0xFF],
                eye: [0xF8, 0xF3, 0xE8, 0xFF],
                lid: [0x38, 0x22, 0x12, 0xFF],
                pupil: Some([0x1B, 0x13, 0x0D, 0xFF]),
                eye_r: 5.7,
                eye_w: 2.0,
                nose: Some([0x1F, 0x19, 0x16, 0xFF]),
                spin_hi: [255, 255, 255],
                spin_lo: [176, 118, 56],
                stripe: None,
                secondary: Some([0xF7, 0xEE, 0xDF, 0xFF]),
                tertiary: None,
                inner_ear: Some([0xF0, 0xD7, 0xBE, 0xFF]),
                mouth: [0x7E, 0x22, 0x2C, 0xFF],
            },
            // Normal black Mameshiba (黑豆柴) inspired by 皮蛋: warm espresso-black coat,
            // pale biscuit-cream Urajiro, toasted-tan maro eyebrow dots & socks, NO scarf.
            Self::ShibaBlack => CoatPalette {
                species: SpeciesRig::Mameshiba,
                fur: [0x24, 0x20, 0x1D, 0xFF],
                rim: [0x38, 0x33, 0x2F, 0xFF],
                eye: [0xF6, 0xF0, 0xE4, 0xFF],
                lid: [0xD9, 0xAC, 0x7A, 0xFF],
                pupil: Some([0x15, 0x12, 0x10, 0xFF]),
                eye_r: 5.8,
                eye_w: 2.0,
                nose: Some([0x12, 0x10, 0x0E, 0xFF]),
                spin_hi: [255, 255, 255],
                spin_lo: [96, 86, 76],
                stripe: None,
                secondary: Some([0xF0, 0xE1, 0xC8, 0xFF]),
                tertiary: Some([0xCE, 0x99, 0x60, 0xFF]),
                inner_ear: Some([0xDF, 0xCE, 0xB8, 0xFF]),
                mouth: [0x88, 0x28, 0x32, 0xFF],
            },
        }
    }
}

/// Complete data-driven look for a procedural 3D pet, shared by presets and custom `[rig]` packs.
#[derive(Debug, Clone, PartialEq)]
pub struct ProceduralStyle {
    pub profile: RigProfile,
    pub pattern: CoatPattern,
    pub palette: CoatPalette,
    pub maro_dots: bool,
    pub cheek_blush: Option<[u8; 4]>,
    pub extras: Option<Arc<CompiledRigExtras>>,
}

/// Face-decal configuration resolved to runtime units at pack compile time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedFaceConfig {
    pub eye_az: f64,
    pub eye_el: f64,
    pub eye_style: EyeStyle,
    pub eye_aspect: f64,
    pub nose_style: NoseStyle,
    pub nose_scale: f64,
    pub mouth_el: f64,
    pub whiskers: bool,
}

impl Default for ResolvedFaceConfig {
    fn default() -> Self {
        Self {
            eye_az: 0.485,
            eye_el: 0.12,
            eye_style: EyeStyle::Default,
            eye_aspect: 1.0,
            nose_style: NoseStyle::Default,
            nose_scale: 1.0,
            mouth_el: -0.34,
            whiskers: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompiledPart {
    pub bone: RigBone,
    pub shape: PartShape,
    pub pos: [f64; 3],
    pub radii: [f64; 3],
    pub end: Option<[f64; 3]>,
    pub end_scale: f64,
    pub segments: u8,
    pub melt: f64,
    pub motion: Option<CompiledPartMotion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CompiledPartMotion {
    pub freq: f64,
    pub phase_offset: f64,
    pub sway: [f64; 3],
    pub flap: [f64; 3],
    pub speed_gain: f64,
    pub anti_phase: bool,
    pub mirrored: bool,
}

impl CompiledPart {
    #[inline]
    pub fn ellipsoid_count(&self) -> usize {
        if self.shape == PartShape::CapsuleChain {
            usize::from(self.segments.max(2))
        } else {
            1
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompiledSolidPart {
    pub part: CompiledPart,
    pub color: [u8; 4],
    pub rim: [u8; 4],
}

impl CompiledSolidPart {
    #[inline]
    pub fn ellipsoid_count(&self) -> usize {
        self.part.ellipsoid_count()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompiledMarking {
    pub shape: MarkingShape,
    pub pos: [f64; 3],
    pub radii: [f64; 3],
    pub axis: MarkingAxis,
    pub min: f64,
    pub max: f64,
    pub softness: f64,
    pub color: [u8; 4],
}

impl CompiledMarking {
    #[inline]
    pub fn weight(&self, local: [f64; 3]) -> f64 {
        let signed = match self.shape {
            MarkingShape::Ellipsoid => {
                let dx = (local[0] - self.pos[0]) / self.radii[0].max(1e-6);
                let dy = (local[1] - self.pos[1]) / self.radii[1].max(1e-6);
                let dz = (local[2] - self.pos[2]) / self.radii[2].max(1e-6);
                (dx * dx + dy * dy + dz * dz).sqrt() - 1.0
            }
            MarkingShape::Band => {
                let v = local[match self.axis {
                    MarkingAxis::X => 0,
                    MarkingAxis::Y => 1,
                    MarkingAxis::Z => 2,
                }];
                (self.min - v).max(v - self.max)
            }
        };
        smoothstep_f64(self.softness, -self.softness, signed) * (f64::from(self.color[3]) / 255.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompiledRigExtras {
    pub face: ResolvedFaceConfig,
    pub fused_parts: Vec<CompiledPart>,
    pub solid_parts: Vec<CompiledSolidPart>,
    pub head_markings: Vec<CompiledMarking>,
    pub body_markings: Vec<CompiledMarking>,
    pub tail_markings: Vec<CompiledMarking>,
    pub leg_markings: Vec<CompiledMarking>,
    pub spec_hash: u64,
}

impl CompiledRigExtras {
    pub fn has_markings(&self) -> bool {
        !self.head_markings.is_empty()
            || !self.body_markings.is_empty()
            || !self.tail_markings.is_empty()
            || !self.leg_markings.is_empty()
    }

    pub fn has_part_motion(&self) -> bool {
        self.fused_parts.iter().any(|part| part.motion.is_some())
            || self
                .solid_parts
                .iter()
                .any(|part| part.part.motion.is_some())
    }
}

#[inline]
fn hash_mix_u64(hash: &mut u64, value: u64) {
    for byte in value.to_le_bytes() {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

#[inline]
fn hash_mix_color(hash: &mut u64, color: [u8; 4]) {
    hash_mix_u64(hash, u64::from(u32::from_le_bytes(color)));
}

#[inline]
fn hash_mix_opt_color(hash: &mut u64, color: Option<[u8; 4]>) {
    hash_mix_u64(hash, u64::from(color.is_some()));
    if let Some(color) = color {
        hash_mix_color(hash, color);
    }
}

#[inline]
fn hash_mix_f64(hash: &mut u64, value: f64) {
    hash_mix_u64(hash, value.to_bits());
}

#[inline]
fn hash_mix_f32(hash: &mut u64, value: f32) {
    hash_mix_u64(hash, u64::from(value.to_bits()));
}

#[inline]
fn hash_mix_opt_f32(hash: &mut u64, value: Option<f32>) {
    hash_mix_u64(hash, u64::from(value.is_some()));
    if let Some(value) = value {
        hash_mix_f32(hash, value);
    }
}

#[inline]
fn hash_mix_opt_str(hash: &mut u64, value: Option<&str>) {
    hash_mix_u64(hash, u64::from(value.is_some()));
    if let Some(value) = value {
        hash_mix_u64(hash, value.len() as u64);
        for &byte in value.as_bytes() {
            hash_mix_u64(hash, u64::from(byte));
        }
    }
}

fn bone_tag(bone: RigBone) -> u64 {
    match bone {
        RigBone::Head => 0,
        RigBone::Chest => 1,
        RigBone::Pelvis => 2,
        RigBone::Tail => 3,
        RigBone::LegFl => 4,
        RigBone::LegFr => 5,
        RigBone::LegBl => 6,
        RigBone::LegBr => 7,
    }
}

fn blend_mode_tag(mode: PartBlendMode) -> u64 {
    match mode {
        PartBlendMode::Fused => 0,
        PartBlendMode::Solid => 1,
    }
}

fn part_shape_tag(shape: PartShape) -> u64 {
    match shape {
        PartShape::Ellipsoid => 0,
        PartShape::CapsuleChain => 1,
    }
}

fn nose_style_tag(style: NoseStyle) -> u64 {
    match style {
        NoseStyle::Default => 1,
        NoseStyle::None => 2,
        NoseStyle::Button => 3,
        NoseStyle::Beak => 4,
    }
}

fn eye_style_tag(style: EyeStyle) -> u64 {
    match style {
        EyeStyle::Default => 1,
        EyeStyle::Cartoon => 2,
    }
}

fn marking_target_tag(target: MarkingTarget) -> u64 {
    match target {
        MarkingTarget::Head => 0,
        MarkingTarget::Body => 1,
        MarkingTarget::Tail => 2,
        MarkingTarget::Legs => 3,
    }
}

fn marking_shape_tag(shape: MarkingShape) -> u64 {
    match shape {
        MarkingShape::Ellipsoid => 0,
        MarkingShape::Band => 1,
    }
}

fn marking_axis_tag(axis: Option<MarkingAxis>) -> u64 {
    match axis {
        None => 0,
        Some(MarkingAxis::X) => 1,
        Some(MarkingAxis::Y) => 2,
        Some(MarkingAxis::Z) => 3,
    }
}

fn hash_rig_face_spec(hash: &mut u64, face: Option<&RigFaceSpec>) {
    hash_mix_u64(hash, u64::from(face.is_some()));
    let Some(face) = face else {
        return;
    };
    hash_mix_opt_f32(hash, face.eye_az);
    hash_mix_opt_f32(hash, face.eye_el);
    hash_mix_u64(hash, face.eye_style.map_or(0, eye_style_tag));
    hash_mix_opt_f32(hash, face.eye_aspect);
    hash_mix_u64(hash, face.nose_style.map_or(0, nose_style_tag));
    hash_mix_opt_f32(hash, face.nose_scale);
    hash_mix_opt_f32(hash, face.mouth_el);
    hash_mix_u64(hash, u64::from(face.whiskers.is_some()));
    if let Some(whiskers) = face.whiskers {
        hash_mix_u64(hash, u64::from(whiskers));
    }
}

fn hash_rig_part_motion_spec(hash: &mut u64, motion: Option<PartMotionSpec>) {
    let Some(motion) = motion else {
        return;
    };
    hash_mix_u64(hash, 1);
    hash_mix_opt_f32(hash, motion.freq);
    hash_mix_opt_f32(hash, motion.phase_offset);
    hash_mix_u64(hash, u64::from(motion.sway.is_some()));
    if let Some(sway) = motion.sway {
        for value in sway {
            hash_mix_f32(hash, value);
        }
    }
    hash_mix_u64(hash, u64::from(motion.flap.is_some()));
    if let Some(flap) = motion.flap {
        for value in flap {
            hash_mix_f32(hash, value);
        }
    }
    hash_mix_opt_f32(hash, motion.speed_gain);
    hash_mix_u64(hash, u64::from(motion.anti_phase));
}

fn hash_rig_part_spec(hash: &mut u64, part: &RigPartSpec) {
    hash_mix_u64(hash, bone_tag(part.bone));
    hash_mix_u64(hash, blend_mode_tag(part.mode));
    hash_mix_u64(hash, part_shape_tag(part.shape));
    for value in part.pos {
        hash_mix_f32(hash, value);
    }
    for value in part.radii {
        hash_mix_f32(hash, value);
    }
    hash_mix_u64(hash, u64::from(part.end.is_some()));
    if let Some(end) = part.end {
        for value in end {
            hash_mix_f32(hash, value);
        }
    }
    hash_mix_opt_f32(hash, part.end_scale);
    hash_mix_u64(hash, part.segments.map_or(0, |v| u64::from(v) + 1));
    hash_mix_opt_f32(hash, part.melt);
    hash_mix_opt_str(hash, part.color.as_deref());
    hash_mix_opt_str(hash, part.rim.as_deref());
    hash_rig_part_motion_spec(hash, part.motion);
    hash_mix_u64(hash, u64::from(part.mirror_x));
}

fn hash_rig_marking_spec(hash: &mut u64, marking: &RigMarkingSpec) {
    hash_mix_u64(hash, marking_target_tag(marking.target));
    hash_mix_u64(hash, marking_shape_tag(marking.shape));
    hash_mix_u64(hash, marking.color.len() as u64);
    for &byte in marking.color.as_bytes() {
        hash_mix_u64(hash, u64::from(byte));
    }
    for value in marking.pos {
        hash_mix_f32(hash, value);
    }
    for value in marking.radii {
        hash_mix_f32(hash, value);
    }
    hash_mix_u64(hash, marking_axis_tag(marking.axis));
    hash_mix_opt_f32(hash, marking.min);
    hash_mix_opt_f32(hash, marking.max);
    hash_mix_opt_f32(hash, marking.softness);
    hash_mix_u64(hash, u64::from(marking.mirror_x));
}

fn hash_rig_spec_extras(spec: &RigSpec) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash_rig_face_spec(&mut hash, spec.face.as_ref());
    hash_mix_u64(&mut hash, spec.parts.len() as u64);
    for part in &spec.parts {
        hash_rig_part_spec(&mut hash, part);
    }
    hash_mix_u64(&mut hash, spec.markings.len() as u64);
    for marking in &spec.markings {
        hash_rig_marking_spec(&mut hash, marking);
    }
    hash
}

fn hash_compiled_part(hash: &mut u64, part: &CompiledPart) {
    hash_mix_u64(hash, bone_tag(part.bone));
    hash_mix_u64(hash, part_shape_tag(part.shape));
    for value in part.pos {
        hash_mix_f64(hash, value);
    }
    for value in part.radii {
        hash_mix_f64(hash, value);
    }
    hash_mix_u64(hash, u64::from(part.end.is_some()));
    if let Some(end) = part.end {
        for value in end {
            hash_mix_f64(hash, value);
        }
    }
    hash_mix_f64(hash, part.end_scale);
    hash_mix_u64(hash, u64::from(part.segments));
    hash_mix_f64(hash, part.melt);
    if let Some(motion) = part.motion {
        hash_mix_u64(hash, 1);
        hash_mix_f64(hash, motion.freq);
        hash_mix_f64(hash, motion.phase_offset);
        for value in motion.sway {
            hash_mix_f64(hash, value);
        }
        for value in motion.flap {
            hash_mix_f64(hash, value);
        }
        hash_mix_f64(hash, motion.speed_gain);
        hash_mix_u64(hash, u64::from(motion.anti_phase));
        hash_mix_u64(hash, u64::from(motion.mirrored));
    }
}

fn hash_compiled_marking(hash: &mut u64, marking: &CompiledMarking) {
    hash_mix_u64(hash, marking_shape_tag(marking.shape));
    for value in marking.pos {
        hash_mix_f64(hash, value);
    }
    for value in marking.radii {
        hash_mix_f64(hash, value);
    }
    hash_mix_u64(hash, marking_axis_tag(Some(marking.axis)));
    hash_mix_f64(hash, marking.min);
    hash_mix_f64(hash, marking.max);
    hash_mix_f64(hash, marking.softness);
    hash_mix_color(hash, marking.color);
}

fn hash_compiled_extras(hash: &mut u64, extras: &CompiledRigExtras) {
    hash_mix_u64(hash, extras.spec_hash);
    let face = extras.face;
    hash_mix_f64(hash, face.eye_az);
    hash_mix_f64(hash, face.eye_el);
    hash_mix_u64(hash, eye_style_tag(face.eye_style));
    hash_mix_f64(hash, face.eye_aspect);
    hash_mix_u64(hash, nose_style_tag(face.nose_style));
    hash_mix_f64(hash, face.nose_scale);
    hash_mix_f64(hash, face.mouth_el);
    hash_mix_u64(hash, u64::from(face.whiskers));

    hash_mix_u64(hash, extras.fused_parts.len() as u64);
    for part in &extras.fused_parts {
        hash_compiled_part(hash, part);
    }
    hash_mix_u64(hash, extras.solid_parts.len() as u64);
    for solid in &extras.solid_parts {
        hash_compiled_part(hash, &solid.part);
        hash_mix_color(hash, solid.color);
        hash_mix_color(hash, solid.rim);
    }
    for markings in [
        &extras.head_markings,
        &extras.body_markings,
        &extras.tail_markings,
        &extras.leg_markings,
    ] {
        hash_mix_u64(hash, markings.len() as u64);
        for marking in markings {
            hash_compiled_marking(hash, marking);
        }
    }
}

fn override_palette_color(target: &mut [u8; 4], raw: Option<&str>) {
    if let Some(color) = raw.and_then(parse_hex_rgba) {
        *target = color;
    }
}

fn override_optional_color(target: &mut Option<[u8; 4]>, raw: Option<&str>) {
    if let Some(color) = raw.and_then(parse_hex_rgba) {
        *target = Some(color);
    }
}

fn hamster_palette() -> CoatPalette {
    CoatPalette {
        species: SpeciesRig::Cat,
        fur: [0xD9, 0x92, 0x42, 0xFF],
        rim: [0x9A, 0x5B, 0x22, 0xFF],
        eye: [0xFA, 0xF5, 0xEB, 0xFF],
        lid: [0x4A, 0x2A, 0x10, 0xFF],
        pupil: Some([0x1B, 0x13, 0x0D, 0xFF]),
        eye_r: 5.5,
        eye_w: 1.9,
        nose: Some([0xE9, 0x96, 0x9D, 0xFF]),
        spin_hi: [255, 255, 255],
        spin_lo: [190, 116, 43],
        stripe: None,
        secondary: Some([0xFA, 0xF1, 0xE2, 0xFF]),
        tertiary: None,
        inner_ear: Some([0xF0, 0xC4, 0xBE, 0xFF]),
        mouth: [0x9B, 0x3D, 0x49, 0xFF],
    }
}

#[inline]
fn body_radii(profile: &RigProfile, spine_len: f64, up: f64) -> (f64, f64, f64, f64) {
    let body_chub = profile.body_chub;
    let base_vol = clamp_f64((28.0 / spine_len.max(8.0)).powf(0.25), 0.93, 1.13);
    let (mut r_pelvis, mut r_mid, r_chest, mut r_neck) = if profile.archetype
        == RigArchetype::Critter
        && profile.walk_stance == WalkStance::Biped
        && profile.torso_shape == TorsoShape::Egg
    {
        // Upright egg bipeds (penguins, birds, oval mascots) form a smooth, continuous vertical
        // egg silhouette from dome head into belly with no pinched waist or neck.
        let vol = clamp_f64((28.0 / spine_len.max(8.0)).powf(0.25), 0.93, 1.13)
            * body_chub
            * CRITTER_BODY_SCALE;
        (
            mix_f64(15.4, 19.2, up) * vol,
            mix_f64(14.8, 18.8, up) * vol,
            mix_f64(13.8, 17.4, up) * vol,
            mix_f64(11.6, 15.8, up) * vol,
        )
    } else if profile.archetype == RigArchetype::Critter {
        let vol = clamp_f64((28.0 / spine_len.max(8.0)).powf(0.25), 0.93, 1.13)
            * body_chub
            * CRITTER_BODY_SCALE;
        (
            mix_f64(15.0, 18.5, up) * vol,
            mix_f64(11.2, 8.8, up) * vol,
            mix_f64(10.4, 11.2, up) * vol,
            mix_f64(if profile.has_muzzle { 10.0 } else { 8.2 }, 9.0, up)
                * (0.62 + 0.38 * body_chub)
                * 0.84,
        )
    } else if profile.archetype == RigArchetype::Floater {
        let vol = clamp_f64((28.0 / spine_len.max(8.0)).powf(0.25), 0.93, 1.13) * body_chub;
        (
            mix_f64(18.0, 19.2, up) * vol,
            mix_f64(16.5, 17.8, up) * vol,
            mix_f64(14.5, 15.6, up) * vol,
            mix_f64(if profile.has_muzzle { 11.0 } else { 8.5 }, 9.0, up)
                * (0.72 + 0.28 * body_chub),
        )
    } else {
        let vol_scale = base_vol * body_chub;
        (
            mix_f64(14.8, 19.0, up) * vol_scale,
            mix_f64(14.4, 19.0, up) * vol_scale,
            mix_f64(14.6, 16.4, up) * vol_scale,
            mix_f64(if profile.has_muzzle { 11.4 } else { 10.6 }, 13.0, up),
        )
    };
    if profile.torso_pear > 0.0 {
        r_pelvis *= 1.0 + 0.24 * profile.torso_pear;
        r_mid *= 1.0 + 0.18 * profile.torso_pear;
    }
    if profile.archetype == RigArchetype::Critter
        && profile.walk_stance == WalkStance::Biped
        && profile.torso_shape == TorsoShape::Egg
    {
        // Keep the neck transition strictly within the scaled skull width on small-headed packs.
        let max_neck = profile.skull_radii[0].min(profile.skull_radii[2]) * profile.head_scale;
        r_neck = r_neck.min(max_neck);
    }
    (r_pelvis, r_mid, r_chest, r_neck)
}

fn compile_part_geometry(spec: &RigPartSpec, mirror_x: bool) -> CompiledPart {
    let sx = if mirror_x { -1.0 } else { 1.0 };
    let motion = spec.motion.map(|m| {
        let sway = m.sway.unwrap_or([0.0; 3]);
        let flap = m.flap.unwrap_or([0.0; 3]);
        CompiledPartMotion {
            freq: f64::from(m.freq.unwrap_or(1.0)),
            phase_offset: f64::from(m.phase_offset.unwrap_or(0.0)),
            sway: [
                f64::from(sway[0]) * sx,
                f64::from(sway[1]),
                f64::from(sway[2]),
            ],
            flap: [
                f64::from(flap[0]) * sx,
                f64::from(flap[1]),
                f64::from(flap[2]),
            ],
            speed_gain: f64::from(m.speed_gain.unwrap_or(1.0)),
            anti_phase: m.anti_phase,
            mirrored: mirror_x,
        }
    });
    CompiledPart {
        bone: spec.bone,
        shape: spec.shape,
        pos: [
            f64::from(spec.pos[0]) * sx,
            f64::from(spec.pos[1]),
            f64::from(spec.pos[2]),
        ],
        radii: [
            f64::from(spec.radii[0]),
            f64::from(spec.radii[1]),
            f64::from(spec.radii[2]),
        ],
        end: spec
            .end
            .map(|end| [f64::from(end[0]) * sx, f64::from(end[1]), f64::from(end[2])]),
        end_scale: f64::from(spec.end_scale.unwrap_or(0.7)),
        segments: spec.segments.unwrap_or(4).clamp(2, 6),
        melt: f64::from(spec.melt.unwrap_or(2.5)),
        motion,
    }
}

fn darken_solid_color(color: [u8; 4]) -> [u8; 4] {
    [
        ((u16::from(color[0]) * 148) / 255) as u8,
        ((u16::from(color[1]) * 148) / 255) as u8,
        ((u16::from(color[2]) * 148) / 255) as u8,
        color[3],
    ]
}

impl CompiledRigExtras {
    fn from_rig_spec(spec: &RigSpec) -> Option<Arc<Self>> {
        if spec.face.is_none() && spec.parts.is_empty() && spec.markings.is_empty() {
            return None;
        }
        let face = spec
            .face
            .as_ref()
            .map(|face| ResolvedFaceConfig {
                eye_az: face.eye_az.map(f64::from).unwrap_or(0.485),
                eye_el: face.eye_el.map(f64::from).unwrap_or(0.12),
                eye_style: face.eye_style.unwrap_or(EyeStyle::Default),
                eye_aspect: face.eye_aspect.map(f64::from).unwrap_or(1.0),
                nose_style: face.nose_style.unwrap_or(NoseStyle::Default),
                nose_scale: face.nose_scale.map(f64::from).unwrap_or(1.0),
                mouth_el: face.mouth_el.map(f64::from).unwrap_or(-0.34),
                whiskers: face.whiskers.unwrap_or(false),
            })
            .unwrap_or_default();

        let mut fused_parts = Vec::new();
        let mut solid_parts = Vec::new();
        for part in &spec.parts {
            let copies = if part.mirror_x { 2 } else { 1 };
            for mirror in 0..copies {
                let compiled = compile_part_geometry(part, mirror == 1);
                match part.mode {
                    PartBlendMode::Fused => fused_parts.push(compiled),
                    PartBlendMode::Solid => {
                        let color = part
                            .color
                            .as_deref()
                            .and_then(parse_hex_rgba)
                            .unwrap_or([0x24, 0x20, 0x1D, 0xFF]);
                        let rim = part
                            .rim
                            .as_deref()
                            .and_then(parse_hex_rgba)
                            .unwrap_or_else(|| darken_solid_color(color));
                        solid_parts.push(CompiledSolidPart {
                            part: compiled,
                            color,
                            rim,
                        });
                    }
                }
            }
        }

        let mut head_markings = Vec::new();
        let mut body_markings = Vec::new();
        let mut tail_markings = Vec::new();
        let mut leg_markings = Vec::new();
        for marking in &spec.markings {
            let compiled = CompiledMarking {
                shape: marking.shape,
                pos: [
                    f64::from(marking.pos[0]),
                    f64::from(marking.pos[1]),
                    f64::from(marking.pos[2]),
                ],
                radii: [
                    f64::from(marking.radii[0]),
                    f64::from(marking.radii[1]),
                    f64::from(marking.radii[2]),
                ],
                axis: marking.axis.unwrap_or(MarkingAxis::Y),
                min: f64::from(marking.min.unwrap_or(0.0)),
                max: f64::from(marking.max.unwrap_or(0.0)),
                softness: f64::from(marking.softness.unwrap_or(0.10)),
                color: parse_hex_rgba(&marking.color).unwrap_or([0, 0, 0, 0]),
            };
            let target = match marking.target {
                MarkingTarget::Head => &mut head_markings,
                MarkingTarget::Body => &mut body_markings,
                MarkingTarget::Tail => &mut tail_markings,
                MarkingTarget::Legs => &mut leg_markings,
            };
            target.push(compiled.clone());
            if marking.mirror_x && marking.shape == MarkingShape::Ellipsoid {
                let mut mirrored = compiled;
                mirrored.pos[0] = -mirrored.pos[0];
                target.push(mirrored);
            }
        }

        Some(Arc::new(Self {
            face,
            fused_parts,
            solid_parts,
            head_markings,
            body_markings,
            tail_markings,
            leg_markings,
            spec_hash: hash_rig_spec_extras(spec),
        }))
    }
}

impl ProceduralStyle {
    pub fn from_coat(coat: ProceduralCoat) -> Self {
        let species = coat.species();
        let (pattern, maro_dots) = match coat {
            ProceduralCoat::Black => (CoatPattern::Solid, false),
            ProceduralCoat::Orange => (CoatPattern::Tabby, false),
            ProceduralCoat::Tuxedo => (CoatPattern::Tuxedo, false),
            ProceduralCoat::Calico => (CoatPattern::Calico, false),
            ProceduralCoat::ShibaYellow => (CoatPattern::Urajiro, false),
            ProceduralCoat::ShibaBlack => (CoatPattern::ShibaBlack, true),
        };
        Self {
            profile: RigProfile::from_species(species),
            pattern,
            palette: coat.palette(),
            maro_dots,
            cheek_blush: None,
            extras: None,
        }
    }

    pub fn from_rig_spec(spec: &RigSpec) -> Self {
        let (mut palette, default_pattern, default_maro, default_blush) = match spec.preset {
            RigPreset::Cat => (
                ProceduralCoat::Black.palette(),
                CoatPattern::Solid,
                false,
                None,
            ),
            RigPreset::Shiba => (
                ProceduralCoat::ShibaYellow.palette(),
                CoatPattern::Urajiro,
                false,
                None,
            ),
            RigPreset::Mameshiba => (
                ProceduralCoat::ShibaBlack.palette(),
                CoatPattern::ShibaBlack,
                true,
                None,
            ),
            RigPreset::Hamster => (
                hamster_palette(),
                CoatPattern::Urajiro,
                false,
                Some([0xF2, 0xA6, 0xA0, 0xFF]),
            ),
        };
        palette.species = match spec.preset {
            RigPreset::Shiba => SpeciesRig::Shiba,
            RigPreset::Mameshiba => SpeciesRig::Mameshiba,
            RigPreset::Cat | RigPreset::Hamster => SpeciesRig::Cat,
        };

        override_palette_color(&mut palette.fur, spec.fur.as_deref());
        if spec.fur.is_some() {
            palette.spin_lo = [
                ((u16::from(palette.fur[0]) * 3) / 4) as u8,
                ((u16::from(palette.fur[1]) * 3) / 4) as u8,
                ((u16::from(palette.fur[2]) * 3) / 4) as u8,
            ];
        }
        override_palette_color(&mut palette.rim, spec.rim.as_deref());
        override_palette_color(&mut palette.eye, spec.eye.as_deref());
        override_palette_color(&mut palette.lid, spec.lid.as_deref());
        override_optional_color(&mut palette.pupil, spec.pupil.as_deref());
        override_optional_color(&mut palette.nose, spec.nose.as_deref());
        override_optional_color(&mut palette.inner_ear, spec.inner_ear.as_deref());
        override_optional_color(&mut palette.stripe, spec.stripe.as_deref());
        override_optional_color(&mut palette.secondary, spec.secondary.as_deref());
        override_optional_color(&mut palette.tertiary, spec.tertiary.as_deref());
        override_palette_color(&mut palette.mouth, spec.mouth.as_deref());
        if let Some(eye_r) = spec.eye_r {
            palette.eye_r = f64::from(eye_r);
        }
        if let Some(eye_w) = spec.eye_w {
            palette.eye_w = f64::from(eye_w);
        }

        Self {
            profile: RigProfile::from_rig_spec(spec),
            pattern: spec.pattern.unwrap_or(default_pattern),
            palette,
            maro_dots: spec.maro_dots.unwrap_or(default_maro),
            cheek_blush: spec
                .cheek_blush
                .as_deref()
                .and_then(parse_hex_rgba)
                .or(default_blush),
            extras: CompiledRigExtras::from_rig_spec(spec),
        }
    }

    pub fn from_pack(pack: &LoadedPetPack) -> Option<Self> {
        if let Some(spec) = pack.manifest.rig.as_ref() {
            return Some(Self::from_rig_spec(spec));
        }
        ProceduralCoat::from_pack_id(pack.id()).map(Self::from_coat)
    }

    pub fn from_summary(summary: &PackSummary) -> Option<Self> {
        if let Some(spec) = summary.rig.as_ref() {
            return Some(Self::from_rig_spec(spec));
        }
        ProceduralCoat::from_pack_id(&summary.meta.id).map(Self::from_coat)
    }

    pub fn face(&self) -> ResolvedFaceConfig {
        self.extras
            .as_ref()
            .map_or(ResolvedFaceConfig::default(), |extras| extras.face)
    }

    pub fn has_part_motion(&self) -> bool {
        self.extras
            .as_ref()
            .is_some_and(|extras| extras.has_part_motion())
    }

    pub fn cache_hash(&self) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let p = &self.profile;
        for value in p.skull_radii {
            hash_mix_f64(&mut hash, value);
        }
        for value in [
            p.head_scale,
            p.body_chub,
            p.leg_plump,
            p.ear_height,
            p.tail_len,
            p.tail_r0,
            p.tail_r1,
            p.cheek_puff,
            p.torso_pear,
            p.leg_scale,
        ] {
            hash_mix_f64(&mut hash, value);
        }
        let ear_tag = match p.ear_shape {
            EarShape::Pointed => 0,
            EarShape::Shiba => 1,
            EarShape::Round => 2,
            EarShape::Long => 3,
            EarShape::None => 4,
        };
        let tail_tag = match p.tail_shape {
            TailShape::Cat => 0,
            TailShape::Shiba => 1,
            TailShape::Pom => 2,
            TailShape::None => 3,
        };
        let voice_tag = match p.voice {
            RigVoice::Cat => 0,
            RigVoice::Dog => 1,
            RigVoice::Squeak => 2,
        };
        let archetype_tag = match p.archetype {
            RigArchetype::Quadruped => 0,
            RigArchetype::Critter => 1,
            RigArchetype::Floater => 2,
        };
        let walk_stance_tag = match p.walk_stance {
            WalkStance::Scurry => 0,
            WalkStance::Biped => 1,
            WalkStance::Float => 2,
            WalkStance::Bounce => 3,
        };
        let pattern_tag = match self.pattern {
            CoatPattern::Solid => 0,
            CoatPattern::Tabby => 1,
            CoatPattern::Tuxedo => 2,
            CoatPattern::Calico => 3,
            CoatPattern::Urajiro => 4,
            CoatPattern::ShibaBlack => 5,
        };
        let torso_shape_tag = match p.torso_shape {
            TorsoShape::Default => 0,
            TorsoShape::Egg => 1,
        };
        for tag in [
            ear_tag,
            tail_tag,
            voice_tag,
            archetype_tag,
            walk_stance_tag,
            torso_shape_tag,
            pattern_tag,
            u64::from(p.has_muzzle),
            u64::from(p.hide_front_limbs),
            u64::from(self.maro_dots),
        ] {
            hash_mix_u64(&mut hash, tag);
        }
        let pal = &self.palette;
        let species_tag = match pal.species {
            SpeciesRig::Cat => 0,
            SpeciesRig::Shiba => 1,
            SpeciesRig::Mameshiba => 2,
        };
        hash_mix_u64(&mut hash, species_tag);
        for color in [pal.fur, pal.rim, pal.eye, pal.lid] {
            hash_mix_color(&mut hash, color);
        }
        for color in [
            pal.pupil,
            pal.nose,
            pal.stripe,
            pal.secondary,
            pal.tertiary,
            pal.inner_ear,
            self.cheek_blush,
        ] {
            hash_mix_opt_color(&mut hash, color);
        }
        hash_mix_f64(&mut hash, pal.eye_r);
        hash_mix_f64(&mut hash, pal.eye_w);
        hash_mix_u64(
            &mut hash,
            u64::from(u32::from_le_bytes([
                pal.spin_hi[0],
                pal.spin_hi[1],
                pal.spin_hi[2],
                0,
            ])),
        );
        hash_mix_u64(
            &mut hash,
            u64::from(u32::from_le_bytes([
                pal.spin_lo[0],
                pal.spin_lo[1],
                pal.spin_lo[2],
                0,
            ])),
        );
        hash_mix_color(&mut hash, pal.mouth);
        if let Some(extras) = &self.extras {
            hash_mix_u64(&mut hash, 1);
            hash_compiled_extras(&mut hash, extras);
        }
        hash
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompiledRig {
    pub style: ProceduralStyle,
    pub budget: RigBudget,
    pub cache_hash: u64,
}

impl CompiledRig {
    pub fn compile(style: ProceduralStyle) -> Self {
        let budget = estimate_rig_budget_for_style(&style);
        validate_rig_budget(budget)
            .unwrap_or_else(|err| panic!("rig exceeds renderer budget: {err}"));
        let cache_hash = style.cache_hash();
        Self {
            style,
            budget,
            cache_hash,
        }
    }
}

/// Options controlling a single `Rig3dRenderer::draw()` call.
#[derive(Debug, Clone, Copy)]
pub struct Rig3dOptions {
    /// Logical canvas origin X where rig `(0, 0)` projects.
    pub x: f32,
    /// Logical canvas origin Y where rig `(0, 0)` projects.
    pub y: f32,
    /// Uniform rig-to-logical-pixel scale (`1.0` = ~85px tall cat).
    pub scale: f32,
    /// Physical backing pixel scale (e.g. `2.0` on Retina) used for adaptive LOD & stroke minimums.
    pub dpi_scale: f32,
    pub coat: ProceduralCoat,
    pub outline: bool,
    pub rim: bool,
    pub shadow: bool,
    pub fx: bool,
    pub debug_bones: bool,
    /// Optional logical canvas bounds `[min_x, min_y, max_x, max_y]` for clamping `"MEOW!"` bubble.
    pub view_bounds: Option<[f32; 4]>,
    /// Monotonic continuous phase in radians for secondary part motion.
    pub anim_phase: f64,
    /// Normalized movement speed in `0.0..=1.0` for secondary part motion.
    pub speed_norm: f64,
}

impl Default for Rig3dOptions {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            dpi_scale: 1.0,
            coat: ProceduralCoat::Black,
            outline: true,
            rim: true,
            shadow: true,
            fx: true,
            debug_bones: false,
            view_bounds: None,
            anim_phase: 0.0,
            speed_norm: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PartSpan {
    part: u8,
    a: usize,
    b: usize,
    rim: u8,
    melt: f32,
}

#[derive(Clone, Copy)]
struct SdfGridParams {
    gx0: f64,
    gy0: f64,
    inv_gstep: f64,
    gw: usize,
    max_gx: f64,
    max_gy: f64,
}

/// Pre-allocated reusable 3D ellipsoid + SDF + Marching Squares rendering engine.
/// Zero large heap allocations in steady-state 60 FPS rendering.
pub struct Rig3dRenderer {
    // 48-direction unit circle LUT
    dir_cos: [f64; SUPPORT_DIRS],
    dir_sin: [f64; SUPPORT_DIRS],

    // Ellipsoid SOA buffers (`MAX_ELLIPSOIDS`)
    count: usize,
    part_id: [u8; MAX_ELLIPSOIDS],
    world_y: [f64; MAX_ELLIPSOIDS],
    px: [f64; MAX_ELLIPSOIDS],
    py: [f64; MAX_ELLIPSOIDS],
    pdepth: [f64; MAX_ELLIPSOIDS],
    cxx: [f64; MAX_ELLIPSOIDS],
    cxy: [f64; MAX_ELLIPSOIDS],
    cyy: [f64; MAX_ELLIPSOIDS],
    inv_xx: [f64; MAX_ELLIPSOIDS],
    inv_xy: [f64; MAX_ELLIPSOIDS],
    inv_yy: [f64; MAX_ELLIPSOIDS],
    grad_x: [f64; MAX_ELLIPSOIDS],
    grad_y: [f64; MAX_ELLIPSOIDS],
    depth_var: [f64; MAX_ELLIPSOIDS],
    rad_sq: [f64; MAX_ELLIPSOIDS],
    rad_sq_3: [f64; MAX_ELLIPSOIDS],
    rad_mean: [f64; MAX_ELLIPSOIDS],

    // Ground shadow ellipsoid buffers
    sh_x: [f64; MAX_ELLIPSOIDS],
    sh_z: [f64; MAX_ELLIPSOIDS],
    sh_xx: [f64; MAX_ELLIPSOIDS],
    sh_xz: [f64; MAX_ELLIPSOIDS],
    sh_zz: [f64; MAX_ELLIPSOIDS],
    sh_r: [f64; MAX_ELLIPSOIDS],

    // 48-direction support points & distances
    sup_x: Vec<f64>,
    sup_y: Vec<f64>,
    sup_d: Vec<f64>,
    sup_pad: Vec<f64>,
    pair_d: [f64; SUPPORT_DIRS],

    spans: Vec<PartSpan>,
    chest_at: usize,

    // Adaptive SDF grid scratch buffers
    gw: usize,
    gh: usize,
    gx0: f64,
    gy0: f64,
    gstep: f64,
    gcap: usize,
    part_sdf: [Vec<f32>; PART_COUNT],
    ear_pure_sdf: [Vec<f32>; 2],
    fused_sdf: Vec<f32>,
    solid_sdf: Vec<f32>,
    saved_sdf: Vec<f32>,
    blur_tmp: Vec<f32>,
    ms_edges: Vec<i32>,

    // Reusable contour extraction & internal crease scratch buffers
    contour_pts: Vec<f32>,
    contour_ranges: Vec<(usize, usize)>,
    contour_smooth_tmp: Vec<f32>,
    crease_w: Vec<f32>,
    crease_nx: Vec<f32>,
    crease_ny: Vec<f32>,
    crease_tmp: Vec<f32>,

    // Reusable fur clip mask
    clip_mask: Option<Mask>,
}

impl Default for Rig3dRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Rig3dRenderer {
    pub fn new() -> Self {
        let mut dir_cos = [0.0; SUPPORT_DIRS];
        let mut dir_sin = [0.0; SUPPORT_DIRS];
        for i in 0..SUPPORT_DIRS {
            let a = (i as f64 / SUPPORT_DIRS as f64) * TWO_PI;
            dir_cos[i] = a.cos();
            dir_sin[i] = a.sin();
        }
        Self {
            dir_cos,
            dir_sin,
            count: 0,
            part_id: [0; MAX_ELLIPSOIDS],
            world_y: [0.0; MAX_ELLIPSOIDS],
            px: [0.0; MAX_ELLIPSOIDS],
            py: [0.0; MAX_ELLIPSOIDS],
            pdepth: [0.0; MAX_ELLIPSOIDS],
            cxx: [0.0; MAX_ELLIPSOIDS],
            cxy: [0.0; MAX_ELLIPSOIDS],
            cyy: [0.0; MAX_ELLIPSOIDS],
            inv_xx: [0.0; MAX_ELLIPSOIDS],
            inv_xy: [0.0; MAX_ELLIPSOIDS],
            inv_yy: [0.0; MAX_ELLIPSOIDS],
            grad_x: [0.0; MAX_ELLIPSOIDS],
            grad_y: [0.0; MAX_ELLIPSOIDS],
            depth_var: [0.0; MAX_ELLIPSOIDS],
            rad_sq: [0.0; MAX_ELLIPSOIDS],
            rad_sq_3: [0.0; MAX_ELLIPSOIDS],
            rad_mean: [0.0; MAX_ELLIPSOIDS],
            sh_x: [0.0; MAX_ELLIPSOIDS],
            sh_z: [0.0; MAX_ELLIPSOIDS],
            sh_xx: [0.0; MAX_ELLIPSOIDS],
            sh_xz: [0.0; MAX_ELLIPSOIDS],
            sh_zz: [0.0; MAX_ELLIPSOIDS],
            sh_r: [0.0; MAX_ELLIPSOIDS],
            sup_x: vec![0.0; MAX_ELLIPSOIDS * SUPPORT_DIRS],
            sup_y: vec![0.0; MAX_ELLIPSOIDS * SUPPORT_DIRS],
            sup_d: vec![0.0; MAX_ELLIPSOIDS * SUPPORT_DIRS],
            sup_pad: vec![0.0; MAX_ELLIPSOIDS * SUPPORT_DIRS],
            pair_d: [0.0; SUPPORT_DIRS],
            spans: Vec::with_capacity(MAX_SPANS),
            chest_at: 0,
            gw: 0,
            gh: 0,
            gx0: 0.0,
            gy0: 0.0,
            gstep: 1.0,
            gcap: 0,
            part_sdf: std::array::from_fn(|_| Vec::new()),
            ear_pure_sdf: std::array::from_fn(|_| Vec::new()),
            fused_sdf: Vec::new(),
            solid_sdf: Vec::new(),
            saved_sdf: Vec::new(),
            blur_tmp: Vec::new(),
            ms_edges: Vec::new(),
            contour_pts: Vec::new(),
            contour_ranges: Vec::new(),
            contour_smooth_tmp: Vec::new(),
            crease_w: Vec::new(),
            crease_nx: Vec::new(),
            crease_ny: Vec::new(),
            crease_tmp: Vec::new(),
            clip_mask: None,
        }
    }

    /// Analytical 3D depth query at projected point `(x, y)` excluding parts in `exclude_mask` (`hq`).
    #[inline]
    pub fn depth_at(&self, x: f64, y: f64, exclude_mask: u32) -> f64 {
        let mut best = -1e9_f64;
        for i in 0..self.count {
            if self.part_id[i] < 32 && (exclude_mask >> self.part_id[i]) & 1 != 0 {
                continue;
            }
            let dx = x - self.px[i];
            let dy = y - self.py[i];
            if dx * dx + dy * dy > self.rad_sq[i] {
                continue;
            }
            let h = 1.0
                - (dx * dx * self.inv_xx[i]
                    + 2.0 * dx * dy * self.inv_xy[i]
                    + dy * dy * self.inv_yy[i]);
            if h <= 0.0 {
                continue;
            }
            let d = self.pdepth[i]
                + self.grad_x[i] * dx
                + self.grad_y[i] * dy
                + (h * self.depth_var[i]).sqrt();
            if d > best {
                best = d;
            }
        }
        best
    }

    #[allow(clippy::too_many_arguments)]
    fn push_ellipsoid(
        &mut self,
        part: u8,
        center: Vec3,
        mut sxx: f64,
        mut sxy: f64,
        mut sxz: f64,
        mut syy: f64,
        mut syz: f64,
        mut szz: f64,
        floor_y: Option<f64>,
    ) -> usize {
        if self.count >= MAX_ELLIPSOIDS {
            return self.count - 1;
        }
        let idx = self.count;
        self.count += 1;

        if let Some(fy) = floor_y {
            let ry = syy.max(1e-9).sqrt();
            let clearance = center.y - fy;
            if clearance < ry {
                let c = (clearance / ry).max(0.3);
                let u = c.powf(-0.22);
                sxy *= c * u;
                syz *= c * u;
                syy *= c * c;
                sxx *= u * u;
                sxz *= u * u;
                szz *= u * u;
            }
        }

        self.part_id[idx] = part;
        self.world_y[idx] = center.y;
        self.px[idx] = center.x;
        self.py[idx] = center.z * SIN_ELEV - center.y * COS_ELEV;
        self.pdepth[idx] = center.z * COS_ELEV + center.y * SIN_ELEV;

        let p_xx = sxx;
        let p_xy = sxz * SIN_ELEV - sxy * COS_ELEV;
        let p_yy =
            szz * SIN_ELEV * SIN_ELEV - 2.0 * syz * SIN_ELEV * COS_ELEV + syy * COS_ELEV * COS_ELEV;
        let p_xd = sxz * COS_ELEV + sxy * SIN_ELEV;
        let p_yd = szz * SIN_ELEV * COS_ELEV + syz * (SIN_ELEV * SIN_ELEV - COS_ELEV * COS_ELEV)
            - syy * SIN_ELEV * COS_ELEV;
        let p_dd =
            szz * COS_ELEV * COS_ELEV + 2.0 * syz * SIN_ELEV * COS_ELEV + syy * SIN_ELEV * SIN_ELEV;

        self.cxx[idx] = p_xx;
        self.cxy[idx] = p_xy;
        self.cyy[idx] = p_yy;
        let det = (p_xx * p_yy - p_xy * p_xy).max(1e-6);
        let ixx = p_yy / det;
        let ixy = -p_xy / det;
        let iyy = p_xx / det;
        self.inv_xx[idx] = ixx;
        self.inv_xy[idx] = ixy;
        self.inv_yy[idx] = iyy;
        let gx = ixx * p_xd + ixy * p_yd;
        let gy = ixy * p_xd + iyy * p_yd;
        self.grad_x[idx] = gx;
        self.grad_y[idx] = gy;
        self.depth_var[idx] = (p_dd - (gx * p_xd + gy * p_yd)).max(0.0);
        self.rad_sq[idx] = p_xx + p_yy;
        self.rad_sq_3[idx] = self.rad_sq[idx] * 3.0;
        self.rad_mean[idx] = ((p_xx + p_yy) * 0.5).max(0.0).sqrt();

        // Ground-plane shadow ellipsoid
        let eb = (-center.y.max(0.0) / SHADOW_H).exp();
        let lx = SHADOW_LX * eb;
        let lz = SHADOW_LZ * eb;
        let sh_shift = SHADOW_H * (1.0 - eb);
        self.sh_x[idx] = center.x + SHADOW_LX * sh_shift;
        self.sh_z[idx] = center.z + SHADOW_LZ * sh_shift;
        let wxx = sxx + 2.0 * lx * sxy + lx * lx * syy;
        let wxz = sxz + lx * syz + lz * sxy + lx * lz * syy;
        let wzz = szz + 2.0 * lz * syz + lz * lz * syy;
        self.sh_xx[idx] = wxx;
        self.sh_xz[idx] = wxz;
        self.sh_zz[idx] = wzz;
        let avg = (wxx + wzz) * 0.5;
        let diff = ((wxx - wzz) * 0.5).hypot(wxz);
        self.sh_r[idx] = if part >= PART_EAR_L {
            (avg + diff).max(0.0).sqrt()
        } else {
            (avg - diff).max(0.0).sqrt()
        };

        idx
    }

    #[allow(clippy::too_many_arguments)]
    fn push_axis_ellipsoid(
        &mut self,
        part: u8,
        center: Vec3,
        ax: Vec3,
        ay: Vec3,
        az: Vec3,
        rx: f64,
        ry: f64,
        rz: f64,
    ) -> usize {
        let rx2 = rx * rx;
        let ry2 = ry * ry;
        let rz2 = rz * rz;
        self.push_ellipsoid(
            part,
            center,
            ax.x * ax.x * rx2 + ay.x * ay.x * ry2 + az.x * az.x * rz2,
            ax.x * ax.y * rx2 + ay.x * ay.y * ry2 + az.x * az.y * rz2,
            ax.x * ax.z * rx2 + ay.x * ay.z * ry2 + az.x * az.z * rz2,
            ax.y * ax.y * rx2 + ay.y * ay.y * ry2 + az.y * az.y * rz2,
            ax.y * ax.z * rx2 + ay.y * ay.z * ry2 + az.y * az.z * rz2,
            ax.z * ax.z * rx2 + ay.z * ay.z * ry2 + az.z * az.z * rz2,
            None,
        )
    }

    fn push_compiled_part(
        &mut self,
        part: u8,
        skel: &SolvedSkeleton,
        part_spec: &CompiledPart,
        anim_phase: f64,
        speed_norm: f64,
    ) {
        let (origin, ax_x, ax_y, ax_z) = skel.bone_frame(part_spec.bone);
        let world = |local: [f64; 3]| {
            origin
                .add_scaled(ax_x, local[0])
                .add_scaled(ax_y, local[1])
                .add_scaled(ax_z, local[2])
        };
        let mut pos = part_spec.pos;
        let mut end = part_spec.end.unwrap_or(part_spec.pos);
        if let Some(motion) = part_spec.motion {
            let phase_sign = if motion.mirrored && motion.anti_phase {
                -1.0
            } else {
                1.0
            };
            let s = (anim_phase * motion.freq + motion.phase_offset).sin()
                * (1.0 + motion.speed_gain * speed_norm)
                * phase_sign;
            for axis in 0..3 {
                pos[axis] += motion.sway[axis] * s;
                end[axis] += (motion.sway[axis] + motion.flap[axis]) * s;
                if part_spec.shape == PartShape::Ellipsoid {
                    pos[axis] += motion.flap[axis] * s;
                }
            }
        }
        if part_spec.shape == PartShape::CapsuleChain {
            let segments = usize::from(part_spec.segments.max(2));
            for j in 0..segments {
                let u = j as f64 / (segments - 1) as f64;
                let center = world([
                    mix_f64(pos[0], end[0], u),
                    mix_f64(pos[1], end[1], u),
                    mix_f64(pos[2], end[2], u),
                ]);
                let scale = mix_f64(1.0, part_spec.end_scale, u);
                self.push_axis_ellipsoid(
                    part,
                    center,
                    ax_x,
                    ax_y,
                    ax_z,
                    part_spec.radii[0] * scale,
                    part_spec.radii[1] * scale,
                    part_spec.radii[2] * scale,
                );
            }
        } else {
            self.push_axis_ellipsoid(
                part,
                world(pos),
                ax_x,
                ax_y,
                ax_z,
                part_spec.radii[0],
                part_spec.radii[1],
                part_spec.radii[2],
            );
        }
    }

    /// Assembles all 3D ellipsoids for torso, neck, 4 legs + paws, 12-seg tail, skull, ears, and v2 extras.
    fn assemble_ellipsoids(
        &mut self,
        skel: &SolvedSkeleton,
        pose: &CatPose,
        extras: Option<&CompiledRigExtras>,
        hi_detail: bool,
        anim_phase: f64,
        speed_norm: f64,
    ) {
        self.count = 0;
        self.spans.clear();
        let xf = skel.xf;
        let up = skel.up;
        let floor_y = pose.root.y;

        let bx = xf.vec(Vec3::new(1.0, 0.0, 0.0));
        let by = xf.vec(Vec3::new(0.0, 1.0, 0.0));
        let bz = xf.vec(Vec3::new(0.0, 0.0, 1.0));
        let m_xx = bx.x * bx.x + by.x * by.x + bz.x * bz.x;
        let m_xy = bx.x * bx.y + by.x * by.y + bz.x * bz.y;
        let m_xz = bx.x * bx.z + by.x * by.z + bz.x * bz.z;
        let m_yy = bx.y * bx.y + by.y * by.y + bz.y * bz.y;
        let m_yz = bx.y * bx.z + by.y * by.z + bz.y * bz.z;
        let m_zz = bx.z * bx.z + by.z * by.z + bz.z * bz.z;

        let push_sphere = |this: &mut Self, part: u8, c: Vec3, r: f64, fy: Option<f64>| {
            let r2 = r * r;
            this.push_ellipsoid(
                part,
                c,
                m_xx * r2,
                m_xy * r2,
                m_xz * r2,
                m_yy * r2,
                m_yz * r2,
                m_zz * r2,
                fy,
            )
        };

        // Torso & neck
        let profile = skel.profile;
        let skull_radii = profile.skull_radii;
        let ear_height = profile.ear_height;
        let body_start = self.count;
        let is_critter = profile.archetype == RigArchetype::Critter;
        // Upright critters have a short spine; skip the quadruped curl-up volume boost so
        // the compact chest-paws and planted feet stay readable around the pear-shaped body.
        let (r_pelvis, r_mid, r_chest, r_neck) = body_radii(&profile, skel.spine_len, up);
        let spine_steps = if hi_detail { 10 } else { 5 };
        let neck_steps = if hi_detail { 8 } else { 3 };

        for i in 0..=spine_steps {
            let u = i as f64 / spine_steps as f64;
            let om = 1.0 - u;
            let r = om * om * r_pelvis + 2.0 * u * om * r_mid + u * u * r_chest;
            let c = Vec3::quad_bezier(skel.pelvis, skel.mid, skel.chest, u);
            push_sphere(self, PART_BODY, c, r, Some(floor_y));
        }
        for i in 1..=neck_steps {
            let u = i as f64 / neck_steps as f64;
            let r = mix_f64(r_chest, r_neck, u.sqrt());
            let c = Vec3::quad_bezier(skel.chest, skel.neck_ctl, skel.head, u);
            push_sphere(self, PART_BODY, c, r, Some(floor_y));
        }
        self.spans.push(PartSpan {
            part: PART_BODY,
            a: body_start,
            b: self.count - 1,
            rim: 0,
            melt: 0.0,
        });
        self.chest_at = body_start + spine_steps;

        // 4 Legs + anisotropic foot ellipsoids (legless Floater uses a fused dome/blob).
        let leg_steps = if hi_detail { 8 } else { 4 };
        if profile.archetype != RigArchetype::Floater {
            for (li, leg) in skel.legs.iter().enumerate() {
                // Hidden front limbs stay solved in `skel` for leg-attached parts and paw FX.
                if profile.hide_front_limbs && li < 2 {
                    continue;
                }
                let part = 1 + li as u8;
                let anchor = leg
                    .hip
                    .lerp(if leg.front { skel.chest } else { skel.pelvis }, 0.22);
                let leg_start = self.count;
                let ctl = Vec3::new(
                    leg.knee.x * 1.7 - (leg.hip.x + leg.paw.x) * 0.35,
                    leg.knee.y * 1.7 - (leg.hip.y + leg.paw.y) * 0.35,
                    leg.knee.z * 1.7 - (leg.hip.z + leg.paw.z) * 0.35,
                );
                let leg_plump = profile.leg_plump;
                let r0 = if leg.front {
                    7.4 + leg_plump
                } else {
                    mix_f64(8.6, 12.0, up) + leg_plump
                };
                let r1 = if leg.front {
                    6.4 + leg_plump * 0.8
                } else {
                    mix_f64(7.2, 9.5, up) + leg_plump * 0.8
                };
                let r2 = 5.1 + leg_plump * 0.55;
                let stubby = is_critter || profile.leg_scale < 0.85;
                let limb_k = if stubby {
                    (0.68 + 0.18 * profile.leg_scale.clamp(0.35, 1.2)).clamp(0.72, 0.90)
                } else {
                    1.0
                };
                let foot_k = if stubby { limb_k.max(0.80) } else { 1.0 };
                let (r0, r1, r2) = if stubby {
                    (r0 * limb_k, r1 * limb_k, r2 * limb_k)
                } else {
                    (r0, r1, r2)
                };
                for j in 0..=leg_steps {
                    let u = j as f64 / leg_steps as f64;
                    let om = 1.0 - u;
                    let r = om * om * r0 + 2.0 * u * om * r1 + u * u * r2;
                    let c = Vec3::quad_bezier(anchor, ctl, leg.paw, u);
                    push_sphere(self, part, c, r, Some(floor_y));
                }
                let fdir = xf.vec(leg.dir);
                let (fa, fb, fc) = if stubby {
                    let fa_r = 4.5 * foot_k;
                    let fb_r = 7.0 * foot_k;
                    let fc_r = 5.2 * foot_k;
                    let fa = fa_r * fa_r;
                    (fa, fb_r * fb_r - fa, fc_r * fc_r - fa)
                } else {
                    let fa = 4.5_f64 * 4.5;
                    (fa, 7.0_f64 * 7.0 - fa, 5.2_f64 * 5.2 - fa)
                };
                let fside_l = Vec3::new(0.0, 1.0, 0.0)
                    .cross(leg.dir)
                    .norm_or(Vec3::new(1.0, 0.0, 0.0));
                let fside = xf.vec(fside_l);
                self.push_ellipsoid(
                    part,
                    leg.foot,
                    m_xx * fa + fdir.x * fdir.x * fb + fside.x * fside.x * fc,
                    m_xy * fa + fdir.x * fdir.y * fb + fside.x * fside.y * fc,
                    m_xz * fa + fdir.x * fdir.z * fb + fside.x * fside.z * fc,
                    m_yy * fa + fdir.y * fdir.y * fb + fside.y * fside.y * fc,
                    m_yz * fa + fdir.y * fdir.z * fb + fside.y * fside.z * fc,
                    m_zz * fa + fdir.z * fdir.z * fb + fside.z * fside.z * fc,
                    Some(floor_y),
                );
                self.spans.push(PartSpan {
                    part,
                    a: leg_start,
                    b: self.count - 1,
                    rim: 1,
                    melt: 0.0,
                });
            }
        }

        // Tail
        if profile.tail_shape != TailShape::None {
            let tail_start = self.count;
            for i in 0..=TAIL_SEGMENTS {
                push_sphere(
                    self,
                    PART_TAIL,
                    skel.tail[i],
                    tail_radius_for_profile(profile, i as f64),
                    None,
                );
                if hi_detail && i < TAIL_SEGMENTS {
                    let p0 = skel.tail[i.saturating_sub(1)];
                    let p1 = skel.tail[i];
                    let p2 = skel.tail[i + 1];
                    let p3 = skel.tail[(i + 2).min(TAIL_SEGMENTS)];
                    let mid = Vec3::new(
                        (9.0 * (p1.x + p2.x) - p0.x - p3.x) / 16.0,
                        (9.0 * (p1.y + p2.y) - p0.y - p3.y) / 16.0,
                        (9.0 * (p1.z + p2.z) - p0.z - p3.z) / 16.0,
                    );
                    push_sphere(
                        self,
                        PART_TAIL,
                        mid,
                        tail_radius_for_profile(profile, i as f64 + 0.5),
                        None,
                    );
                }
            }
            self.spans.push(PartSpan {
                part: PART_TAIL,
                a: tail_start,
                b: self.count - 1,
                rim: 1,
                melt: 0.0,
            });
        }

        // Skull
        let ha = skel.head_axes;
        let skull_start = self.count;
        self.push_axis_ellipsoid(
            PART_SKULL,
            skel.head,
            ha.x,
            ha.y,
            ha.z,
            skull_radii[0],
            skull_radii[1],
            skull_radii[2],
        );
        self.spans.push(PartSpan {
            part: PART_SKULL,
            a: skull_start,
            b: self.count - 1,
            rim: 2,
            melt: 0.0,
        });

        // Bilateral puffy hamster cheek pouches (kept on PART_SKULL so face decals ignore them).
        if profile.cheek_puff > 0.01 {
            let cheek_start = self.count;
            let puff = 0.65 + 0.35 * profile.cheek_puff;
            let cheek_r = [
                0.46 * skull_radii[0] * puff,
                0.40 * skull_radii[1] * puff,
                0.44 * skull_radii[2] * puff,
            ];
            for side in [1.0, -1.0] {
                let center = skel.head_pt(
                    side * 0.60 * skull_radii[0],
                    -0.24 * skull_radii[1],
                    0.28 * skull_radii[2],
                );
                self.push_axis_ellipsoid(
                    PART_SKULL, center, ha.x, ha.y, ha.z, cheek_r[0], cheek_r[1], cheek_r[2],
                );
            }
            self.spans.push(PartSpan {
                part: PART_SKULL,
                a: cheek_start,
                b: self.count - 1,
                rim: 0,
                melt: 0.0,
            });
        }

        // Smooth sculpted 3D muzzle/snout when the profile requests one.
        if profile.has_muzzle {
            let muzzle_start = self.count;
            let muzzle_steps = if hi_detail { 5 } else { 3 };
            for j in 0..=muzzle_steps {
                let u = j as f64 / muzzle_steps as f64;
                let c = skel.muzzle_base.lerp(skel.muzzle_tip, u);
                let r = mix_f64(skel.muzzle_r0, skel.muzzle_r1, u.powf(0.92));
                push_sphere(self, PART_MUZZLE, c, r, None);
            }
            self.spans.push(PartSpan {
                part: PART_MUZZLE,
                a: muzzle_start,
                b: self.count - 1,
                rim: 0,
                melt: 0.0,
            });
        }

        // Sculpted 3D Ears (L and R)
        if profile.ear_shape != EarShape::None {
            let ear_steps = if hi_detail { 12 } else { 6 };
            for (part, side, ep) in [
                (PART_EAR_L, 1.0, &pose.ear_l),
                (PART_EAR_R, -1.0, &pose.ear_r),
            ] {
                let ear_start = self.count;
                for j in 0..ear_steps {
                    let u = j as f64 / (ear_steps - 1) as f64;
                    let d = ear_height * (0.4 * u + 0.6 * u * u);
                    let sl = eval_ear_slice_for_profile(profile, side, ep, d);
                    let ca = sl.a.cos();
                    let sa = sl.a.sin();
                    let cb = sl.b.cos();
                    let sb = sl.b.sin();
                    let ear_axis = |lx: f64, ly: f64, lz: f64| -> Vec3 {
                        let py = ly * ca - lz * sa;
                        let pz = ly * sa + lz * ca;
                        let rx = lx * cb - py * sb;
                        let ry = lx * sb + py * cb;
                        Vec3::new(
                            ha.x.x * rx + ha.y.x * ry + ha.z.x * pz,
                            ha.x.y * rx + ha.y.y * ry + ha.z.y * pz,
                            ha.x.z * rx + ha.y.z * ry + ha.z.z * pz,
                        )
                    };
                    self.push_axis_ellipsoid(
                        part,
                        skel.head_pt(sl.x, sl.y, sl.z),
                        ear_axis(1.0, 0.0, 0.0),
                        ear_axis(0.0, 1.0, 0.0),
                        ear_axis(0.0, 0.0, 1.0),
                        sl.hw,
                        1.85 + 0.045 * d,
                        sl.th,
                    );
                }
                self.spans.push(PartSpan {
                    part,
                    a: ear_start,
                    b: self.count - 1,
                    rim: 3,
                    melt: 0.0,
                });
                // Smooth weld base of ear into skull
                let weld_a = self.count - 1;
                self.push_axis_ellipsoid(
                    PART_SKULL,
                    skel.head,
                    ha.x,
                    ha.y,
                    ha.z,
                    skull_radii[0] * 0.995,
                    skull_radii[1] * 0.995,
                    skull_radii[2] * 0.995,
                );
                self.spans.push(PartSpan {
                    part,
                    a: weld_a,
                    b: self.count - 1,
                    rim: 0,
                    melt: 0.0,
                });
            }
        }

        if let Some(extras) = extras {
            for compiled in &extras.fused_parts {
                let parent = bone_parent_part(compiled.bone);
                let start = self.count;
                self.push_compiled_part(parent, skel, compiled, anim_phase, speed_norm);
                if self.count > start {
                    self.spans.push(PartSpan {
                        part: parent,
                        a: start,
                        b: self.count - 1,
                        rim: 0,
                        melt: compiled.melt as f32,
                    });
                }
            }
            for (idx, solid) in extras.solid_parts.iter().take(MAX_SOLID_PARTS).enumerate() {
                let part = PART_SOLID_BASE + idx as u8;
                let start = self.count;
                self.push_compiled_part(part, skel, &solid.part, anim_phase, speed_norm);
                if self.count > start {
                    self.spans.push(PartSpan {
                        part,
                        a: start,
                        b: self.count - 1,
                        rim: 0,
                        melt: 0.0,
                    });
                }
            }
        }
    }

    fn compute_support(&mut self, dir_step: usize) {
        for i in 0..self.count {
            let xx = self.cxx[i];
            let xy = self.cxy[i];
            let yy = self.cyy[i];
            let cx = self.px[i];
            let cy = self.py[i];
            let base = i * SUPPORT_DIRS;
            let mut g = 0;
            while g < SUPPORT_DIRS {
                let dx = self.dir_cos[g];
                let dy = self.dir_sin[g];
                let tx = xx * dx + xy * dy;
                let ty = xy * dx + yy * dy;
                let w = (tx * dx + ty * dy).max(1e-12).sqrt();
                self.sup_x[base + g] = cx + tx / w;
                self.sup_y[base + g] = cy + ty / w;
                self.sup_d[base + g] = cx * dx + cy * dy + w;
                g += dir_step;
            }
        }
    }

    fn draw_shadow(
        &mut self,
        pixmap: &mut Pixmap,
        pose: &CatPose,
        base_xf: Transform,
        hi_detail: bool,
    ) {
        let total_alpha = clamp_f64(pose.shadow.alpha, 0.0, 1.0) * 0.16;
        if total_alpha <= 0.002 {
            return;
        }
        let sc = pose.shadow.scale;
        let passes = if hi_detail { 11 } else { 8 };
        let rx = pose.root.x;
        let rz = pose.root.z;
        const STEP: usize = 4;

        for i in 0..self.count {
            let base = i * SUPPORT_DIRS;
            let gx = rx + (self.sh_x[i] - rx) * sc;
            let gz = rz + (self.sh_z[i] - rz) * sc;
            let xx = self.sh_xx[i] * sc * sc;
            let xz = self.sh_xz[i] * sc * sc;
            let zz = self.sh_zz[i] * sc * sc;
            let mut g = 0;
            while g < SUPPORT_DIRS {
                let dx = self.dir_cos[g];
                let dy = self.dir_sin[g];
                let tx = xx * dx + xz * dy;
                let ty = xz * dx + zz * dy;
                let m = (tx * dx + ty * dy).max(1e-12).sqrt();
                self.sup_x[base + g] = gx + tx / m;
                self.sup_y[base + g] = gz + ty / m;
                self.sup_d[base + g] = gx * dx + gz * dy + m;
                self.sup_pad[base + g] = m * 0.95;
                g += STEP;
            }
        }

        let layer_alpha = (1.0 - (1.0 - total_alpha).powf(1.0 / passes as f64)) as f32;
        let mut paint = Paint::default();
        paint.set_color(rgba_alpha([0, 0, 0, 255], layer_alpha));
        paint.anti_alias = true;
        let shadow_xf = base_xf.pre_scale(1.0, SIN_ELEV as f32);

        for pass in 0..passes {
            let s = mix_f64(-4.5, 4.5, pass as f64 / (passes - 1) as f64);
            let mut pb = PathBuilder::new();
            for sp in &self.spans {
                let stride = if sp.part >= PART_EAR_L && sp.part < PART_SOLID_BASE && sp.b > sp.a {
                    sp.b - sp.a
                } else if sp.a == sp.b {
                    1
                } else if sp.part == PART_TAIL {
                    2
                } else {
                    1
                };
                let limit = sp.b.max(sp.a + 1);
                let mut t = sp.a;
                while t < limit {
                    let t2 = (t + stride).min(sp.b);
                    let b1 = t * SUPPORT_DIRS;
                    let b2 = t2 * SUPPORT_DIRS;
                    let off1 = s * (0.55 + self.world_y[t].max(0.0) / 38.0);
                    let off2 = s * (0.55 + self.world_y[t2].max(0.0) / 38.0);
                    if !(off1 < -self.sh_r[t] && off2 < -self.sh_r[t2]) {
                        let mut q = 0;
                        while q < SUPPORT_DIRS {
                            let dx = self.dir_cos[q];
                            let dy = self.dir_sin[q];
                            let d1 = off1.max(-self.sup_pad[b1 + q]);
                            let d2 = off2.max(-self.sup_pad[b2 + q]);
                            let pick1 = self.sup_d[b1 + q] + d1 >= self.sup_d[b2 + q] + d2;
                            let idx = (if pick1 { b1 } else { b2 }) + q;
                            let off = if pick1 { d1 } else { d2 };
                            let x = (self.sup_x[idx] + dx * off) as f32;
                            let y = (self.sup_y[idx] + dy * off) as f32;
                            if q == 0 {
                                pb.move_to(x, y);
                            } else {
                                pb.line_to(x, y);
                            }
                            q += STEP;
                        }
                        pb.close();
                    }
                    t += stride;
                }
            }
            if let Some(path) = pb.finish() {
                pixmap.fill_path(&path, &paint, FillRule::Winding, shadow_xf, None);
            }
        }
    }

    fn prepare_grid(&mut self, eff_scale: f64) {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for i in 0..self.count {
            let rx = self.cxx[i].max(0.0).sqrt();
            let ry = self.cyy[i].max(0.0).sqrt();
            min_x = min_x.min(self.px[i] - rx);
            max_x = max_x.max(self.px[i] + rx);
            min_y = min_y.min(self.py[i] - ry);
            max_y = max_y.max(self.py[i] + ry);
        }
        let step = if eff_scale > 3.0 {
            0.55
        } else {
            clamp_f64(3.2 / eff_scale.max(0.5), 1.0, 1.25)
        };
        self.gstep = step;
        self.gx0 = ((min_x - SDF_PAD) / step).floor() * step;
        self.gy0 = ((min_y - SDF_PAD) / step).floor() * step;
        self.gw = (((max_x + SDF_PAD - self.gx0) / step).ceil() as usize) + 1;
        self.gh = (((max_y + SDF_PAD - self.gy0) / step).ceil() as usize) + 1;
        let needed = self.gw * self.gh;
        if needed > self.gcap {
            self.gcap = (needed as f64 * 1.3).ceil() as usize;
            for arr in &mut self.part_sdf {
                arr.resize(self.gcap, SDF_INF);
            }
            for arr in &mut self.ear_pure_sdf {
                arr.resize(self.gcap, SDF_INF);
            }
            self.fused_sdf.resize(self.gcap, SDF_INF);
            self.solid_sdf.resize(self.gcap, SDF_INF);
            self.saved_sdf.resize(self.gcap, SDF_INF);
            self.blur_tmp.resize(self.gcap, 0.0);
            self.ms_edges.resize(self.gcap * 2, -1);
        }
    }

    fn part_bounds(&self, part: u8) -> [usize; 4] {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for i in 0..self.count {
            if self.part_id[i] == part
                || (matches!(part, PART_EAR_L | PART_EAR_R) && self.part_id[i] == PART_SKULL)
            {
                let r = self.rad_mean[i] * 1.5 + 4.0;
                min_x = min_x.min(self.px[i] - r);
                max_x = max_x.max(self.px[i] + r);
                min_y = min_y.min(self.py[i] - r);
                max_y = max_y.max(self.py[i] + r);
            }
        }
        [
            (((min_x - self.gx0) / self.gstep).floor().max(0.0) as usize).min(self.gw - 1),
            (((min_y - self.gy0) / self.gstep).floor().max(0.0) as usize).min(self.gh - 1),
            (((max_x - self.gx0) / self.gstep).ceil().max(0.0) as usize).min(self.gw - 1),
            (((max_y - self.gy0) / self.gstep).ceil().max(0.0) as usize).min(self.gh - 1),
        ]
    }

    /// Evaluates exact 2D convex-hull SDF for ellipsoid pair `(e1, e2)` into `part_sdf[part]` (`zA`).
    fn stamp_pair(
        &mut self,
        part: usize,
        e1: usize,
        e2: usize,
        dir_step: usize,
        smin_k: f64,
        shrink: f64,
    ) {
        let b1 = e1 * SUPPORT_DIRS;
        let b2 = e2 * SUPPORT_DIRS;
        let mut g = 0;
        while g < SUPPORT_DIRS {
            self.pair_d[g] = self.sup_d[b1 + g].max(self.sup_d[b2 + g]) - shrink;
            g += dir_step;
        }
        const OCT: usize = SUPPORT_DIRS / 8;
        let x0 = (((-self.pair_d[SUPPORT_DIRS / 2] - SDF_PAD - self.gx0) / self.gstep)
            .floor()
            .max(0.0) as usize)
            .min(self.gw - 1);
        let x1 = (((self.pair_d[0] + SDF_PAD - self.gx0) / self.gstep)
            .ceil()
            .max(0.0) as usize)
            .min(self.gw - 1);
        let y0 = (((-self.pair_d[SUPPORT_DIRS * 3 / 4] - SDF_PAD - self.gy0) / self.gstep)
            .floor()
            .max(0.0) as usize)
            .min(self.gh - 1);
        let y1 = (((self.pair_d[SUPPORT_DIRS / 4] + SDF_PAD - self.gy0) / self.gstep)
            .ceil()
            .max(0.0) as usize)
            .min(self.gh - 1);

        let d0 = self.pair_d[0];
        let d1 = self.pair_d[OCT];
        let d2 = self.pair_d[2 * OCT];
        let d3 = self.pair_d[3 * OCT];
        let d4 = self.pair_d[4 * OCT];
        let d5 = self.pair_d[5 * OCT];
        let d6 = self.pair_d[6 * OCT];
        let d7 = self.pair_d[7 * OCT];

        let mid_x = 0.5 * (self.px[e1] + self.px[e2]);
        let mid_y = 0.5 * (self.py[e1] + self.py[e2]);
        let bound_r = (self.cxx[e1].max(self.cyy[e1]) + self.cxy[e1].abs())
            .sqrt()
            .max((self.cxx[e2].max(self.cyy[e2]) + self.cxy[e2].abs()).sqrt())
            + 0.5 * (self.px[e1] - self.px[e2]).hypot(self.py[e1] - self.py[e2])
            - shrink;

        let gw = self.gw;
        let gx0 = self.gx0;
        let gy0 = self.gy0;
        let gstep = self.gstep;
        let dir_cos = &self.dir_cos;
        let dir_sin = &self.dir_sin;
        let pair_d = &self.pair_d;
        let grid = &mut self.part_sdf[part];
        let lim_max = bound_r + SDF_PAD;

        for iy in y0..=y1 {
            let py = gy0 + iy as f64 * gstep;
            let dy = py - mid_y;
            let dy2 = dy * dy;
            if lim_max < 0.0 || dy2 > lim_max * lim_max {
                continue;
            }
            let row = iy * gw;
            let mut px = gx0 + x0 as f64 * gstep;
            let mut dx_mid = px - mid_x;
            for ix in x0..=x1 {
                let cell = row + ix;
                let cur = grid[cell] as f64;
                if cur >= -7.0 {
                    let lim = bound_r + (cur + smin_k).min(SDF_PAD);
                    if lim >= 0.0 && dx_mid * dx_mid + dy2 <= lim * lim {
                        let diag_p = (px + py) * FRAC_1_SQRT_2;
                        let diag_m = (py - px) * FRAC_1_SQRT_2;

                        let mut best = px - d0;
                        let mut best_idx = 0usize;
                        let mut c = diag_p - d1;
                        if c > best {
                            best = c;
                            best_idx = OCT;
                        }
                        c = py - d2;
                        if c > best {
                            best = c;
                            best_idx = 2 * OCT;
                        }
                        c = diag_m - d3;
                        if c > best {
                            best = c;
                            best_idx = 3 * OCT;
                        }
                        c = -px - d4;
                        if c > best {
                            best = c;
                            best_idx = 4 * OCT;
                        }
                        c = -diag_p - d5;
                        if c > best {
                            best = c;
                            best_idx = 5 * OCT;
                        }
                        c = -py - d6;
                        if c > best {
                            best = c;
                            best_idx = 6 * OCT;
                        }
                        c = -diag_m - d7;
                        if c > best {
                            best = c;
                            best_idx = 7 * OCT;
                        }
                        if best <= cur + smin_k && best <= SDF_PAD {
                            let mut next_i = best_idx + dir_step;
                            if next_i == SUPPORT_DIRS {
                                next_i = 0;
                            }
                            let mut v_next =
                                px * dir_cos[next_i] + py * dir_sin[next_i] - pair_d[next_i];
                            let prev_i = if best_idx == 0 {
                                SUPPORT_DIRS - dir_step
                            } else {
                                best_idx - dir_step
                            };
                            let mut v_prev =
                                px * dir_cos[prev_i] + py * dir_sin[prev_i] - pair_d[prev_i];

                            if v_next > best {
                                while v_next > best {
                                    v_prev = best;
                                    best = v_next;
                                    best_idx = if best_idx + dir_step == SUPPORT_DIRS {
                                        0
                                    } else {
                                        best_idx + dir_step
                                    };
                                    let ni = if best_idx + dir_step == SUPPORT_DIRS {
                                        0
                                    } else {
                                        best_idx + dir_step
                                    };
                                    v_next = px * dir_cos[ni] + py * dir_sin[ni] - pair_d[ni];
                                }
                            } else {
                                while v_prev > best {
                                    v_next = best;
                                    best = v_prev;
                                    best_idx = if best_idx == 0 {
                                        SUPPORT_DIRS - dir_step
                                    } else {
                                        best_idx - dir_step
                                    };
                                    let pi = if best_idx == 0 {
                                        SUPPORT_DIRS - dir_step
                                    } else {
                                        best_idx - dir_step
                                    };
                                    v_prev = px * dir_cos[pi] + py * dir_sin[pi] - pair_d[pi];
                                }
                            }

                            let denom = 2.0 * best - v_prev - v_next;
                            if denom > 1e-6 {
                                best += (v_next - v_prev) * (v_next - v_prev) / (8.0 * denom);
                            }

                            if smin_k > 0.0 {
                                let h = (smin_k - (best - cur).abs()).max(0.0) / smin_k;
                                grid[cell] = (best.min(cur) - h * h * smin_k * 0.25) as f32;
                            } else if best < cur {
                                grid[cell] = best as f32;
                            }
                        }
                    }
                }
                px += gstep;
                dx_mid += gstep;
            }
        }
    }

    fn blur_grid_inplace(
        grid: &mut [f32],
        tmp: &mut [f32],
        gw: usize,
        iters: usize,
        bounds: [usize; 4],
    ) {
        let [x0, y0, x1, y1] = bounds;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        for _ in 0..iters {
            for iy in y0..=y1 {
                let start = iy * gw + x0;
                let end = iy * gw + x1;
                tmp[start] = grid[start];
                tmp[end] = grid[end];
                for k in (start + 1)..end {
                    tmp[k] = (grid[k - 1] + 2.0 * grid[k] + grid[k + 1]) * 0.25;
                }
            }
            for iy in (y0 + 1)..y1 {
                let start = iy * gw + x0;
                let end = iy * gw + x1;
                for k in start..=end {
                    grid[k] = (tmp[k - gw] + 2.0 * tmp[k] + tmp[k + gw]) * 0.25;
                }
            }
        }
    }

    #[inline]
    fn smin_f32(a: f32, b: f32, k: f32) -> f32 {
        let h = k - (a - b).abs();
        a.min(b) - if h > 0.0 { h * h / (4.0 * k) } else { 0.0 }
    }

    /// Builds per-part SDFs + fused silhouette SDF with ear-tip sharpness preservation (`bA`).
    fn build_sdf(
        &mut self,
        eff_scale: f64,
        dir_step: usize,
        skel: &SolvedSkeleton,
        pose: &CatPose,
    ) {
        self.prepare_grid(eff_scale);
        let n_cells = self.gw * self.gh;
        let mut touched = [false; PART_COUNT];

        let mut spans_buf = [PartSpan {
            part: 0,
            a: 0,
            b: 0,
            rim: 0,
            melt: 0.0,
        }; MAX_SPANS];
        let n_spans = self.spans.len().min(MAX_SPANS);
        debug_assert_eq!(n_spans, self.spans.len());
        spans_buf[..n_spans].copy_from_slice(&self.spans[..n_spans]);
        for arr in &mut self.ear_pure_sdf {
            arr[..n_cells].fill(SDF_INF);
        }
        for sp in &spans_buf[..n_spans] {
            let p = sp.part as usize;
            if !touched[p] {
                touched[p] = true;
                self.part_sdf[p][..n_cells].fill(SDF_INF);
            }
            let is_leg = sp.rim == 1 && sp.part != PART_TAIL;
            if sp.part >= PART_SOLID_BASE && sp.b > sp.a {
                // CapsuleChain centers and radii interpolate linearly, so the smooth tapered
                // capsule is exactly the convex hull of its first and last ellipsoids.
                self.stamp_pair(p, sp.a, sp.b, dir_step, 0.0, 0.0);
            } else {
                let limit = sp.b.max(sp.a + 1);
                for j in sp.a..limit {
                    let j2 = (j + 1).min(sp.b);
                    let smin_k = if sp.melt > 0.0 {
                        f64::from(sp.melt)
                    } else if sp.part >= PART_SOLID_BASE {
                        1.2
                    } else if is_leg && j == limit - 1 {
                        2.5
                    } else {
                        0.0
                    };
                    self.stamp_pair(p, j, j2, dir_step, smin_k, 0.0);
                }
            }
            // Snapshot pure ear SDF BEFORE the `rim == 0` skull-weld span stamps the full skull into `part_sdf[ear]`.
            if (sp.part == PART_EAR_L || sp.part == PART_EAR_R) && sp.rim != 0 {
                let ei = (sp.part - PART_EAR_L) as usize;
                self.ear_pure_sdf[ei][..n_cells].copy_from_slice(&self.part_sdf[p][..n_cells]);
            }
        }
        for (part, &was_touched) in touched.iter().enumerate() {
            if !was_touched {
                self.part_sdf[part][..n_cells].fill(SDF_INF);
            }
        }

        // Crouch belly fill (fuses curled paws under torso when sitting/sleeping)
        let root_y = pose.root.y;
        let up = skel.up;
        let crouch = (1.0 - smoothstep_f64(17.0, 24.0, skel.pelvis.y - root_y))
            * (1.0 - smoothstep_f64(0.2, 0.6, pose.root.roll.abs()));
        if crouch > 0.02 && skel.profile.archetype != RigArchetype::Floater {
            let critter_upright = skel.profile.archetype == RigArchetype::Critter && up > 0.35;
            let mut paw_info: [(usize, f64, bool); 4] = [(0, 0.0, false); 4];
            let mut pi = 0usize;
            for sp in &spans_buf[..n_spans] {
                if sp.rim == 1 && sp.part != PART_TAIL && pi < 4 {
                    let raised = critter_upright && self.world_y[sp.b] > root_y + 10.0;
                    if !raised {
                        paw_info[pi] = (
                            sp.b,
                            (self.world_y[sp.b] - root_y - 5.0).max(0.0),
                            sp.part <= 2,
                        );
                        pi += 1;
                    }
                }
            }
            if pi >= 2 {
                let chest_idx = self.chest_at;
                for q in 0..pi {
                    for m in (q + 1)..pi {
                        let shrink = 14.0 * (1.0 - crouch) + 1.2 * paw_info[q].1.max(paw_info[m].1);
                        self.stamp_pair(
                            PART_BODY as usize,
                            paw_info[q].0,
                            paw_info[m].0,
                            dir_step,
                            0.0,
                            shrink,
                        );
                    }
                    if paw_info[q].2 && up > 0.05 {
                        let shrink = 14.0 * (1.0 - crouch * up) + 1.2 * paw_info[q].1;
                        self.stamp_pair(
                            PART_BODY as usize,
                            chest_idx,
                            paw_info[q].0,
                            dir_step,
                            0.0,
                            shrink,
                        );
                    }
                }
            }
        }

        let blur_iters = |sigma: f64, gstep: f64| -> usize {
            ((2.0 * sigma * sigma) / (gstep * gstep)).round().max(0.0) as usize
        };
        let leg_blur = blur_iters(1.1, self.gstep);
        for (leg_p, &is_touched) in touched.iter().enumerate().take(5).skip(1) {
            if is_touched {
                let b = self.part_bounds(leg_p as u8);
                Self::blur_grid_inplace(
                    &mut self.part_sdf[leg_p],
                    &mut self.blur_tmp,
                    self.gw,
                    leg_blur,
                    b,
                );
            }
        }

        let leg_melt = (0.5 + 4.5 * (1.0 - crouch)) as f32;
        let critter_round_ears = skel.profile.archetype == RigArchetype::Critter
            && skel.profile.ear_shape == EarShape::Round;
        let ear_melt: f32 = if critter_round_ears { 0.75 } else { 2.0 };
        const MUZZLE_MELT: f32 = 4.2;
        let has_muzzle = touched[PART_MUZZLE as usize];

        for idx in 0..n_cells {
            let body = self.part_sdf[PART_BODY as usize][idx];
            let skull = if has_muzzle {
                Self::smin_f32(
                    self.part_sdf[PART_SKULL as usize][idx],
                    self.part_sdf[PART_MUZZLE as usize][idx],
                    MUZZLE_MELT,
                )
            } else {
                self.part_sdf[PART_SKULL as usize][idx]
            };
            let mut m = Self::smin_f32(body, skull, 4.0);
            if skel.profile.archetype != RigArchetype::Floater {
                for leg_sdf in &self.part_sdf[1..=4] {
                    let v = Self::smin_f32(body, leg_sdf[idx], leg_melt);
                    if v < m {
                        m = v;
                    }
                }
            }
            let ears = self.part_sdf[PART_EAR_L as usize][idx]
                .min(self.part_sdf[PART_EAR_R as usize][idx]);
            self.fused_sdf[idx] = m.min(Self::smin_f32(skull, ears, ear_melt));
        }

        self.saved_sdf[..n_cells].copy_from_slice(&self.fused_sdf[..n_cells]);
        let full = [0, 0, self.gw - 1, self.gh - 1];
        let body_blur = blur_iters(1.7, self.gstep);
        Self::blur_grid_inplace(
            &mut self.fused_sdf,
            &mut self.blur_tmp,
            self.gw,
            body_blur,
            full,
        );

        // Preserve sharp ear tips + smooth-fuse tail (tighter weld on Shiba so curled tail keeps a clean gap!)
        let is_shiba_tail = skel.profile.tail_shape == TailShape::Shiba;
        let has_tail = skel.profile.tail_shape != TailShape::None;
        let tail_melt: f32 = match skel.profile.tail_shape {
            TailShape::Shiba => 2.0,
            TailShape::Pom => 1.5,
            TailShape::Cat | TailShape::None => 5.0,
        };
        // Smooth fillet ONLY where the tail leaves the rump so the root flows seamlessly
        // while the rounded tail tip rests cleanly ON the side of the back (never welded into the spine!).
        let tail_root = project_22(skel.tail[1].lerp(skel.chest, 0.15));
        let tip_l = project_22(skel.ear_l.tip);
        let tip_r = project_22(skel.ear_r.tip);
        let (ear_restore_inner, ear_restore_outer) = if critter_round_ears {
            (5.0, 17.0)
        } else {
            (4.0, 12.0)
        };
        let ear_restore_outer2 = ear_restore_outer * ear_restore_outer;
        let mut q = 0usize;
        let has_ears = skel.profile.ear_shape != EarShape::None;
        for iy in 0..self.gh {
            let py = self.gy0 + iy as f64 * self.gstep;
            for ix in 0..self.gw {
                let px = self.gx0 + ix as f64 * self.gstep;
                if has_ears {
                    let dl = (px - tip_l.x) * (px - tip_l.x) + (py - tip_l.y) * (py - tip_l.y);
                    let dr = (px - tip_r.x) * (px - tip_r.x) + (py - tip_r.y) * (py - tip_r.y);
                    let dmin2 = dl.min(dr);
                    if dmin2 < ear_restore_outer2 {
                        let w = smoothstep_f64(ear_restore_inner, ear_restore_outer, dmin2.sqrt())
                            as f32;
                        self.fused_sdf[q] =
                            self.saved_sdf[q] + (self.fused_sdf[q] - self.saved_sdf[q]) * w;
                    }
                }
                let melt = if is_shiba_tail {
                    let dr = (px - tail_root.x).hypot(py - tail_root.y);
                    tail_melt + (16.0 * (1.0 - smoothstep_f64(4.0, 10.0, dr))) as f32
                } else {
                    tail_melt
                };
                if has_tail {
                    self.fused_sdf[q] = Self::smin_f32(
                        self.fused_sdf[q],
                        self.part_sdf[PART_TAIL as usize][q],
                        melt,
                    );
                }
                q += 1;
            }
        }
        Self::blur_grid_inplace(&mut self.fused_sdf, &mut self.blur_tmp, self.gw, 1, full);

        if spans_buf[..n_spans]
            .iter()
            .any(|sp| sp.part >= PART_SOLID_BASE)
        {
            self.solid_sdf[..n_cells].fill(SDF_INF);
            for sp in &spans_buf[..n_spans] {
                if sp.part < PART_SOLID_BASE {
                    continue;
                }
                let grid = &self.part_sdf[sp.part as usize];
                for (solid, &value) in self.solid_sdf[..n_cells].iter_mut().zip(&grid[..n_cells]) {
                    *solid = solid.min(value);
                }
            }
            for (fused, &solid) in self.fused_sdf[..n_cells]
                .iter_mut()
                .zip(&self.solid_sdf[..n_cells])
            {
                *fused = fused.min(solid);
            }
        }
    }

    /// Dual Marching Squares contour extraction with Laplacian smoothing (`Pq`).
    #[allow(clippy::too_many_arguments)]
    fn extract_contours(
        ms_edges: &mut [i32],
        grid: &[f32],
        gw: usize,
        gh: usize,
        gx0: f64,
        gy0: f64,
        gstep: f64,
        iso: f32,
        smooth_iters: usize,
        bounds: [usize; 4],
        out_pts: &mut Vec<f32>,
        out_ranges: &mut Vec<(usize, usize)>,
        smooth_tmp: &mut Vec<f32>,
    ) {
        out_pts.clear();
        out_ranges.clear();
        smooth_tmp.clear();
        let total = gw * gh;
        ms_edges[..total * 2].fill(-1);
        let [x0, y0, x1, y1] = bounds;

        for iy in y0..y1 {
            let row = iy * gw;
            for ix in x0..x1 {
                let g = row + ix;
                let mask = (if grid[g] < iso { 1 } else { 0 })
                    | (if grid[g + 1] < iso { 2 } else { 0 })
                    | (if grid[g + gw + 1] < iso { 4 } else { 0 })
                    | (if grid[g + gw] < iso { 8 } else { 0 });
                if mask == 0 || mask == 15 {
                    continue;
                }
                let e_top = (g * 2) as i32;
                let e_right = ((g + 1) * 2 + 1) as i32;
                let e_bot = ((g + gw) * 2) as i32;
                let e_left = (g * 2 + 1) as i32;
                match mask {
                    1 => ms_edges[e_left as usize] = e_top,
                    2 => ms_edges[e_top as usize] = e_right,
                    3 => ms_edges[e_left as usize] = e_right,
                    4 => ms_edges[e_right as usize] = e_bot,
                    6 => ms_edges[e_top as usize] = e_bot,
                    7 => ms_edges[e_left as usize] = e_bot,
                    8 => ms_edges[e_bot as usize] = e_left,
                    9 => ms_edges[e_bot as usize] = e_top,
                    11 => ms_edges[e_bot as usize] = e_right,
                    12 => ms_edges[e_right as usize] = e_left,
                    13 => ms_edges[e_right as usize] = e_top,
                    14 => ms_edges[e_top as usize] = e_left,
                    5 => {
                        ms_edges[e_left as usize] = e_top;
                        ms_edges[e_right as usize] = e_bot;
                    }
                    10 => {
                        ms_edges[e_top as usize] = e_right;
                        ms_edges[e_bot as usize] = e_left;
                    }
                    _ => {}
                }
            }
        }

        let start_e = y0 * gw * 2;
        let end_e = total.min((y1 + 1) * gw) * 2;
        for s in start_e..end_e {
            if ms_edges[s] < 0 {
                continue;
            }
            let start = out_pts.len();
            let mut w = s as i32;
            while w >= 0 && ms_edges[w as usize] >= 0 {
                let wu = w as usize;
                let cell = wu >> 1;
                let vert = (wu & 1) != 0;
                let a = grid[cell];
                let b = grid[if vert { cell + gw } else { cell + 1 }];
                let frac = ((iso - a) / (b - a)).clamp(0.0, 1.0) as f64;
                let cx = cell % gw;
                let cy = cell / gw;
                out_pts.push((gx0 + (cx as f64 + if vert { 0.0 } else { frac }) * gstep) as f32);
                out_pts.push((gy0 + (cy as f64 + if vert { frac } else { 0.0 }) * gstep) as f32);
                let next = ms_edges[wu];
                ms_edges[wu] = -1;
                w = next;
            }
            let len = out_pts.len() - start;
            if len < 12 {
                out_pts.truncate(start);
                continue;
            }
            if smooth_iters > 0 {
                smooth_tmp.resize(len, 0.0);
                for _ in 0..smooth_iters {
                    {
                        let poly = &out_pts[start..start + len];
                        for (k, dst) in smooth_tmp.iter_mut().enumerate().take(len) {
                            let prev = (k + len - 2) % len;
                            let next = (k + 2) % len;
                            *dst = (poly[prev] + 2.0 * poly[k] + poly[next]) * 0.25;
                        }
                    }
                    out_pts[start..start + len].copy_from_slice(&smooth_tmp[..len]);
                }
            }
            out_ranges.push((start / 2, len / 2));
        }
    }

    fn contours_to_path(contours: &[f32], ranges: &[(usize, usize)]) -> Option<Path> {
        let mut pb = PathBuilder::new();
        for &(start, count) in ranges {
            let n = count * 2;
            if n < 6 {
                continue;
            }
            let poly = &contours[start * 2..start * 2 + n];
            pb.move_to((poly[n - 2] + poly[0]) * 0.5, (poly[n - 1] + poly[1]) * 0.5);
            let mut k = 0;
            while k < n {
                let next = (k + 2) % n;
                pb.quad_to(
                    poly[k],
                    poly[k + 1],
                    (poly[k] + poly[next]) * 0.5,
                    (poly[k + 1] + poly[next + 1]) * 0.5,
                );
                k += 2;
            }
            pb.close();
        }
        pb.finish()
    }

    /// Depth-tested tapered internal rim crease ribbons (`zq` in `app.js`).
    fn draw_internal_creases(
        &mut self,
        pixmap: &mut Pixmap,
        eff_scale: f64,
        skel: &SolvedSkeleton,
        rim_color: [u8; 4],
        xf: Transform,
    ) {
        let width = (1.0 / eff_scale.max(0.25)).max(0.85);
        let is_critter = skel.profile.archetype == RigArchetype::Critter;
        let is_fused_body = matches!(
            skel.profile.archetype,
            RigArchetype::Critter | RigArchetype::Floater
        );
        let mut pb = PathBuilder::new();
        let mut spans_buf = [PartSpan {
            part: 0,
            a: 0,
            b: 0,
            rim: 0,
            melt: 0.0,
        }; MAX_SPANS];
        let n_spans = self.spans.len().min(MAX_SPANS);
        debug_assert_eq!(n_spans, self.spans.len());
        spans_buf[..n_spans].copy_from_slice(&self.spans[..n_spans]);

        for sp in &spans_buf[..n_spans] {
            if sp.rim == 0 || sp.part >= PART_SOLID_BASE {
                continue;
            }
            let rim_mode = sp.rim;
            // Critters and Floaters are intentionally fused forms; skull/ear/tail contours cut
            // hard rings across their dome. Keep only restrained local paw creases for Critters.
            if is_fused_body && (rim_mode >= 2 || sp.part == PART_TAIL) {
                continue;
            }
            let critter_paw_anchor = if is_critter && rim_mode == 1 && (1..=4).contains(&sp.part) {
                let leg = &skel.legs[(sp.part - 1) as usize];
                Some((project_22(leg.paw), project_22(leg.foot)))
            } else {
                None
            };
            let bit = 1u32 << sp.part;
            let excl = match rim_mode {
                1 => bit,
                2 => bit | (1u32 << PART_EAR_L) | (1u32 << PART_EAR_R) | (1u32 << PART_MUZZLE),
                _ => bit | (1u32 << PART_SKULL) | (1u32 << PART_MUZZLE),
            };
            let (d0, d1) = match rim_mode {
                3 => (5.0, 14.0),
                2 => (0.8, 5.0),
                _ => (0.6, 3.6),
            };
            let ear_tip = if rim_mode == 3 {
                Some(project_22(if sp.part == PART_EAR_L {
                    skel.ear_l.tip
                } else {
                    skel.ear_r.tip
                }))
            } else {
                None
            };

            let bounds = self.part_bounds(sp.part);
            let (gw, gh, gx0, gy0, gstep) = (self.gw, self.gh, self.gx0, self.gy0, self.gstep);
            {
                let Self {
                    ms_edges,
                    part_sdf,
                    contour_pts,
                    contour_ranges,
                    contour_smooth_tmp,
                    ..
                } = self;
                Self::extract_contours(
                    ms_edges,
                    &part_sdf[sp.part as usize],
                    gw,
                    gh,
                    gx0,
                    gy0,
                    gstep,
                    0.0,
                    3,
                    bounds,
                    contour_pts,
                    contour_ranges,
                    contour_smooth_tmp,
                );
            }

            for range_idx in 0..self.contour_ranges.len() {
                let (start_idx, m) = self.contour_ranges[range_idx];
                let poly = &self.contour_pts[start_idx * 2..(start_idx + m) * 2];
                self.crease_w.clear();
                self.crease_w.resize(m, 0.0);
                self.crease_nx.clear();
                self.crease_nx.resize(m, 0.0);
                self.crease_ny.clear();
                self.crease_ny.resize(m, 0.0);
                let mut any = false;

                for q in 0..m {
                    let prev = (q + m - 2) % m;
                    let next = (q + 2) % m;
                    let tx = (poly[next * 2] - poly[prev * 2]) as f64;
                    let ty = (poly[next * 2 + 1] - poly[prev * 2 + 1]) as f64;
                    let tlen = tx.hypot(ty).max(1e-6);
                    let nqx = ty / tlen;
                    let nqy = -tx / tlen;
                    self.crease_nx[q] = nqx as f32;
                    self.crease_ny[q] = nqy as f32;

                    let ux = poly[q * 2] as f64;
                    let uy = poly[q * 2 + 1] as f64;
                    let mut depth_sum = 0.0;
                    let mut weight_sum = 0.0;
                    for ei in sp.a..=sp.b {
                        let dx = ux - self.px[ei];
                        let dy = uy - self.py[ei];
                        let dist = (dx * dx + dy * dy).sqrt() - self.rad_mean[ei];
                        if dist > 12.0 {
                            continue;
                        }
                        let ew = if dist > 0.0 { (-dist / 1.5).exp() } else { 1.0 };
                        depth_sum +=
                            ew * (self.pdepth[ei] + self.grad_x[ei] * dx + self.grad_y[ei] * dy);
                        weight_sum += ew;
                    }
                    if weight_sum < 1e-9 {
                        continue;
                    }
                    let my_depth = depth_sum / weight_sum;
                    let behind = self.depth_at(ux + nqx * 0.6, uy + nqy * 0.6, excl);
                    let gx = (((ux - self.gx0) / self.gstep).round() as isize)
                        .clamp(0, self.gw as isize - 1) as usize;
                    let gy = (((uy - self.gy0) / self.gstep).round() as isize)
                        .clamp(0, self.gh as isize - 1) as usize;
                    let inside = -(self.fused_sdf[gy * self.gw + gx] as f64);

                    if behind > -1e8 && behind < my_depth + 0.4 {
                        let mut val = smoothstep_f64(d0, d1, my_depth - behind)
                            * smoothstep_f64(0.8, 2.6, inside);
                        if skel.profile.has_muzzle && rim_mode == 2 {
                            // Keep jaw-to-neck crease gentle on dogs so chin & dark neck stay silky clean.
                            val *= 0.62;
                        }
                        if let Some(et) = ear_tip {
                            val *= 1.0 - smoothstep_f64(7.0, 15.0, (ux - et.x).hypot(uy - et.y));
                        }
                        if let Some((paw, foot)) = critter_paw_anchor {
                            let paw_d = (ux - paw.x).hypot(uy - paw.y);
                            let foot_d = (ux - foot.x).hypot(uy - foot.y);
                            val = (val * 1.35).min(1.0)
                                * (1.0 - smoothstep_f64(12.0, 20.0, paw_d.min(foot_d)));
                        }
                        if val > 0.0 {
                            self.crease_w[q] = val as f32;
                            any = true;
                        }
                    }
                }
                if !any {
                    continue;
                }

                // Morphological close + open + 2x box blur
                let rad = ((2.6 / self.gstep).round() as isize).max(1);
                self.crease_tmp.clear();
                self.crease_tmp.resize(m, 0.0);
                for op in [true, false, false, true] {
                    for p in 0..m {
                        let mut acc = self.crease_w[p];
                        for o in -rad..=rad {
                            let idx = (p as isize + o).rem_euclid(m as isize) as usize;
                            acc = if op {
                                acc.max(self.crease_w[idx])
                            } else {
                                acc.min(self.crease_w[idx])
                            };
                        }
                        self.crease_tmp[p] = acc;
                    }
                    self.crease_w[..m].copy_from_slice(&self.crease_tmp[..m]);
                }
                let denom = (2 * rad + 1) as f32;
                for _ in 0..2 {
                    for p in 0..m {
                        let mut acc = 0.0f32;
                        for o in -rad..=rad {
                            let idx = (p as isize + o).rem_euclid(m as isize) as usize;
                            acc += self.crease_w[idx];
                        }
                        self.crease_tmp[p] = acc / denom;
                    }
                    self.crease_w[..m].copy_from_slice(&self.crease_tmp[..m]);
                }

                let mut start = 0usize;
                while start < m && self.crease_w[start] > 0.04 {
                    start += 1;
                }
                if start == m {
                    start = 0;
                }

                let mut q = 0usize;
                while q < m {
                    if self.crease_w[(start + q) % m] <= 0.04 {
                        q += 1;
                        continue;
                    }
                    let mut end = q;
                    let mut arc_len = 0.0f64;
                    let mut peak = 0.0f32;
                    while end < m && self.crease_w[(start + end) % m] > 0.04 {
                        let u = (start + end) % m;
                        let u2 = (u + 1) % m;
                        arc_len += ((poly[u2 * 2] - poly[u * 2]) as f64)
                            .hypot((poly[u2 * 2 + 1] - poly[u * 2 + 1]) as f64);
                        peak = peak.max(self.crease_w[u]);
                        end += 1;
                    }
                    if arc_len > 9.0 && peak > 0.45 {
                        for u in q..end {
                            let d = (start + u) % m;
                            if u == q {
                                pb.move_to(poly[d * 2], poly[d * 2 + 1]);
                            } else {
                                pb.line_to(poly[d * 2], poly[d * 2 + 1]);
                            }
                        }
                        for u in (q..end).rev() {
                            let d = (start + u) % m;
                            let thick = self.crease_w[d] * width as f32;
                            pb.line_to(
                                poly[d * 2] - self.crease_nx[d] * thick,
                                poly[d * 2 + 1] - self.crease_ny[d] * thick,
                            );
                        }
                        pb.close();
                    }
                    q = end;
                }
            }
        }

        if let Some(path) = pb.finish() {
            let bounds = path.bounds();
            if bounds.width() > 1e-4 && bounds.height() > 1e-4 {
                let mut paint = Paint::default();
                paint.set_color(rgba(rim_color));
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
            }
        }
    }

    /// Projects a 3D surface ribbon onto 2D with normal-facing + depth-occlusion binary search (`Tq`).
    fn add_surface_band<F>(
        &self,
        pb: &mut PathBuilder,
        sampler: F,
        half_width: f64,
        steps: usize,
        depth_bias: f64,
        taper: bool,
    ) where
        F: Fn(f64) -> (Vec3, Vec3, Vec3),
    {
        #[derive(Clone, Copy)]
        struct Sample {
            k: f64,
            p: Vec3,
            t: Vec3,
            q: crate::skeleton3d::ProjectedPt,
            no: u8,
        }
        let eval = |k: f64| -> Sample {
            let (p, n, t) = sampler(k);
            let q = project_22(p);
            let no = if n.y * SIN_ELEV + n.z * COS_ELEV < -0.12 {
                1
            } else if self.depth_at(q.x, q.y, 0) > q.depth + depth_bias {
                2
            } else {
                0
            };
            Sample { k, p, t, q, no }
        };
        let bisect = |mut good: Sample, mut bad: Sample| -> (Sample, bool) {
            for _ in 0..4 {
                let mid = eval(0.5 * (good.k + bad.k));
                if mid.no != 0 {
                    bad = mid;
                } else {
                    good = mid;
                }
            }
            (good, bad.no == 2)
        };

        let mut seg: Vec<Sample> = Vec::with_capacity(steps + 2);
        let mut start_cut = false;
        let flush =
            |pb: &mut PathBuilder, seg: &mut Vec<Sample>, start_cut: bool, end_cut: bool| {
                let n = seg.len();
                if n < 2 {
                    seg.clear();
                    return;
                }
                let mut dist = Vec::with_capacity(n);
                dist.push(0.0);
                for i in 1..n {
                    dist.push(
                        dist[i - 1]
                            + (seg[i].q.x - seg[i - 1].q.x).hypot(seg[i].q.y - seg[i - 1].q.y),
                    );
                }
                let total_len = dist[n - 1];
                let vis = smoothstep_f64(half_width * 1.4, half_width * 4.0, total_len);
                let cut_fade = half_width * 4.0;
                if vis > 0.05 {
                    let mut left = Vec::with_capacity(n);
                    let mut right = Vec::with_capacity(n);
                    for (i, s) in seg.iter().enumerate() {
                        let mut w = half_width
                            * vis
                            * if taper {
                                (1.0 - s.k * s.k).max(0.0).powf(0.6)
                            } else {
                                1.0
                            };
                        if taper && start_cut {
                            w *= (dist[i] / cut_fade).min(1.0).sqrt();
                        }
                        if taper && end_cut {
                            w *= ((total_len - dist[i]) / cut_fade).min(1.0).sqrt();
                        }
                        left.push(project_22(s.p.add_scaled(s.t, w)));
                        right.push(project_22(s.p.add_scaled(s.t, -w)));
                    }
                    pb.move_to(left[0].x as f32, left[0].y as f32);
                    for i in 1..n {
                        pb.quad_to(
                            left[i - 1].x as f32,
                            left[i - 1].y as f32,
                            ((left[i - 1].x + left[i].x) * 0.5) as f32,
                            ((left[i - 1].y + left[i].y) * 0.5) as f32,
                        );
                    }
                    pb.line_to(left[n - 1].x as f32, left[n - 1].y as f32);
                    right.reverse();
                    pb.line_to(right[0].x as f32, right[0].y as f32);
                    for i in 1..n {
                        pb.quad_to(
                            right[i - 1].x as f32,
                            right[i - 1].y as f32,
                            ((right[i - 1].x + right[i].x) * 0.5) as f32,
                            ((right[i - 1].y + right[i].y) * 0.5) as f32,
                        );
                    }
                    pb.line_to(right[n - 1].x as f32, right[n - 1].y as f32);
                    pb.close();
                }
                seg.clear();
            };

        let mut prev: Option<Sample> = None;
        for m in 0..=steps {
            let cur = eval(m as f64 / steps as f64 * 2.0 - 1.0);
            if cur.no != 0 {
                if let Some(p) = prev {
                    if p.no == 0 {
                        let (edge, cut) = bisect(p, cur);
                        if (edge.k - p.k).abs() > 1e-9 {
                            seg.push(edge);
                        }
                        flush(pb, &mut seg, start_cut, cut);
                    }
                }
            } else {
                if let Some(p) = prev {
                    if p.no != 0 {
                        let (edge, cut) = bisect(cur, p);
                        start_cut = cut;
                        if (edge.k - cur.k).abs() > 1e-9 {
                            seg.push(edge);
                        }
                    }
                } else {
                    start_cut = false;
                }
                seg.push(cur);
            }
            prev = Some(cur);
        }
        flush(pb, &mut seg, start_cut, false);
    }

    /// 3D surface-projected orange tabby stripes (`sV` in `app.js`).
    #[allow(clippy::too_many_arguments)]
    fn draw_orange_stripes(
        &self,
        pixmap: &mut Pixmap,
        skel: &SolvedSkeleton,
        pose: &CatPose,
        stripe_color: [u8; 4],
        hi_detail: bool,
        xf: Transform,
        mask: &Mask,
    ) {
        let steps = if hi_detail { 28 } else { 16 };
        let mut pb = PathBuilder::new();

        let cyl_band = |center: Vec3, axis: Vec3, ref_up: Vec3, r: f64, span: f64| {
            let v = ref_up
                .add_scaled(axis, -ref_up.dot(axis))
                .norm_or(Vec3::new(0.0, 1.0, 0.0));
            let o = axis.cross(v);
            move |k: f64| {
                let a = k * span;
                let n = v.scale(a.cos()).add_scaled(o, a.sin());
                (center.add_scaled(n, r), n, axis)
            }
        };
        let bez_tan = |a: Vec3, b: Vec3, c: Vec3, u: f64| {
            Vec3::quad_bezier(a, b, c, (u + 0.05).min(1.0))
                .sub(Vec3::quad_bezier(a, b, c, (u - 0.05).max(0.0)))
                .norm_or(Vec3::new(0.0, 0.0, 1.0))
        };

        let up = skel.up;
        let body_chub = skel.profile.body_chub;
        let leg_plump = skel.profile.leg_plump;
        let skull_radii = skel.profile.skull_radii;
        let vol = clamp_f64((28.0 / skel.spine_len.max(8.0)).powf(0.25), 0.93, 1.13) * body_chub;
        let r_p = mix_f64(14.8, 19.0, up) * vol;
        let r_m = mix_f64(14.4, 19.0, up) * vol;
        let r_c = mix_f64(14.6, 16.4, up) * vol;

        // 5 torso dorsal stripes
        for (u, span, hw) in [
            (-0.02, 1.5, 1.9),
            (0.24, 1.95, 2.1),
            (0.49, 1.5, 2.1),
            (0.74, 1.95, 2.1),
            (0.98, 1.45, 1.9),
        ] {
            let c = Vec3::quad_bezier(skel.pelvis, skel.mid, skel.chest, u);
            let om = 1.0 - u;
            let r = om * om * r_p + 2.0 * u * om * r_m + u * u * r_c;
            let tan = bez_tan(skel.pelvis, skel.mid, skel.chest, clamp_f64(u, 0.0, 1.0));
            self.add_surface_band(
                &mut pb,
                cyl_band(c, tan, skel.back, r, span),
                hw,
                steps,
                4.0,
                true,
            );
        }

        // 2 stripes per leg
        for leg in &skel.legs {
            let anchor = leg
                .hip
                .lerp(if leg.front { skel.chest } else { skel.pelvis }, 0.22);
            let out = skel.xf.dir(Vec3::new(leg.side, 0.0, 0.35));
            let ctl = Vec3::new(
                leg.knee.x * 1.7 - (leg.hip.x + leg.paw.x) * 0.35,
                leg.knee.y * 1.7 - (leg.hip.y + leg.paw.y) * 0.35,
                leg.knee.z * 1.7 - (leg.hip.z + leg.paw.z) * 0.35,
            );
            let r0 = if leg.front {
                7.4 + leg_plump
            } else {
                mix_f64(8.6, 12.0, up) + leg_plump
            };
            let r1 = if leg.front {
                6.4 + leg_plump * 0.8
            } else {
                mix_f64(7.2, 9.5, up) + leg_plump * 0.8
            };
            let r2 = 5.1 + leg_plump * 0.55;
            for u in [0.56, 0.86] {
                let om = 1.0 - u;
                let r = om * om * r0 + 2.0 * u * om * r1 + u * u * r2;
                let c = Vec3::quad_bezier(anchor, ctl, leg.paw, u);
                let tan = bez_tan(anchor, ctl, leg.paw, u);
                self.add_surface_band(&mut pb, cyl_band(c, tan, out, r, 1.35), 1.35, 10, 2.5, true);
            }
        }

        // 4 tail ring stripes
        if skel.profile.tail_shape != TailShape::None {
            let cam_up = Vec3::new(0.0, SIN_ELEV, COS_ELEV);
            for u in [2.5_f64, 4.7, 6.9, 9.1] {
                let idx = u.floor() as usize;
                let c = skel.tail[idx].lerp(skel.tail[idx + 1], u - idx as f64);
                let tan = skel.tail[idx + 1]
                    .sub(skel.tail[idx])
                    .norm_or(Vec3::new(0.0, 1.0, 0.0));
                self.add_surface_band(
                    &mut pb,
                    cyl_band(
                        c,
                        tan,
                        cam_up,
                        tail_radius_for_profile(skel.profile, u),
                        1.75,
                    ),
                    1.25,
                    10,
                    2.0,
                    false,
                );
            }

            // Dark tail tip dots
            let tip = project_22(skel.tail[TAIL_SEGMENTS]);
            if self.depth_at(tip.x, tip.y, 1 << PART_TAIL) < tip.depth + 1.0 {
                for u in [10.9_f64, 11.4, 12.0] {
                    let idx = (u.floor() as usize).min(TAIL_SEGMENTS - 1);
                    let p = project_22(skel.tail[idx].lerp(skel.tail[idx + 1], u - idx as f64));
                    pb.push_circle(
                        p.x as f32,
                        p.y as f32,
                        (tail_radius_for_profile(skel.profile, u) + 0.9) as f32,
                    );
                }
            }
        }

        // Skull cheek & crown stripes
        let hx = skel.head_axes.x.norm_or(Vec3::new(1.0, 0.0, 0.0));
        let hy = skel.head_axes.y.norm_or(Vec3::new(0.0, 1.0, 0.0));
        let hz = skel.head_axes.z.norm_or(Vec3::new(0.0, 0.0, 1.0));
        let skull_pt = |az: f64, el: f64| -> (Vec3, Vec3) {
            let lx = skull_radii[0] * az.sin();
            let ly = skull_radii[1] * az.cos() * el.sin();
            let lz = skull_radii[2] * az.cos() * el.cos();
            let nx = lx / (skull_radii[0] * skull_radii[0]);
            let ny = ly / (skull_radii[1] * skull_radii[1]);
            let nz = lz / (skull_radii[2] * skull_radii[2]);
            let n = hx
                .scale(nx)
                .add_scaled(hy, ny)
                .add_scaled(hz, nz)
                .norm_or(Vec3::new(0.0, 0.0, 1.0));
            (skel.head_pt(lx, ly, lz), n)
        };
        let add_skull_arc =
            |pb: &mut PathBuilder, a0: f64, e0: f64, a1: f64, e1: f64, hw: f64, segs: usize| {
                self.add_surface_band(
                    pb,
                    |k| {
                        let u = (k + 1.0) * 0.5;
                        let (p0, n0) = skull_pt(mix_f64(a0, a1, u), mix_f64(e0, e1, u));
                        let (p1, _) =
                            skull_pt(mix_f64(a0, a1, u + 0.03), mix_f64(e0, e1, u + 0.03));
                        let t = p1.sub(p0).cross(n0).norm_or(Vec3::new(1.0, 0.0, 0.0));
                        (p0, n0, t)
                    },
                    hw,
                    segs,
                    1.2,
                    true,
                );
            };

        for side in [1.0, -1.0] {
            add_skull_arc(&mut pb, side * 0.98, 0.02, side * 1.5, -0.25, 1.25, 8);
            add_skull_arc(&mut pb, side * 0.94, -0.42, side * 1.42, -0.95, 1.2, 8);
            add_skull_arc(&mut pb, side * 0.36, 1.85, side * 0.42, 2.75, 1.5, 10);
        }
        add_skull_arc(&mut pb, 0.0, 1.75, 0.0, 2.95, 1.7, 12);

        let mut paint = Paint::default();
        paint.set_color(rgba(stripe_color));
        paint.anti_alias = true;
        if let Some(path) = pb.finish() {
            pixmap.fill_path(&path, &paint, FillRule::Winding, xf, Some(mask));
        }

        // Forehead tabby "M" stripes fade cleanly when loading spinner is active
        let m_alpha = (1.0 - clamp_f64(pose.spinner.alpha, 0.0, 1.0)) as f32;
        if m_alpha > 0.01 {
            let mut pb2 = PathBuilder::new();
            add_skull_arc(&mut pb2, 0.0, 0.62, 0.0, 1.6, 1.7, 12);
            for side in [1.0, -1.0] {
                add_skull_arc(&mut pb2, side * 0.27, 0.68, side * 0.3, 1.5, 1.5, 12);
            }
            if let Some(path) = pb2.finish() {
                paint.set_color(rgba_alpha(stripe_color, m_alpha));
                pixmap.fill_path(&path, &paint, FillRule::Winding, xf, Some(mask));
            }
        }
    }

    /// Smoothly maps a list of 2D/3D points into a closed quadratic-Bézier `Path`.
    fn closed_smooth_path(pts: &[(f32, f32)]) -> Option<Path> {
        let n = pts.len();
        if n < 3 {
            return None;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(
            (pts[n - 1].0 + pts[0].0) * 0.5,
            (pts[n - 1].1 + pts[0].1) * 0.5,
        );
        for i in 0..n {
            let cur = pts[i];
            let next = pts[(i + 1) % n];
            pb.quad_to(cur.0, cur.1, (cur.0 + next.0) * 0.5, (cur.1 + next.1) * 0.5);
        }
        pb.close();
        pb.finish()
    }

    /// Projects a smooth tangent-plane oval directly onto the 3D skull ellipsoid
    /// (razor-sharp anti-aliased vector shape — exact same math as `catcursor`'s eyebrows/eyes!).
    #[allow(clippy::too_many_arguments)]
    fn draw_skull_oval(
        &self,
        pixmap: &mut Pixmap,
        skel: &SolvedSkeleton,
        az: f64,
        el: f64,
        rx: f64,
        ry: f64,
        tilt: f64,
        color: [u8; 4],
        alpha: f32,
        xf: Transform,
        mask: &Mask,
    ) {
        let k = skel.profile.skull_radii;
        let dx = az.sin() * el.cos();
        let dy = el.sin();
        let dz = az.cos() * el.cos();
        let inv = 1.0 / ((dx / k[0]).powi(2) + (dy / k[1]).powi(2) + (dz / k[2]).powi(2)).sqrt();
        let gx = dx * inv;
        let gy = dy * inv;
        let gz = dz * inv;
        let n = Vec3::new(gx / (k[0] * k[0]), gy / (k[1] * k[1]), gz / (k[2] * k[2]))
            .norm_or(Vec3::new(0.0, 0.0, 1.0));
        let ha = &skel.head_axes;
        let n_world =
            ha.x.scale(n.x)
                .add_scaled(ha.y, n.y)
                .add_scaled(ha.z, n.z)
                .norm_or(Vec3::new(0.0, 0.0, 1.0));
        let facing = n_world.y * SIN_ELEV + n_world.z * COS_ELEV;
        let fade = smoothstep_f64(0.04, 0.28, facing) as f32;
        if fade <= 0.01 {
            return;
        }
        let tan_x = Vec3::new(n.z, 0.0, -n.x).norm_or(Vec3::new(1.0, 0.0, 0.0));
        let tan_y = n.cross(tan_x);
        let ct = tilt.cos();
        let st = tilt.sin();
        const SEGS: usize = 20;
        let mut pts = Vec::with_capacity(SEGS);
        for i in 0..SEGS {
            let ang = i as f64 / SEGS as f64 * TWO_PI;
            let ux = ang.cos() * rx;
            let uy = ang.sin() * ry;
            let bx = ux * ct - uy * st;
            let by = ux * st + uy * ct;
            let mut lx = gx + tan_x.x * bx + tan_y.x * by;
            let mut ly = gy + tan_x.y * bx + tan_y.y * by;
            let mut lz = gz + tan_x.z * bx + tan_y.z * by;
            let s = 1.0 / ((lx / k[0]).powi(2) + (ly / k[1]).powi(2) + (lz / k[2]).powi(2)).sqrt();
            lx *= s;
            ly *= s;
            lz *= s;
            let pr = project_22(skel.head_pt(lx, ly, lz));
            pts.push((pr.x as f32, pr.y as f32));
        }
        if let Some(path) = Self::closed_smooth_path(&pts) {
            let mut paint = Paint {
                anti_alias: true,
                ..Default::default()
            };
            paint.set_color(rgba_alpha(color, alpha * fade));
            pixmap.fill_path(&path, &paint, FillRule::Winding, xf, Some(mask));
        }
    }

    /// Draws a single silky-smooth rounded inner-ear triangle inside a projected ear.
    #[allow(clippy::too_many_arguments)]
    fn draw_ear_inner(
        &self,
        pixmap: &mut Pixmap,
        skel: &SolvedSkeleton,
        part: u8,
        color: [u8; 4],
        alpha: f32,
        xf: Transform,
        mask: &Mask,
    ) {
        if skel.profile.ear_shape == EarShape::None {
            return;
        }
        let hz_n = skel.head_axes.z.norm_or(Vec3::new(0.0, 0.0, 1.0));
        let facing = hz_n.y * SIN_ELEV + hz_n.z * COS_ELEV;
        let fade = smoothstep_f64(0.14, 0.44, facing) as f32;
        if fade <= 0.01 {
            return;
        }
        let ear = if part == PART_EAR_L {
            &skel.ear_l
        } else {
            &skel.ear_r
        };
        let pb = project_22(ear.base);
        let pt = project_22(ear.tip);
        let dx = pt.x - pb.x;
        let dy = pt.y - pb.y;
        let len = dx.hypot(dy).max(1e-4);
        let ux = dx / len;
        let uy = dy / len;
        let px = -uy;
        let py = ux;
        let w = match skel.profile.ear_shape {
            EarShape::Shiba => 3.5,
            EarShape::Pointed => 4.0,
            EarShape::Round => 3.8,
            EarShape::Long => 3.2,
            EarShape::None => return,
        };
        let w = w * (0.6 + 0.4 * fade as f64);
        let tri = [
            (
                (pb.x + ux * (len * 0.16) - px * w) as f32,
                (pb.y + uy * (len * 0.16) - py * w) as f32,
            ),
            (
                (pb.x + ux * (len * 0.16) + px * w) as f32,
                (pb.y + uy * (len * 0.16) + py * w) as f32,
            ),
            (
                (pb.x + ux * (len * 0.76)) as f32,
                (pb.y + uy * (len * 0.76)) as f32,
            ),
        ];
        if let Some(path) = Self::closed_smooth_path(&tri) {
            let mut paint = Paint {
                anti_alias: true,
                ..Default::default()
            };
            paint.set_color(rgba_alpha(color, alpha * fade));
            pixmap.fill_path(&path, &paint, FillRule::Winding, xf, Some(mask));
        }
    }

    /// Bilinearly samples a 2D SDF grid at rig-space point `(ux, uy)` for smooth 1-pixel AA.
    #[inline]
    fn sample_sdf_bilinear(grid: &[f32], ux: f64, uy: f64, params: SdfGridParams) -> f64 {
        let fx = ((ux - params.gx0) * params.inv_gstep).clamp(0.0, params.max_gx);
        let fy = ((uy - params.gy0) * params.inv_gstep).clamp(0.0, params.max_gy);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let tx = fx - x0 as f64;
        let ty = fy - y0 as f64;
        let r0 = y0 * params.gw + x0;
        let r1 = r0 + params.gw;
        let v00 = grid[r0] as f64;
        let v01 = grid[r0 + 1] as f64;
        let v10 = grid[r1] as f64;
        let v11 = grid[r1 + 1] as f64;
        let a = v00 + (v01 - v00) * tx;
        let b = v10 + (v11 - v10) * tx;
        a + (b - a) * ty
    }

    /// Evaluates exact analytical 3D depth for a specific logical part group (0=BODY, 1..4=LEGS,
    /// 5=TAIL, 6=HEAD(SKULL+MUZZLE), 7=EAR_L, 8=EAR_R), with smooth fallback in the 1px AA fringe.
    #[inline]
    fn group_depth_at(&self, ranges: &[(usize, usize)], ux: f64, uy: f64) -> Option<f64> {
        // Smooth max: a hard max over a sphere chain scallops the surface, which shows up as
        // ragged edges on any coat pattern that follows the 3D surface.
        const K: f64 = 2.5;
        let smax = |a: f64, b: f64| {
            let h = (K - (a - b).abs()).max(0.0) / K;
            a.max(b) + h * h * K * 0.25
        };
        let mut best_d = f64::NEG_INFINITY;
        for &(a, b) in ranges {
            for i in a..=b {
                let dx = ux - self.px[i];
                let dy = uy - self.py[i];
                let dist2 = dx * dx + dy * dy;
                if dist2 > self.rad_sq_3[i] {
                    continue;
                }
                let q = dx * dx * self.inv_xx[i]
                    + 2.0 * dx * dy * self.inv_xy[i]
                    + dy * dy * self.inv_yy[i];
                if q >= 1.0 {
                    continue;
                }
                let d = self.pdepth[i]
                    + self.grad_x[i] * dx
                    + self.grad_y[i] * dy
                    + ((1.0 - q) * self.depth_var[i]).sqrt();
                best_d = if best_d.is_finite() {
                    smax(best_d, d)
                } else {
                    d
                };
            }
        }
        if best_d.is_finite() {
            return Some(best_d);
        }
        // AA fringe outside every projected ellipsoid: smooth-max the tangent planes, each pushed back
        // in proportion to how far outside its ellipse the pixel is. A single nearest plane steps
        // between ellipsoids there, which tears the edges of any pattern drawn on the 3D surface.
        for &(a, b) in ranges {
            for i in a..=b {
                let dx = ux - self.px[i];
                let dy = uy - self.py[i];
                if dx * dx + dy * dy > self.rad_sq_3[i] {
                    continue;
                }
                let q = dx * dx * self.inv_xx[i]
                    + 2.0 * dx * dy * self.inv_xy[i]
                    + dy * dy * self.inv_yy[i];
                let d = self.pdepth[i] + self.grad_x[i] * dx + self.grad_y[i] * dy
                    - 25.0 * (q - 1.0).max(0.0);
                best_d = if best_d.is_finite() {
                    smax(best_d, d)
                } else {
                    d
                };
            }
        }
        best_d.is_finite().then_some(best_d)
    }

    /// Smooth continuous front depth for a straight, linearly tapered solid `CapsuleChain`.
    #[inline]
    fn solid_capsule_depth_at(
        &self,
        a: usize,
        b: usize,
        end_scale: f64,
        ux: f64,
        uy: f64,
    ) -> Option<f64> {
        if b <= a {
            return self.group_depth_at(&[(a, b)], ux, uy);
        }
        // shortcut: 6 substeps approximate continuous chain depth; upgrade to analytic roots on visible banding.
        const SUBSTEPS: usize = 6;
        let e = end_scale - 1.0;
        let span = (b - a) as f64;
        let mut best = f64::NEG_INFINITY;
        for i in a..b {
            let u0 = (i - a) as f64 / span;
            let u1 = (i + 1 - a) as f64 / span;
            let s0 = 1.0 + e * u0;
            let s1 = 1.0 + e * u1;
            for step in 0..=SUBSTEPS {
                let f = step as f64 / SUBSTEPS as f64;
                let dx = ux - mix_f64(self.px[i], self.px[i + 1], f);
                let dy = uy - mix_f64(self.py[i], self.py[i + 1], f);
                let scale_ratio = mix_f64(s0, s1, f) / s0;
                let scale_sq = scale_ratio * scale_ratio;
                let q = (dx * dx * self.inv_xx[i]
                    + 2.0 * dx * dy * self.inv_xy[i]
                    + dy * dy * self.inv_yy[i])
                    / scale_sq;
                if q >= 1.0 {
                    continue;
                }
                let d = mix_f64(self.pdepth[i], self.pdepth[i + 1], f)
                    + self.grad_x[i] * dx
                    + self.grad_y[i] * dy
                    + ((1.0 - q) * self.depth_var[i] * scale_sq).sqrt();
                if d > best {
                    best = d;
                }
            }
        }
        if best.is_finite() {
            Some(best)
        } else {
            self.group_depth_at(&[(a, b)], ux, uy)
        }
    }

    /// Smooth analytical depth across all non-solid ellipsoids (body, legs, tail, head, ears, fused parts).
    fn body_depth_at(&self, ux: f64, uy: f64) -> f64 {
        const K: f64 = 2.5;
        let smax = |a: f64, b: f64| {
            let h = (K - (a - b).abs()).max(0.0) / K;
            a.max(b) + h * h * K * 0.25
        };
        let mut best_d = f64::NEG_INFINITY;
        for i in 0..self.count {
            if self.part_id[i] >= PART_SOLID_BASE {
                continue;
            }
            let dx = ux - self.px[i];
            let dy = uy - self.py[i];
            let dist2 = dx * dx + dy * dy;
            if dist2 > self.rad_sq_3[i] {
                continue;
            }
            let q = dx * dx * self.inv_xx[i]
                + 2.0 * dx * dy * self.inv_xy[i]
                + dy * dy * self.inv_yy[i];
            if q >= 1.0 {
                continue;
            }
            let d = self.pdepth[i]
                + self.grad_x[i] * dx
                + self.grad_y[i] * dy
                + ((1.0 - q) * self.depth_var[i]).sqrt();
            best_d = if best_d.is_finite() {
                smax(best_d, d)
            } else {
                d
            };
        }
        if best_d.is_finite() {
            return best_d;
        }
        for i in 0..self.count {
            if self.part_id[i] >= PART_SOLID_BASE {
                continue;
            }
            let dx = ux - self.px[i];
            let dy = uy - self.py[i];
            if dx * dx + dy * dy > self.rad_sq_3[i] {
                continue;
            }
            let q = dx * dx * self.inv_xx[i]
                + 2.0 * dx * dy * self.inv_xy[i]
                + dy * dy * self.inv_yy[i];
            let d = self.pdepth[i] + self.grad_x[i] * dx + self.grad_y[i] * dy
                - 25.0 * (q - 1.0).max(0.0);
            best_d = if best_d.is_finite() {
                smax(best_d, d)
            } else {
                d
            };
        }
        best_d
    }

    /// True 3D depth-composited smooth-SDF coat shader:
    /// - Strictly back-to-front 3D depth sorting across BODY, 4 LEGS, TAIL, unified HEAD, and pure EARS
    ///   (far legs NEVER float over belly; head NEVER leaks into chest; near ear NEVER speckles).
    /// - Bilinear smooth SDF 1-pixel AA at every part overlap boundary (ZERO jagged pixel steps).
    /// - True 3D local-coordinate surface shading within each part (ZERO side-view flattened needles
    ///   and ZERO floating underbelly bars).
    #[allow(clippy::too_many_arguments)]
    fn draw_3d_coat_composited(
        &self,
        pixmap: &mut Pixmap,
        skel: &SolvedSkeleton,
        pose: &CatPose,
        style: &ProceduralStyle,
        opts: &Rig3dOptions,
        mask: &Mask,
    ) {
        let pattern = style.pattern;
        let palette = &style.palette;
        let extras = style.extras.as_deref();
        let has_secondary = palette.secondary.is_some();
        let sec_u8 = palette.secondary.unwrap_or(palette.fur);
        let fur_f = [
            palette.fur[0] as f32,
            palette.fur[1] as f32,
            palette.fur[2] as f32,
        ];
        let sec_f = [sec_u8[0] as f32, sec_u8[1] as f32, sec_u8[2] as f32];
        let ter_f = palette
            .tertiary
            .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32]);

        let dpi = opts.dpi_scale.max(1.0) as f64;
        let sc = (opts.scale as f64 * dpi).max(1e-4);
        let ox = opts.x as f64 * dpi;
        let oy = opts.y as f64 * dpi;

        let pw = pixmap.width() as usize;
        let ph = pixmap.height() as usize;
        let x0 = ((self.gx0 * sc + ox).floor().max(0.0) as usize).min(pw);
        let y0 = ((self.gy0 * sc + oy).floor().max(0.0) as usize).min(ph);
        let x1 = (((self.gx0 + self.gw as f64 * self.gstep) * sc + ox)
            .ceil()
            .max(0.0) as usize)
            .min(pw);
        let y1 = (((self.gy0 + self.gh as f64 * self.gstep) * sc + oy)
            .ceil()
            .max(0.0) as usize)
            .min(ph);
        if x1 <= x0 || y1 <= y0 || self.gw < 2 || self.gh < 2 {
            return;
        }

        // Collect exact ellipsoid index ranges for each of the 9 logical groups:
        // 0=BODY, 1..4=LEGS, 5=TAIL, 6=HEAD(SKULL+MUZZLE), 7=EAR_L(pure), 8=EAR_R(pure).
        let mut grp_ranges = [[(0usize, 0usize); 32]; 9];
        let mut grp_lens = [0usize; 9];
        let mut push_group = |g: usize, range: (usize, usize)| {
            let slot = grp_lens[g];
            if slot < grp_ranges[g].len() {
                grp_ranges[g][slot] = range;
                grp_lens[g] = slot + 1;
            }
        };
        let mut has_muzzle = false;
        for sp in &self.spans {
            match sp.part {
                PART_BODY => push_group(0, (sp.a, sp.b)),
                1..=4 => push_group(sp.part as usize, (sp.a, sp.b)),
                PART_TAIL => push_group(5, (sp.a, sp.b)),
                PART_SKULL => push_group(6, (sp.a, sp.b)),
                PART_MUZZLE => {
                    push_group(6, (sp.a, sp.b));
                    has_muzzle = true;
                }
                PART_EAR_L if sp.rim != 0 => push_group(7, (sp.a, sp.b)),
                PART_EAR_R if sp.rim != 0 => push_group(8, (sp.a, sp.b)),
                _ => {}
            }
        }

        // Precompute exact inverse skull-axes projection -> skull-local (lx, ly, lz).
        let hx = skel.head_axes.x;
        let hy = skel.head_axes.y;
        let hz = skel.head_axes.z;
        let h_len2_x = hx.dot(hx).max(1e-6);
        let h_len2_y = hy.dot(hy).max(1e-6);
        let h_len2_z = hz.dot(hz).max(1e-6);
        let to_skull_local = |w: Vec3| -> (f64, f64, f64) {
            let d = w.sub(skel.head);
            (
                d.dot(hx) / h_len2_x,
                d.dot(hy) / h_len2_y,
                d.dot(hz) / h_len2_z,
            )
        };
        let to_skull_norm = |w: Vec3| -> [f64; 3] {
            let (lx, ly, lz) = to_skull_local(w);
            let k = skel.profile.skull_radii;
            [lx / k[0], ly / k[1], lz / k[2]]
        };

        // Precompute torso frame vectors & spine polyline.
        let spine_vec = skel.chest.sub(skel.pelvis);
        let spine_dir = spine_vec.norm_or(Vec3::new(0.0, 0.0, 1.0));
        let torso_fwd = skel.xf.dir(Vec3::new(0.0, 0.0, 1.0)).norm_or(spine_dir);
        let torso_side = skel
            .xf
            .dir(Vec3::new(1.0, 0.0, 0.0))
            .norm_or(Vec3::new(1.0, 0.0, 0.0));
        let torso_up = skel.back.norm_or(Vec3::new(0.0, 1.0, 0.0));
        let chest_front = Vec3::new(torso_fwd.x, 0.0, torso_fwd.z).norm_or(torso_fwd);
        let neck_vec = skel.head.sub(skel.chest);
        let neck_len2 = neck_vec.dot(neck_vec).max(1e-6);
        let is_sit = skel.up > 0.35;
        let is_critter = skel.profile.archetype == RigArchetype::Critter;
        let root_y = skel.root.y;

        const SPINE_SAMPLES: usize = 10;
        let mut spine_pts = [Vec3::default(); SPINE_SAMPLES + 1];
        for (i, slot) in spine_pts.iter_mut().enumerate() {
            let t = i as f64 / SPINE_SAMPLES as f64;
            *slot = Vec3::quad_bezier(skel.pelvis, skel.mid, skel.chest, t);
        }
        let mut spine_segs = [(Vec3::default(), Vec3::default(), 0.0_f64); SPINE_SAMPLES];
        for (i, slot) in spine_segs.iter_mut().enumerate() {
            let a = spine_pts[i];
            let ab = spine_pts[i + 1].sub(a);
            *slot = (a, ab, 1.0 / ab.dot(ab).max(1e-6));
        }
        let spine_info_at = |w: Vec3| -> (f64, Vec3) {
            let mut best_d2 = f64::INFINITY;
            let mut best_u = 0.0;
            let mut best_c = skel.pelvis;
            for (i, &(a, ab, inv_l2)) in spine_segs.iter().enumerate() {
                let t = clamp_f64(w.sub(a).dot(ab) * inv_l2, 0.0, 1.0);
                let c = a.add_scaled(ab, t);
                let off = w.sub(c);
                let d2 = off.dot(off);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_u = (i as f64 + t) / SPINE_SAMPLES as f64;
                    best_c = c;
                }
            }
            (best_u, best_c)
        };
        let (r_pelvis, r_mid, r_chest, _) = body_radii(&skel.profile, skel.spine_len, skel.up);
        let body_radius_at = |u: f64| -> f64 {
            let om = 1.0 - u;
            om * om * r_pelvis + 2.0 * u * om * r_mid + u * u * r_chest
        };
        let to_body_local = |w: Vec3| -> [f64; 3] {
            let (best_u, best_c) = spine_info_at(w);
            let off = w.sub(best_c);
            let r = body_radius_at(best_u).max(1.0);
            [off.dot(torso_side) / r, off.dot(torso_up) / r, best_u]
        };

        // Smooth continuous bone height for leg socks (0=hip -> 1=toe tip).
        let mut leg_segs = [[(Vec3::default(), Vec3::default(), 0.0_f64, 0.0_f64, 0.0_f64); 4]; 4];
        let mut leg_top_y = [0.0_f64; 4];
        let mut leg_inv_span_y = [1.0_f64; 4];
        for (li, leg) in skel.legs.iter().enumerate() {
            let anchor = leg
                .hip
                .lerp(if leg.front { skel.chest } else { skel.pelvis }, 0.22);
            let segs = [
                (anchor, leg.knee, 0.0_f64, 0.42_f64),
                (leg.knee, leg.paw, 0.42, 0.78),
                (leg.paw, leg.foot, 0.78, 0.90),
                (leg.foot, leg.toe, 0.90, 1.0),
            ];
            for (slot, (a, b, u0, u1)) in leg_segs[li].iter_mut().zip(segs) {
                let ab = b.sub(a);
                let l2 = ab.dot(ab).max(1e-6);
                *slot = (a, ab, 1.0 / l2, u0, u1);
            }
            let top_y = leg.hip.y;
            let bot_y = leg.foot.y.min(root_y + 4.5);
            leg_top_y[li] = top_y;
            leg_inv_span_y[li] = 1.0 / (top_y - bot_y).max(4.0);
        }
        let leg_sock_u = |li: usize, w: Vec3| -> f64 {
            // Inverse-distance blend of all bone segments: a nearest-segment switch would step the sock line.
            let mut w_sum = 0.0;
            let mut u_sum = 0.0;
            for &(a, ab, inv_l2, u0, u1) in &leg_segs[li] {
                let t = clamp_f64(w.sub(a).dot(ab) * inv_l2, 0.0, 1.0);
                let c = a.add_scaled(ab, t);
                let off = w.sub(c);
                let d2 = off.dot(off);
                let wt = 1.0 / (d2 * d2 * d2 + 1e-3);
                w_sum += wt;
                u_sum += wt * mix_f64(u0, u1, t);
            }
            let best_u = u_sum / w_sum;
            let height_u = clamp_f64((leg_top_y[li] - w.y) * leg_inv_span_y[li], 0.0, 1.0);
            let height_mix = if is_critter && is_sit { 0.0 } else { 0.45 };
            mix_f64(best_u, height_u, height_mix)
        };
        let to_leg_local = |li: usize, w: Vec3| -> [f64; 3] {
            let leg = &skel.legs[li];
            let mut best_d2 = f64::INFINITY;
            let mut best_c = leg.hip;
            for &(a, ab, inv_l2, _, _) in &leg_segs[li] {
                let t = clamp_f64(w.sub(a).dot(ab) * inv_l2, 0.0, 1.0);
                let c = a.add_scaled(ab, t);
                let off = w.sub(c);
                let d2 = off.dot(off);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_c = c;
                }
            }
            let off = w.sub(best_c);
            let r = (10.0 + skel.profile.leg_plump).max(1.0);
            [
                off.dot(torso_side) / r,
                leg_sock_u(li, w),
                if leg.front { 1.0 } else { -1.0 },
            ]
        };

        // Smooth centreline (Catmull-Rom through the tail joints, 4 sub-chords each): projecting onto
        // the 12-chord polyline leaves a wedge at every joint, which notches any pattern that follows
        // the tail.
        const TAIL_SUB: usize = 4;
        const TAIL_CHORD_COUNT: usize = TAIL_SEGMENTS * TAIL_SUB;
        let mut tail_curve = [Vec3::default(); TAIL_CHORD_COUNT + 1];
        for i in 0..TAIL_SEGMENTS {
            let p0 = skel.tail[i.saturating_sub(1)];
            let p1 = skel.tail[i];
            let p2 = skel.tail[i + 1];
            let p3 = skel.tail[(i + 2).min(TAIL_SEGMENTS)];
            let m1 = p2.sub(p0).scale(0.5);
            let m2 = p3.sub(p1).scale(0.5);
            for k in 0..TAIL_SUB {
                let t = k as f64 / TAIL_SUB as f64;
                let t2 = t * t;
                let t3 = t2 * t;
                tail_curve[i * TAIL_SUB + k] = p1
                    .scale(2.0 * t3 - 3.0 * t2 + 1.0)
                    .add_scaled(m1, t3 - 2.0 * t2 + t)
                    .add_scaled(p2, -2.0 * t3 + 3.0 * t2)
                    .add_scaled(m2, t3 - t2);
            }
        }
        tail_curve[TAIL_CHORD_COUNT] = skel.tail[TAIL_SEGMENTS];

        let mut tail_coarse = [(Vec3::default(), Vec3::default(), 0.0_f64); TAIL_SEGMENTS];
        for (i, slot) in tail_coarse.iter_mut().enumerate() {
            let a = skel.tail[i];
            let ab = skel.tail[i + 1].sub(a);
            *slot = (a, ab, 1.0 / ab.dot(ab).max(1e-6));
        }
        let mut tail_chords =
            [(Vec3::default(), Vec3::default(), 0.0_f64, Vec3::default()); TAIL_CHORD_COUNT];
        for (i, slot) in tail_chords.iter_mut().enumerate() {
            let a = tail_curve[i];
            let ab = tail_curve[i + 1].sub(a);
            let l2 = ab.dot(ab).max(1e-6);
            *slot = (a, ab, 1.0 / l2, ab.scale(1.0 / l2.sqrt()));
        }

        // Smooth continuous tail parameter (0=base -> 1=tip) + closest centreline point + tangent there.
        let tail_info_at = |w: Vec3| -> (f64, Vec3, Vec3) {
            let mut best_coarse_d2 = f64::INFINITY;
            let mut best_coarse_seg = 0usize;
            let mut coarse_d2 = [0.0_f64; TAIL_SEGMENTS];
            for (i, &(a, ab, inv_l2)) in tail_coarse.iter().enumerate() {
                let t = clamp_f64(w.sub(a).dot(ab) * inv_l2, 0.0, 1.0);
                let c = a.add_scaled(ab, t);
                let off = w.sub(c);
                let d2 = off.dot(off);
                coarse_d2[i] = d2;
                if d2 < best_coarse_d2 {
                    best_coarse_d2 = d2;
                    best_coarse_seg = i;
                }
            }
            let near_limit = best_coarse_d2 * 1.5 + 16.0;
            let mut search_seg = [false; TAIL_SEGMENTS];
            search_seg[best_coarse_seg.saturating_sub(1)..(best_coarse_seg + 2).min(TAIL_SEGMENTS)]
                .fill(true);
            for (i, &d2) in coarse_d2.iter().enumerate() {
                if i != best_coarse_seg && d2 <= near_limit {
                    search_seg[i.saturating_sub(1)..(i + 2).min(TAIL_SEGMENTS)].fill(true);
                }
            }

            let mut best_d2 = f64::INFINITY;
            let mut best_u = 0.0;
            let mut best_c = tail_curve[0];
            let mut best_t = Vec3::new(0.0, 1.0, 0.0);
            for (i, &(a, ab, inv_l2, tangent)) in tail_chords.iter().enumerate() {
                if !search_seg[i / TAIL_SUB] {
                    continue;
                }
                let t = clamp_f64(w.sub(a).dot(ab) * inv_l2, 0.0, 1.0);
                let c = a.add_scaled(ab, t);
                let off = w.sub(c);
                let d2 = off.dot(off);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_u = (i as f64 + t) / TAIL_CHORD_COUNT as f64;
                    best_c = c;
                    best_t = tangent;
                }
            }
            (best_u, best_c, best_t)
        };
        let tail_u_at = |w: Vec3| -> f64 { tail_info_at(w).0 };
        // Curl plane + centre (circumcircle of the tail arc): the tail's underside is the side facing
        // away from the centre, i.e. `plane x tangent`.
        let (tail_center, tail_plane, tail_curled) = {
            let a = skel.tail[0];
            let b = skel.tail[TAIL_SEGMENTS / 2];
            let c = skel.tail[TAIL_SEGMENTS];
            let ab = b.sub(a);
            let ac = c.sub(a);
            let n = ab.cross(ac);
            let n2 = n.dot(n);
            if n2 < 1.0 {
                (a, Vec3::new(0.0, 0.0, 1.0), false)
            } else {
                (
                    a.add(n.cross(ab).scale(ac.dot(ac) * 0.5 / n2))
                        .add(ac.cross(n).scale(ab.dot(ab) * 0.5 / n2)),
                    n.scale(1.0 / n2.sqrt()),
                    true,
                )
            }
        };
        let mid = TAIL_SEGMENTS * TAIL_SUB / 2;
        let mid_t = tail_curve[mid + 1]
            .sub(tail_curve[mid])
            .norm_or(Vec3::new(0.0, 1.0, 0.0));
        let tail_out_sign = if tail_plane
            .cross(mid_t)
            .dot(tail_curve[mid].sub(tail_center))
            >= 0.0
        {
            1.0
        } else {
            -1.0
        };
        let tail_rise = (skel.tail[TAIL_SEGMENTS / 2].y - skel.tail[0].y).max(0.0);
        let tail_awake = smoothstep_f64(3.5, 9.5, tail_rise);
        let shiba_tail_urajiro = |w: Vec3| -> f64 {
            // Cream runs continuously along the tail's underside (outer rim of the curl)
            // all the way down to the tail root so it connects seamlessly to the rump/belly urajiro.
            // Suppresses cleanly while sleeping flat.
            if !tail_curled || tail_awake <= 0.004 {
                return 0.0;
            }
            let (tu, c, t) = tail_info_at(w);
            let out = tail_plane.cross(t).scale(tail_out_sign);
            let r = tail_radius_for_profile(skel.profile, tu * TAIL_SEGMENTS as f64);
            // Match cream rim width smoothly at the tail root (`tu = 0`) so it hands off cleanly to the rump.
            smoothstep_f64(r * 0.24, r * 0.40, w.sub(c).dot(out)) * tail_awake
        };

        // Shared continuous rear-rump + ventral-belly urajiro ribbon for both Shibas:
        // picks up straight from the tail root's outer cream edge, hugs the back of the rump,
        // wraps around the bottom corner behind the hind legs, and flows smoothly along the belly.
        let shiba_rump_belly_urajiro = |w: Vec3| -> f64 {
            if is_sit {
                return 0.0;
            }
            let (best_u, best_c) = spine_info_at(w);
            let off = w.sub(best_c);
            let rr = off.len().max(1e-4);
            let down_c = (-off.dot(torso_up)).max(0.0);
            if is_critter {
                // Scurrying critters keep the cream belly strictly underneath the bean so the
                // rump/back stays pure gold with no rear-view seam.
                return smoothstep_f64(0.78, 0.84, down_c / rr)
                    * smoothstep_f64(0.95, 0.78, best_u);
            }
            let rear_side = off.dot(torso_side).abs();
            // Narrow the rear rump band to match the tail width straight above it (avoids a wide
            // white round patch when seen from behind), while keeping the belly ribbon clean.
            let rear_narrow = smoothstep_f64(4.8, 2.8, rear_side);
            let back_c = (-off.dot(spine_dir)).max(0.0)
                * (1.0 - smoothstep_f64(0.02, 0.14, best_u))
                * rear_narrow;
            let rim_cos = back_c.hypot(down_c) / rr;
            // Crisp cel-shaded edge matching the tail's cream band thickness at the rump handoff.
            smoothstep_f64(0.78, 0.84, rim_cos) * smoothstep_f64(0.95, 0.78, best_u)
        };

        let mix_rgb = |a: [f32; 3], b: [f32; 3], t: f64| -> [f32; 3] {
            let f = t.clamp(0.0, 1.0) as f32;
            [
                a[0] + (b[0] - a[0]) * f,
                a[1] + (b[1] - a[1]) * f,
                a[2] + (b[2] - a[2]) * f,
            ]
        };
        let critter_paw_col = palette
            .inner_ear
            .map(|c| mix_rgb(sec_f, [c[0] as f32, c[1] as f32, c[2] as f32], 0.30))
            .unwrap_or_else(|| mix_rgb(sec_f, [255.0, 232.0, 216.0], 0.36));

        // Exact 1-pixel SDF anti-aliasing half-width in rig units.
        let aa_rig = (0.78 / sc).max(0.28);
        let cull_body = aa_rig.max(3.6);
        let cull_other = aa_rig * 1.4;
        let crouch = (1.0 - smoothstep_f64(17.0, 24.0, skel.pelvis.y - pose.root.y))
            * (1.0 - smoothstep_f64(0.2, 0.6, pose.root.roll.abs()));
        let mut gboxes = [[0.0_f64; 4]; 9];
        for (g, slot) in gboxes.iter_mut().enumerate() {
            if grp_lens[g] == 0 {
                continue;
            }
            let mut min_x = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            let mut include_ranges = |ranges: &[(usize, usize)]| {
                for &(a, b) in ranges {
                    for i in a..=b {
                        let rx = self.cxx[i].max(0.0).sqrt();
                        let ry = self.cyy[i].max(0.0).sqrt();
                        min_x = min_x.min(self.px[i] - rx);
                        max_x = max_x.max(self.px[i] + rx);
                        min_y = min_y.min(self.py[i] - ry);
                        max_y = max_y.max(self.py[i] + ry);
                    }
                }
            };
            include_ranges(&grp_ranges[g][..grp_lens[g]]);
            if g == 0 && crouch > 0.02 {
                for leg_g in 1..=4 {
                    include_ranges(&grp_ranges[leg_g][..grp_lens[leg_g]]);
                }
            }
            let pad = (if g == 0 { cull_body } else { cull_other }) + 1.0;
            *slot = [min_x - pad, max_x + pad, min_y - pad, max_y + pad];
        }
        let inv_sc = 1.0 / sc;
        let inv_255 = 1.0_f32 / 255.0;
        let sdf_grid = SdfGridParams {
            gx0: self.gx0,
            gy0: self.gy0,
            inv_gstep: 1.0 / self.gstep,
            gw: self.gw,
            max_gx: (self.gw - 2) as f64,
            max_gy: (self.gh - 2) as f64,
        };
        let head_fwd = skel.head_axes.z.y * SIN_ELEV + skel.head_axes.z.z * COS_ELEV;
        let mask_data = mask.data();
        let pix_data = pixmap.data_mut();

        for iy in y0..y1 {
            let uy = (iy as f64 + 0.5 - oy) * inv_sc;
            let row_m = iy * pw;
            for ix in x0..x1 {
                let ma = mask_data[row_m + ix];
                if ma == 0 {
                    continue;
                }
                let ux = (ix as f64 + 0.5 - ox) * inv_sc;

                // Gather all overlapping 3D part groups at (ux, uy) using smooth bilinear SDFs.
                let mut entries: [(u8, f64, f64); 9] = [(0, 0.0, 0.0); 9];
                let mut n_entries = 0usize;

                for g in 0u8..9 {
                    let gi = g as usize;
                    if grp_lens[gi] == 0 {
                        continue;
                    }
                    let gb = gboxes[gi];
                    if ux < gb[0] || ux > gb[1] || uy < gb[2] || uy > gb[3] {
                        continue;
                    }
                    let cull_limit = if g == 0 {
                        // Extend body coat smoothly through the `body_blur` + `leg_melt` fillet band
                        // so belly urajiro reaches right to the clean silhouette edge with zero raw-fur sliver.
                        cull_body
                    } else {
                        cull_other
                    };
                    let sdf_g = match g {
                        0..=5 => Self::sample_sdf_bilinear(&self.part_sdf[gi], ux, uy, sdf_grid),
                        6 => {
                            let s_sk = Self::sample_sdf_bilinear(
                                &self.part_sdf[PART_SKULL as usize],
                                ux,
                                uy,
                                sdf_grid,
                            );
                            if has_muzzle {
                                let s_mz = Self::sample_sdf_bilinear(
                                    &self.part_sdf[PART_MUZZLE as usize],
                                    ux,
                                    uy,
                                    sdf_grid,
                                );
                                Self::smin_f32(s_sk as f32, s_mz as f32, 4.2) as f64
                            } else {
                                s_sk
                            }
                        }
                        7 => Self::sample_sdf_bilinear(&self.ear_pure_sdf[0], ux, uy, sdf_grid),
                        _ => Self::sample_sdf_bilinear(&self.ear_pure_sdf[1], ux, uy, sdf_grid),
                    };
                    if sdf_g > cull_limit {
                        continue;
                    }
                    if let Some(d_g) = self.group_depth_at(&grp_ranges[gi][..grp_lens[gi]], ux, uy)
                    {
                        entries[n_entries] = (g, sdf_g, d_g);
                        n_entries += 1;
                    }
                }
                if n_entries == 0 {
                    continue;
                }

                // Insertion sort ascending by 3D depth (farthest first -> nearest last).
                // On the front chin seam where HEAD (`g == 6`) dips within ~2.2 units behind the
                // neck (`g == 0`) right at `q == 1.0`, keep HEAD cleanly in front so its smooth
                // SDF AA edge meets the neck without a jagged 1px black crack slicing the chin!
                let mut head_idx = None;
                let mut body_idx = None;
                for (idx, &(g, _, _)) in entries.iter().enumerate().take(n_entries) {
                    if g == 6 {
                        head_idx = Some(idx);
                    } else if g == 0 {
                        body_idx = Some(idx);
                    }
                }
                if let (Some(hi), Some(bi)) = (head_idx, body_idx) {
                    let dh = entries[hi].2;
                    let db = entries[bi].2;
                    let head_sdf = entries[hi].1;
                    // On the front chin seam, keep HEAD's smooth AA outer rim cleanly in front of
                    // the neck so the `smin(SKULL, MUZZLE)` chin valley never shows a jagged slit.
                    if head_fwd > 0.15 && head_sdf > -2.8 && db > dh && db - dh < 8.0 {
                        entries[hi].2 = db + 0.05;
                    }
                }
                let body_depth = body_idx.map(|bi| entries[bi].2).unwrap_or(-1e9);

                for i in 1..n_entries {
                    let key = entries[i];
                    let mut j = i;
                    while j > 0 && entries[j - 1].2 > key.2 {
                        entries[j] = entries[j - 1];
                        j -= 1;
                    }
                    entries[j] = key;
                }

                // Composite each visible 3D part back-to-front with smooth 1-pixel SDF AA!
                let mut col = fur_f;
                for &(g, sdf_g, depth_g) in entries.iter().take(n_entries) {
                    let mut cov = if g == 0 {
                        smoothstep_f64(3.6, 0.2, sdf_g)
                    } else {
                        smoothstep_f64(aa_rig, -aa_rig, sdf_g)
                    };
                    if is_sit && (1..=4).contains(&g) && body_idx.is_some() {
                        // Soften leg-vs-torso depth crossings while sitting so paws never get
                        // chewed by hard 1px binary depth-swap notches.
                        cov *= smoothstep_f64(-0.9, 0.9, depth_g - body_depth);
                    }
                    if cov <= 0.003 {
                        continue;
                    }
                    // Exact orthogonal inverse of `project_22` for this part's true 3D surface!
                    let has_group_markings = extras.is_some_and(|extras| match g {
                        0 => !extras.body_markings.is_empty(),
                        1..=4 => !extras.leg_markings.is_empty(),
                        5 => !extras.tail_markings.is_empty(),
                        6 => !extras.head_markings.is_empty(),
                        _ => false,
                    });
                    let needs_w = has_group_markings
                        || match pattern {
                            CoatPattern::ShibaBlack
                            | CoatPattern::Urajiro
                            | CoatPattern::Tuxedo => g != 7 && g != 8,
                            CoatPattern::Calico => matches!(g, 0 | 5 | 6),
                            _ => false,
                        };
                    let w = if needs_w {
                        Vec3::new(
                            ux,
                            -uy * COS_ELEV + depth_g * SIN_ELEV,
                            uy * SIN_ELEV + depth_g * COS_ELEV,
                        )
                    } else {
                        Vec3::default()
                    };

                    // Evaluate this part's smooth 3D coat color and whether it should composite.
                    let mut part_col = fur_f;
                    let mut effective_cov = cov;

                    if has_secondary {
                        match pattern {
                            CoatPattern::ShibaBlack => {
                                let tan = ter_f.unwrap_or([210.0, 158.0, 100.0]);
                                match g {
                                    6 => {
                                        // Crisp cel-shaded Shiba Urajiro strictly BELOW the eyes & along lower jawline,
                                        // preserving 皮蛋's cute dark espresso nose bridge!
                                        let (lx, ly, lz) = to_skull_local(w);
                                        let ax = lx.abs();
                                        let jaw_curve = -2.2
                                            - (ax - 9.0).max(0.0) * 0.24
                                            - (13.0 - lz).max(0.0) * 0.52;
                                        let cheek_side =
                                            smoothstep_f64(0.65, -0.65, ly - jaw_curve)
                                                * smoothstep_f64(4.0, 6.2, lz);
                                        let snout_lower = smoothstep_f64(16.6, 18.0, lz)
                                            * smoothstep_f64(-2.8, -4.2, ly)
                                            * smoothstep_f64(9.4, 7.8, ax);
                                        let dark_bridge = smoothstep_f64(3.9, 2.7, ax)
                                            * smoothstep_f64(-4.6, -3.4, ly)
                                            * smoothstep_f64(12.2, 13.8, lz);
                                        let cream = (cheek_side.max(snout_lower)
                                            * (1.0 - dark_bridge))
                                            .clamp(0.0, 1.0);
                                        part_col = mix_rgb(fur_f, sec_f, cream);
                                    }
                                    0 => {
                                        // Authentic Shiba Inu butterfly chest flower ("胸花") + subtle ventral belly urajiro:
                                        // - Solid dark espresso neck band cleanly separates the cream chin from the chest flower.
                                        // - Wide symmetrical twin wings flare out gracefully toward both shoulders.
                                        // - Clean longer tapering center sternum stem creates the signature bow-tie / Y-shield!
                                        let on_neck = w.sub(skel.chest).dot(neck_vec) / neck_len2;
                                        let neck_keep = smoothstep_f64(0.32, 0.16, on_neck);
                                        let flower = if neck_keep <= 0.004 {
                                            0.0
                                        } else {
                                            let off = w.sub(skel.chest);
                                            let cf = off.dot(chest_front);
                                            let cs = off.dot(torso_side).abs();
                                            let dy = off.y;
                                            let front = smoothstep_f64(4.8, 6.6, cf - cs * 0.34);
                                            // Full symmetrical twin wings sweeping smoothly outward toward shoulders.
                                            let dy_w = dy - (cs - 5.4) * 0.18 + 3.0;
                                            let wing_d = 1.0
                                                - (((cs - 6.8) / 6.7).powi(2)
                                                    + (dy_w / 4.8).powi(2))
                                                .sqrt();
                                            let wings = smoothstep_f64(-0.08, 0.08, wing_d);
                                            // Crisp tapering sternum stem pointing downward between the front legs.
                                            let stem_bot = if is_sit { -18.8 } else { -12.0 };
                                            let stem_w = 5.0 - (-dy - 1.2).max(0.0) * 0.19;
                                            let stem = smoothstep_f64(-0.6, 0.6, stem_w - cs)
                                                * smoothstep_f64(1.4, -0.4, dy)
                                                * smoothstep_f64(stem_bot, stem_bot + 2.5, dy);
                                            // Smooth center knot joining both wings cleanly.
                                            let bridge_d = 1.0
                                                - ((cs / 5.4).powi(2) + ((dy + 3.2) / 4.2).powi(2))
                                                    .sqrt();
                                            let bridge = smoothstep_f64(-0.10, 0.10, bridge_d);
                                            neck_keep * front * wings.max(stem).max(bridge)
                                        };
                                        // Continuous 3D urajiro from tail root down the back of the rump and along the belly.
                                        let belly = shiba_rump_belly_urajiro(w);
                                        part_col = mix_rgb(fur_f, sec_f, flower.max(belly));
                                    }
                                    1..=4 => {
                                        let li = (g - 1) as usize;
                                        let hu = leg_sock_u(li, w);
                                        if is_sit {
                                            let paw = smoothstep_f64(0.65, 0.71, hu);
                                            if paw <= 0.004 {
                                                effective_cov = 0.0;
                                            } else {
                                                part_col = tan;
                                                effective_cov *= paw;
                                            }
                                        } else {
                                            let sock = smoothstep_f64(0.54, 0.59, hu);
                                            part_col = mix_rgb(fur_f, tan, sock);
                                        }
                                    }
                                    5 => {
                                        // Cream underside band along the outer rim of the curl.
                                        let ur = shiba_tail_urajiro(w);
                                        part_col = mix_rgb(fur_f, sec_f, ur);
                                    }
                                    _ => {}
                                }
                            }
                            CoatPattern::Urajiro => match g {
                                6 => {
                                    // Crisp cel-shaded Shiba cream Urajiro strictly BELOW the eyes & along lower jawline.
                                    let (lx, ly, lz) = to_skull_local(w);
                                    let ax = lx.abs();
                                    let jaw_curve = -1.7
                                        - (ax - 9.0).max(0.0) * 0.22
                                        - (13.0 - lz).max(0.0) * 0.50;
                                    let cheek_side = smoothstep_f64(0.65, -0.65, ly - jaw_curve)
                                        * smoothstep_f64(3.8, 6.0, lz);
                                    let snout = smoothstep_f64(15.6, 16.8, lz)
                                        * smoothstep_f64(0.0, -0.75, ly)
                                        * smoothstep_f64(9.8, 8.2, ax);
                                    let cream = cheek_side.max(snout).clamp(0.0, 1.0);
                                    part_col = mix_rgb(fur_f, sec_f, cream);
                                }
                                0 => {
                                    // Soft fuller cream chest Urajiro + smooth 3D ventral belly countershading
                                    // (natural broad cream chest, reserving the distinct butterfly chest flower for Black Mameshiba).
                                    let on_neck = w.sub(skel.chest).dot(neck_vec) / neck_len2;
                                    // One continuous egg-shaped field (wide under the throat, rounded tip between
                                    // the front legs) so neck and chest never meet at a hard step.
                                    let off = w.sub(skel.chest);
                                    let cf = off.dot(chest_front);
                                    let cs = off.dot(torso_side).abs();
                                    let (ry, cy, max_w) = if is_critter {
                                        (19.0, -7.0, 13.0)
                                    } else {
                                        (if is_sit { 20.5 } else { 14.0 }, 2.0, 10.6)
                                    };
                                    let v = ((off.y - cy) / ry).clamp(-1.0, 1.0);
                                    let half_w = max_w * (1.0 - v * v).sqrt();
                                    let thr = mix_f64(5.8, 4.6, smoothstep_f64(-2.0, 3.0, on_neck));
                                    let bib = smoothstep_f64(thr, thr + 1.4, cf - cs * 0.62)
                                        * smoothstep_f64(half_w, half_w - 1.6, cs);
                                    let belly = shiba_rump_belly_urajiro(w);
                                    part_col = mix_rgb(fur_f, sec_f, bib.max(belly));
                                }
                                1..=4 => {
                                    let li = (g - 1) as usize;
                                    let hu = leg_sock_u(li, w);
                                    if is_critter {
                                        let paw = if is_sit {
                                            smoothstep_f64(0.54, 0.66, hu)
                                        } else {
                                            smoothstep_f64(0.50, 0.62, hu)
                                        };
                                        part_col = mix_rgb(fur_f, critter_paw_col, paw);
                                    } else if is_sit {
                                        let paw = smoothstep_f64(0.65, 0.71, hu);
                                        if paw <= 0.004 {
                                            effective_cov = 0.0;
                                        } else {
                                            part_col = sec_f;
                                            effective_cov *= paw;
                                        }
                                    } else {
                                        let sock = smoothstep_f64(0.58, 0.64, hu);
                                        part_col = mix_rgb(fur_f, sec_f, sock);
                                    }
                                }
                                5 => {
                                    if is_critter && skel.profile.tail_shape == TailShape::Pom {
                                        let tu = tail_u_at(w);
                                        let nub = smoothstep_f64(0.12, 0.42, tu);
                                        part_col = mix_rgb(fur_f, critter_paw_col, nub);
                                    } else {
                                        // Cream underside band along the outer rim of the curl.
                                        let ur = shiba_tail_urajiro(w);
                                        part_col = mix_rgb(fur_f, sec_f, ur);
                                    }
                                }
                                _ => {}
                            },
                            CoatPattern::Tuxedo => match g {
                                6 => {
                                    // Crisp symmetrical inverted-V snowy muzzle & chin strictly on the front face.
                                    let (lx, ly, lz) = to_skull_local(w);
                                    let ax = lx.abs();
                                    let v_width = 2.6 + (6.0 - ly).max(0.0) * 0.56;
                                    let v_mask = smoothstep_f64(-0.6, 0.6, v_width - ax)
                                        * smoothstep_f64(6.2, 5.0, ly)
                                        * smoothstep_f64(13.2, 14.8, lz);
                                    let chin = smoothstep_f64(-8.2, -9.6, ly)
                                        * smoothstep_f64(10.0, 11.8, lz)
                                        * smoothstep_f64(12.2, 10.6, ax);
                                    part_col = mix_rgb(fur_f, sec_f, v_mask.max(chin));
                                }
                                0 => {
                                    // Crisp 3D front snowy chest bib ONLY (zero side needle, zero belly bar!).
                                    let on_neck = w.sub(skel.chest).dot(neck_vec) / neck_len2;
                                    let bib = if on_neck > 0.0 {
                                        let nc = skel.chest.add_scaled(neck_vec, on_neck.min(1.0));
                                        let off = w.sub(nc);
                                        let cf = off.dot(chest_front);
                                        let cs = off.dot(torso_side).abs();
                                        smoothstep_f64(5.6, 7.0, cf - cs * 0.68)
                                    } else {
                                        let off = w.sub(skel.chest);
                                        let cf = off.dot(chest_front);
                                        let cs = off.dot(torso_side).abs();
                                        let drop = -off.y;
                                        let max_drop = if is_sit { 17.5 } else { 11.2 };
                                        smoothstep_f64(6.4, 7.8, cf - cs * 0.68)
                                            * smoothstep_f64(9.5, 8.1, cs)
                                            * smoothstep_f64(max_drop, max_drop - 1.8, drop)
                                    };
                                    part_col = mix_rgb(fur_f, sec_f, bib);
                                }
                                1..=4 => {
                                    let li = (g - 1) as usize;
                                    let hu = leg_sock_u(li, w);
                                    if is_sit {
                                        let paw = smoothstep_f64(0.72, 0.77, hu);
                                        if paw <= 0.004 {
                                            effective_cov = 0.0;
                                        } else {
                                            part_col = sec_f;
                                            effective_cov *= paw;
                                        }
                                    } else {
                                        let sock = smoothstep_f64(0.70, 0.75, hu);
                                        part_col = mix_rgb(fur_f, sec_f, sock);
                                    }
                                }
                                5 => {
                                    let tu = tail_u_at(w);
                                    let tip = smoothstep_f64(0.82, 0.86, tu);
                                    part_col = mix_rgb(fur_f, sec_f, tip);
                                }
                                _ => {}
                            },
                            CoatPattern::Calico => {
                                let dark = ter_f.unwrap_or([43.0, 35.0, 32.0]);
                                match g {
                                    7 => part_col = sec_f,
                                    8 => part_col = dark,
                                    6 => {
                                        // Crisp organic asymmetric Mi-ke crown & temple caps wrapping smoothly
                                        // around the 3D skull while keeping the cream face 100% clean!
                                        let (lx, ly, lz) = to_skull_local(w);
                                        let warp = (ly * 0.14 + lz * 0.09).sin() * 1.4;
                                        let ginger = smoothstep_f64(
                                            -0.65,
                                            0.65,
                                            (lx - 6.0) * 0.85
                                                + (ly - 5.5) * 0.65
                                                + (6.0 - lz) * 0.35
                                                + warp,
                                        ) * smoothstep_f64(-4.5, -2.8, ly);
                                        let esp = smoothstep_f64(
                                            -0.65,
                                            0.65,
                                            (-lx - 7.5) * 0.90
                                                + (ly - 6.8) * 0.75
                                                + (4.5 - lz) * 0.30
                                                - warp * 0.5,
                                        ) * smoothstep_f64(-2.2, -0.5, ly);
                                        let mut c = mix_rgb(fur_f, sec_f, ginger);
                                        c = mix_rgb(c, dark, esp);
                                        part_col = c;
                                    }
                                    0 => {
                                        // Smooth 3D surface-wrapped calico patches on torso (zero hard neck notch!).
                                        let (best_u, best_c) = spine_info_at(w);
                                        let off = w.sub(best_c);
                                        let dorsal = off.dot(torso_up);
                                        let side_s = off.dot(torso_side);
                                        let warp = (best_u * 7.5 + side_s * 0.14).sin() * 0.06;
                                        let saddle_d = 1.0
                                            - (((best_u - 0.56) / 0.27).powi(2)
                                                + ((side_s - 4.8) / 13.8).powi(2))
                                            .sqrt();
                                        let ginger = smoothstep_f64(-0.03, 0.03, saddle_d + warp)
                                            * smoothstep_f64(-1.8, 0.4, dorsal);

                                        let rump_d = 1.0
                                            - (((best_u - 0.15) / 0.25).powi(2)
                                                + ((side_s + 4.5) / 13.0).powi(2))
                                            .sqrt();
                                        let esp = smoothstep_f64(-0.03, 0.03, rump_d - warp * 0.7)
                                            * smoothstep_f64(-1.8, 0.4, dorsal + 0.8);
                                        let mut c = mix_rgb(fur_f, sec_f, ginger);
                                        c = mix_rgb(c, dark, esp);
                                        part_col = c;
                                    }
                                    5 => {
                                        let tu = tail_u_at(w);
                                        let mid_g = smoothstep_f64(0.30, 0.34, tu)
                                            * (1.0 - smoothstep_f64(0.60, 0.64, tu));
                                        let tip_d = smoothstep_f64(0.68, 0.72, tu);
                                        let mut c = mix_rgb(fur_f, sec_f, mid_g);
                                        c = mix_rgb(c, dark, tip_d);
                                        part_col = c;
                                    }
                                    _ => {}
                                }
                            }
                            _ => {}
                        }
                    }

                    if let Some(extras) = extras {
                        let local = match g {
                            0 => Some(to_body_local(w)),
                            1..=4 => Some(to_leg_local((g - 1) as usize, w)),
                            5 => Some([0.0, 0.0, tail_u_at(w)]),
                            6 => Some(to_skull_norm(w)),
                            _ => None,
                        };
                        if let Some(local) = local {
                            let markings: &[CompiledMarking] = match g {
                                0 => &extras.body_markings,
                                1..=4 => &extras.leg_markings,
                                5 => &extras.tail_markings,
                                6 => &extras.head_markings,
                                _ => &[],
                            };
                            for marking in markings {
                                let weight = marking.weight(local);
                                if weight > 0.001 {
                                    let mark_f = [
                                        marking.color[0] as f32,
                                        marking.color[1] as f32,
                                        marking.color[2] as f32,
                                    ];
                                    part_col = mix_rgb(part_col, mark_f, weight);
                                }
                            }
                        }
                    }

                    if effective_cov > 0.003 {
                        col = mix_rgb(col, part_col, effective_cov);
                    }
                }

                // Write final composited color into `pixmap` strictly weighted by `clip_mask`
                // while preserving strict premultiplied alpha invariant `rgb <= a`!
                let mask_f = ma as f32 * inv_255;
                let inv_m = 1.0 - mask_f;
                let dst = (row_m + ix) * 4;
                let out_a = (pix_data[dst + 3] as f32 * inv_m + 255.0 * mask_f)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let r = ((pix_data[dst] as f32 * inv_m + col[0] * mask_f)
                    .round()
                    .clamp(0.0, 255.0) as u8)
                    .min(out_a);
                let g = ((pix_data[dst + 1] as f32 * inv_m + col[1] * mask_f)
                    .round()
                    .clamp(0.0, 255.0) as u8)
                    .min(out_a);
                let b = ((pix_data[dst + 2] as f32 * inv_m + col[2] * mask_f)
                    .round()
                    .clamp(0.0, 255.0) as u8)
                    .min(out_a);
                pix_data[dst] = r;
                pix_data[dst + 1] = g;
                pix_data[dst + 2] = b;
                pix_data[dst + 3] = out_a;
            }
        }
    }

    /// Depth-sorted 3D solid accessories painted after the coat pass, clipped by the unified silhouette.
    #[allow(clippy::too_many_arguments)]
    fn draw_solid_parts(
        &self,
        pixmap: &mut Pixmap,
        style: &ProceduralStyle,
        opts: &Rig3dOptions,
        mask: &Mask,
    ) {
        let Some(extras) = style.extras.as_deref() else {
            return;
        };
        if extras.solid_parts.is_empty() {
            return;
        }

        let dpi = opts.dpi_scale.max(1.0) as f64;
        let sc = (opts.scale as f64 * dpi).max(1e-4);
        let inv_sc = 1.0 / sc;
        let ox = opts.x as f64 * dpi;
        let oy = opts.y as f64 * dpi;
        let pw = pixmap.width() as usize;
        let ph = pixmap.height() as usize;
        let aa_rig = (0.78 / sc).max(0.28);
        let inv_255 = 1.0_f32 / 255.0;
        let sdf_grid = SdfGridParams {
            gx0: self.gx0,
            gy0: self.gy0,
            inv_gstep: 1.0 / self.gstep,
            gw: self.gw,
            max_gx: (self.gw - 2) as f64,
            max_gy: (self.gh - 2) as f64,
        };

        let mut solid_spans = [(0usize, 0usize, 0usize); MAX_SOLID_PARTS];
        let mut n_solid = 0usize;
        for sp in &self.spans {
            if sp.part < PART_SOLID_BASE {
                continue;
            }
            let idx = (sp.part - PART_SOLID_BASE) as usize;
            if idx >= extras.solid_parts.len() || n_solid >= MAX_SOLID_PARTS {
                continue;
            }
            solid_spans[n_solid] = (idx, sp.a, sp.b);
            n_solid += 1;
        }
        if n_solid == 0 {
            return;
        }

        let mut boxes = [[0usize; 4]; MAX_SOLID_PARTS];
        let mut union_x0 = pw;
        let mut union_y0 = ph;
        let mut union_x1 = 0usize;
        let mut union_y1 = 0usize;
        for s in 0..n_solid {
            let (_, a, b) = solid_spans[s];
            let mut min_x = f64::INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for i in a..=b {
                let rx = self.cxx[i].max(0.0).sqrt();
                let ry = self.cyy[i].max(0.0).sqrt();
                min_x = min_x.min(self.px[i] - rx);
                max_x = max_x.max(self.px[i] + rx);
                min_y = min_y.min(self.py[i] - ry);
                max_y = max_y.max(self.py[i] + ry);
            }
            let pad = 4.0;
            let px0 = (((min_x - pad) * sc + ox).floor().max(0.0) as usize).min(pw);
            let py0 = (((min_y - pad) * sc + oy).floor().max(0.0) as usize).min(ph);
            let px1 = (((max_x + pad) * sc + ox).ceil().max(0.0) as usize).min(pw);
            let py1 = (((max_y + pad) * sc + oy).ceil().max(0.0) as usize).min(ph);
            boxes[s] = [px0, py0, px1, py1];
            union_x0 = union_x0.min(px0);
            union_y0 = union_y0.min(py0);
            union_x1 = union_x1.max(px1);
            union_y1 = union_y1.max(py1);
        }
        if union_x1 <= union_x0 || union_y1 <= union_y0 {
            return;
        }

        let mix_rgb = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
            let f = t.clamp(0.0, 1.0);
            [
                a[0] + (b[0] - a[0]) * f,
                a[1] + (b[1] - a[1]) * f,
                a[2] + (b[2] - a[2]) * f,
            ]
        };

        let mask_data = mask.data();
        let pix_data = pixmap.data_mut();
        for iy in union_y0..union_y1 {
            let uy = (iy as f64 + 0.5 - oy) * inv_sc;
            let row_m = iy * pw;
            for ix in union_x0..union_x1 {
                let ma = mask_data[row_m + ix];
                if ma == 0 {
                    continue;
                }
                let ux = (ix as f64 + 0.5 - ox) * inv_sc;
                if Self::sample_sdf_bilinear(&self.solid_sdf, ux, uy, sdf_grid) > aa_rig + 0.5 {
                    continue;
                }

                let mut entries = [(0usize, 0.0_f64, 0.0_f64); MAX_SOLID_PARTS];
                let mut n_entries = 0usize;
                for s in 0..n_solid {
                    let b = boxes[s];
                    if ix < b[0] || ix >= b[2] || iy < b[1] || iy >= b[3] {
                        continue;
                    }
                    let (idx, a, end) = solid_spans[s];
                    let sdf_solid = Self::sample_sdf_bilinear(
                        &self.part_sdf[PART_SOLID_BASE as usize + idx],
                        ux,
                        uy,
                        sdf_grid,
                    );
                    if sdf_solid > aa_rig + 0.05 {
                        continue;
                    }
                    let d_solid = if extras.solid_parts[idx].part.shape == PartShape::CapsuleChain {
                        self.solid_capsule_depth_at(
                            a,
                            end,
                            extras.solid_parts[idx].part.end_scale,
                            ux,
                            uy,
                        )
                    } else {
                        self.group_depth_at(&[(a, end)], ux, uy)
                    };
                    let Some(d_solid) = d_solid else {
                        continue;
                    };
                    entries[n_entries] = (idx, sdf_solid, d_solid);
                    n_entries += 1;
                }
                if n_entries == 0 {
                    continue;
                }

                let d_body = self.body_depth_at(ux, uy);
                for i in 1..n_entries {
                    let key = entries[i];
                    let mut j = i;
                    while j > 0 && entries[j - 1].2 > key.2 {
                        entries[j] = entries[j - 1];
                        j -= 1;
                    }
                    entries[j] = key;
                }

                let mask_f = ma as f32 * inv_255;
                for &(idx, sdf_solid, d_solid) in entries.iter().take(n_entries) {
                    let depth_cov = if d_body <= -1e8 {
                        1.0
                    } else {
                        smoothstep_f64(-0.95, 0.25, d_solid - d_body)
                    };
                    if depth_cov <= 0.003 {
                        continue;
                    }
                    let sdf_cov = smoothstep_f64(aa_rig, -aa_rig, sdf_solid);
                    let alpha_cov = sdf_cov * depth_cov;
                    if alpha_cov <= 0.003 {
                        continue;
                    }

                    let solid = &extras.solid_parts[idx];
                    let base_col = [
                        solid.color[0] as f32,
                        solid.color[1] as f32,
                        solid.color[2] as f32,
                    ];
                    let rim_col = [
                        solid.rim[0] as f32,
                        solid.rim[1] as f32,
                        solid.rim[2] as f32,
                    ];
                    let rim_t = smoothstep_f64(-2.0, -0.25, sdf_solid) as f32;
                    let mut col = mix_rgb(base_col, rim_col, 0.58 * rim_t);
                    if d_body > -1e8 {
                        let crease_t =
                            smoothstep_f64(-0.9, -0.15, sdf_solid) as f32 * depth_cov as f32;
                        if crease_t > 0.001 {
                            let dark_rim =
                                [rim_col[0] * 0.68, rim_col[1] * 0.68, rim_col[2] * 0.68];
                            col = mix_rgb(col, dark_rim, 0.55 * crease_t);
                        }
                    }

                    let src_a = (alpha_cov as f32 * mask_f * (solid.color[3] as f32 * inv_255))
                        .clamp(0.0, 1.0);
                    if src_a <= 0.003 {
                        continue;
                    }
                    let dst = (row_m + ix) * 4;
                    let dst_a = pix_data[dst + 3] as f32 * inv_255;
                    let inv = 1.0 - src_a;
                    let out_a = src_a + dst_a * inv;
                    let r = (col[0] * src_a + pix_data[dst] as f32 * inv)
                        .min(out_a * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    let g = (col[1] * src_a + pix_data[dst + 1] as f32 * inv)
                        .min(out_a * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    let b = (col[2] * src_a + pix_data[dst + 2] as f32 * inv)
                        .min(out_a * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    pix_data[dst] = r;
                    pix_data[dst + 1] = g;
                    pix_data[dst + 2] = b;
                    pix_data[dst + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// Crisp anti-aliased vector accents layered over the 3D surface.
    #[allow(clippy::too_many_arguments)]
    fn draw_surface_accents(
        &self,
        pixmap: &mut Pixmap,
        skel: &SolvedSkeleton,
        style: &ProceduralStyle,
        xf: Transform,
        mask: &Mask,
    ) {
        // Black Mameshiba's signature toasted-tan eyebrow dots.
        if style.maro_dots {
            let tan = style.palette.tertiary.unwrap_or([0xCE, 0x99, 0x60, 0xFF]);
            for side in [1.0, -1.0] {
                self.draw_skull_oval(
                    pixmap,
                    skel,
                    side * 0.35,
                    0.54,
                    2.95,
                    1.90,
                    side * -0.20,
                    tan,
                    1.0,
                    xf,
                    mask,
                );
            }
        }
        if let Some(blush) = style.cheek_blush {
            for side in [1.0, -1.0] {
                self.draw_skull_oval(
                    pixmap,
                    skel,
                    side * 0.82,
                    -0.28,
                    3.35,
                    2.05,
                    side * 0.16,
                    blush,
                    0.58,
                    xf,
                    mask,
                );
            }
        }
        if let Some(inner_ear) = style.palette.inner_ear {
            self.draw_ear_inner(pixmap, skel, PART_EAR_L, inner_ear, 0.88, xf, mask);
            self.draw_ear_inner(pixmap, skel, PART_EAR_R, inner_ear, 0.88, xf, mask);
        }
    }

    fn ensure_clip_mask(&mut self, w: u32, h: u32) -> Option<&mut Mask> {
        let needs_new = match &self.clip_mask {
            Some(m) => m.width() != w || m.height() != h,
            None => true,
        };
        if needs_new {
            self.clip_mask = Mask::new(w, h);
        }
        if let Some(m) = &mut self.clip_mask {
            m.data_mut().fill(0);
            Some(m)
        } else {
            None
        }
    }

    /// Renders a complete procedural 3D cat frame onto `pixmap` (`uV` in `app.js`).
    /// Returns the exported `SkeletonDebug` for optional `Show bones` UI rendering.
    pub fn draw(
        &mut self,
        pixmap: &mut Pixmap,
        pose: &CatPose,
        opts: &Rig3dOptions,
    ) -> SkeletonDebug {
        self.draw_with_style(pixmap, pose, opts, None)
    }

    /// Renders with an optional custom style, falling back to `opts.coat` when omitted.
    pub fn draw_with_style(
        &mut self,
        pixmap: &mut Pixmap,
        pose: &CatPose,
        opts: &Rig3dOptions,
        custom_style: Option<ProceduralStyle>,
    ) -> SkeletonDebug {
        let style = CompiledRig::compile(
            custom_style.unwrap_or_else(|| ProceduralStyle::from_coat(opts.coat)),
        )
        .style;
        let palette = style.palette;
        let dpi = opts.dpi_scale.max(1.0);
        let eff_scale = (opts.scale * dpi) as f64;
        let hi_detail = eff_scale > 3.0;
        let dir_step = if hi_detail { 1 } else { 2 };

        let skel = solve_skeleton_for_profile(pose, style.profile);
        let debug = skel.to_debug();

        // Physical transform: rig-space -> physical pixmap pixels
        let xf = Transform::from_translate(opts.x * dpi, opts.y * dpi)
            .pre_scale(opts.scale * dpi, opts.scale * dpi);

        // Coarse ellipsoid assembly for shadow
        self.assemble_ellipsoids(
            &skel,
            pose,
            style.extras.as_deref(),
            false,
            opts.anim_phase,
            opts.speed_norm,
        );
        if opts.shadow {
            self.draw_shadow(pixmap, pose, xf, hi_detail);
        }

        // Back FX layer (back orbiting stars, purr arcs, rear paw impact)
        if opts.fx {
            draw_fx_layer(pixmap, pose, &skel, FxLayer::Back, xf, None);
        }

        // Upgrade ellipsoid assembly for high-DPI LOD
        if hi_detail {
            self.assemble_ellipsoids(
                &skel,
                pose,
                style.extras.as_deref(),
                true,
                opts.anim_phase,
                opts.speed_norm,
            );
        }
        self.compute_support(dir_step);
        self.build_sdf(eff_scale, dir_step, &skel, pose);

        let full = [0, 0, self.gw - 1, self.gh - 1];
        let (gw, gh, gx0, gy0, gstep) = (self.gw, self.gh, self.gx0, self.gy0, self.gstep);

        // Sticker outline (`#F6F6F3`, iso = +3.1, 6 smoothing passes)
        if opts.outline {
            {
                let Self {
                    ms_edges,
                    fused_sdf,
                    contour_pts,
                    contour_ranges,
                    contour_smooth_tmp,
                    ..
                } = self;
                Self::extract_contours(
                    ms_edges,
                    fused_sdf,
                    gw,
                    gh,
                    gx0,
                    gy0,
                    gstep,
                    OUTLINE_OFFSET as f32,
                    6,
                    full,
                    contour_pts,
                    contour_ranges,
                    contour_smooth_tmp,
                );
            }
            if let Some(path) = Self::contours_to_path(&self.contour_pts, &self.contour_ranges) {
                let mut paint = Paint::default();
                paint.set_color(rgba(STICKER_RGBA));
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
            }
        }

        // Fur silhouette (`iso = 0.0`, 1 smoothing pass)
        {
            let Self {
                ms_edges,
                fused_sdf,
                contour_pts,
                contour_ranges,
                contour_smooth_tmp,
                ..
            } = self;
            Self::extract_contours(
                ms_edges,
                fused_sdf,
                gw,
                gh,
                gx0,
                gy0,
                gstep,
                0.0,
                1,
                full,
                contour_pts,
                contour_ranges,
                contour_smooth_tmp,
            );
        }
        let fur_path = Self::contours_to_path(&self.contour_pts, &self.contour_ranges);
        if let Some(path) = &fur_path {
            let mut paint = Paint::default();
            paint.set_color(rgba(palette.fur));
            paint.anti_alias = true;
            pixmap.fill_path(path, &paint, FillRule::Winding, xf, None);
        }

        // Clipped 3D surface coat patterns (Orange tabby stripes / Tuxedo / Calico / Shibas)
        if let Some(path) = &fur_path {
            let extras = style.extras.as_deref();
            let has_markings = extras.is_some_and(CompiledRigExtras::has_markings);
            let has_solids = extras.is_some_and(|extras| !extras.solid_parts.is_empty());
            let needs_surface_pattern = match style.pattern {
                CoatPattern::Solid => has_markings,
                CoatPattern::Tabby => palette.stripe.is_some() || has_markings,
                _ => palette.secondary.is_some() || has_markings,
            };
            let needs_accents =
                style.maro_dots || style.cheek_blush.is_some() || palette.inner_ear.is_some();
            let needs_pattern = needs_surface_pattern || needs_accents || has_solids;
            if needs_pattern {
                let pw = pixmap.width();
                let ph = pixmap.height();
                // Fill reusable mask, temporarily take ownership to satisfy borrow checker cleanly.
                let mut mask_opt = self.clip_mask.take();
                let recreate = match &mask_opt {
                    Some(m) => m.width() != pw || m.height() != ph,
                    None => true,
                };
                if recreate {
                    mask_opt = Mask::new(pw, ph);
                }
                if let Some(mask) = &mut mask_opt {
                    mask.data_mut().fill(0);
                    mask.fill_path(path, FillRule::Winding, true, xf);
                    if needs_surface_pattern {
                        if style.pattern == CoatPattern::Tabby {
                            if let Some(stripe_col) = palette.stripe {
                                self.draw_orange_stripes(
                                    pixmap, &skel, pose, stripe_col, hi_detail, xf, mask,
                                );
                            }
                            if has_markings {
                                self.draw_3d_coat_composited(
                                    pixmap, &skel, pose, &style, opts, mask,
                                );
                            }
                        } else {
                            self.draw_3d_coat_composited(pixmap, &skel, pose, &style, opts, mask);
                        }
                    }
                    if needs_accents {
                        self.draw_surface_accents(pixmap, &skel, &style, xf, mask);
                    }
                    if has_solids {
                        self.draw_solid_parts(pixmap, &style, opts, mask);
                    }
                }
                self.clip_mask = mask_opt;
            }
        }

        // 3D skull facial decals (eyes, pupils, happy arcs, dizzy spirals, open mouth, loading spinner)
        draw_face_decals(
            pixmap,
            &skel,
            pose,
            &palette,
            style.face(),
            eff_scale,
            hi_detail,
            xf,
            |x, y, excl| self.depth_at(x, y, excl),
        );

        // Depth-tested tapered internal depth creases
        if opts.rim {
            self.draw_internal_creases(pixmap, eff_scale, &skel, palette.rim, xf);
        }

        // Front FX layer (front orbiting stars, Zzz, amber hearts, front paw impact, boiling MEOW! bubble)
        if opts.fx {
            let rig_view = opts.view_bounds.map(|[vx0, vy0, vx1, vy1]| {
                [
                    ((vx0 - opts.x) / opts.scale) as f64,
                    ((vy0 - opts.y) / opts.scale) as f64,
                    ((vx1 - opts.x) / opts.scale) as f64,
                    ((vy1 - opts.y) / opts.scale) as f64,
                ]
            });
            draw_fx_layer(pixmap, pose, &skel, FxLayer::Front, xf, rig_view);
        }

        // Optional color-coded skeleton debug (`Show bones`)
        if opts.debug_bones {
            draw_skeleton_debug(pixmap, &debug, opts.scale, xf);
        }

        // Silence unused helper warning if clip_mask helper isn't called directly
        let _ = Self::ensure_clip_mask;

        debug
    }
}

/// Draws an expanding click ripple ring at logical `(x, y)` (`I` in `app.js`).
pub fn draw_click_ripple(pixmap: &mut Pixmap, x: f32, y: f32, progress: f32, dpi_scale: f32) {
    let p = progress.clamp(0.0, 1.0);
    let alpha = 0.25 * (1.0 - p);
    if alpha <= 0.005 {
        return;
    }
    let radius = (4.0 + 18.0 * p) * dpi_scale;
    let mut pb = PathBuilder::new();
    pb.push_circle(x * dpi_scale, y * dpi_scale, radius);
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(rgba_alpha([20, 20, 20, 255], alpha));
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 1.5 * dpi_scale,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// Draws the subtle 3-ring distant hotspot cue dot at logical `(x, y)` when the cat
/// lags behind the cursor (`EA` in `app.js`: r = 4.5, 6.0, 7.5; `rgba(60, 60, 58)`).
pub fn draw_distant_hotspot_dot(pixmap: &mut Pixmap, x: f32, y: f32, alpha: f32, dpi_scale: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }
    let cx = x * dpi_scale;
    let cy = y * dpi_scale;
    let mut paint = Paint {
        anti_alias: true,
        ..Default::default()
    };
    for (r, mul) in [(4.5_f32, 0.24_f32), (6.0, 0.14), (7.5, 0.07)] {
        let mut pb = PathBuilder::new();
        pb.push_circle(cx, cy, r * dpi_scale);
        if let Some(path) = pb.finish() {
            paint.set_color(rgba_alpha([60, 60, 58, 255], a * mul));
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use petxcursor_pack::{builtin_pack_light, PackSummary, PartMotionSpec, BUILTIN_BLACK_CAT_ID};
    use std::collections::{BTreeMap, HashSet};

    #[test]
    fn builtin_coat_styles_preserve_palettes_profiles_and_cache_hashes() {
        let coats = [
            (ProceduralCoat::Black, CoatPattern::Solid, false),
            (ProceduralCoat::Orange, CoatPattern::Tabby, false),
            (ProceduralCoat::Tuxedo, CoatPattern::Tuxedo, false),
            (ProceduralCoat::Calico, CoatPattern::Calico, false),
            (ProceduralCoat::ShibaYellow, CoatPattern::Urajiro, false),
            (ProceduralCoat::ShibaBlack, CoatPattern::ShibaBlack, true),
        ];
        let mut hashes = HashSet::new();
        for (coat, pattern, maro_dots) in coats {
            let style = ProceduralStyle::from_coat(coat);
            assert_eq!(style.profile, RigProfile::from_species(coat.species()));
            assert_eq!(style.palette, coat.palette());
            assert_eq!(style.pattern, pattern);
            assert_eq!(style.maro_dots, maro_dots);
            assert_eq!(style.cheek_blush, None);
            assert_eq!(style.cache_hash(), style.cache_hash());
            hashes.insert(style.cache_hash());
        }
        assert_eq!(hashes.len(), 6);
    }

    #[test]
    fn dual_lod_budget_matches_assembled_builtin_coats_and_fits_renderer_limits() {
        let cases = [
            (ProceduralCoat::Black, 61, 111, 11, 11),
            (ProceduralCoat::Orange, 61, 111, 11, 11),
            (ProceduralCoat::Tuxedo, 61, 111, 11, 11),
            (ProceduralCoat::Calico, 61, 111, 11, 11),
            (ProceduralCoat::ShibaYellow, 65, 117, 12, 12),
            (ProceduralCoat::ShibaBlack, 65, 117, 12, 12),
        ];
        let pose = CatPose::default();
        let mut renderer = Rig3dRenderer::new();

        for (coat, normal_ellipsoids, hi_detail_ellipsoids, normal_spans, hi_detail_spans) in cases
        {
            let style = ProceduralStyle::from_coat(coat);
            let expected = RigBudget {
                normal_ellipsoids,
                hi_detail_ellipsoids,
                normal_spans,
                hi_detail_spans,
            };
            let budget = estimate_rig_budget(&style.profile);
            assert_eq!(budget, expected, "{coat:?}");
            assert_eq!(validate_rig_budget(budget), Ok(()), "{coat:?}");
            assert!(budget.normal_ellipsoids <= MAX_ELLIPSOIDS);
            assert!(budget.hi_detail_ellipsoids <= MAX_ELLIPSOIDS);
            assert!(budget.normal_spans <= MAX_SPANS);
            assert!(budget.hi_detail_spans <= MAX_SPANS);

            let skel = solve_skeleton_for_profile(&pose, style.profile);
            renderer.assemble_ellipsoids(&skel, &pose, None, false, 0.0, 0.0);
            assert_eq!(renderer.count, budget.normal_ellipsoids, "{coat:?}");
            assert_eq!(renderer.spans.len(), budget.normal_spans, "{coat:?}");
            renderer.assemble_ellipsoids(&skel, &pose, None, true, 0.0, 0.0);
            assert_eq!(renderer.count, budget.hi_detail_ellipsoids, "{coat:?}");
            assert_eq!(renderer.spans.len(), budget.hi_detail_spans, "{coat:?}");

            let compiled = CompiledRig::compile(style.clone());
            assert_eq!(compiled.style, style);
            assert_eq!(compiled.budget, budget);
            assert_eq!(compiled.cache_hash, style.cache_hash());
        }
    }

    #[test]
    fn rig_budget_guard_rejects_overflows_in_both_lods() {
        let valid = RigBudget {
            normal_ellipsoids: MAX_ELLIPSOIDS,
            hi_detail_ellipsoids: MAX_ELLIPSOIDS,
            normal_spans: MAX_SPANS,
            hi_detail_spans: MAX_SPANS,
        };
        assert_eq!(validate_rig_budget(valid), Ok(()));

        let cases = [
            (
                RigBudget {
                    normal_ellipsoids: MAX_ELLIPSOIDS + 1,
                    ..valid
                },
                "normal LOD uses",
            ),
            (
                RigBudget {
                    hi_detail_ellipsoids: MAX_ELLIPSOIDS + 1,
                    ..valid
                },
                "hi-detail LOD uses",
            ),
            (
                RigBudget {
                    normal_spans: MAX_SPANS + 1,
                    ..valid
                },
                "normal LOD uses",
            ),
            (
                RigBudget {
                    hi_detail_spans: MAX_SPANS + 1,
                    ..valid
                },
                "hi-detail LOD uses",
            ),
        ];
        for (budget, expected) in cases {
            assert!(validate_rig_budget(budget)
                .expect_err("over-budget rig must be rejected")
                .contains(expected));
        }
    }

    #[test]
    fn critter_dual_lod_budget_matches_cheek_puff_assembly() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};
        use petxcursor_core::{RigArchetype, WalkStance};

        let style = ProceduralStyle::from_rig_spec(&RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            ..RigSpec::default()
        });
        assert!(style.profile.cheek_puff > 0.0);
        let budget = estimate_rig_budget(&style.profile);
        assert_eq!(
            budget,
            RigBudget {
                normal_ellipsoids: 63,
                hi_detail_ellipsoids: 113,
                normal_spans: 12,
                hi_detail_spans: 12,
            }
        );
        assert_eq!(validate_rig_budget(budget), Ok(()));

        let mut no_cheeks = style.profile;
        no_cheeks.cheek_puff = 0.0;
        let base_budget = estimate_rig_budget(&no_cheeks);
        assert_eq!(budget.normal_ellipsoids, base_budget.normal_ellipsoids + 2);
        assert_eq!(
            budget.hi_detail_ellipsoids,
            base_budget.hi_detail_ellipsoids + 2
        );
        assert_eq!(budget.normal_spans, base_budget.normal_spans + 1);
        assert_eq!(budget.hi_detail_spans, base_budget.hi_detail_spans + 1);

        let idle = eval_clip_for_archetype(
            RigArchetype::Critter,
            WalkStance::Scurry,
            ClipId::Idle,
            0.0,
            0.0,
        );
        let walk = eval_clip_for_archetype(
            RigArchetype::Critter,
            WalkStance::Scurry,
            ClipId::Walk,
            0.25,
            0.0,
        );
        let mut renderer = Rig3dRenderer::new();
        for pose in [idle, walk] {
            let skel = solve_skeleton_for_profile(&pose, style.profile);
            renderer.assemble_ellipsoids(&skel, &pose, None, false, 0.0, 0.0);
            assert_eq!(renderer.count, budget.normal_ellipsoids);
            assert_eq!(renderer.spans.len(), budget.normal_spans);
            renderer.assemble_ellipsoids(&skel, &pose, None, true, 0.0, 0.0);
            assert_eq!(renderer.count, budget.hi_detail_ellipsoids);
            assert_eq!(renderer.spans.len(), budget.hi_detail_spans);
        }
        let compiled = CompiledRig::compile(style);
        assert_eq!(compiled.budget, budget);
    }

    #[test]
    fn hide_front_limbs_budget_assembly_and_cache_hash_match_dual_lod() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};
        use petxcursor_core::{RigArchetype, WalkStance};

        let visible = ProceduralStyle::from_rig_spec(&RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            ..RigSpec::default()
        });
        let hidden = ProceduralStyle::from_rig_spec(&RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            hide_front_limbs: Some(true),
            ..RigSpec::default()
        });
        let visible_budget = estimate_rig_budget(&visible);
        let hidden_budget = estimate_rig_budget(&hidden);
        assert_eq!(
            visible_budget.normal_ellipsoids - hidden_budget.normal_ellipsoids,
            2 * (4 + 2)
        );
        assert_eq!(
            visible_budget.hi_detail_ellipsoids - hidden_budget.hi_detail_ellipsoids,
            2 * (8 + 2)
        );
        assert_eq!(visible_budget.normal_spans - hidden_budget.normal_spans, 2);
        assert_eq!(
            visible_budget.hi_detail_spans - hidden_budget.hi_detail_spans,
            2
        );
        assert_ne!(hidden.cache_hash(), visible.cache_hash());
        assert_eq!(CompiledRig::compile(hidden.clone()).budget, hidden_budget);

        let mut renderer = Rig3dRenderer::new();
        for (clip, phase) in [
            (ClipId::Idle, 0.0),
            (ClipId::Walk, 0.25),
            (ClipId::Sleep, 0.25),
        ] {
            let pose = eval_clip_for_archetype(
                RigArchetype::Critter,
                WalkStance::Scurry,
                clip,
                phase,
                0.0,
            );
            let visible_skel = solve_skeleton_for_profile(&pose, visible.profile);
            let hidden_skel = solve_skeleton_for_profile(&pose, hidden.profile);
            assert_eq!(hidden_skel.legs[0].paw, visible_skel.legs[0].paw);
            assert_eq!(hidden_skel.legs[1].foot, visible_skel.legs[1].foot);

            renderer.assemble_ellipsoids(
                &hidden_skel,
                &pose,
                hidden.extras.as_deref(),
                false,
                0.0,
                0.0,
            );
            assert_eq!(renderer.count, hidden_budget.normal_ellipsoids);
            assert_eq!(renderer.spans.len(), hidden_budget.normal_spans);
            assert!(renderer.spans.iter().all(|sp| sp.part != 1 && sp.part != 2));

            renderer.assemble_ellipsoids(
                &hidden_skel,
                &pose,
                hidden.extras.as_deref(),
                true,
                0.0,
                0.0,
            );
            assert_eq!(renderer.count, hidden_budget.hi_detail_ellipsoids);
            assert_eq!(renderer.spans.len(), hidden_budget.hi_detail_spans);
        }
    }

    #[test]
    fn hidden_front_limb_custom_parts_still_follow_leg_animation() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};
        use petxcursor_core::{RigArchetype, WalkStance};

        let style = ProceduralStyle::from_rig_spec(&RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            hide_front_limbs: Some(true),
            parts: vec![RigPartSpec {
                bone: RigBone::LegFl,
                mode: PartBlendMode::Solid,
                shape: PartShape::Ellipsoid,
                pos: [0.0, 0.0, 4.0],
                radii: [2.0, 2.0, 2.0],
                end: None,
                end_scale: None,
                segments: None,
                melt: None,
                color: Some("#D24740".to_string()),
                rim: Some("#751C1C".to_string()),
                motion: None,
                mirror_x: false,
            }],
            ..RigSpec::default()
        });
        let budget = estimate_rig_budget(&style);
        assert_eq!(validate_rig_budget(budget), Ok(()));

        let idle = eval_clip_for_archetype(
            RigArchetype::Critter,
            WalkStance::Scurry,
            ClipId::Idle,
            0.0,
            0.0,
        );
        let walk = eval_clip_for_archetype(
            RigArchetype::Critter,
            WalkStance::Scurry,
            ClipId::Walk,
            0.25,
            0.0,
        );
        let mut renderer = Rig3dRenderer::new();
        let idle_skel = solve_skeleton_for_profile(&idle, style.profile);
        renderer.assemble_ellipsoids(&idle_skel, &idle, style.extras.as_deref(), false, 0.0, 0.0);
        assert_eq!(renderer.count, budget.normal_ellipsoids);
        assert_eq!(renderer.spans.len(), budget.normal_spans);
        let last = renderer.count - 1;
        let idle_pos = (renderer.px[last], renderer.py[last]);

        let walk_skel = solve_skeleton_for_profile(&walk, style.profile);
        renderer.assemble_ellipsoids(&walk_skel, &walk, style.extras.as_deref(), false, 0.0, 0.0);
        let walk_pos = (renderer.px[last], renderer.py[last]);
        assert!(
            (walk_pos.0 - idle_pos.0).hypot(walk_pos.1 - idle_pos.1) > 0.05,
            "custom leg_fl part did not follow the solved front-leg animation"
        );
    }

    #[test]
    fn critter_upright_chest_paws_render_in_front_of_plump_torso() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};
        use petxcursor_core::{RigArchetype, WalkStance};

        let style = ProceduralStyle::from_rig_spec(&RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            ..RigSpec::default()
        });
        let idle = eval_clip_for_archetype(
            RigArchetype::Critter,
            WalkStance::Scurry,
            ClipId::Idle,
            0.0,
            0.0,
        );
        let skel = solve_skeleton_for_profile(&idle, style.profile);
        let mut renderer = Rig3dRenderer::new();
        renderer.assemble_ellipsoids(&skel, &idle, None, true, 0.0, 0.0);
        let body_span = renderer.spans[0];
        let body_ranges = [(body_span.a, body_span.b)];
        for (idx, leg) in skel.legs.iter().take(2).enumerate() {
            let sp = renderer.spans[idx + 1];
            let leg_ranges = [(sp.a, sp.b)];
            let p = project_22(leg.paw);
            let d_leg = renderer.group_depth_at(&leg_ranges, p.x, p.y);
            let d_body = renderer.group_depth_at(&body_ranges, p.x, p.y);
            let (d_leg, d_body) = (
                d_leg.expect("front paw depth"),
                d_body.expect("torso depth"),
            );
            assert!(
                d_leg > d_body + 1.0,
                "front paw {idx} should sit in front of the torso: leg={d_leg} body={d_body}"
            );
        }
    }

    #[test]
    fn cache_hash_tracks_all_v2_renderer_fields() {
        let base = ProceduralStyle::from_rig_spec(&RigSpec {
            preset: RigPreset::Cat,
            ..RigSpec::default()
        });
        let mut archetype = base.clone();
        archetype.profile.archetype = RigArchetype::Critter;
        let mut walk_stance = base.clone();
        walk_stance.profile.walk_stance = WalkStance::Biped;
        let mut cheek_puff = base.clone();
        cheek_puff.profile.cheek_puff = 0.75;
        let mut torso_pear = base.clone();
        torso_pear.profile.torso_pear = 0.5;
        let mut leg_scale = base.clone();
        leg_scale.profile.leg_scale = 0.8;
        let mut hide_front_limbs = base.clone();
        hide_front_limbs.profile.hide_front_limbs = true;

        let mut hashes = HashSet::from([base.cache_hash()]);
        for style in [
            archetype,
            walk_stance,
            cheek_puff,
            torso_pear,
            leg_scale,
            hide_front_limbs,
        ] {
            assert_ne!(style.cache_hash(), base.cache_hash());
            assert!(hashes.insert(style.cache_hash()));
        }
    }

    fn phase2_penguin_spec() -> RigSpec {
        RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            walk_stance: Some(WalkStance::Biped),
            pattern: Some(CoatPattern::Solid),
            ear_shape: Some(EarShape::None),
            tail_shape: Some(TailShape::None),
            skull_radii: Some([25.5, 21.0, 21.0]),
            head_scale: Some(0.92),
            body_chub: Some(1.12),
            cheek_puff: Some(0.5),
            torso_pear: Some(0.6),
            leg_scale: Some(0.45),
            hide_front_limbs: Some(true),
            face: Some(RigFaceSpec {
                eye_az: Some(0.49),
                eye_el: Some(0.14),
                eye_style: None,
                eye_aspect: None,
                nose_style: Some(NoseStyle::Beak),
                nose_scale: Some(1.30),
                mouth_el: Some(-0.34),
                whiskers: Some(false),
            }),
            parts: vec![RigPartSpec {
                bone: RigBone::Chest,
                mode: PartBlendMode::Solid,
                shape: PartShape::CapsuleChain,
                pos: [18.0, 6.0, 12.0],
                radii: [3.2, 5.4, 4.0],
                end: Some([20.5, -6.5, 9.5]),
                end_scale: Some(0.36),
                segments: Some(5),
                melt: None,
                color: Some("#0E1A29".to_string()),
                rim: Some("#07111C".to_string()),
                motion: None,
                mirror_x: true,
            }],
            markings: vec![
                RigMarkingSpec {
                    target: MarkingTarget::Body,
                    shape: MarkingShape::Ellipsoid,
                    color: "#F7F1E4".to_string(),
                    pos: [0.0, -0.62, 0.55],
                    radii: [0.95, 1.05, 0.86],
                    axis: None,
                    min: None,
                    max: None,
                    softness: Some(0.10),
                    mirror_x: false,
                },
                RigMarkingSpec {
                    target: MarkingTarget::Body,
                    shape: MarkingShape::Band,
                    color: "#F3BA4C".to_string(),
                    pos: [0.0, 0.0, 0.0],
                    radii: [0.0, 0.0, 0.0],
                    axis: Some(MarkingAxis::Z),
                    min: Some(0.90),
                    max: Some(1.06),
                    softness: Some(0.09),
                    mirror_x: false,
                },
                RigMarkingSpec {
                    target: MarkingTarget::Head,
                    shape: MarkingShape::Ellipsoid,
                    color: "#F6BC4E".to_string(),
                    pos: [0.68, -0.35, 0.48],
                    radii: [0.30, 0.38, 0.48],
                    axis: None,
                    min: None,
                    max: None,
                    softness: Some(0.12),
                    mirror_x: true,
                },
            ],
            ..RigSpec::default()
        }
    }

    fn phase2_panda_spec() -> RigSpec {
        RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            walk_stance: Some(WalkStance::Scurry),
            pattern: Some(CoatPattern::Solid),
            ear_shape: Some(EarShape::None),
            skull_radii: Some([27.0, 22.0, 22.5]),
            head_scale: Some(0.94),
            body_chub: Some(1.22),
            cheek_puff: Some(1.0),
            torso_pear: Some(0.7),
            leg_scale: Some(0.55),
            face: Some(RigFaceSpec {
                eye_az: Some(0.50),
                eye_el: Some(0.12),
                eye_style: None,
                eye_aspect: None,
                nose_style: Some(NoseStyle::Button),
                nose_scale: Some(1.1),
                mouth_el: Some(-0.30),
                whiskers: Some(false),
            }),
            parts: vec![
                RigPartSpec {
                    bone: RigBone::Head,
                    mode: PartBlendMode::Fused,
                    shape: PartShape::Ellipsoid,
                    pos: [17.5, 17.0, -1.0],
                    radii: [7.2, 7.6, 5.4],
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
                    bone: RigBone::Chest,
                    mode: PartBlendMode::Solid,
                    shape: PartShape::Ellipsoid,
                    pos: [0.0, 1.0, 0.0],
                    radii: [18.5, 4.8, 21.0],
                    end: None,
                    end_scale: None,
                    segments: None,
                    melt: None,
                    color: Some("#C83B35".to_string()),
                    rim: Some("#751C1C".to_string()),
                    motion: None,
                    mirror_x: false,
                },
                RigPartSpec {
                    bone: RigBone::Chest,
                    mode: PartBlendMode::Solid,
                    shape: PartShape::CapsuleChain,
                    pos: [11.0, -2.0, 16.0],
                    radii: [3.4, 3.3, 2.9],
                    end: Some([13.0, -14.5, 16.5]),
                    end_scale: Some(0.85),
                    segments: Some(4),
                    melt: None,
                    color: Some("#D24740".to_string()),
                    rim: Some("#751C1C".to_string()),
                    motion: None,
                    mirror_x: false,
                },
            ],
            markings: vec![
                RigMarkingSpec {
                    target: MarkingTarget::Head,
                    shape: MarkingShape::Ellipsoid,
                    color: "#24211F".to_string(),
                    pos: [0.66, 0.80, 0.0],
                    radii: [0.34, 0.40, 0.30],
                    axis: None,
                    min: None,
                    max: None,
                    softness: Some(0.12),
                    mirror_x: true,
                },
                RigMarkingSpec {
                    target: MarkingTarget::Head,
                    shape: MarkingShape::Ellipsoid,
                    color: "#24211F".to_string(),
                    pos: [0.49, 0.12, 0.82],
                    radii: [0.34, 0.32, 0.34],
                    axis: Some(MarkingAxis::Y),
                    min: Some(0.10),
                    max: Some(0.90),
                    softness: Some(0.09),
                    mirror_x: true,
                },
                RigMarkingSpec {
                    target: MarkingTarget::Body,
                    shape: MarkingShape::Band,
                    color: "#24211F".to_string(),
                    pos: [0.0, 0.0, 0.0],
                    radii: [0.0, 0.0, 0.0],
                    axis: Some(MarkingAxis::Z),
                    min: Some(0.32),
                    max: Some(0.64),
                    softness: Some(0.08),
                    mirror_x: false,
                },
                RigMarkingSpec {
                    target: MarkingTarget::Legs,
                    shape: MarkingShape::Band,
                    color: "#24211F".to_string(),
                    pos: [0.0, 0.0, 0.0],
                    radii: [0.0, 0.0, 0.0],
                    axis: Some(MarkingAxis::Y),
                    min: Some(0.66),
                    max: Some(1.20),
                    softness: Some(0.09),
                    mirror_x: false,
                },
            ],
            ..RigSpec::default()
        }
    }

    #[test]
    fn phase2_showcase_dual_lod_budgets_match_assembled_counts() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};

        let cases = [
            (
                "penguin",
                phase2_penguin_spec(),
                RigBudget {
                    normal_ellipsoids: 34,
                    hi_detail_ellipsoids: 52,
                    normal_spans: 7,
                    hi_detail_spans: 7,
                },
                0,
                2,
            ),
            (
                "panda",
                phase2_panda_spec(),
                RigBudget {
                    normal_ellipsoids: 56,
                    hi_detail_ellipsoids: 94,
                    normal_spans: 12,
                    hi_detail_spans: 12,
                },
                2,
                2,
            ),
        ];
        let mut renderer = Rig3dRenderer::new();
        for (name, spec, expected, fused_count, solid_count) in cases {
            let style = ProceduralStyle::from_rig_spec(&spec);
            let extras = style.extras.as_deref().expect("phase 2 extras");
            assert_eq!(extras.fused_parts.len(), fused_count, "{name}");
            assert_eq!(extras.solid_parts.len(), solid_count, "{name}");
            assert_eq!(style.profile.ear_shape, EarShape::None, "{name}");

            let budget = estimate_rig_budget(&style);
            assert_eq!(budget, expected, "{name}");
            assert_eq!(validate_rig_budget(budget), Ok(()), "{name}");
            assert_eq!(CompiledRig::compile(style.clone()).budget, budget, "{name}");

            for (clip, phase) in [(ClipId::Idle, 0.0), (ClipId::Walk, 0.25)] {
                let pose = eval_clip_for_archetype(
                    style.profile.archetype,
                    style.profile.walk_stance,
                    clip,
                    phase,
                    0.0,
                );
                let skel = solve_skeleton_for_profile(&pose, style.profile);
                renderer.assemble_ellipsoids(
                    &skel,
                    &pose,
                    style.extras.as_deref(),
                    false,
                    0.0,
                    0.0,
                );
                assert_eq!(renderer.count, budget.normal_ellipsoids, "{name} {clip:?}");
                assert_eq!(renderer.spans.len(), budget.normal_spans, "{name} {clip:?}");
                renderer.assemble_ellipsoids(&skel, &pose, style.extras.as_deref(), true, 0.0, 0.0);
                assert_eq!(
                    renderer.count, budget.hi_detail_ellipsoids,
                    "{name} {clip:?}"
                );
                assert_eq!(
                    renderer.spans.len(),
                    budget.hi_detail_spans,
                    "{name} {clip:?}"
                );
            }
        }
    }

    #[test]
    fn cache_hash_tracks_every_phase2_face_part_and_marking_field() {
        let base_spec = phase2_panda_spec();
        let base = ProceduralStyle::from_rig_spec(&base_spec);
        let base_hash = base.cache_hash();
        assert_eq!(base_hash, base.cache_hash());
        assert!(base.extras.is_some());

        type Mutation = (&'static str, Box<dyn Fn(&mut RigSpec)>);
        let mutations: Vec<Mutation> = vec![
            (
                "rig.hide_front_limbs",
                Box::new(|spec| spec.hide_front_limbs = Some(true)),
            ),
            (
                "ear_shape",
                Box::new(|spec| spec.ear_shape = Some(EarShape::Round)),
            ),
            ("face", Box::new(|spec| spec.face = None)),
            (
                "face.eye_az",
                Box::new(|spec| spec.face.as_mut().unwrap().eye_az = None),
            ),
            (
                "face.eye_el",
                Box::new(|spec| spec.face.as_mut().unwrap().eye_el = Some(0.18)),
            ),
            (
                "face.eye_style",
                Box::new(|spec| spec.face.as_mut().unwrap().eye_style = Some(EyeStyle::Cartoon)),
            ),
            (
                "face.eye_aspect",
                Box::new(|spec| spec.face.as_mut().unwrap().eye_aspect = Some(1.45)),
            ),
            (
                "rig.torso_shape",
                Box::new(|spec| spec.torso_shape = Some(TorsoShape::Egg)),
            ),
            (
                "face.nose_style",
                Box::new(|spec| spec.face.as_mut().unwrap().nose_style = Some(NoseStyle::Beak)),
            ),
            (
                "face.nose_scale",
                Box::new(|spec| spec.face.as_mut().unwrap().nose_scale = None),
            ),
            (
                "face.mouth_el",
                Box::new(|spec| spec.face.as_mut().unwrap().mouth_el = Some(-0.18)),
            ),
            (
                "face.whiskers",
                Box::new(|spec| spec.face.as_mut().unwrap().whiskers = Some(true)),
            ),
            (
                "part.bone",
                Box::new(|spec| spec.parts[0].bone = RigBone::Chest),
            ),
            (
                "part.mode",
                Box::new(|spec| spec.parts[0].mode = PartBlendMode::Solid),
            ),
            (
                "part.shape",
                Box::new(|spec| spec.parts[0].shape = PartShape::CapsuleChain),
            ),
            ("part.pos", Box::new(|spec| spec.parts[0].pos[0] += 1.0)),
            ("part.radii", Box::new(|spec| spec.parts[0].radii[1] += 0.5)),
            (
                "part.end",
                Box::new(|spec| spec.parts[0].end = Some([1.0, 2.0, 3.0])),
            ),
            (
                "part.end_scale",
                Box::new(|spec| spec.parts[1].end_scale = Some(0.9)),
            ),
            (
                "part.segments",
                Box::new(|spec| spec.parts[1].segments = Some(4)),
            ),
            ("part.melt", Box::new(|spec| spec.parts[0].melt = None)),
            (
                "part.color",
                Box::new(|spec| spec.parts[1].color = Some("#D94A3A".to_string())),
            ),
            ("part.rim", Box::new(|spec| spec.parts[1].rim = None)),
            (
                "part.mirror_x",
                Box::new(|spec| spec.parts[0].mirror_x = false),
            ),
            (
                "marking.target",
                Box::new(|spec| spec.markings[1].target = MarkingTarget::Tail),
            ),
            (
                "marking.shape",
                Box::new(|spec| spec.markings[0].shape = MarkingShape::Band),
            ),
            (
                "marking.color",
                Box::new(|spec| spec.markings[0].color = "#332F2D".to_string()),
            ),
            (
                "marking.pos",
                Box::new(|spec| spec.markings[0].pos[1] += 0.1),
            ),
            (
                "marking.radii",
                Box::new(|spec| spec.markings[0].radii[2] += 0.1),
            ),
            (
                "marking.axis",
                Box::new(|spec| spec.markings[3].axis = None),
            ),
            ("marking.min", Box::new(|spec| spec.markings[3].min = None)),
            (
                "marking.max",
                Box::new(|spec| spec.markings[3].max = Some(0.95)),
            ),
            (
                "marking.softness",
                Box::new(|spec| spec.markings[3].softness = Some(0.16)),
            ),
            (
                "marking.mirror_x",
                Box::new(|spec| spec.markings[0].mirror_x = false),
            ),
        ];

        let mut hashes = HashSet::from([base_hash]);
        for (field, mutate) in mutations {
            let mut spec = base_spec.clone();
            mutate(&mut spec);
            let hash = ProceduralStyle::from_rig_spec(&spec).cache_hash();
            assert_ne!(hash, base_hash, "{field} did not change cache_hash");
            assert!(
                hashes.insert(hash),
                "{field} collided with another cache_hash"
            );
        }
    }

    #[test]
    fn solid_capsule_chain_builds_smooth_hull_and_continuous_depth() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};
        use petxcursor_core::{RigArchetype, WalkStance};

        let style = ProceduralStyle::from_rig_spec(&RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            parts: vec![RigPartSpec {
                bone: RigBone::Chest,
                mode: PartBlendMode::Solid,
                shape: PartShape::CapsuleChain,
                pos: [0.0, 12.0, 10.0],
                radii: [3.0, 3.0, 3.0],
                end: Some([0.0, -12.0, 10.0]),
                end_scale: Some(0.8),
                segments: Some(4),
                melt: None,
                color: Some("#D24740".to_string()),
                rim: Some("#751C1C".to_string()),
                motion: None,
                mirror_x: false,
            }],
            ..RigSpec::default()
        });
        let pose = eval_clip_for_archetype(
            RigArchetype::Critter,
            WalkStance::Scurry,
            ClipId::Idle,
            0.0,
            0.0,
        );
        let skel = solve_skeleton_for_profile(&pose, style.profile);
        let mut renderer = Rig3dRenderer::new();
        renderer.assemble_ellipsoids(&skel, &pose, style.extras.as_deref(), true, 0.0, 0.0);
        renderer.compute_support(1);
        renderer.build_sdf(2.0, 1, &skel, &pose);

        let sp = renderer
            .spans
            .iter()
            .find(|sp| sp.part == PART_SOLID_BASE)
            .copied()
            .expect("solid chain span");
        assert_eq!(sp.b - sp.a + 1, 4);
        let params = SdfGridParams {
            gx0: renderer.gx0,
            gy0: renderer.gy0,
            inv_gstep: 1.0 / renderer.gstep,
            gw: renderer.gw,
            max_gx: (renderer.gw - 2) as f64,
            max_gy: (renderer.gh - 2) as f64,
        };
        let dx = renderer.px[sp.b] - renderer.px[sp.a];
        let dy = renderer.py[sp.b] - renderer.py[sp.a];
        let len = dx.hypot(dy);
        let perp = (-dy / len, dx / len);
        let r0 = renderer.cyy[sp.a].sqrt();
        let r1 = renderer.cyy[sp.b].sqrt();
        let mut min_side = f64::INFINITY;
        let mut max_side = f64::NEG_INFINITY;
        for step in 0..=12 {
            let t = step as f64 / 12.0;
            let cx = mix_f64(renderer.px[sp.a], renderer.px[sp.b], t);
            let cy = mix_f64(renderer.py[sp.a], renderer.py[sp.b], t);
            let r = mix_f64(r0, r1, t);
            let ux = cx + perp.0 * (r + 0.5);
            let uy = cy + perp.1 * (r + 0.5);
            let sdf = Rig3dRenderer::sample_sdf_bilinear(
                &renderer.part_sdf[PART_SOLID_BASE as usize],
                ux,
                uy,
                params,
            );
            let solid = Rig3dRenderer::sample_sdf_bilinear(&renderer.solid_sdf, ux, uy, params);
            min_side = min_side.min(sdf);
            max_side = max_side.max(sdf);
            assert!(
                (sdf - solid).abs() < 0.05,
                "solid_sdf should match the smooth chain SDF"
            );
        }
        assert!(
            min_side > -0.25 && max_side < 1.25,
            "capsule silhouette should not scallop between segment centers: {min_side}..{max_side}"
        );

        let mut max_depth_error: f64 = 0.0;
        for t in [0.1, 0.3, 0.5, 0.7, 0.9] {
            let cx = mix_f64(renderer.px[sp.a], renderer.px[sp.b], t);
            let cy = mix_f64(renderer.py[sp.a], renderer.py[sp.b], t);
            let fast = renderer
                .solid_capsule_depth_at(
                    sp.a,
                    sp.b,
                    style.extras.as_deref().unwrap().solid_parts[0]
                        .part
                        .end_scale,
                    cx + 0.75,
                    cy + 0.75,
                )
                .expect("capsule depth");
            let mut brute = f64::NEG_INFINITY;
            for i in sp.a..sp.b {
                for step in 0..=200 {
                    let f = step as f64 / 200.0;
                    let u0 = (i - sp.a) as f64 / (sp.b - sp.a) as f64;
                    let u1 = (i + 1 - sp.a) as f64 / (sp.b - sp.a) as f64;
                    let s0 = 1.0 + (0.8 - 1.0) * u0;
                    let s1 = 1.0 + (0.8 - 1.0) * u1;
                    let px = mix_f64(renderer.px[i], renderer.px[i + 1], f);
                    let py = mix_f64(renderer.py[i], renderer.py[i + 1], f);
                    let scale_ratio = mix_f64(s0, s1, f) / s0;
                    let scale_sq = scale_ratio * scale_ratio;
                    let ex = cx + 0.75 - px;
                    let ey = cy + 0.75 - py;
                    let q = (ex * ex * renderer.inv_xx[i]
                        + 2.0 * ex * ey * renderer.inv_xy[i]
                        + ey * ey * renderer.inv_yy[i])
                        / scale_sq;
                    if q >= 1.0 {
                        continue;
                    }
                    let d = mix_f64(renderer.pdepth[i], renderer.pdepth[i + 1], f)
                        + renderer.grad_x[i] * ex
                        + renderer.grad_y[i] * ey
                        + ((1.0 - q) * renderer.depth_var[i] * scale_sq).sqrt();
                    brute = brute.max(d);
                }
            }
            if brute.is_finite() {
                max_depth_error = max_depth_error.max((fast - brute).abs());
            }
        }
        assert!(
            max_depth_error < 0.2,
            "substep chain depth drifted from continuous capsule depth by {max_depth_error}"
        );
    }

    #[test]
    fn switching_to_hide_front_limbs_leaves_no_stale_pixels_or_sdf() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};
        use petxcursor_core::{RigArchetype, WalkStance};

        let pose = eval_clip_for_archetype(
            RigArchetype::Critter,
            WalkStance::Scurry,
            ClipId::Idle,
            0.0,
            0.0,
        );
        let options = Rig3dOptions {
            x: 220.0,
            y: 320.0,
            scale: 2.0,
            dpi_scale: 1.0,
            outline: true,
            rim: true,
            shadow: false,
            fx: false,
            ..Rig3dOptions::default()
        };
        let visible_spec = RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            ..RigSpec::default()
        };
        let visible_style = ProceduralStyle::from_rig_spec(&visible_spec);
        let hidden_style = ProceduralStyle::from_rig_spec(&RigSpec {
            hide_front_limbs: Some(true),
            ..visible_spec
        });

        let mut renderer = Rig3dRenderer::new();
        let mut visible_pixmap = Pixmap::new(440, 420).expect("visible pixmap");
        renderer.draw_with_style(&mut visible_pixmap, &pose, &options, Some(visible_style));
        let mut switched_pixmap = Pixmap::new(440, 420).expect("switched pixmap");
        renderer.draw_with_style(
            &mut switched_pixmap,
            &pose,
            &options,
            Some(hidden_style.clone()),
        );

        let n_cells = renderer.gw * renderer.gh;
        for leg in [1usize, 2] {
            assert!(
                renderer.part_sdf[leg][..n_cells]
                    .iter()
                    .all(|&value| value == SDF_INF),
                "stale front-leg SDF remained in part {leg}"
            );
        }

        let mut fresh_renderer = Rig3dRenderer::new();
        let mut fresh_pixmap = Pixmap::new(440, 420).expect("fresh pixmap");
        fresh_renderer.draw_with_style(&mut fresh_pixmap, &pose, &options, Some(hidden_style));
        assert_ne!(
            visible_pixmap.data(),
            fresh_pixmap.data(),
            "hiding front limbs should change rendered pixels"
        );
        assert_eq!(
            switched_pixmap.data(),
            fresh_pixmap.data(),
            "stale front-limb pixels leaked after switching profiles"
        );
    }

    #[test]
    fn switching_cat_tail_to_none_leaves_no_stale_tail_pixels_or_sdf() {
        use petxcursor_core::clips::{eval_clip, ClipId};

        let mut pose = eval_clip(ClipId::Idle, 0.35, -0.35);
        pose.root.yaw = -0.35;
        pose.tail.lift = 1.0;
        pose.tail.side = 1.1;
        pose.tail.curl_up = 0.1;
        pose.tail.curl_side = -0.7;
        let options = Rig3dOptions {
            x: 220.0,
            y: 300.0,
            scale: 2.0,
            dpi_scale: 1.0,
            outline: true,
            rim: true,
            shadow: false,
            fx: false,
            ..Rig3dOptions::default()
        };
        let cat_style = ProceduralStyle::from_coat(ProceduralCoat::Black);
        let mut no_tail_style = cat_style.clone();
        no_tail_style.profile.tail_shape = TailShape::None;

        let mut renderer = Rig3dRenderer::new();
        let mut cat_pixmap = Pixmap::new(440, 400).expect("cat pixmap");
        renderer.draw_with_style(&mut cat_pixmap, &pose, &options, Some(cat_style));

        let mut switched_pixmap = Pixmap::new(440, 400).expect("switched pixmap");
        renderer.draw_with_style(
            &mut switched_pixmap,
            &pose,
            &options,
            Some(no_tail_style.clone()),
        );
        let n_cells = renderer.gw * renderer.gh;
        assert!(renderer.part_sdf[PART_TAIL as usize][..n_cells]
            .iter()
            .all(|&value| value == SDF_INF));

        let mut fresh_renderer = Rig3dRenderer::new();
        let mut fresh_pixmap = Pixmap::new(440, 400).expect("fresh pixmap");
        fresh_renderer.draw_with_style(&mut fresh_pixmap, &pose, &options, Some(no_tail_style));
        assert_ne!(
            cat_pixmap.data(),
            fresh_pixmap.data(),
            "the cat tail should change rendered pixels"
        );
        assert_eq!(
            switched_pixmap.data(),
            fresh_pixmap.data(),
            "stale tail pixels leaked after switching profiles"
        );
    }

    #[test]
    fn hamster_rig_spec_defaults_overrides_pack_and_summary_styles() {
        let mut spec = RigSpec {
            preset: RigPreset::Hamster,
            ..RigSpec::default()
        };
        let style = ProceduralStyle::from_rig_spec(&spec);
        assert_eq!(style.profile, RigProfile::from_preset(RigPreset::Hamster));
        assert_eq!(style.pattern, CoatPattern::Urajiro);
        assert_eq!(style.palette.fur, [0xD9, 0x92, 0x42, 0xFF]);
        assert_eq!(style.palette.rim, [0x9A, 0x5B, 0x22, 0xFF]);
        assert_eq!(style.palette.eye, [0xFA, 0xF5, 0xEB, 0xFF]);
        assert_eq!(style.palette.lid, [0x4A, 0x2A, 0x10, 0xFF]);
        assert_eq!(style.palette.pupil, Some([0x1B, 0x13, 0x0D, 0xFF]));
        assert_eq!(style.palette.eye_r, 5.5);
        assert_eq!(style.palette.eye_w, 1.9);
        assert_eq!(style.palette.nose, Some([0xE9, 0x96, 0x9D, 0xFF]));
        assert_eq!(style.palette.secondary, Some([0xFA, 0xF1, 0xE2, 0xFF]));
        assert_eq!(style.palette.inner_ear, Some([0xF0, 0xC4, 0xBE, 0xFF]));
        assert_eq!(style.cheek_blush, Some([0xF2, 0xA6, 0xA0, 0xFF]));

        spec.fur = Some("#112233".to_string());
        spec.eye_r = Some(6.25);
        spec.ear_shape = Some(EarShape::Long);
        spec.tail_shape = Some(TailShape::None);
        spec.cheek_blush = Some("#ABCDEF80".to_string());
        spec.voice = Some(RigVoice::Dog);
        spec.maro_dots = Some(true);
        let overridden = ProceduralStyle::from_rig_spec(&spec);
        assert_eq!(overridden.palette.fur, [0x11, 0x22, 0x33, 0xFF]);
        assert_eq!(overridden.palette.spin_lo, [0x0C, 0x19, 0x26]);
        assert_eq!(overridden.palette.eye_r, 6.25);
        assert_eq!(overridden.profile.ear_shape, EarShape::Long);
        assert_eq!(overridden.profile.tail_shape, TailShape::None);
        assert_eq!(overridden.profile.voice, RigVoice::Dog);
        assert_eq!(overridden.cheek_blush, Some([0xAB, 0xCD, 0xEF, 0x80]));
        assert!(overridden.maro_dots);
        assert_ne!(overridden.cache_hash(), style.cache_hash());

        let mut manifest = builtin_pack_light(BUILTIN_BLACK_CAT_ID)
            .expect("builtin manifest")
            .manifest;
        manifest.meta.id = "custom-golden-hamster".to_string();
        manifest.rig = Some(spec.clone());
        manifest.sheets.clear();
        manifest.animations.clear();
        let pack = LoadedPetPack {
            manifest: manifest.clone(),
            clips: BTreeMap::new(),
            icon: None,
            total_pixels: 0,
            source_path: None,
        };
        assert_eq!(ProceduralStyle::from_pack(&pack), Some(overridden.clone()));
        let summary = PackSummary {
            meta: manifest.meta,
            builtin: false,
            source_path: None,
            animation_count: 0,
            rig: manifest.rig,
        };
        assert_eq!(ProceduralStyle::from_summary(&summary), Some(overridden));
    }

    fn phase3_floater_spec(walk_stance: WalkStance) -> RigSpec {
        RigSpec {
            preset: RigPreset::Cat,
            archetype: Some(RigArchetype::Floater),
            walk_stance: Some(walk_stance),
            pattern: Some(CoatPattern::Solid),
            fur: Some("#F5F2FF".to_string()),
            rim: Some("#B9A5E8".to_string()),
            eye: Some("#191622".to_string()),
            lid: Some("#191622".to_string()),
            cheek_blush: Some("#F1A6C0".to_string()),
            ..RigSpec::default()
        }
    }

    #[test]
    fn floater_dual_lod_budget_matches_legless_assembly_with_custom_parts() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};

        let mut spec = phase3_floater_spec(WalkStance::Float);
        spec.parts = vec![
            RigPartSpec {
                bone: RigBone::Chest,
                mode: PartBlendMode::Fused,
                shape: PartShape::CapsuleChain,
                pos: [7.0, 12.0, 0.0],
                radii: [3.0, 3.0, 3.0],
                end: Some([10.0, 4.0, 2.0]),
                end_scale: Some(0.6),
                segments: Some(3),
                melt: Some(2.0),
                color: None,
                rim: None,
                motion: None,
                mirror_x: true,
            },
            RigPartSpec {
                bone: RigBone::Head,
                mode: PartBlendMode::Solid,
                shape: PartShape::CapsuleChain,
                pos: [0.0, 22.0, 0.0],
                radii: [2.5, 2.5, 2.5],
                end: Some([0.0, 30.0, 0.0]),
                end_scale: Some(0.7),
                segments: Some(4),
                melt: None,
                color: Some("#4AAE60".to_string()),
                rim: None,
                motion: Some(PartMotionSpec {
                    freq: Some(1.5),
                    phase_offset: Some(0.4),
                    sway: Some([0.0, 1.0, 0.0]),
                    flap: Some([0.0, 2.0, 0.0]),
                    speed_gain: Some(1.0),
                    anti_phase: false,
                }),
                mirror_x: true,
            },
        ];
        let style = ProceduralStyle::from_rig_spec(&spec);
        assert_eq!(style.profile.archetype, RigArchetype::Floater);
        assert_eq!(style.profile.ear_shape, EarShape::None);
        assert_eq!(style.profile.tail_shape, TailShape::None);
        let expected = RigBudget {
            normal_ellipsoids: 24,
            hi_detail_ellipsoids: 34,
            normal_spans: 6,
            hi_detail_spans: 6,
        };
        let budget = estimate_rig_budget(&style);
        assert_eq!(budget, expected);
        assert_eq!(
            estimate_rig_budget(&style.profile),
            RigBudget {
                normal_ellipsoids: 10,
                hi_detail_ellipsoids: 20,
                normal_spans: 2,
                hi_detail_spans: 2,
            }
        );
        assert_eq!(validate_rig_budget(budget), Ok(()));

        let pose = eval_clip_for_archetype(
            RigArchetype::Floater,
            WalkStance::Float,
            ClipId::Idle,
            0.0,
            0.0,
        );
        let skel = solve_skeleton_for_profile(&pose, style.profile);
        let mut renderer = Rig3dRenderer::new();
        renderer.assemble_ellipsoids(&skel, &pose, style.extras.as_deref(), false, 0.0, 0.0);
        assert_eq!(renderer.count, expected.normal_ellipsoids);
        assert_eq!(renderer.spans.len(), expected.normal_spans);
        assert!(
            renderer
                .spans
                .iter()
                .all(|sp| sp.part != 1 && sp.part != 2 && sp.part != 3 && sp.part != 4),
            "Floater must not assemble leg spans"
        );
        renderer.assemble_ellipsoids(&skel, &pose, style.extras.as_deref(), true, 0.0, 0.0);
        assert_eq!(renderer.count, expected.hi_detail_ellipsoids);
        assert_eq!(renderer.spans.len(), expected.hi_detail_spans);
    }

    #[test]
    #[allow(clippy::type_complexity)]
    fn part_motion_cache_hash_tracks_every_spec_field_and_stance() {
        let mut base_spec = phase3_floater_spec(WalkStance::Float);
        base_spec.parts = vec![RigPartSpec {
            bone: RigBone::Head,
            mode: PartBlendMode::Fused,
            shape: PartShape::Ellipsoid,
            pos: [0.0, 18.0, 0.0],
            radii: [3.0, 4.0, 3.0],
            end: None,
            end_scale: None,
            segments: None,
            melt: None,
            color: None,
            rim: None,
            motion: Some(PartMotionSpec {
                freq: Some(1.0),
                phase_offset: Some(0.0),
                sway: Some([0.0, 0.0, 0.0]),
                flap: Some([0.0, 0.0, 0.0]),
                speed_gain: Some(1.0),
                anti_phase: false,
            }),
            mirror_x: false,
        }];
        let base_hash = ProceduralStyle::from_rig_spec(&base_spec).cache_hash();
        let mut no_motion = base_spec.clone();
        no_motion.parts[0].motion = None;
        assert_ne!(
            ProceduralStyle::from_rig_spec(&no_motion).cache_hash(),
            base_hash,
            "presence of PartMotionSpec must affect cache_hash"
        );

        let mutations: Vec<(&str, Box<dyn Fn(&mut RigSpec)>)> = vec![
            (
                "motion.freq",
                Box::new(|spec| spec.parts[0].motion.as_mut().unwrap().freq = Some(2.5)),
            ),
            (
                "motion.phase_offset",
                Box::new(|spec| spec.parts[0].motion.as_mut().unwrap().phase_offset = Some(0.75)),
            ),
            (
                "motion.sway",
                Box::new(|spec| {
                    spec.parts[0].motion.as_mut().unwrap().sway = Some([1.0, 2.0, 3.0])
                }),
            ),
            (
                "motion.flap",
                Box::new(|spec| {
                    spec.parts[0].motion.as_mut().unwrap().flap = Some([2.0, 1.0, 4.0])
                }),
            ),
            (
                "motion.speed_gain",
                Box::new(|spec| spec.parts[0].motion.as_mut().unwrap().speed_gain = Some(2.0)),
            ),
            (
                "motion.anti_phase",
                Box::new(|spec| spec.parts[0].motion.as_mut().unwrap().anti_phase = true),
            ),
        ];
        let mut hashes = HashSet::from([base_hash]);
        for (field, mutate) in mutations {
            let mut spec = base_spec.clone();
            mutate(&mut spec);
            let hash = ProceduralStyle::from_rig_spec(&spec).cache_hash();
            assert_ne!(hash, base_hash, "{field} did not change cache_hash");
            assert!(
                hashes.insert(hash),
                "{field} collided with another cache_hash"
            );
        }

        let mut bounce_spec = base_spec.clone();
        bounce_spec.walk_stance = Some(WalkStance::Bounce);
        let bounce_hash = ProceduralStyle::from_rig_spec(&bounce_spec).cache_hash();
        assert_ne!(bounce_hash, base_hash);
        assert!(hashes.insert(bounce_hash));
    }

    #[test]
    fn secondary_part_motion_phase_speed_mirror_and_antiphase_are_deterministic() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};

        let make_style = |anti_phase: bool| {
            let mut spec = phase3_floater_spec(WalkStance::Float);
            spec.parts = vec![RigPartSpec {
                bone: RigBone::Head,
                mode: PartBlendMode::Fused,
                shape: PartShape::Ellipsoid,
                pos: [14.0, 18.0, 0.0],
                radii: [2.5, 2.5, 2.5],
                end: None,
                end_scale: None,
                segments: None,
                melt: None,
                color: None,
                rim: None,
                motion: Some(PartMotionSpec {
                    freq: Some(1.0),
                    phase_offset: Some(0.0),
                    sway: Some([2.0, 0.0, 0.0]),
                    flap: Some([4.0, 3.0, 0.0]),
                    speed_gain: Some(1.0),
                    anti_phase,
                }),
                mirror_x: true,
            }];
            ProceduralStyle::from_rig_spec(&spec)
        };
        let pose = eval_clip_for_archetype(
            RigArchetype::Floater,
            WalkStance::Float,
            ClipId::Idle,
            0.0,
            0.0,
        );

        let style = make_style(false);
        let extras = style.extras.as_deref().expect("compiled extras");
        let mirrored_motion = extras.fused_parts[1].motion.expect("mirrored motion");
        assert_eq!(extras.fused_parts[0].motion.expect("motion").sway[0], 2.0);
        assert_eq!(mirrored_motion.sway[0], -2.0);
        assert_eq!(mirrored_motion.flap[0], -4.0);
        assert!(mirrored_motion.mirrored);
        assert!(!mirrored_motion.anti_phase);

        let skel = solve_skeleton_for_profile(&pose, style.profile);
        let mut renderer = Rig3dRenderer::new();
        renderer.assemble_ellipsoids(&skel, &pose, Some(extras), false, 0.0, 0.0);
        let last = renderer.count - 1;
        let rest_x = renderer.px[last];
        let rest_y = renderer.py[last];

        renderer.assemble_ellipsoids(
            &skel,
            &pose,
            Some(extras),
            false,
            std::f64::consts::FRAC_PI_2,
            0.0,
        );
        let moved_x = renderer.px[last];
        let moved_y = renderer.py[last];
        assert!(
            (moved_x - rest_x).abs() > 0.5 && (moved_y - rest_y).abs() > 0.5,
            "anim_phase change must displace the animated custom part"
        );
        let first_moved = (moved_x, moved_y);
        renderer.assemble_ellipsoids(
            &skel,
            &pose,
            Some(extras),
            false,
            std::f64::consts::FRAC_PI_2,
            0.0,
        );
        assert_eq!((renderer.px[last], renderer.py[last]), first_moved);

        let speed_x = renderer.px[last - 1];
        renderer.assemble_ellipsoids(
            &skel,
            &pose,
            Some(extras),
            false,
            std::f64::consts::FRAC_PI_2,
            1.0,
        );
        assert!(
            (renderer.px[last - 1] - speed_x).abs() > 0.5,
            "speed_norm must scale secondary motion via speed_gain"
        );

        let antiphase_style = make_style(true);
        let anti_extras = antiphase_style.extras.as_deref().expect("antiphase extras");
        let anti_skel = solve_skeleton_for_profile(&pose, antiphase_style.profile);
        renderer.assemble_ellipsoids(
            &anti_skel,
            &pose,
            Some(anti_extras),
            false,
            std::f64::consts::FRAC_PI_2,
            0.0,
        );
        let a = renderer.count - 2;
        let b = renderer.count - 1;
        assert!(
            (renderer.py[a] - renderer.py[b]).abs() > 3.0,
            "anti_phase must alternate the mirrored pair's flap"
        );
    }

    #[test]
    fn switching_builtin_black_cat_to_floater_leaves_no_stale_leg_pixels_or_sdf() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};

        let pose = eval_clip_for_archetype(
            RigArchetype::Floater,
            WalkStance::Float,
            ClipId::Idle,
            0.0,
            0.0,
        );
        let options = Rig3dOptions {
            x: 220.0,
            y: 320.0,
            scale: 2.0,
            dpi_scale: 1.0,
            outline: true,
            rim: true,
            shadow: false,
            fx: false,
            anim_phase: 0.65,
            ..Rig3dOptions::default()
        };
        let cat_style = ProceduralStyle::from_coat(ProceduralCoat::Black);
        let floater_spec = RigSpec {
            parts: vec![RigPartSpec {
                bone: RigBone::Head,
                mode: PartBlendMode::Fused,
                shape: PartShape::Ellipsoid,
                pos: [0.0, -16.0, 0.0],
                radii: [5.0, 2.5, 4.0],
                end: None,
                end_scale: None,
                segments: None,
                melt: Some(2.0),
                color: None,
                rim: None,
                motion: None,
                mirror_x: false,
            }],
            ..phase3_floater_spec(WalkStance::Float)
        };
        let floater_style = ProceduralStyle::from_rig_spec(&floater_spec);

        let mut renderer = Rig3dRenderer::new();
        let mut cat_pixmap = Pixmap::new(440, 420).expect("cat pixmap");
        renderer.draw_with_style(&mut cat_pixmap, &pose, &options, Some(cat_style));
        let mut switched_pixmap = Pixmap::new(440, 420).expect("switched pixmap");
        renderer.draw_with_style(
            &mut switched_pixmap,
            &pose,
            &options,
            Some(floater_style.clone()),
        );

        let n_cells = renderer.gw * renderer.gh;
        for leg in [1usize, 2, 3, 4] {
            assert!(
                renderer.part_sdf[leg][..n_cells]
                    .iter()
                    .all(|&value| value == SDF_INF),
                "stale leg SDF remained in part {leg}"
            );
        }
        assert!(renderer.spans.iter().all(|sp| !(1..=4).contains(&sp.part)));

        let mut fresh_renderer = Rig3dRenderer::new();
        let mut fresh_pixmap = Pixmap::new(440, 420).expect("fresh pixmap");
        fresh_renderer.draw_with_style(&mut fresh_pixmap, &pose, &options, Some(floater_style));
        assert_ne!(
            cat_pixmap.data(),
            fresh_pixmap.data(),
            "switching to Floater should visibly remove cat legs/tail/ears"
        );
        assert_eq!(
            switched_pixmap.data(),
            fresh_pixmap.data(),
            "stale leg pixels leaked after switching from builtin-black-cat to Floater"
        );
    }

    #[test]
    fn floater_paw_impact_burst_draws_in_front_of_the_body_not_at_missing_legs() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};

        let style = ProceduralStyle::from_rig_spec(&phase3_floater_spec(WalkStance::Float));
        let pose = eval_clip_for_archetype(
            RigArchetype::Floater,
            WalkStance::Float,
            ClipId::PawLeft,
            0.42,
            0.0,
        );
        let opts = Rig3dOptions {
            x: 220.0,
            y: 360.0,
            scale: 2.0,
            dpi_scale: 1.0,
            outline: false,
            rim: false,
            shadow: false,
            fx: true,
            ..Rig3dOptions::default()
        };
        let no_fx = Rig3dOptions { fx: false, ..opts };
        let mut with_fx = Pixmap::new(440, 440).expect("fx pixmap");
        let mut without_fx = Pixmap::new(440, 440).expect("base pixmap");
        let mut renderer = Rig3dRenderer::new();
        renderer.draw_with_style(&mut with_fx, &pose, &opts, Some(style.clone()));
        renderer.draw_with_style(&mut without_fx, &pose, &no_fx, Some(style.clone()));

        let skel = solve_skeleton_for_profile(&pose, style.profile);
        let fwd = skel.xf.dir(Vec3::new(0.0, 0.0, 1.0));
        let mut expected_pt = skel.chest.add_scaled(fwd, 18.0);
        expected_pt.y = mix_f64(pose.root.y, skel.chest.y, 0.7);
        let expected_px = project_22(expected_pt);
        let expected_x = expected_px.x * f64::from(opts.scale) + f64::from(opts.x);
        let expected_y = expected_px.y * f64::from(opts.scale) + f64::from(opts.y);
        let leg_px = project_22(skel.legs[0].foot);
        let leg_x = leg_px.x * f64::from(opts.scale) + f64::from(opts.x);
        let leg_y = leg_px.y * f64::from(opts.scale) + f64::from(opts.y);

        let mut near_front = 0usize;
        let mut near_leg = 0usize;
        for (idx, (a, b)) in with_fx
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(without_fx.data().as_chunks::<4>().0.iter())
            .enumerate()
        {
            if a == b {
                continue;
            }
            let x = (idx % 440) as f64;
            let y = (idx / 440) as f64;
            if (x - expected_x).hypot(y - expected_y) < 60.0 {
                near_front += 1;
            }
            if (x - leg_x).hypot(y - leg_y) < 45.0 {
                near_leg += 1;
            }
        }
        assert!(
            near_front > 20 && near_front > near_leg,
            "Floater paw burst should land in front of the chest: front={near_front}, leg={near_leg}"
        );
    }
}
