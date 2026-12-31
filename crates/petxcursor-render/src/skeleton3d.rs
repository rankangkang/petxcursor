//! 3D skeleton solver (`fA` in `app.js`): 22° orthographic projection, root squash/pivot
//! transform, 2-bone analytical leg IK with smooth 1.7x stretch, 12-segment articulated
//! grounded tail, sculpted 3D ears, and exported `SkeletonDebug` for `Show bones`.

use std::f64::consts::PI;

use petxcursor_core::controller::{COS_ELEV, SIN_ELEV};
use petxcursor_core::pose::{clamp_f64, mix_f64, smoothstep_f64, CatPose, EarPose, LegPose};
use petxcursor_core::{RigArchetype, TorsoShape, WalkStance};
use petxcursor_pack::{EarShape, RigBone, RigPreset, RigSpec, RigVoice, TailShape};

pub const SKULL_RADII: [f64; 3] = [26.0, 20.0, 21.5];
pub const HEAD_SCALE: f64 = 0.8;
pub const HEAD_PULL: f64 = 0.85;
pub const THIGH_LEN: f64 = 11.5;
pub const SHIN_LEN: f64 = 11.0;
pub const UPPER_LEN: f64 = 10.5;
pub const FORE_LEN: f64 = 10.5;
pub const TAIL_SEGMENTS: usize = 12;
pub const TAIL_LEN: f64 = 52.0;
pub const TAIL_R0: f64 = 4.5;
pub const TAIL_R1: f64 = 1.7;
pub const EAR_TIP_X: f64 = 15.5;
pub const EAR_TIP_Y: f64 = 41.0;
pub const EAR_TIP_Z: f64 = -2.5;
pub const EAR_HEIGHT: f64 = 25.0;
// Keeps the Critter belly plump without its mid-blend swallowing the neck tuck.
pub(crate) const CRITTER_BODY_SCALE: f64 = 0.82;

/// Species anatomical rig profile for procedural 3D rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SpeciesRig {
    #[default]
    Cat,
    Shiba,
    Mameshiba,
}

impl SpeciesRig {
    #[inline]
    pub const fn is_dog(self) -> bool {
        !matches!(self, Self::Cat)
    }

    #[inline]
    pub const fn skull_radii(self) -> [f64; 3] {
        match self {
            Self::Cat => SKULL_RADII,
            // Rounder puppy dome: taller crown so the forehead arcs between the ears.
            Self::Shiba => [25.0, 23.4, 21.8],
            Self::Mameshiba => [25.4, 23.6, 22.0],
        }
    }

    #[inline]
    pub const fn head_scale(self) -> f64 {
        match self {
            Self::Cat => HEAD_SCALE,
            Self::Shiba => 0.82,
            Self::Mameshiba => 0.85,
        }
    }

    #[inline]
    pub const fn ear_height(self) -> f64 {
        match self {
            Self::Cat => EAR_HEIGHT,
            Self::Shiba => 11.6,
            Self::Mameshiba => 11.0,
        }
    }

    #[inline]
    pub const fn tail_segments(self) -> usize {
        TAIL_SEGMENTS
    }

    #[inline]
    pub const fn tail_r0(self) -> f64 {
        match self {
            Self::Cat => TAIL_R0,
            Self::Shiba => 4.8,
            Self::Mameshiba => 4.9,
        }
    }

    #[inline]
    pub const fn tail_r1(self) -> f64 {
        match self {
            Self::Cat => TAIL_R1,
            Self::Shiba => 2.5,
            Self::Mameshiba => 2.6,
        }
    }

    #[inline]
    pub const fn tail_len(self) -> f64 {
        match self {
            Self::Cat => TAIL_LEN,
            Self::Shiba => 46.0,
            Self::Mameshiba => 45.0,
        }
    }
}

/// Data-driven anatomical rig profile shared by skeleton solving and 3D rendering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigProfile {
    pub skull_radii: [f64; 3],
    pub head_scale: f64,
    pub body_chub: f64,
    pub leg_plump: f64,
    pub ear_shape: EarShape,
    pub ear_height: f64,
    pub tail_shape: TailShape,
    pub tail_len: f64,
    pub tail_r0: f64,
    pub tail_r1: f64,
    pub has_muzzle: bool,
    pub voice: RigVoice,
    pub archetype: RigArchetype,
    pub walk_stance: WalkStance,
    pub cheek_puff: f64,
    pub torso_pear: f64,
    pub torso_shape: TorsoShape,
    pub leg_scale: f64,
    pub hide_front_limbs: bool,
}

impl RigProfile {
    pub fn from_species(species: SpeciesRig) -> Self {
        let (body_chub, leg_plump, ear_shape, tail_shape, has_muzzle) = match species {
            SpeciesRig::Cat => (1.0, 0.0, EarShape::Pointed, TailShape::Cat, false),
            SpeciesRig::Shiba => (1.04, 0.7, EarShape::Shiba, TailShape::Shiba, true),
            SpeciesRig::Mameshiba => (1.07, 1.0, EarShape::Shiba, TailShape::Shiba, true),
        };
        Self {
            skull_radii: species.skull_radii(),
            head_scale: species.head_scale(),
            body_chub,
            leg_plump,
            ear_shape,
            ear_height: species.ear_height(),
            tail_shape,
            tail_len: species.tail_len(),
            tail_r0: species.tail_r0(),
            tail_r1: species.tail_r1(),
            has_muzzle,
            voice: if species.is_dog() {
                RigVoice::Dog
            } else {
                RigVoice::Cat
            },
            archetype: RigArchetype::Quadruped,
            walk_stance: WalkStance::Scurry,
            cheek_puff: 0.0,
            torso_pear: 0.0,
            torso_shape: TorsoShape::Default,
            leg_scale: 1.0,
            hide_front_limbs: false,
        }
    }

    pub fn from_preset(preset: RigPreset) -> Self {
        match preset {
            RigPreset::Cat => Self::from_species(SpeciesRig::Cat),
            RigPreset::Shiba => Self::from_species(SpeciesRig::Shiba),
            RigPreset::Mameshiba => Self::from_species(SpeciesRig::Mameshiba),
            RigPreset::Hamster => Self {
                skull_radii: [28.0, 21.5, 22.0],
                head_scale: 0.88,
                body_chub: 1.18,
                leg_plump: 1.1,
                ear_shape: EarShape::Round,
                ear_height: 10.5,
                tail_shape: TailShape::Pom,
                tail_len: 12.0,
                tail_r0: 5.5,
                tail_r1: 4.5,
                has_muzzle: false,
                voice: RigVoice::Squeak,
                archetype: RigArchetype::Quadruped,
                walk_stance: WalkStance::Scurry,
                cheek_puff: 0.0,
                torso_pear: 0.0,
                torso_shape: TorsoShape::Default,
                leg_scale: 1.0,
                hide_front_limbs: false,
            },
        }
    }

