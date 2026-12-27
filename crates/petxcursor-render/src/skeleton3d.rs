//! 3D skeleton solver (`fA` in `app.js`): 22° orthographic projection, root squash/pivot
//! transform, 2-bone analytical leg IK with smooth 1.7x stretch, 12-segment articulated
//! grounded tail, sculpted 3D ears, and exported `SkeletonDebug` for `Show bones`.

use std::f64::consts::PI;

use petxcursor_core::controller::{COS_ELEV, SIN_ELEV};
use petxcursor_core::pose::{clamp_f64, mix_f64, smoothstep_f64, CatPose, EarPose, LegPose};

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

/// Species-specific Shiba anatomy constants (compact Mameshiba, short equilateral ears, plush donut tail).
pub const SHIBA_EAR_TIP_X: f64 = 16.8;
pub const SHIBA_EAR_TIP_Y: f64 = 30.8;
pub const SHIBA_EAR_TIP_Z: f64 = 3.4;
pub const SHIBA_EAR_HEIGHT: f64 = 15.2;
pub const SHIBA_TAIL_LEN: f64 = 45.0;
pub const SHIBA_HEAD_SCALE: f64 = HEAD_SCALE * 1.03;

/// Species anatomy profile controlling ear geometry, limb proportions, and tail curl.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SpeciesAnatomy {
    #[default]
    Cat,
    Shiba,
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

/// Ear height in head-local units for a given species.
#[inline]
pub const fn ear_height_for_species(species: SpeciesAnatomy) -> f64 {
    match species {
        SpeciesAnatomy::Cat => EAR_HEIGHT,
        SpeciesAnatomy::Shiba => SHIBA_EAR_HEIGHT,
    }
}

/// Evaluates sculpted 3D ear cross-section at distance `d` from tip (`LA` in `app.js`).
pub fn eval_ear_slice(side: f64, ear: &EarPose, d: f64) -> EarSlice {
    eval_ear_slice_for_species(side, ear, d, SpeciesAnatomy::Cat)
}

/// Evaluates sculpted 3D ear cross-section tailored for `Cat` or `Shiba` anatomy.
pub fn eval_ear_slice_for_species(
    side: f64,
    ear: &EarPose,
    d: f64,
    species: SpeciesAnatomy,
) -> EarSlice {
    let (o, i, th, k, ax, ay, az, piv_x, piv_y, piv_z, splay_bias) = match species {
        SpeciesAnatomy::Cat => {
            let o = 1.0 + ear_taper(d, 10.4, 1.9);
            let i = 1.0 + ear_taper(d, 12.5, 1.6);
            let th = 1.0 + ear_taper(d, 9.5, 1.5);
            let k = smoothstep_f64(-34.0, -10.0, -d);
            (
                o,
                i,
                th,
                k,
                EAR_TIP_X + (o - i) * 0.5,
                EAR_TIP_Y - d,
                EAR_TIP_Z + 0.06 * d,
                15.0,
                13.0,
                -2.0,
                0.0,
            )
        }
        SpeciesAnatomy::Shiba => {
            // Shorter (~62% of cat height), sturdy equilateral Shiba ears tilted gently forward,
            // slim enough in side profile to reveal the rounded cranium cleanly behind the ear.
            let o = 3.0 + ear_taper(d * 1.48, 10.6, 1.45);
            let i = 3.0 + ear_taper(d * 1.48, 11.8, 1.38);
            let th = 1.8 + ear_taper(d * 1.55, 5.2, 1.45);
            let k = smoothstep_f64(-24.0, -7.0, -d);
            (
                o,
                i,
                th,
                k,
                SHIBA_EAR_TIP_X + (o - i) * 0.40,
                SHIBA_EAR_TIP_Y - d,
                SHIBA_EAR_TIP_Z - 0.14 * d,
                16.2,
                13.0,
                -0.6,
                0.22,
            )
        }
    };

    let a = -ear.pitch * k;
    let b = -(ear.splay + splay_bias) * k;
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
    mix_f64(TAIL_R0, TAIL_R1, (idx_f / TAIL_SEGMENTS as f64).powf(0.9))
}