    pub fn from_rig_spec(spec: &RigSpec) -> Self {
        let mut profile = Self::from_preset(spec.preset);
        if spec.archetype == Some(RigArchetype::Critter) {
            profile.archetype = RigArchetype::Critter;
            profile.walk_stance = WalkStance::Scurry;
            profile.cheek_puff = 0.9;
            profile.torso_pear = 0.55;
            profile.leg_scale = 0.58;
            profile.skull_radii = [26.5, 21.5, 22.0];
            profile.ear_shape = EarShape::Round;
            profile.ear_height = 8.8;
            profile.tail_shape = TailShape::Pom;
            profile.tail_len = 9.5;
            profile.tail_r0 = 4.2;
            profile.tail_r1 = 4.6;
            profile.has_muzzle = false;
        }
        if spec.archetype == Some(RigArchetype::Floater) {
            profile.archetype = RigArchetype::Floater;
            profile.walk_stance = spec.walk_stance.unwrap_or(WalkStance::Float);
            profile.ear_shape = spec.ear_shape.unwrap_or(EarShape::None);
            profile.tail_shape = spec.tail_shape.unwrap_or(TailShape::None);
            profile.has_muzzle = spec.has_muzzle.unwrap_or(false);
            profile.torso_pear = f64::from(spec.torso_pear.unwrap_or(0.45));
            profile.cheek_puff = f64::from(spec.cheek_puff.unwrap_or(0.0));
            profile.skull_radii = spec
                .skull_radii
                .map(|radii| {
                    [
                        f64::from(radii[0]),
                        f64::from(radii[1]),
                        f64::from(radii[2]),
                    ]
                })
                .unwrap_or([24.0, 20.5, 21.5]);
            profile.head_scale = f64::from(spec.head_scale.unwrap_or(0.94));
        }
        if let Some(voice) = spec.voice {
            profile.voice = voice;
        }
        if let Some(radii) = spec.skull_radii {
            profile.skull_radii = [
                f64::from(radii[0]),
                f64::from(radii[1]),
                f64::from(radii[2]),
            ];
        }
        if let Some(value) = spec.head_scale {
            profile.head_scale = f64::from(value);
        }
        if let Some(value) = spec.body_chub {
            profile.body_chub = f64::from(value);
        }
        if let Some(value) = spec.leg_plump {
            profile.leg_plump = f64::from(value);
        }
        if let Some(value) = spec.ear_shape {
            profile.ear_shape = value;
        }
        if let Some(value) = spec.ear_height {
            profile.ear_height = f64::from(value);
        }
        if let Some(value) = spec.tail_shape {
            profile.tail_shape = value;
        }
        if let Some(value) = spec.tail_len {
            profile.tail_len = f64::from(value);
        }
        if let Some(value) = spec.tail_r0 {
            profile.tail_r0 = f64::from(value);
        }
        if let Some(value) = spec.tail_r1 {
            profile.tail_r1 = f64::from(value);
        }
        if let Some(value) = spec.has_muzzle {
            profile.has_muzzle = value;
        }
        if let Some(value) = spec.archetype {
            profile.archetype = value;
        }
        if let Some(value) = spec.walk_stance {
            profile.walk_stance = value;
        }
        if let Some(value) = spec.cheek_puff {
            profile.cheek_puff = f64::from(value);
        }
        if let Some(value) = spec.torso_pear {
            profile.torso_pear = f64::from(value);
        }
        if let Some(value) = spec.torso_shape {
            profile.torso_shape = value;
        }
        if let Some(value) = spec.leg_scale {
            profile.leg_scale = f64::from(value);
        }
        if let Some(value) = spec.hide_front_limbs {
            profile.hide_front_limbs = value;
        }
        profile
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    #[inline]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }

    #[inline]
    pub fn add_scaled(self, o: Self, s: f64) -> Self {
        Self::new(self.x + o.x * s, self.y + o.y * s, self.z + o.z * s)
    }

    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }

    #[inline]
    pub fn scale(self, s: f64) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }

    #[inline]
    pub fn dot(self, o: Self) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline]
    pub fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    #[inline]
    pub fn len(self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    #[inline]
    pub fn norm_or(self, fallback: Self) -> Self {
        let l = self.len();
        if l > 1e-6 {
            Self::new(self.x / l, self.y / l, self.z / l)
        } else {
            fallback
        }
    }

    #[inline]
    pub fn lerp(self, o: Self, t: f64) -> Self {
        Self::new(
            mix_f64(self.x, o.x, t),
            mix_f64(self.y, o.y, t),
            mix_f64(self.z, o.z, t),
        )
    }

    #[inline]
    pub fn quad_bezier(a: Self, b: Self, c: Self, t: f64) -> Self {
        let u = 1.0 - t;
        let w0 = u * u;
        let w1 = 2.0 * u * t;
        let w2 = t * t;
        Self::new(
            a.x * w0 + b.x * w1 + c.x * w2,
            a.y * w0 + b.y * w1 + c.y * w2,
            a.z * w0 + b.z * w1 + c.z * w2,
        )
    }

    /// Rodrigues rotation around unit `axis` by `angle` radians.
    #[inline]
    pub fn rotate_axis(self, axis: Self, angle: f64) -> Self {
        let c = angle.cos();
        let s = angle.sin();
        let d = self.dot(axis) * (1.0 - c);
        let cr = axis.cross(self);
        Self::new(
            self.x * c + cr.x * s + axis.x * d,
            self.y * c + cr.y * s + axis.y * d,
            self.z * c + cr.z * s + axis.z * d,
        )
    }
}

/// 22° orthographic screen projection + signed camera depth (`dq` in `app.js`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ProjectedPt {
    pub x: f64,
    pub y: f64,
    pub depth: f64,
}

/// Pitch the solved Shiba curl around its root so the 22° preview keeps the ring
/// under the crown. Segment lengths stay intact; only the carry angle changes.
fn tuck_shiba_tail_under_crown(
    tail: &mut [Vec3; TAIL_SEGMENTS + 1],
    profile: RigProfile,
    crown: Vec3,
) {
    let crown_proj = project_22(crown);
    if crown_proj.y >= -47.0 {
        return;
    }
    let margin = 0.85;
    let clearance = |pts: &[Vec3; TAIL_SEGMENTS + 1]| -> f64 {
        let mut worst = f64::INFINITY;
        for (i, pt) in pts.iter().enumerate().skip(2) {
            let r = tail_radius_for_profile(profile, i as f64);
            let surf = project_22(*pt).y - r * COS_ELEV;
            worst = worst.min(surf - crown_proj.y);
        }
        worst
    };
    if clearance(tail) >= margin {
        return;
    }

    let pitched = |angle: f64| -> [Vec3; TAIL_SEGMENTS + 1] {
        let mut out = *tail;
        let origin = out[0];
        let c = angle.cos();
        let s = angle.sin();
        for pt in out.iter_mut().skip(1) {
            let dy = pt.y - origin.y;
            let dz = pt.z - origin.z;
            pt.y = origin.y + dy * c - dz * s;
            pt.z = origin.z + dy * s + dz * c;
        }
        out
    };

    // Positive pitch drops the upright curl backward/down in the sagittal plane.
    let mut lo = 0.0;
    let mut hi = 0.72;
    if clearance(&pitched(hi)) < margin {
        *tail = pitched(hi);
        return;
    }
    for _ in 0..14 {
        let mid = 0.5 * (lo + hi);
        if clearance(&pitched(mid)) >= margin {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    *tail = pitched(hi);
}

#[inline]
pub fn project_22(p: Vec3) -> ProjectedPt {
    ProjectedPt {
        x: p.x,
        y: p.z * SIN_ELEV - p.y * COS_ELEV,
        depth: p.z * COS_ELEV + p.y * SIN_ELEV,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RootTransform {
    pub lift: f64,
    pub kx: f64,
    pub sq: f64,
    pub pivot_y: f64,
    pub tx: f64,
    pub ty: f64,
    pub tz: f64,
    cy: f64,
    sy: f64,
    cp: f64,
    sp: f64,
    cr: f64,
    sr: f64,
}

impl RootTransform {
    pub fn from_pose(pose: &CatPose) -> Self {
        let sq = clamp_f64(pose.root.squash, 0.4, 2.0);
        let kx = 1.0 / sq.sqrt();
        Self {
            lift: 0.0,
            kx,
            sq,
            pivot_y: pose.root.pivot_y,
            tx: pose.root.x,
            ty: pose.root.y,
            tz: pose.root.z,
            cy: pose.root.yaw.cos(),
            sy: pose.root.yaw.sin(),
            cp: pose.root.pitch.cos(),
            sp: pose.root.pitch.sin(),
            cr: pose.root.roll.cos(),
            sr: pose.root.roll.sin(),
        }
    }

    #[inline]
    fn rot(&self, x: f64, y: f64, z: f64) -> Vec3 {
        let rx = x * self.cr - y * self.sr;
        let ry = x * self.sr + y * self.cr;
        let py = ry * self.cp - z * self.sp;
        let pz = ry * self.sp + z * self.cp;
        Vec3::new(
            rx * self.cy + pz * self.sy,
            py,
            -rx * self.sy + pz * self.cy,
        )
    }

    #[inline]
    pub fn dir(&self, v: Vec3) -> Vec3 {
        self.rot(v.x, v.y, v.z)
    }

    #[inline]
    pub fn vec(&self, v: Vec3) -> Vec3 {
        self.rot(v.x * self.kx, v.y * self.sq, v.z * self.kx)
    }

    #[inline]
    pub fn pt(&self, p: Vec3) -> Vec3 {
        let r = self.rot(p.x * self.kx, p.y * self.sq - self.pivot_y, p.z * self.kx);
        Vec3::new(
            r.x + self.tx,
            r.y + self.pivot_y + self.ty + self.lift,
            r.z + self.tz,
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EarSlice {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub hw: f64,
    pub th: f64,
    pub a: f64,
    pub b: f64,
}

#[inline]
fn ear_taper(d: f64, scale: f64, power: f64) -> f64 {
    let u = (d / 34.0).min(1.0);
    scale * (1.0 - (1.0 - u).powf(power)).powf(0.86)
}

/// Evaluates sculpted 3D ear cross-section at distance `d` from tip (`LA` in `app.js`).
pub fn eval_ear_slice(side: f64, ear: &EarPose, d: f64) -> EarSlice {
    eval_ear_slice_for_species(SpeciesRig::Cat, side, ear, d)
}

/// Evaluates sculpted 3D ear cross-section tailored to Cat vs Shiba / Mameshiba ears.
pub fn eval_ear_slice_for_species(
    species: SpeciesRig,
    side: f64,
    ear: &EarPose,
    d: f64,
) -> EarSlice {
    eval_ear_slice_for_profile(RigProfile::from_species(species), side, ear, d)
}

/// Evaluates an ear cross-section using the profile's shape and height.
pub fn eval_ear_slice_for_profile(
    profile: RigProfile,
    side: f64,
    ear: &EarPose,
    d: f64,
) -> EarSlice {
    let (o, i, th, ax, ay, az, piv_x, piv_y, piv_z, k) = match profile.ear_shape {
        EarShape::Pointed => {
            let d = d / (profile.ear_height / EAR_HEIGHT).max(1e-4);
            let o = 1.0 + ear_taper(d, 10.4, 1.9);
            let i = 1.0 + ear_taper(d, 12.5, 1.6);
            let th = 1.0 + ear_taper(d, 9.5, 1.5);
            let k = smoothstep_f64(-34.0, -10.0, -d);
            (
                o,
                i,
                th,
                EAR_TIP_X + (o - i) * 0.5,
                EAR_TIP_Y - d,
                EAR_TIP_Z + 0.06 * d,
                15.0,
                13.0,
                -2.0,
                k,
            )
        }
        EarShape::Shiba => {
            // Iconic rounded-triangular Shiba ears: small, thick, softly rounded tips, set back on the
            // skull so the forehead dome shows in profile (distinct from tall sharp cat ears!).
            let h = profile.ear_height;
            let u = (d / (h + 4.5)).min(1.0);
            let o = 2.3 + ear_taper(d * 1.14, 8.8, 1.58);
            let i = 2.2 + ear_taper(d * 1.14, 10.2, 1.42);
            let th = 1.7 + ear_taper(d * 1.14, 6.6, 1.38);
            let k = smoothstep_f64(-24.0, -6.0, -d);
            let out_splay = (1.0 - u) * 2.1;
            (
                o,
                i,
                th,
                16.6 + out_splay + (o - i) * 0.38,
                30.4 - d,
                -1.3 - 0.025 * d,
                14.0,
                13.5,
                0.6,
                k,
            )
        }
        EarShape::Round if profile.archetype == RigArchetype::Critter => {
            let h = profile.ear_height.max(5.0);
            let u = (d / (h + 3.2)).clamp(0.0, 1.0);
            let cap = (u * (2.0 - u)).max(0.0).sqrt();
            let o = 2.0 + 9.2 * cap;
            let i = 2.0 + 10.6 * cap;
            let th = 1.8 + 7.0 * cap;
            let k = smoothstep_f64(-24.0, -6.0, -d);
            let out_splay = (1.0 - u) * 1.0;
            (
                o,
                i,
                th,
                18.0 + out_splay + (o - i) * 0.35,
                27.5 - d,
                -10.5 - 0.03 * d,
                16.0,
                13.5,
                -7.0,
                k,
            )
        }
        EarShape::Round => {
            let h = profile.ear_height.max(5.0);
            let u = (d / (h + 4.0)).clamp(0.0, 1.0);
            let cap = (u * (2.0 - u)).max(0.0).sqrt();
            let o = 2.0 + 9.2 * cap;
            let i = 2.0 + 10.6 * cap;
            let th = 1.8 + 3.8 * cap;
            let k = smoothstep_f64(-24.0, -6.0, -d);
            let out_splay = (1.0 - u) * 1.1;
            (
                o,
                i,
                th,
                18.0 + out_splay + (o - i) * 0.35,
                28.5 - d,
                -0.2 - 0.025 * d,
                16.0,
                13.5,
                0.6,
                k,
            )
        }
        EarShape::Long => {
            let h = profile.ear_height.max(5.0);
            let u = (d / h).clamp(0.0, 1.0);
            let cap = (u * (2.0 - u)).max(0.0).sqrt();
            let o = 1.4 + 6.8 * cap;
            let i = 1.4 + 8.0 * cap;
            let th = 1.5 + 3.0 * cap;
            let k = smoothstep_f64(-30.0, -8.0, -d);
            (
                o,
                i,
                th,
                13.5 + (o - i) * 0.5,
                14.0 + h - d,
                -1.2 + 0.02 * d,
                13.5,
                13.0,
                -1.5,
                k,
            )
        }
        EarShape::None => (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
    };

    let a = -ear.pitch * k;
    let b = -ear.splay * k;
    let mut wx = ax - piv_x;
    let mut wy = ay - piv_y;
    let mut wz = az - piv_z;

    let ca = a.cos();
    let sa = a.sin();
    let ny = wy * ca - wz * sa;
    let nz = wy * sa + wz * ca;
    wy = ny;
    wz = nz;

    let cb = b.cos();
    let sb = b.sin();
    let nx = wx * cb - wy * sb;
    let ny2 = wx * sb + wy * cb;
    wx = nx;
    wy = ny2;

    EarSlice {
        x: side * (piv_x + wx),
        y: piv_y + wy,
        z: piv_z + wz,
        hw: (o + i) * 0.5,
        th,
        a,
        b: side * b,
    }
}

/// Analytical 2-bone leg IK with smooth 1.7x stretch (`YV` in `app.js`).
fn solve_leg_ik(hip: Vec3, target: Vec3, mut l1: f64, mut l2: f64, pole: Vec3) -> (Vec3, Vec3) {
    let mut d = target.sub(hip);
    let mut dist = d.len();
    let max_reach = (l1 + l2) * 0.985;
    let mut paw = target;
    if dist > max_reach {
        let stretch = (dist / max_reach).min(1.7);
        l1 *= stretch;
        l2 *= stretch;
        if dist > max_reach * 1.7 {
            paw = hip.add_scaled(d, max_reach * 1.7 / dist);
            d = paw.sub(hip);
            dist = max_reach * 1.7;
        }
    }
    let dir = d.norm_or(Vec3::new(0.0, -1.0, 0.0));
    let s = dist.max((l1 - l2).abs() + 0.5);
    let mut bend = pole.add_scaled(dir, -pole.dot(dir));
    if bend.len() < 0.05 {
        bend = Vec3::new(0.0, 1.0, 0.0).add_scaled(dir, -dir.y);
    }
    bend = bend.norm_or(Vec3::new(0.0, 1.0, 0.0));
    let along = clamp_f64((l1 * l1 - l2 * l2 + s * s) / (2.0 * s), -l1, l1);
    let out = (l1 * l1 - along * along).max(0.0).sqrt();
    let knee = hip.add_scaled(dir, along).add_scaled(bend, out);
    (knee, paw)
}

#[derive(Debug, Clone, Copy)]
pub struct SolvedLeg {
    pub hip: Vec3,
    pub knee: Vec3,
    pub paw: Vec3,
    pub foot: Vec3,
    pub toe: Vec3,
    pub dir: Vec3,
    pub side: f64,
    pub front: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct SolvedEar {
    pub base: Vec3,
    pub tip: Vec3,
}

#[derive(Debug, Clone, Copy)]
pub struct HeadAxes {
    pub x: Vec3,
    pub y: Vec3,
    pub z: Vec3,
}

#[inline]
pub fn tail_radius(idx_f: f64) -> f64 {
    tail_radius_for_species(SpeciesRig::Cat, idx_f)
}

#[inline]
pub fn tail_radius_for_species(species: SpeciesRig, idx_f: f64) -> f64 {
    tail_radius_for_profile(RigProfile::from_species(species), idx_f)
}

/// Evaluates tail thickness along `0.0..=TAIL_SEGMENTS` for a rig profile.
pub fn tail_radius_for_profile(profile: RigProfile, idx_f: f64) -> f64 {
    let u = (idx_f / TAIL_SEGMENTS as f64).clamp(0.0, 1.0);
    match profile.tail_shape {
        TailShape::Cat => mix_f64(profile.tail_r0, profile.tail_r1, u.powf(0.9)),
        TailShape::Shiba => {
            // Thick at the base, tapering to a soft tip: an even taper keeps the curl's inner gap open.
            mix_f64(profile.tail_r0, profile.tail_r1, u.powf(1.3))
        }
        TailShape::Pom => {
            let base = mix_f64(
                profile.tail_r0,
                profile.tail_r1,
                smoothstep_f64(0.15, 1.0, u),
            );
            let bulge = if profile.archetype == RigArchetype::Critter {
                0.12
            } else {
                0.62
            };
            base + profile.tail_r1 * bulge * (PI * u).sin().powi(2)
        }
        TailShape::None => 0.0,
    }
}

/// Complete 3D solved pet skeleton (`fA(pose)`).
#[derive(Debug, Clone)]
pub struct SolvedSkeleton {
    pub species: SpeciesRig,
    pub profile: RigProfile,
    pub root: Vec3,
    pub pelvis: Vec3,
    pub spine: Vec3,
    pub chest: Vec3,
    pub neck: Vec3,
    pub head: Vec3,
    pub ear_l: SolvedEar,
    pub ear_r: SolvedEar,
    pub legs: [SolvedLeg; 4], // FL, FR, BL, BR
    pub tail: [Vec3; TAIL_SEGMENTS + 1],
    pub head_axes: HeadAxes,
    pub muzzle_base: Vec3,
    pub muzzle_tip: Vec3,
    pub muzzle_r0: f64,
    pub muzzle_r1: f64,

    // Auxiliary frame data (`eV._` in `app.js`)
    pub xf: RootTransform,
    pub mid: Vec3,
    pub neck_ctl: Vec3,
    pub back: Vec3,
    pub up: f64,
    pub spine_len: f64,
}

impl SolvedSkeleton {
    #[inline]
    pub fn head_pt(&self, lx: f64, ly: f64, lz: f64) -> Vec3 {
        let a = &self.head_axes;
        Vec3::new(
            self.head.x + a.x.x * lx + a.y.x * ly + a.z.x * lz,
            self.head.y + a.x.y * lx + a.y.y * ly + a.z.y * lz,
            self.head.z + a.x.z * lx + a.y.z * ly + a.z.z * lz,
        )
    }

    /// Returns the world-space origin and local right/up/forward axes for a rig bone.
    /// Head axes include `head_scale`; the other bones use orthonormal frames.
    pub fn bone_frame(&self, bone: RigBone) -> (Vec3, Vec3, Vec3, Vec3) {
        let root_x = self
            .xf
            .dir(Vec3::new(1.0, 0.0, 0.0))
            .norm_or(Vec3::new(1.0, 0.0, 0.0));
        let root_y = self
            .xf
            .dir(Vec3::new(0.0, 1.0, 0.0))
            .norm_or(Vec3::new(0.0, 1.0, 0.0));
        let root_z = self
            .xf
            .dir(Vec3::new(0.0, 0.0, 1.0))
            .norm_or(Vec3::new(0.0, 0.0, 1.0));
        let along = |origin: Vec3, dir: Vec3| -> (Vec3, Vec3, Vec3, Vec3) {
            let fwd = dir.norm_or(root_z);
            let mut x = root_x.add_scaled(fwd, -root_x.dot(fwd));
            if x.len() < 1e-4 {
                x = fwd.cross(root_y);
            }
            let x = x.norm_or(Vec3::new(1.0, 0.0, 0.0));
            let y = fwd.cross(x).norm_or(root_y);
            (origin, x, y, fwd)
        };
        match bone {
            RigBone::Head => (
                self.head,
                self.head_axes.x,
                self.head_axes.y,
                self.head_axes.z,
            ),
            RigBone::Chest => (self.chest, root_x, root_y, root_z),
            RigBone::Pelvis => (self.pelvis, root_x, root_y, root_z),
            RigBone::Tail => along(self.tail[0], self.tail[1].sub(self.tail[0])),
            RigBone::LegFl => {
                let leg = &self.legs[0];
                along(leg.hip, leg.paw.sub(leg.hip))
            }
            RigBone::LegFr => {
                let leg = &self.legs[1];
                along(leg.hip, leg.paw.sub(leg.hip))
            }
            RigBone::LegBl => {
                let leg = &self.legs[2];
                along(leg.hip, leg.paw.sub(leg.hip))
            }
            RigBone::LegBr => {
                let leg = &self.legs[3];
                along(leg.hip, leg.paw.sub(leg.hip))
            }
        }
    }

    /// Exports 2D projected bone chains for the `Show bones` debug overlay (`xV`).
    pub fn to_debug(&self) -> SkeletonDebug {
        let proj = |v: Vec3| -> [f32; 2] {
            let p = project_22(v);
            [p.x as f32, p.y as f32]
        };
        let leg_chain = |anchor: Vec3, leg: &SolvedLeg| -> [[f32; 2]; 5] {
            [
                proj(anchor),
                proj(leg.hip),
                proj(leg.knee),
                proj(leg.paw),
                proj(leg.toe),
            ]
        };
        let mut tail_pts = [[0.0f32; 2]; TAIL_SEGMENTS + 2];
        tail_pts[0] = proj(self.pelvis);
        for (i, t) in self.tail.iter().enumerate() {
            tail_pts[i + 1] = proj(*t);
        }
        SkeletonDebug {
            spine: [
                proj(self.pelvis),
                proj(self.spine),
                proj(self.chest),
                proj(self.neck),
                proj(self.head),
            ],
            ear_l: [proj(self.head), proj(self.ear_l.base), proj(self.ear_l.tip)],
            ear_r: [proj(self.head), proj(self.ear_r.base), proj(self.ear_r.tip)],
            leg_fl: leg_chain(self.chest, &self.legs[0]),
            leg_fr: leg_chain(self.chest, &self.legs[1]),
            leg_bl: leg_chain(self.pelvis, &self.legs[2]),
            leg_br: leg_chain(self.pelvis, &self.legs[3]),
            tail: tail_pts,
        }
    }
}

/// Exported 2D projected bone chains in rig-space units for `Show bones` debug rendering.
#[derive(Debug, Clone, Copy)]
pub struct SkeletonDebug {
    pub spine: [[f32; 2]; 5],
    pub ear_l: [[f32; 2]; 3],
    pub ear_r: [[f32; 2]; 3],
    pub leg_fl: [[f32; 2]; 5],
    pub leg_fr: [[f32; 2]; 5],
    pub leg_bl: [[f32; 2]; 5],
    pub leg_br: [[f32; 2]; 5],
    pub tail: [[f32; 2]; TAIL_SEGMENTS + 2],
}

/// Solves the complete 3D cat skeleton from a 70-channel `CatPose` (`fA` in `app.js`).
pub fn solve_skeleton(pose: &CatPose) -> SolvedSkeleton {
    solve_skeleton_for_species(pose, SpeciesRig::Cat)
}

/// Solves the complete 3D skeleton for a specific species rig (Cat, Shiba, or Mameshiba).
pub fn solve_skeleton_for_species(pose: &CatPose, species: SpeciesRig) -> SolvedSkeleton {
    solve_skeleton_for_profile(pose, RigProfile::from_species(species))
}

/// Solves the complete 3D skeleton for an arbitrary data-driven rig profile.
pub fn solve_skeleton_for_profile(pose: &CatPose, profile: RigProfile) -> SolvedSkeleton {
    let species_check = RigProfile {
        hide_front_limbs: false,
        ..profile
    };
    let species = if species_check == RigProfile::from_species(SpeciesRig::Mameshiba) {
        SpeciesRig::Mameshiba
    } else if species_check == RigProfile::from_species(SpeciesRig::Shiba) {
        SpeciesRig::Shiba
    } else {
        SpeciesRig::Cat
    };
    let mut xf = RootTransform::from_pose(pose);
    let skull_radii = profile.skull_radii;
    let head_scale = profile.head_scale;
    let ear_height = profile.ear_height;
    let is_critter = profile.archetype == RigArchetype::Critter;
    let leg_scale = profile.leg_scale.clamp(0.35, 1.4);
    let upper_len = UPPER_LEN * leg_scale;
    let fore_len = FORE_LEN * leg_scale;
    let thigh_len = THIGH_LEN * leg_scale;
    let shin_len = SHIN_LEN * leg_scale;
    let head_pull = if is_critter { 0.78 } else { HEAD_PULL };
    let pelvis_l = Vec3::new(pose.pelvis.x, pose.pelvis.y, pose.pelvis.z);
    let chest_l = Vec3::new(pose.chest.x, pose.chest.y, pose.chest.z);
    let spine_vec = chest_l.sub(pelvis_l);
    let spine_dir = spine_vec.norm_or(Vec3::new(0.0, 0.0, 1.0));
    let spine_len = spine_vec.len();
    let up = smoothstep_f64(0.05, 0.85, spine_dir.y);
    let fwd_flat = Vec3::new(spine_vec.x, 0.0, spine_vec.z.max(-6.0) + 9.0 + 6.0 * up)
        .norm_or(Vec3::new(0.0, 0.0, 1.0));
    let side_flat = Vec3::new(fwd_flat.z, 0.0, -fwd_flat.x);

    let hip_anchor = |base: Vec3, side: f64, width: f64, drop: f64, fwd: f64, roll: f64| -> Vec3 {
        let cr = roll.cos();
        let sr = roll.sin();
        let sx = side * width;
        let sy = -drop;
        let rx = sx * cr - sy * sr;
        let ry = sx * sr + sy * cr;
        Vec3::new(base.x, base.y + ry, base.z)
            .add_scaled(side_flat, rx)
            .add_scaled(fwd_flat, fwd)
    };

    let mut back_l = Vec3::new(-fwd_flat.x * up, 1.0 - up, -fwd_flat.z * up);
    back_l = back_l
        .add_scaled(spine_dir, -back_l.dot(spine_dir))
        .norm_or(Vec3::new(0.0, 1.0, 0.0));
    let arch = if is_critter
        && profile.walk_stance == WalkStance::Biped
        && profile.torso_shape == TorsoShape::Egg
    {
        0.0
    } else {
        clamp_f64(1.5 + (28.0 - spine_len) * 0.35, -2.0, 7.0) * if is_critter { 0.55 } else { 1.0 }
    };
    let mid_l = pelvis_l.lerp(chest_l, 0.5).add_scaled(back_l, arch);

    // Prevent pelvis/chest from dipping through ground during roll/fall
    let min_body_y = (xf.pt(pelvis_l).y - pose.root.y).min(xf.pt(chest_l).y - pose.root.y);
    xf.lift = (8.0 - min_body_y).max(0.0);

    // Head frame
    let h = &pose.head;
    let cy = h.yaw.cos();
    let sy = h.yaw.sin();
    let cp = h.pitch.cos();
    let sp = h.pitch.sin();
    let cr = h.roll.cos();
    let sr = h.roll.sin();
    let head_rot = |x: f64, y: f64, z: f64| -> Vec3 {
        let rx = x * cr - y * sr;
        let ry = x * sr + y * cr;
        let py = ry * cp - z * sp;
        let pz = ry * sp + z * cp;
        Vec3::new(rx * cy + pz * sy, py, -rx * sy + pz * cy)
    };

    let hx = xf.vec(head_rot(head_scale, 0.0, 0.0));
    let hy = xf.vec(head_rot(0.0, head_scale, 0.0));
    let hz = xf.vec(head_rot(0.0, 0.0, head_scale));
    let mut head_w = xf.pt(chest_l.lerp(Vec3::new(h.x, h.y, h.z), head_pull));
    let skull_floor = ((hx.y * skull_radii[0]).powi(2)
        + (hy.y * skull_radii[1]).powi(2)
        + (hz.y * skull_radii[2]).powi(2))
    .sqrt();
    head_w.y += (skull_floor - (head_w.y - pose.root.y)).max(0.0);

    let head_pt = |lx: f64, ly: f64, lz: f64| -> Vec3 {
        Vec3::new(
            head_w.x + hx.x * lx + hy.x * ly + hz.x * lz,
            head_w.y + hx.y * lx + hy.y * ly + hz.y * lz,
            head_w.z + hx.z * lx + hy.z * ly + hz.z * lz,
        )
    };

    // Legs (FL, FR, BL, BR)
    let solve_one_leg = |side: f64, front: bool, lp: &LegPose| -> SolvedLeg {
        let hip_l = if front {
            if is_critter {
                let tuck = smoothstep_f64(0.30, 0.75, up);
                hip_anchor(
                    chest_l,
                    side,
                    8.0,
                    4.6 - 1.6 * tuck,
                    1.0 + 6.5 * tuck,
                    pose.chest.roll,
                )
            } else {
                hip_anchor(
                    chest_l,
                    side,
                    8.6,
                    5.0 + 1.0 * up,
                    1.0 + 9.5 * up,
                    pose.chest.roll,
                )
            }
        } else if is_critter {
            hip_anchor(pelvis_l, side, 9.5, 3.5, 2.0 * up, pose.pelvis.roll)
        } else {
            hip_anchor(
                pelvis_l,
                side,
                9.2 + 2.0 * up,
                5.0 - 4.0 * up,
                2.5 * up,
                pose.pelvis.roll,
            )
        };
        let air_w = smoothstep_f64(4.0, 16.0, lp.y);
        let curl = clamp_f64(lp.curl, 0.0, 1.0);
        let base_dir = Vec3::new(0.1 * side, 0.0, 1.0)
            .add_scaled(fwd_flat, 0.6)
            .norm_or(Vec3::new(0.0, 0.0, 1.0));
        let mut paw_target = Vec3::new(lp.x, lp.y + 4.6, lp.z);
        if is_critter && front {
            // Keep upright chest-paws and raised stretch arms readable in front of the plump body;
            // fade the offset out as an active paw reaches forward so the paw-hit metric stays exact.
            let raised_arm = smoothstep_f64(25.0, 30.5, lp.y);
            let chest_tuck =
                smoothstep_f64(0.35, 0.75, up) * (1.0 - smoothstep_f64(20.0, 24.0, lp.z));
            paw_target.z += (5.5 + 6.0 * raised_arm) * chest_tuck;
        }
        let to_paw = paw_target.sub(hip_l).norm_or(Vec3::new(0.0, -1.0, 0.0));
        let cross_s = to_paw.cross(side_flat);
        let sign = if front { -1.0 } else { 1.0 };
        let lat_bias = to_paw.dot(side_flat).powi(2);
        let pole = cross_s
            .scale(sign)
            .add_scaled(
                if front {
                    Vec3::new(0.0, 1.0, 0.0)
                } else {
                    fwd_flat
                },
                0.7 * sign * lat_bias,
            )
            .add_scaled(side_flat, 0.28 * side);
        let (knee_l, paw_l) = if front {
            solve_leg_ik(hip_l, paw_target, upper_len, fore_len, pole)
        } else {
            solve_leg_ik(hip_l, paw_target, thigh_len, shin_len, pole)
        };
        let shin_dir = paw_l
            .sub(knee_l)
            .norm_or(Vec3::new(0.0, -1.0, 0.0))
            .add_scaled(fwd_flat, if front { 0.9 } else { 0.0 })
            .norm_or(Vec3::new(0.0, 0.0, 1.0));
        let mut foot_dir = base_dir.lerp(shin_dir, air_w * 0.85).norm_or(base_dir);
        foot_dir = foot_dir
            .lerp(Vec3::new(0.0, -1.0, -0.25), curl * 0.8)
            .norm_or(base_dir);
        let mut foot_l = paw_l.add_scaled(foot_dir, 1.8);
        foot_l.y -= 0.2;
        let toe_len = 6.5 * leg_scale.clamp(0.45, 1.2);
        SolvedLeg {
            hip: xf.pt(hip_l),
            knee: xf.pt(knee_l),
            paw: xf.pt(paw_l),
            foot: xf.pt(foot_l),
            toe: xf.pt(foot_l.add_scaled(foot_dir, toe_len)),
            dir: foot_dir,
            side,
            front,
        }
    };

    let legs = [
        solve_one_leg(1.0, true, &pose.leg_fl),
        solve_one_leg(-1.0, true, &pose.leg_fr),
        solve_one_leg(1.0, false, &pose.leg_bl),
        solve_one_leg(-1.0, false, &pose.leg_br),
    ];

    // 12-segment 3D articulated tail with real-time floor collision
    let tail_pose = &pose.tail;
    let is_shiba = profile.tail_shape == TailShape::Shiba;
    let is_pom = profile.tail_shape == TailShape::Pom;
    let seg_len = profile.tail_len / TAIL_SEGMENTS as f64;
    let root_y = pose.root.y;
    let ground_w = clamp_f64(tail_pose.ground, 0.0, 1.0);
    let sleep_relax = if is_shiba {
        // Only relax the curled tail when genuinely lying down / sleeping (`up` near 0),
        // NEVER while sitting upright (`Sit` has low pelvis.y=14 but high chest.y=33 -> `up` ~ 1.0)!
        (1.0 - smoothstep_f64(16.0, 23.0, pelvis_l.y - root_y))
            * (1.0 - smoothstep_f64(0.15, 0.45, up))
            * (1.0 - smoothstep_f64(0.2, 0.6, pose.root.roll.abs()))
    } else {
        0.0
    };

    let tail_lift = if is_shiba {
        // Spirited forward-swept Shiba curl when walking/standing so the tail sweeps
        // smoothly out of the rump curve with zero flat shelf; lifts slightly clear & to the side
        // when sitting so the curled ring rests neatly on the back in Rear, Side & 3/4 views!
        let awake_lift = mix_f64(1.36, 1.12, up) + (tail_pose.lift - 0.5) * 0.12;
        mix_f64(awake_lift, 0.02, sleep_relax)
    } else if is_pom {
        let gentle = mix_f64(1.15, 0.82, up);
        if profile.archetype == RigArchetype::Critter {
            let nub = mix_f64(0.22, 0.30, up);
            (nub + (tail_pose.lift - 0.55) * 0.10).clamp(0.08, 0.55)
        } else {
            (gentle + (tail_pose.lift - 0.65) * 0.10).clamp(0.45, 1.35)
        }
    } else {
        tail_pose.lift
    };
    let tail_side = if is_shiba {
        // Rise straight up dead-center from the spine (tiny wag only); the upper curling
        // section gradually sweeps rightward via negative `curl_side_total`.
        let wag = (tail_pose.phase * 1.0).sin() * tail_pose.wave * 0.35;
        mix_f64(wag, tail_pose.side, sleep_relax)
    } else if is_pom {
        tail_pose.side * 0.22 + (tail_pose.phase * 2.4).sin() * tail_pose.wave * 0.18
    } else {
        tail_pose.side
    };

    let mut t_tan = Vec3::new(
        -fwd_flat.x * tail_lift.cos(),
        tail_lift.sin(),
        -fwd_flat.z * tail_lift.cos(),
    );
    let mut t_up = Vec3::new(
        fwd_flat.x * tail_lift.sin(),
        tail_lift.cos(),
        fwd_flat.z * tail_lift.sin(),
    );
    t_tan = t_tan.rotate_axis(Vec3::new(0.0, 1.0, 0.0), -tail_side);
    t_up = t_up.rotate_axis(Vec3::new(0.0, 1.0, 0.0), -tail_side);

    let tail_base_l = if is_shiba {
        // In Sit (`up` -> 1), seat the tail higher & clear behind the wide pelvis sphere so the
        // curled ring reads cleanly instead of flattening into the butt!
        pelvis_l
            .add_scaled(spine_dir, mix_f64(-8.4, -3.6, up))
            .add_scaled(fwd_flat, mix_f64(-0.6, -13.4, up))
            .add_scaled(back_l, mix_f64(4.4, 5.2, up))
    } else if is_pom && profile.archetype == RigArchetype::Critter {
        let rump_r = mix_f64(15.0, 18.5, up)
            * clamp_f64((28.0 / spine_len.max(8.0)).powf(0.25), 0.93, 1.13)
            * profile.body_chub
            * (1.0 + 0.24 * profile.torso_pear)
            * CRITTER_BODY_SCALE;
        pelvis_l
            .add_scaled(spine_dir, -2.0)
            .add_scaled(fwd_flat, -rump_r * 0.92)
    } else {
        pelvis_l
            .add_scaled(spine_dir, -9.0 - 1.0 * up)
            .add_scaled(fwd_flat, -3.0 - 7.0 * up)
            .add_scaled(back_l, 3.0 * (1.0 - up))
    };
    t_tan = xf.dir(t_tan);
    t_up = xf.dir(t_up);

    let mut tail = [Vec3::default(); TAIL_SEGMENTS + 1];
    tail[0] = xf.pt(tail_base_l);
    if ground_w > 0.0 {
        let floor0 = root_y + tail_radius_for_profile(profile, 0.0);
        tail[0].y = tail[0].y.max(mix_f64(tail[0].y, floor0, ground_w));
    }

    let mut prev_wave = 0.0;
    let init_horiz = xf.dir(
        Vec3::new(-fwd_flat.x, 0.0, -fwd_flat.z).rotate_axis(Vec3::new(0.0, 1.0, 0.0), -tail_side),
    );
    let ih_len = init_horiz.x.hypot(init_horiz.z);
    let (mut hx_dir, mut hz_dir) = if ih_len > 0.05 {
        (init_horiz.x / ih_len, init_horiz.z / ih_len)
    } else {
        (0.0, 1.0)
    };

    let curl_up_total = if is_shiba {
        // Compact plush Shiba "makio" (巻尾) arching straight up and curling forward, then
        // gradually sweeping onto the dog's right flank so its rounded tip rests ON the back.
        mix_f64(3.12, 0.06, sleep_relax)
    } else if is_pom {
        (tail_pose.curl_up * 0.08).clamp(-0.18, 0.18)
    } else {
        tail_pose.curl_up
    };
    let curl_side_total = if is_shiba {
        // Negative = dog's anatomical right side (viewer's RIGHT when seen from behind!).
        mix_f64(-1.55 - 0.15 * up, tail_pose.curl_side * 0.85, sleep_relax)
    } else if is_pom {
        (tail_pose.curl_side * 0.14).clamp(-0.28, 0.28)
    } else {
        tail_pose.curl_side
    };
    let wave_amp = if is_shiba {
        tail_pose.wave * 0.35
    } else if is_pom {
        tail_pose.wave * 0.45
    } else {
        tail_pose.wave
    };

    for idx in 1..=TAIL_SEGMENTS {
        let side_ax = t_up.cross(t_tan);
        let u = idx as f64 / TAIL_SEGMENTS as f64;
        let wv = wave_amp * (tail_pose.phase - 3.6 * u).sin() * (0.15 + 0.85 * u);
        let d_side = if is_shiba {
            // Keep the base rising straight up along the midline; bend gradually rightward in the
            // upper curling section so it looks like a natural Shiba right-curl ("右巻").
            let sw = smoothstep_f64(0.18, 0.72, u);
            let snorm = 0.56;
            (curl_side_total / TAIL_SEGMENTS as f64) * (sw / snorm) * (1.0 - sleep_relax)
                + (curl_side_total / TAIL_SEGMENTS as f64) * sleep_relax
                + (wv - prev_wave)
        } else {
            curl_side_total / TAIL_SEGMENTS as f64 + (wv - prev_wave)
        };
        let d_up = if is_shiba {
            // Smooth progressive curl ramp: lifts gracefully out of the rump curve with zero kink,
            // then tightens into a crisp ring resting cleanly over the back.
            let w = smoothstep_f64(0.08, 0.50, u);
            let norm = 0.725; // integral approximation so total bend matches `curl_up_total`
            (curl_up_total / TAIL_SEGMENTS as f64) * (w / norm)
        } else {
            curl_up_total / TAIL_SEGMENTS as f64
        };
        prev_wave = wv;

        let bent = t_tan
            .add_scaled(side_ax, -clamp_f64(d_side, -1.2, 1.2).tan())
            .norm_or(t_tan);
        let c_up = d_up.cos();
        let s_up = d_up.sin();
        let next_tan = bent.scale(c_up).add_scaled(t_up, s_up);
        t_up = t_up
            .add_scaled(bent, -s_up / c_up.max(0.2))
            .norm_or(Vec3::new(0.0, 1.0, 0.0));
        t_tan = next_tan.norm_or(bent);
        t_up = t_up
            .add_scaled(t_tan, -t_up.dot(t_tan))
            .norm_or(Vec3::new(0.0, 1.0, 0.0));

        let prev_pt = tail[idx - 1];
        let mut cur_pt = prev_pt.add_scaled(t_tan, seg_len);
        let floor_y = root_y + tail_radius_for_profile(profile, idx as f64);
        if ground_w > 0.0 && cur_pt.y < floor_y && (!is_shiba || sleep_relax > 0.5) {
            let raw_pt = cur_pt;
            let raw_up = t_up;
            let pen = ((floor_y - cur_pt.y) / seg_len).min(1.0);
            let target_y = mix_f64(cur_pt.y, floor_y, ground_w);
            let dy = clamp_f64(target_y - prev_pt.y, -seg_len, seg_len);
            let horiz = (seg_len * seg_len - dy * dy).max(0.05).sqrt();
            let push = (0.45 - (t_tan.x * hx_dir + t_tan.z * hz_dir)).max(0.0);
            let mut zx = t_tan.x + hx_dir * push;
            let mut zz = t_tan.z + hz_dir * push;
            let zlen = zx.hypot(zz).max(1e-6);
            zx /= zlen;
            zz /= zlen;
            cur_pt = Vec3::new(prev_pt.x + zx * horiz, target_y, prev_pt.z + zz * horiz);
            t_tan = cur_pt.sub(prev_pt).norm_or(t_tan);
            t_up = t_up.add_scaled(Vec3::new(0.0, 1.0, 0.0), 3.0 * pen * ground_w);
            t_up = t_up
                .add_scaled(t_tan, -t_up.dot(t_tan))
                .norm_or(Vec3::new(0.0, 1.0, 0.0));
            if ground_w < 1.0 {
                cur_pt = raw_pt.lerp(cur_pt, ground_w);
                t_tan = cur_pt.sub(prev_pt).norm_or(t_tan);
                t_up = raw_up
                    .lerp(t_up, ground_w)
                    .add_scaled(t_tan, -raw_up.lerp(t_up, ground_w).dot(t_tan))
                    .norm_or(raw_up);
            }
        }
        let h_mag = t_tan.x.hypot(t_tan.z);
        let nx = hx_dir * (1.0 - h_mag) + t_tan.x;
        let nz = hz_dir * (1.0 - h_mag) + t_tan.z;
        let nlen = nx.hypot(nz).max(1.0);
        hx_dir = nx / nlen;
        hz_dir = nz / nlen;
        tail[idx] = cur_pt;
    }
    if is_shiba && sleep_relax < 0.40 {
        tuck_shiba_tail_under_crown(
            &mut tail,
            profile,
            head_pt(0.0, profile.skull_radii[1], 0.0),
        );
    }
    if profile.tail_shape == TailShape::None {
        tail.fill(xf.pt(pelvis_l));
    }

    let neck_ctl_l = chest_l.add_scaled(spine_dir, 6.0);
    let neck_ctl = xf.pt(neck_ctl_l);
    let neck = neck_ctl.lerp(head_w, 0.45);
    let ear_pair = |side: f64, ep: &EarPose| -> SolvedEar {
        if profile.ear_shape == EarShape::None {
            return SolvedEar {
                base: head_w,
                tip: head_w,
            };
        }
        let tip = eval_ear_slice_for_profile(profile, side, ep, 0.0);
        let base = eval_ear_slice_for_profile(profile, side, ep, ear_height);
        SolvedEar {
            base: head_pt(base.x, base.y, base.z),
            tip: head_pt(tip.x, tip.y, tip.z),
        }
    };

    let (muzzle_base, muzzle_tip, muzzle_r0, muzzle_r1) = if !profile.has_muzzle {
        (Vec3::default(), Vec3::default(), 0.0, 0.0)
    } else if species == SpeciesRig::Mameshiba {
        (
            head_pt(0.0, -4.4, 13.8),
            head_pt(0.0, -6.0, 23.6),
            10.4 * head_scale,
            6.9 * head_scale,
        )
    } else {
        (
            head_pt(0.0, -4.6, 14.2),
            head_pt(0.0, -6.2, 24.6),
            10.2 * head_scale,
            6.7 * head_scale,
        )
    };

    let pelvis_w = xf.pt(pelvis_l);
    let chest_w = xf.pt(chest_l);
    let spine_w = xf.pt(pelvis_l.lerp(chest_l, 0.5).lerp(mid_l, 0.5));

    SolvedSkeleton {
        species,
        profile,
        root: Vec3::new(pose.root.x, pose.root.y, pose.root.z),
        pelvis: pelvis_w,
        spine: spine_w,
        chest: chest_w,
        neck,
        head: head_w,
        ear_l: ear_pair(1.0, &pose.ear_l),
        ear_r: ear_pair(-1.0, &pose.ear_r),
        legs,
        tail,
        head_axes: HeadAxes {
            x: hx,
            y: hy,
            z: hz,
        },
        muzzle_base,
        muzzle_tip,
        muzzle_r0,
        muzzle_r1,
        xf,
        mid: xf.pt(mid_l),
        neck_ctl,
        back: xf.dir(back_l),
        up,
        spine_len,
    }
}

/// Convenience angle constant for modules importing `skeleton3d`.
pub const TWO_PI: f64 = PI * 2.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rig_profiles_preserve_species_constants_and_hamster_defaults() {
        for species in [SpeciesRig::Cat, SpeciesRig::Shiba, SpeciesRig::Mameshiba] {
            let profile = RigProfile::from_species(species);
            assert_eq!(profile.skull_radii, species.skull_radii());
            assert_eq!(profile.head_scale, species.head_scale());
            assert_eq!(profile.ear_height, species.ear_height());
            assert_eq!(profile.tail_len, species.tail_len());
            assert_eq!(profile.tail_r0, species.tail_r0());
            assert_eq!(profile.tail_r1, species.tail_r1());
            assert_eq!(profile.archetype, RigArchetype::Quadruped);
            assert_eq!(profile.walk_stance, WalkStance::Scurry);
            assert_eq!(profile.cheek_puff, 0.0);
            assert_eq!(profile.torso_pear, 0.0);
            assert_eq!(profile.leg_scale, 1.0);
            assert!(!profile.hide_front_limbs);
        }

        let hamster = RigProfile::from_preset(RigPreset::Hamster);
        assert_eq!(hamster.skull_radii, [28.0, 21.5, 22.0]);
        assert_eq!(hamster.head_scale, 0.88);
        assert_eq!(hamster.body_chub, 1.18);
        assert_eq!(hamster.leg_plump, 1.1);
        assert_eq!(hamster.ear_shape, EarShape::Round);
        assert_eq!(hamster.ear_height, 10.5);
        assert_eq!(hamster.tail_shape, TailShape::Pom);
        assert_eq!(hamster.tail_len, 12.0);
        assert_eq!(hamster.tail_r0, 5.5);
        assert_eq!(hamster.tail_r1, 4.5);
        assert!(!hamster.has_muzzle);
        assert_eq!(hamster.voice, RigVoice::Squeak);
        assert_eq!(hamster.archetype, RigArchetype::Quadruped);
        assert_eq!(hamster.walk_stance, WalkStance::Scurry);
        assert_eq!(hamster.cheek_puff, 0.0);
        assert_eq!(hamster.torso_pear, 0.0);
        assert_eq!(hamster.leg_scale, 1.0);
        assert!(!hamster.hide_front_limbs);
    }

    #[test]
    fn rig_spec_applies_every_profile_override() {
        let spec = RigSpec {
            preset: RigPreset::Hamster,
            voice: Some(RigVoice::Cat),
            skull_radii: Some([22.0, 18.0, 19.0]),
            head_scale: Some(1.1),
            body_chub: Some(1.3),
            leg_plump: Some(1.8),
            ear_shape: Some(EarShape::Long),
            ear_height: Some(30.0),
            tail_shape: Some(TailShape::None),
            tail_len: Some(8.0),
            tail_r0: Some(3.0),
            tail_r1: Some(2.0),
            has_muzzle: Some(true),
            archetype: Some(RigArchetype::Critter),
            walk_stance: Some(WalkStance::Biped),
            cheek_puff: Some(1.25),
            torso_pear: Some(0.75),
            leg_scale: Some(0.8),
            hide_front_limbs: Some(true),
            ..RigSpec::default()
        };
        let profile = RigProfile::from_rig_spec(&spec);
        assert_eq!(profile.voice, RigVoice::Cat);
        assert_eq!(profile.skull_radii, [22.0, 18.0, 19.0]);
        assert_eq!(profile.head_scale, f64::from(1.1_f32));
        assert_eq!(profile.body_chub, f64::from(1.3_f32));
        assert_eq!(profile.leg_plump, f64::from(1.8_f32));
        assert_eq!(profile.ear_shape, EarShape::Long);
        assert_eq!(profile.ear_height, 30.0);
        assert_eq!(profile.tail_shape, TailShape::None);
        assert_eq!(profile.tail_len, 8.0);
        assert_eq!(profile.tail_r0, 3.0);
        assert_eq!(profile.tail_r1, 2.0);
        assert!(profile.has_muzzle);
        assert_eq!(profile.archetype, RigArchetype::Critter);
        assert_eq!(profile.walk_stance, WalkStance::Biped);
        assert_eq!(profile.cheek_puff, f64::from(1.25_f32));
        assert_eq!(profile.torso_pear, f64::from(0.75_f32));
        assert_eq!(profile.leg_scale, f64::from(0.8_f32));
        assert!(profile.hide_front_limbs);
    }

    #[test]
    fn critter_spec_defaults_apply_only_to_v2_critters_and_respect_overrides() {
        use petxcursor_core::clips::{eval_clip_for_archetype, ClipId};
        use petxcursor_core::{RigArchetype, WalkStance};

        let critter_spec = RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            ..RigSpec::default()
        };
        let critter = RigProfile::from_rig_spec(&critter_spec);
        assert_eq!(critter.archetype, RigArchetype::Critter);
        assert_eq!(critter.walk_stance, WalkStance::Scurry);
        assert_eq!(critter.cheek_puff, 0.9);
        assert_eq!(critter.torso_pear, 0.55);
        assert_eq!(critter.leg_scale, 0.58);
        assert_eq!(critter.skull_radii, [26.5, 21.5, 22.0]);
        assert_eq!(critter.ear_shape, EarShape::Round);
        assert_eq!(critter.ear_height, 8.8);
        assert_eq!(critter.tail_shape, TailShape::Pom);
        assert_eq!(critter.tail_len, 9.5);
        assert_eq!(critter.tail_r0, 4.2);
        assert_eq!(critter.tail_r1, 4.6);
        assert!(!critter.has_muzzle);

        let legacy = RigProfile::from_rig_spec(&RigSpec {
            preset: RigPreset::Hamster,
            ..RigSpec::default()
        });
        assert_eq!(legacy, RigProfile::from_preset(RigPreset::Hamster));
        assert_eq!(legacy.archetype, RigArchetype::Quadruped);
        assert_eq!(legacy.leg_scale, 1.0);

        let overridden = RigProfile::from_rig_spec(&RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            walk_stance: Some(WalkStance::Biped),
            cheek_puff: Some(0.3),
            torso_pear: Some(0.4),
            leg_scale: Some(0.8),
            skull_radii: Some([22.0, 18.0, 19.0]),
            ear_shape: Some(EarShape::Long),
            ear_height: Some(14.0),
            tail_shape: Some(TailShape::Cat),
            tail_len: Some(20.0),
            tail_r0: Some(4.0),
            tail_r1: Some(3.0),
            has_muzzle: Some(true),
            ..RigSpec::default()
        });
        assert_eq!(overridden.walk_stance, WalkStance::Biped);
        assert_eq!(overridden.cheek_puff, f64::from(0.3_f32));
        assert_eq!(overridden.torso_pear, f64::from(0.4_f32));
        assert_eq!(overridden.leg_scale, f64::from(0.8_f32));
        assert_eq!(overridden.skull_radii, [22.0, 18.0, 19.0]);
        assert_eq!(overridden.ear_shape, EarShape::Long);
        assert_eq!(overridden.ear_height, 14.0);
        assert_eq!(overridden.tail_shape, TailShape::Cat);
        assert_eq!(overridden.tail_len, 20.0);
        assert_eq!(overridden.tail_r0, 4.0);
        assert_eq!(overridden.tail_r1, 3.0);
        assert!(overridden.has_muzzle);

        let idle = eval_clip_for_archetype(
            RigArchetype::Critter,
            WalkStance::Scurry,
            ClipId::Idle,
            0.0,
            0.0,
        );
        let mut far_pose = CatPose::rest();
        far_pose.leg_bl.z = -90.0;
        let short = solve_skeleton_for_profile(&far_pose, critter);
        let long =
            solve_skeleton_for_profile(&far_pose, RigProfile::from_preset(RigPreset::Hamster));
        let short_leg = short.legs[2].paw.sub(short.legs[2].hip).len();
        let long_leg = long.legs[2].paw.sub(long.legs[2].hip).len();
        assert!(
            (short_leg / long_leg - 0.58).abs() < 0.03,
            "critter hind leg segments should scale by leg_scale: short={short_leg} long={long_leg}"
        );
        let short_idle = solve_skeleton_for_profile(&idle, critter);
        let long_idle =
            solve_skeleton_for_profile(&idle, RigProfile::from_preset(RigPreset::Hamster));
        let short_toe = short_idle.legs[0].toe.sub(short_idle.legs[0].foot).len();
        let long_toe = long_idle.legs[0].toe.sub(long_idle.legs[0].foot).len();
        assert!(
            short_toe < long_toe * 0.8,
            "critter paw tip extension should be compact: short={short_toe} long={long_toe}"
        );
    }

    #[test]
    fn floater_spec_defaults_are_legless_and_respect_v2_overrides() {
        let floater_spec = RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Floater),
            ..RigSpec::default()
        };
        let floater = RigProfile::from_rig_spec(&floater_spec);
        assert_eq!(floater.archetype, RigArchetype::Floater);
        assert_eq!(floater.walk_stance, WalkStance::Float);
        assert_eq!(floater.ear_shape, EarShape::None);
        assert_eq!(floater.tail_shape, TailShape::None);
        assert!(!floater.has_muzzle);
        assert_eq!(floater.torso_pear, f64::from(0.45_f32));
        assert_eq!(floater.cheek_puff, 0.0);
        assert_eq!(floater.skull_radii, [24.0, 20.5, 21.5]);
        assert_eq!(floater.head_scale, f64::from(0.94_f32));

        let overridden = RigProfile::from_rig_spec(&RigSpec {
            archetype: Some(RigArchetype::Floater),
            walk_stance: Some(WalkStance::Bounce),
            ear_shape: Some(EarShape::Round),
            tail_shape: Some(TailShape::Pom),
            has_muzzle: Some(true),
            torso_pear: Some(0.8),
            cheek_puff: Some(0.4),
            skull_radii: Some([22.0, 19.0, 20.0]),
            head_scale: Some(1.05),
            ..RigSpec::default()
        });
        assert_eq!(overridden.walk_stance, WalkStance::Bounce);
        assert_eq!(overridden.ear_shape, EarShape::Round);
        assert_eq!(overridden.tail_shape, TailShape::Pom);
        assert!(overridden.has_muzzle);
        assert_eq!(overridden.torso_pear, f64::from(0.8_f32));
        assert_eq!(overridden.cheek_puff, f64::from(0.4_f32));
        assert_eq!(overridden.skull_radii, [22.0, 19.0, 20.0]);
        assert_eq!(overridden.head_scale, f64::from(1.05_f32));
    }

    #[test]
    fn round_long_and_pom_none_profiles_solve_distinct_shapes() {
        let pose = CatPose::default();
        let round = RigProfile::from_preset(RigPreset::Hamster);
        let round_tip = eval_ear_slice_for_profile(round, 1.0, &pose.ear_l, 0.0);
        let round_base = eval_ear_slice_for_profile(round, 1.0, &pose.ear_l, round.ear_height);
        assert!(round_base.hw > round_tip.hw * 2.5);

        let mut long = RigProfile::from_preset(RigPreset::Cat);
        long.ear_shape = EarShape::Long;
        long.ear_height = 32.0;
        let long_tip = eval_ear_slice_for_profile(long, 1.0, &pose.ear_l, 0.0);
        let long_base = eval_ear_slice_for_profile(long, 1.0, &pose.ear_l, long.ear_height);
        assert!(long_base.y < long_tip.y - 25.0);

        let pom_mid = tail_radius_for_profile(round, TAIL_SEGMENTS as f64 * 0.5);
        assert!(pom_mid > tail_radius_for_profile(round, 0.0));
        assert!(pom_mid > tail_radius_for_profile(round, TAIL_SEGMENTS as f64));

        let mut none = round;
        none.tail_shape = TailShape::None;
        assert_eq!(tail_radius_for_profile(none, 6.0), 0.0);
        let solved = solve_skeleton_for_profile(&pose, none);
        assert!(solved.tail.iter().all(|point| *point == solved.pelvis));
    }

    #[test]
    fn critter_round_ears_and_pom_tail_are_plumper_and_clear_of_the_rump() {
        let spec = RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            ..RigSpec::default()
        };
        let critter = RigProfile::from_rig_spec(&spec);
        let legacy = RigProfile::from_preset(RigPreset::Hamster);
        let pose = CatPose::default();

        let critter_ear = eval_ear_slice_for_profile(critter, 1.0, &pose.ear_l, critter.ear_height);
        let legacy_ear = eval_ear_slice_for_profile(legacy, 1.0, &pose.ear_l, legacy.ear_height);
        assert!(critter_ear.th > legacy_ear.th * 1.4);

        let mid = tail_radius_for_profile(critter, TAIL_SEGMENTS as f64 * 0.5);
        let legacy_mid = tail_radius_for_profile(legacy, TAIL_SEGMENTS as f64 * 0.5);
        assert!(mid < legacy_mid * 0.8);
        assert!(mid < critter.tail_r1 * 1.2);

        let solved = solve_skeleton_for_profile(&pose, critter);
        assert!(solved.tail[0].z < solved.pelvis.z - 15.0);
        assert!(solved.tail[TAIL_SEGMENTS].z < solved.pelvis.z - 25.0);
    }

    #[test]
    fn shiba_idle_tail_keeps_segment_lengths_and_stays_under_the_crown() {
        let profile = RigProfile::from_species(SpeciesRig::Shiba);
        let pose = CatPose::default();
        let solved = solve_skeleton_for_profile(&pose, profile);
        let rest = profile.tail_len / TAIL_SEGMENTS as f64;
        for i in 1..=TAIL_SEGMENTS {
            let delta = solved.tail[i].sub(solved.tail[i - 1]);
            assert!(
                (delta.len() - rest).abs() < 1e-6,
                "segment {i} length {} != {rest}",
                delta.len()
            );
        }
        let crown = project_22(solved.head_pt(0.0, profile.skull_radii[1], 0.0));
        let mut highest_surf = f64::INFINITY;
        for (i, pt) in solved.tail.iter().enumerate().skip(2) {
            let r = tail_radius_for_profile(profile, i as f64);
            highest_surf = highest_surf.min(project_22(*pt).y - r * COS_ELEV);
        }
        assert!(
            highest_surf - crown.y >= 0.8,
            "projected tail rim {highest_surf} clears crown {}",
            crown.y
        );
        let max_tail_y = solved
            .tail
            .iter()
            .map(|pt| pt.y)
            .fold(f64::NEG_INFINITY, f64::max);
        let crown_y = solved.head_pt(0.0, profile.skull_radii[1], 0.0).y;
        assert!(
            max_tail_y < crown_y,
            "3D tail {max_tail_y} vs crown {crown_y}"
        );
    }
}