#[inline]
pub fn tail_radius_for_species(idx_f: f64, species: SpeciesAnatomy) -> f64 {
    match species {
        SpeciesAnatomy::Cat => tail_radius(idx_f),
        SpeciesAnatomy::Shiba => {
            // Fluffy plush Shiba donut tail: full swelling curve with softly rounded tip.
            let u = clamp_f64(idx_f / TAIL_SEGMENTS as f64, 0.0, 1.0);
            let puff = 2.25 * (u * PI).sin().powf(0.75);
            mix_f64(6.4, 4.7, u.powf(0.85)) + puff
        }
    }
}

/// Complete 3D solved skeleton (`fA(pose)`).
#[derive(Debug, Clone)]
pub struct SolvedSkeleton {
    pub species: SpeciesAnatomy,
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
    solve_skeleton_for_species(pose, SpeciesAnatomy::Cat)
}

/// Solves a complete 3D skeleton using either `Cat` or `Shiba` species anatomy.
pub fn solve_skeleton_for_species(pose: &CatPose, species: SpeciesAnatomy) -> SolvedSkeleton {
    let is_shiba = species == SpeciesAnatomy::Shiba;
    let head_scale = if is_shiba {
        SHIBA_HEAD_SCALE
    } else {
        HEAD_SCALE
    };
    let mut xf = RootTransform::from_pose(pose);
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
    let arch = if is_shiba {
        // Proud, straight Shiba back instead of a hunched feline spine arch.
        clamp_f64(0.35 + (28.0 - spine_len) * 0.09, -1.2, 2.0)
    } else {
        clamp_f64(1.5 + (28.0 - spine_len) * 0.35, -2.0, 7.0)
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
    let mut head_w = xf.pt(chest_l.lerp(Vec3::new(h.x, h.y, h.z), HEAD_PULL));
    if is_shiba {
        // Proud, alert Mameshiba head carriage when sitting upright.
        head_w.y += 2.2 * up;
    }
    let skull_floor = ((hx.y * SKULL_RADII[0]).powi(2)
        + (hy.y * SKULL_RADII[1]).powi(2)
        + (hz.y * SKULL_RADII[2]).powi(2))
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
    let leg_mul = if is_shiba { 0.90 } else { 1.0 };
    let hip_w_extra = if is_shiba { 0.35 } else { 0.0 };
    let toe_len = if is_shiba { 5.0 } else { 6.5 };
    let solve_one_leg = |side: f64, front: bool, lp: &LegPose| -> SolvedLeg {
        let hip_l = if front {
            hip_anchor(
                chest_l,
                side,
                8.6 + hip_w_extra,
                5.0 + 1.0 * up,
                1.0 + 9.5 * up,
                pose.chest.roll,
            )
        } else {
            hip_anchor(
                pelvis_l,
                side,
                9.2 + hip_w_extra + 2.0 * up,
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
        let paw_target = Vec3::new(lp.x, lp.y + 4.6, lp.z);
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
            solve_leg_ik(
                hip_l,
                paw_target,
                UPPER_LEN * leg_mul,
                FORE_LEN * leg_mul,
                pole,
            )
        } else {
            solve_leg_ik(
                hip_l,
                paw_target,
                THIGH_LEN * leg_mul,
                SHIN_LEN * leg_mul,
                pole,
            )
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
    // For Shiba anatomy, shape a plush curled ring tail arching over the back with lively wag.
    let tail_pose = &pose.tail;
    let total_tail_len = if is_shiba { SHIBA_TAIL_LEN } else { TAIL_LEN };
    let seg_len = total_tail_len / TAIL_SEGMENTS as f64;
    let sleep_relax = if is_shiba {
        clamp_f64(pose.fx.zzz, 0.0, 1.0)
    } else {
        0.0
    };
    let happy_energy = if is_shiba {
        (pose.fx.purr.max(pose.fx.hearts) + pose.fx.meow * 0.85 + pose.eyes.happy * 0.5)
            .clamp(0.0, 1.0)
    } else {
        0.0
    };
    let wag_amp = if is_shiba {
        (tail_pose.wave.abs() * 0.95 + 0.14 + 0.34 * happy_energy) * (1.0 - 0.85 * sleep_relax)
    } else {
        tail_pose.wave
    };
    let wag_phase = if is_shiba {
        tail_pose.phase * (1.35 + 0.9 * happy_energy)
    } else {
        tail_pose.phase
    };
    let tail_lift = if is_shiba {
        // High, proud Shiba tail base rising boldly upward from rump, relaxing slightly when asleep.
        mix_f64(1.68, 0.95, sleep_relax) + clamp_f64(tail_pose.lift - 0.8, -0.35, 0.4) * 0.35
    } else {
        tail_pose.lift
    };
    let tail_side = if is_shiba {
        // Slight charming off-center Shiba curl tilt plus lively whole-tail wag!
        let wag_base = wag_amp * wag_phase.sin() * 0.55;
        0.26 * (1.0 - 0.5 * sleep_relax) + clamp_f64(tail_pose.side, -0.7, 0.7) * 0.25 + wag_base
    } else {
        tail_pose.side
    };
    let tail_curl_up = if is_shiba {
        // Tight fluffy cinnamon-roll curl arching cleanly over the back (~4.65 rad).
        mix_f64(4.65, 2.85, sleep_relax) + happy_energy * 0.25
    } else {
        tail_pose.curl_up
    };
    let tail_curl_side = if is_shiba {
        // Slight sideways tuck so the donut silhouette reads clearly from front, 3/4, and back!
        0.65 + clamp_f64(tail_pose.curl_side, -0.6, 0.6) * 0.22
    } else {
        tail_pose.curl_side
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
        pelvis_l
            .add_scaled(spine_dir, -8.4 - 0.8 * up)
            .add_scaled(fwd_flat, -2.8 - 6.0 * up)
            .add_scaled(back_l, 8.0 * (1.0 - up) + 3.8 * up)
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
    let root_y = pose.root.y;
    let ground_w = if is_shiba {
        clamp_f64(tail_pose.ground * 0.35, 0.0, 1.0)
    } else {
        clamp_f64(tail_pose.ground, 0.0, 1.0)
    };
    if ground_w > 0.0 {
        let floor0 = root_y + tail_radius_for_species(0.0, species);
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

    for idx in 1..=TAIL_SEGMENTS {
        let side_ax = t_up.cross(t_tan);
        let u = idx as f64 / TAIL_SEGMENTS as f64;
        let wv = if is_shiba {
            wag_amp * (wag_phase - 1.5 * u).sin() * (0.25 + 0.55 * u)
        } else {
            wag_amp * (wag_phase - 3.6 * u).sin() * (0.15 + 0.85 * u)
        };
        let d_side = tail_curl_side / TAIL_SEGMENTS as f64 + (wv - prev_wave);
        let d_up = if is_shiba {
            // Tighten curl progressively toward the tip like a real Shiba cinnamon-roll tail.
            (tail_curl_up / TAIL_SEGMENTS as f64) * (0.65 + 0.72 * u)
        } else {
            tail_curl_up / TAIL_SEGMENTS as f64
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
        let floor_y = root_y + tail_radius_for_species(idx as f64, species);
        if ground_w > 0.0 && cur_pt.y < floor_y {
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

    let neck_ctl_l = chest_l.add_scaled(spine_dir, 6.0);
    let neck_ctl = xf.pt(neck_ctl_l);
    let neck = neck_ctl.lerp(head_w, 0.45);
    let ear_h = ear_height_for_species(species);
    let ear_pair = |side: f64, ep: &EarPose| -> SolvedEar {
        let tip = eval_ear_slice_for_species(side, ep, 0.0, species);
        let base = eval_ear_slice_for_species(side, ep, ear_h, species);
        SolvedEar {
            base: head_pt(base.x, base.y, base.z),
            tip: head_pt(tip.x, tip.y, tip.z),
        }
    };

    let pelvis_w = xf.pt(pelvis_l);
    let chest_w = xf.pt(chest_l);
    let spine_w = xf.pt(pelvis_l.lerp(chest_l, 0.5).lerp(mid_l, 0.5));

    SolvedSkeleton {
        species,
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
