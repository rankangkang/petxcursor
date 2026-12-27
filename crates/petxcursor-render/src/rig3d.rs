//! Real-time 60 FPS procedural 3D cat vector renderer (`JA.CatRig` in `app.js`):
//! 3D ellipsoid covariance projection, floor contact flattening, analytical depth
//! occlusion (`depth_at`), 8-11 layer analytical ground shadow, 48-dir support-function
//! 2D SDF with smooth-min fusion & ear-tip-masked binomial blur, dual Marching Squares +
//! quadratic Bézier sticker border & fur silhouette, depth-tested tapered internal creases,
//! and 3D surface-projected tabby stripes / tuxedo bib / calico patches.

use std::f64::consts::FRAC_1_SQRT_2;

use petxcursor_core::controller::{COS_ELEV, SIN_ELEV};
use petxcursor_core::pose::{clamp_f64, mix_f64, smoothstep_f64, CatPose};
use tiny_skia::{Color, FillRule, Mask, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::rig3d_fx::{
    draw_face_decals, draw_fx_layer, draw_shiba_face_decals, draw_skeleton_debug, FxLayer,
};
use crate::skeleton3d::{
    ear_height_for_species, eval_ear_slice_for_species, project_22, solve_skeleton_for_species,
    tail_radius, tail_radius_for_species, SkeletonDebug, SolvedSkeleton, SpeciesAnatomy, Vec3,
    SKULL_RADII, TAIL_SEGMENTS, TWO_PI,
};

pub const PART_BODY: u8 = 0;
pub const PART_TAIL: u8 = 5;
pub const PART_SKULL: u8 = 6;
pub const PART_EAR_L: u8 = 7;
pub const PART_EAR_R: u8 = 8;

pub const OUTLINE_OFFSET: f64 = 3.1;
pub const STICKER_RGBA: [u8; 4] = [0xF6, 0xF6, 0xF3, 0xFF];
pub const INK_RGBA: [u8; 4] = [0x05, 0x05, 0x05, 0xFF];
pub const AMBER_RGBA: [u8; 4] = [0xEA, 0xB7, 0x3C, 0xFF];

const MAX_ELLIPSOIDS: usize = 160;
const SUPPORT_DIRS: usize = 48;
const SDF_PAD: f64 = 7.0;
const SDF_INF: f32 = 30.0;
const SHADOW_LX: f64 = 0.34;
const SHADOW_LZ: f64 = 0.13;
const SHADOW_H: f64 = 34.0;

#[inline]
pub fn rgba(c: [u8; 4]) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], c[3])
}

#[inline]
pub fn rgba_alpha(c: [u8; 4], alpha: f32) -> Color {
    let a = (alpha.clamp(0.0, 1.0) * (c[3] as f32 / 255.0) * 255.0).round() as u8;
    Color::from_rgba8(c[0], c[1], c[2], a)
}

/// Built-in procedural 3D pet coat styles (4 cats + black-and-tan Mameshiba 皮蛋).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProceduralCoat {
    Black,
    Orange,
    Tuxedo,
    Calico,
    Pidan,
}

#[derive(Debug, Clone, Copy)]
pub struct CoatPalette {
    pub fur: [u8; 4],
    pub rim: [u8; 4],
    pub eye: [u8; 4],
    pub lid: [u8; 4],
    pub pupil: Option<[u8; 4]>,
    pub spin_hi: [u8; 3],
    pub spin_lo: [u8; 3],
    pub stripe: Option<[u8; 4]>,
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
            "builtin-pidan" => Some(Self::Pidan),
            _ => None,
        }
    }

    /// Returns the species anatomy profile (`Cat` for built-in cats, `Shiba` for `Pidan`).
    #[inline]
    pub const fn species(self) -> SpeciesAnatomy {
        match self {
            Self::Pidan => SpeciesAnatomy::Shiba,
            Self::Black | Self::Orange | Self::Tuxedo | Self::Calico => SpeciesAnatomy::Cat,
        }
    }

    pub const fn palette(self) -> CoatPalette {
        match self {
            Self::Black => CoatPalette {
                fur: [0x05, 0x05, 0x05, 0xFF],
                rim: [0x41, 0x41, 0x41, 0xFF],
                eye: [0xEA, 0xB7, 0x3C, 0xFF],
                lid: [0xEA, 0xB7, 0x3C, 0xFF],
                pupil: None,
                spin_hi: [255, 255, 255],
                spin_lo: [62, 62, 62],
                stripe: None,
                mouth: [0xA3, 0x2A, 0x38, 0xFF],
            },
            Self::Orange => CoatPalette {
                fur: [0xEE, 0x8E, 0x35, 0xFF],
                rim: [0xB4, 0x52, 0x0F, 0xFF],
                eye: [0xFF, 0xF3, 0xD6, 0xFF],
                lid: [0x4A, 0x1F, 0x06, 0xFF],
                pupil: Some([0x1D, 0x0D, 0x04, 0xFF]),
                spin_hi: [255, 255, 255],
                spin_lo: [190, 92, 20],
                stripe: Some([0xC5, 0x5F, 0x14, 0xFF]),
                mouth: [0x6B, 0x14, 0x20, 0xFF],
            },
            Self::Tuxedo => CoatPalette {
                fur: [0x11, 0x13, 0x19, 0xFF],
                rim: [0x48, 0x4D, 0x5C, 0xFF],
                eye: [0x6F, 0xD6, 0x88, 0xFF],
                lid: [0x1B, 0x38, 0x24, 0xFF],
                pupil: Some([0x10, 0x26, 0x18, 0xFF]),
                spin_hi: [255, 255, 255],
                spin_lo: [74, 80, 94],
                stripe: None,
                mouth: [0xA3, 0x2A, 0x38, 0xFF],
            },
            Self::Calico => CoatPalette {
                fur: [0xF7, 0xF1, 0xE5, 0xFF],
                rim: [0xC3, 0xB1, 0x9B, 0xFF],
                eye: [0xD9, 0x93, 0x26, 0xFF],
                lid: [0x4A, 0x2E, 0x0E, 0xFF],
                pupil: Some([0x2A, 0x18, 0x06, 0xFF]),
                spin_hi: [255, 255, 255],
                spin_lo: [168, 134, 96],
                stripe: None,
                mouth: [0xB5, 0x45, 0x52, 0xFF],
            },
            Self::Pidan => CoatPalette {
                fur: [0x1E, 0x20, 0x25, 0xFF],
                rim: [0x4A, 0x4E, 0x58, 0xFF],
                eye: [0xFF, 0xFF, 0xFF, 0xFF],
                lid: [0x44, 0x44, 0x50, 0xFF],
                pupil: Some([0x14, 0x11, 0x14, 0xFF]),
                spin_hi: [255, 255, 255],
                spin_lo: [82, 82, 92],
                stripe: None,
                mouth: [0x26, 0x12, 0x17, 0xFF],
            },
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
    /// When `true`, Shiba bark speech bubble uses `"汪!"` instead of `"WOOF!"`.
    pub bubble_zh: bool,
    /// Optional logical canvas bounds `[min_x, min_y, max_x, max_y]` for clamping speech bubble.
    pub view_bounds: Option<[f32; 4]>,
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
            bubble_zh: false,
            view_bounds: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PartSpan {
    part: u8,
    a: usize,
    b: usize,
    rim: u8,
}

/// Lightweight damped spring state for secondary physics sway on 皮蛋's crimson knitted scarf.
#[derive(Debug, Clone, Copy, Default)]
struct ScarfPhysics {
    initialized: bool,
    last_x: f64,
    last_y: f64,
    last_yaw: f64,
    last_pitch: f64,
    last_roll: f64,
    sway_x: f64,
    sway_y: f64,
    vel_x: f64,
    vel_y: f64,
    flap: f64,
}

impl ScarfPhysics {
    fn step(&mut self, world_x: f64, world_y: f64, pose: &CatPose) {
        let yaw = pose.root.yaw;
        let pitch = pose.root.pitch;
        let roll = pose.root.roll;
        if !self.initialized || (world_x - self.last_x).hypot(world_y - self.last_y) > 90.0 {
            self.initialized = true;
            self.last_x = world_x;
            self.last_y = world_y;
            self.last_yaw = yaw;
            self.last_pitch = pitch;
            self.last_roll = roll;
            self.sway_x = 0.0;
            self.sway_y = 0.0;
            self.vel_x = 0.0;
            self.vel_y = 0.0;
            self.flap = 0.0;
            return;
        }

        let dx = world_x - self.last_x;
        let dy = world_y - self.last_y;
        let mut dyaw = yaw - self.last_yaw;
        while dyaw > std::f64::consts::PI {
            dyaw -= TWO_PI;
        }
        while dyaw < -std::f64::consts::PI {
            dyaw += TWO_PI;
        }
        let dpitch = pitch - self.last_pitch;
        let droll = roll - self.last_roll;

        self.last_x = world_x;
        self.last_y = world_y;
        self.last_yaw = yaw;
        self.last_pitch = pitch;
        self.last_roll = roll;

        // Impulse opposing linear velocity, hopping, turning, shaking, rolling, and dragging
        let impulse_x = (-dx * 1.45 - dyaw * 26.0 - droll * 18.0).clamp(-18.0, 18.0);
        let impulse_y = (-dy * 0.9 - dpitch.abs() * 10.0).clamp(-10.0, 12.0);
        self.vel_x += impulse_x;
        self.vel_y += impulse_y;

        // Spring-damper relaxation (tuned for ~60 FPS calls, also pleasant on Inspect scrubbing)
        let stiffness = 0.20;
        let damping = 0.78;
        self.vel_x = (self.vel_x - self.sway_x * stiffness) * damping;
        self.vel_y = (self.vel_y - self.sway_y * stiffness) * damping;
        self.sway_x = (self.sway_x + self.vel_x).clamp(-16.0, 16.0);
        self.sway_y = (self.sway_y + self.vel_y).clamp(-10.0, 12.0);
        let speed = dx.hypot(dy) + dyaw.abs() * 10.0 + droll.abs() * 8.0;
        self.flap = (self.flap * 0.86 + speed * 0.25).clamp(0.0, 1.0);
    }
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
    part_sdf: [Vec<f32>; 9],
    fused_sdf: Vec<f32>,
    saved_sdf: Vec<f32>,
    blur_tmp: Vec<f32>,
    ms_edges: Vec<i32>,

    // Reusable fur clip mask
    clip_mask: Option<Mask>,

    // Secondary physics spring for 皮蛋's red knitted scarf
    scarf_phys: ScarfPhysics,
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
            spans: Vec::with_capacity(16),
            chest_at: 0,
            gw: 0,
            gh: 0,
            gx0: 0.0,
            gy0: 0.0,
            gstep: 1.0,
            gcap: 0,
            part_sdf: std::array::from_fn(|_| Vec::new()),
            fused_sdf: Vec::new(),
            saved_sdf: Vec::new(),
            blur_tmp: Vec::new(),
            ms_edges: Vec::new(),
            clip_mask: None,
            scarf_phys: ScarfPhysics::default(),
        }
    }

    /// Analytical 3D depth query at projected point `(x, y)` excluding parts in `exclude_mask` (`hq`).
    #[inline]
    pub fn depth_at(&self, x: f64, y: f64, exclude_mask: u32) -> f64 {
        let mut best = -1e9_f64;
        for i in 0..self.count {
            if (exclude_mask >> self.part_id[i]) & 1 != 0 {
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

    /// Assembles all 3D ellipsoids for torso, neck, 4 legs + paws, 12-seg tail, skull, and ears (`fq`).
    fn assemble_ellipsoids(&mut self, skel: &SolvedSkeleton, pose: &CatPose, hi_detail: bool) {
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
        let is_shiba = skel.species == SpeciesAnatomy::Shiba;
        let body_mul = if is_shiba { 1.07 } else { 1.0 };
        let leg_mul = if is_shiba { 1.09 } else { 1.0 };
        let body_start = self.count;
        let vol_scale = clamp_f64((28.0 / skel.spine_len.max(8.0)).powf(0.25), 0.93, 1.13);
        let r_pelvis = mix_f64(14.8, 19.0, up) * vol_scale * body_mul;
        let r_mid = mix_f64(14.4, 19.0, up) * vol_scale * body_mul;
        let r_chest = mix_f64(14.6, 16.4, up) * vol_scale * body_mul;
        let r_neck = mix_f64(10.6, 12.6, up) * body_mul;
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
        });
        self.chest_at = body_start + spine_steps;

        // 4 Legs + anisotropic foot ellipsoids
        let leg_steps = if hi_detail { 8 } else { 4 };
        for (li, leg) in skel.legs.iter().enumerate() {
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
            let r0 = if leg.front {
                7.4
            } else {
                mix_f64(8.6, 12.0, up)
            } * leg_mul;
            let r1 = if leg.front {
                6.4
            } else {
                mix_f64(7.2, 9.5, up)
            } * leg_mul;
            let r2 = 5.1 * leg_mul;
            for j in 0..=leg_steps {
                let u = j as f64 / leg_steps as f64;
                let om = 1.0 - u;
                let r = om * om * r0 + 2.0 * u * om * r1 + u * u * r2;
                let c = Vec3::quad_bezier(anchor, ctl, leg.paw, u);
                push_sphere(self, part, c, r, Some(floor_y));
            }
            let fdir = xf.vec(leg.dir);
            let fa = 4.5_f64 * 4.5;
            let fb = 7.0_f64 * 7.0 - fa;
            let fside_l = Vec3::new(0.0, 1.0, 0.0)
                .cross(leg.dir)
                .norm_or(Vec3::new(1.0, 0.0, 0.0));
            let fside = xf.vec(fside_l);
            let fc = 5.2_f64 * 5.2 - fa;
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
            });
        }

        // Tail
        let tail_start = self.count;
        for i in 0..=TAIL_SEGMENTS {
            push_sphere(
                self,
                PART_TAIL,
                skel.tail[i],
                tail_radius_for_species(i as f64, skel.species),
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
                    tail_radius_for_species(i as f64 + 0.5, skel.species),
                    None,
                );
            }
        }
        self.spans.push(PartSpan {
            part: PART_TAIL,
            a: tail_start,
            b: self.count - 1,
            rim: 1,
        });

        // Skull
        let ha = skel.head_axes;
        let skull_start = self.count;
        if is_shiba {
            // Broad, gently rounded Mameshiba cranium with distinct 45° stop above the snout
            self.push_axis_ellipsoid(PART_SKULL, skel.head, ha.x, ha.y, ha.z, 22.8, 19.6, 20.0);
            // Tapered protruding 3D conical Shiba muzzle set lower to form a crisp forehead stop
            self.push_axis_ellipsoid(
                PART_SKULL,
                skel.head_pt(0.0, -4.4, 15.8),
                ha.x,
                ha.y,
                ha.z,
                11.0,
                8.4,
                9.8,
            );
            self.push_axis_ellipsoid(
                PART_SKULL,
                skel.head_pt(0.0, -5.4, 22.8),
                ha.x,
                ha.y,
                ha.z,
                8.2,
                6.6,
                8.4,
            );
            self.push_axis_ellipsoid(
                PART_SKULL,
                skel.head_pt(0.0, -5.6, 28.2),
                ha.x,
                ha.y,
                ha.z,
                5.4,
                4.8,
                5.6,
            );
            // Plush gently tapered heart-shaped Shiba cheek puffs flowing smoothly into the snout
            for side in [1.0_f64, -1.0] {
                self.push_axis_ellipsoid(
                    PART_SKULL,
                    skel.head_pt(side * 12.2, -5.2, 8.2),
                    ha.x,
                    ha.y,
                    ha.z,
                    9.8,
                    8.2,
                    9.2,
                );
            }
        } else {
            self.push_axis_ellipsoid(
                PART_SKULL,
                skel.head,
                ha.x,
                ha.y,
                ha.z,
                SKULL_RADII[0],
                SKULL_RADII[1],
                SKULL_RADII[2],
            );
        }
        self.spans.push(PartSpan {
            part: PART_SKULL,
            a: skull_start,
            b: self.count - 1,
            rim: 2,
        });

        // Sculpted 3D Ears (L and R)
        let ear_steps = if hi_detail { 12 } else { 6 };
        let ear_h = ear_height_for_species(skel.species);
        for (part, side, ep) in [
            (PART_EAR_L, 1.0, &pose.ear_l),
            (PART_EAR_R, -1.0, &pose.ear_r),
        ] {
            let ear_start = self.count;
            for j in 0..ear_steps {
                let u = j as f64 / (ear_steps - 1) as f64;
                let d = ear_h * (0.4 * u + 0.6 * u * u);
                let sl = eval_ear_slice_for_species(side, ep, d, skel.species);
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
                    1.0 + 0.03 * d,
                    sl.th,
                );
            }
            self.spans.push(PartSpan {
                part,
                a: ear_start,
                b: self.count - 1,
                rim: 3,
            });
            // Smooth weld base of ear into skull
            let weld_a = self.count - 1;
            self.push_axis_ellipsoid(
                PART_SKULL,
                skel.head,
                ha.x,
                ha.y,
                ha.z,
                SKULL_RADII[0] * 0.995,
                SKULL_RADII[1] * 0.995,
                SKULL_RADII[2] * 0.995,
            );
            self.spans.push(PartSpan {
                part,
                a: weld_a,
                b: self.count - 1,
                rim: 0,
            });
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
                let stride = if sp.part >= PART_EAR_L && sp.b > sp.a {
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
            0.50
        } else {
            clamp_f64(2.6 / eff_scale.max(0.5), 0.78, 1.05)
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
            self.fused_sdf.resize(self.gcap, SDF_INF);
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
            if self.part_id[i] == part || (part >= PART_EAR_L && self.part_id[i] == PART_SKULL) {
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

        for iy in y0..=y1 {
            let py = gy0 + iy as f64 * gstep;
            let dy2 = (py - mid_y) * (py - mid_y);
            let row = iy * gw;
            for ix in x0..=x1 {
                let px = gx0 + ix as f64 * gstep;
                let cell = row + ix;
                let cur = grid[cell] as f64;
                if cur < -7.0 {
                    continue;
                }
                let lim = bound_r + (cur + smin_k).min(SDF_PAD);
                if lim < 0.0 || (px - mid_x) * (px - mid_x) + dy2 > lim * lim {
                    continue;
                }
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
                if best > cur + smin_k || best > SDF_PAD {
                    continue;
                }

                let mut next_i = best_idx + dir_step;
                if next_i == SUPPORT_DIRS {
                    next_i = 0;
                }
                let mut v_next = px * dir_cos[next_i] + py * dir_sin[next_i] - pair_d[next_i];
                let prev_i = if best_idx == 0 {
                    SUPPORT_DIRS - dir_step
                } else {
                    best_idx - dir_step
                };
                let mut v_prev = px * dir_cos[prev_i] + py * dir_sin[prev_i] - pair_d[prev_i];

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
        let mut touched = [false; 9];

        let spans_snapshot: Vec<PartSpan> = self.spans.clone();
        for sp in &spans_snapshot {
            let p = sp.part as usize;
            if !touched[p] {
                touched[p] = true;
                self.part_sdf[p][..n_cells].fill(SDF_INF);
            }
            let limit = sp.b.max(sp.a + 1);
            let is_leg = sp.rim == 1 && sp.part != PART_TAIL;
            for j in sp.a..limit {
                let j2 = (j + 1).min(sp.b);
                let smin_k = if is_leg && j == limit - 1 { 2.5 } else { 0.0 };
                self.stamp_pair(p, j, j2, dir_step, smin_k, 0.0);
            }
        }

        // Crouch belly fill (fuses curled paws under torso when sitting/sleeping)
        let root_y = pose.root.y;
        let up = skel.up;
        let crouch = (1.0 - smoothstep_f64(17.0, 24.0, skel.pelvis.y - root_y))
            * (1.0 - smoothstep_f64(0.2, 0.6, pose.root.roll.abs()));
        if crouch > 0.02 {
            let mut paw_info: [(usize, f64); 4] = [(0, 0.0); 4];
            let mut pi = 0usize;
            for sp in &spans_snapshot {
                if sp.rim == 1 && sp.part != PART_TAIL && pi < 4 {
                    paw_info[pi] = (sp.b, (self.world_y[sp.b] - root_y - 5.0).max(0.0));
                    pi += 1;
                }
            }
            if pi == 4 {
                let chest_idx = self.chest_at;
                for q in 0..4 {
                    for m in (q + 1)..4 {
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
                    if q < 2 && up > 0.05 {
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

        let is_shiba = skel.species == SpeciesAnatomy::Shiba;
        let leg_melt = if is_shiba {
            (1.2 + 3.2 * (1.0 - crouch)) as f32
        } else {
            (0.5 + 4.5 * (1.0 - crouch)) as f32
        };
        let ear_melt: f32 = if is_shiba { 1.6 } else { 2.0 };
        let neck_melt: f32 = if is_shiba { 2.6 } else { 4.0 };
        let tail_melt: f32 = if is_shiba { 2.6 } else { 5.0 };

        for idx in 0..n_cells {
            let body = self.part_sdf[PART_BODY as usize][idx];
            let skull = self.part_sdf[PART_SKULL as usize][idx];
            let mut m = Self::smin_f32(body, skull, neck_melt);
            for leg_p in 1..=4 {
                let v = Self::smin_f32(body, self.part_sdf[leg_p][idx], leg_melt);
                if v < m {
                    m = v;
                }
            }
            let ears = self.part_sdf[PART_EAR_L as usize][idx]
                .min(self.part_sdf[PART_EAR_R as usize][idx]);
            self.fused_sdf[idx] = m.min(Self::smin_f32(skull, ears, ear_melt));
        }

        self.saved_sdf[..n_cells].copy_from_slice(&self.fused_sdf[..n_cells]);
        let full = [0, 0, self.gw - 1, self.gh - 1];
        let body_blur = blur_iters(if is_shiba { 1.25 } else { 1.7 }, self.gstep);
        Self::blur_grid_inplace(
            &mut self.fused_sdf,
            &mut self.blur_tmp,
            self.gw,
            body_blur,
            full,
        );

        // Preserve sharp cat ear tips (gently rounded equilateral triangle for Shiba) + smooth-fuse tail
        let tip_l = project_22(skel.ear_l.tip);
        let tip_r = project_22(skel.ear_r.tip);
        let mut q = 0usize;
        for iy in 0..self.gh {
            let py = self.gy0 + iy as f64 * self.gstep;
            for ix in 0..self.gw {
                let px = self.gx0 + ix as f64 * self.gstep;
                let dl = (px - tip_l.x) * (px - tip_l.x) + (py - tip_l.y) * (py - tip_l.y);
                let dr = (px - tip_r.x) * (px - tip_r.x) + (py - tip_r.y) * (py - tip_r.y);
                let dmin2 = dl.min(dr);
                if dmin2 < 144.0 {
                    let raw_w = smoothstep_f64(4.0, 12.0, dmin2.sqrt()) as f32;
                    let w = if is_shiba { 0.42 + 0.58 * raw_w } else { raw_w };
                    self.fused_sdf[q] =
                        self.saved_sdf[q] + (self.fused_sdf[q] - self.saved_sdf[q]) * w;
                }
                self.fused_sdf[q] = Self::smin_f32(
                    self.fused_sdf[q],
                    self.part_sdf[PART_TAIL as usize][q],
                    tail_melt,
                );
                q += 1;
            }
        }
        Self::blur_grid_inplace(
            &mut self.fused_sdf,
            &mut self.blur_tmp,
            self.gw,
            if is_shiba { 2 } else { 1 },
            full,
        );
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
    ) -> Vec<Vec<f32>> {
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

        let mut contours = Vec::new();
        let start_e = y0 * gw * 2;
        let end_e = total.min((y1 + 1) * gw) * 2;
        for s in start_e..end_e {
            if ms_edges[s] < 0 {
                continue;
            }
            let mut poly = Vec::with_capacity(64);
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
                poly.push((gx0 + (cx as f64 + if vert { 0.0 } else { frac }) * gstep) as f32);
                poly.push((gy0 + (cy as f64 + if vert { frac } else { 0.0 }) * gstep) as f32);
                let next = ms_edges[wu];
                ms_edges[wu] = -1;
                w = next;
            }
            if poly.len() < 12 {
                continue;
            }
            let len = poly.len();
            if smooth_iters > 0 {
                let mut tmp = vec![0.0f32; len];
                for _ in 0..smooth_iters {
                    for k in 0..len {
                        let prev = (k + len - 2) % len;
                        let next = (k + 2) % len;
                        tmp[k] = (poly[prev] + 2.0 * poly[k] + poly[next]) * 0.25;
                    }
                    poly.copy_from_slice(&tmp);
                }
            }
            contours.push(poly);
        }
        contours
    }

    fn contours_to_path(contours: &[Vec<f32>]) -> Option<Path> {
        let mut pb = PathBuilder::new();
        for poly in contours {
            let n = poly.len();
            if n < 6 {
                continue;
            }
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
        let is_shiba = skel.species == SpeciesAnatomy::Shiba;
        let width = (1.0 / eff_scale.max(0.25)).max(0.85);
        let mut pb = PathBuilder::new();
        let spans_snapshot: Vec<PartSpan> = self.spans.clone();

        for sp in &spans_snapshot {
            if sp.rim == 0 || (is_shiba && sp.rim != 1) {
                continue;
            }
            let rim_mode = sp.rim;
            let bit = 1u32 << sp.part;
            let excl = match rim_mode {
                1 => bit,
                2 => bit | (1u32 << PART_EAR_L) | (1u32 << PART_EAR_R),
                _ => bit | (1u32 << PART_SKULL),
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
            let contours = Self::extract_contours(
                &mut self.ms_edges,
                &self.part_sdf[sp.part as usize],
                self.gw,
                self.gh,
                self.gx0,
                self.gy0,
                self.gstep,
                0.0,
                3,
                bounds,
            );

            for poly in contours {
                let m = poly.len() / 2;
                let mut w = vec![0.0f32; m];
                let mut nx = vec![0.0f32; m];
                let mut ny = vec![0.0f32; m];
                let mut any = false;

                for q in 0..m {
                    let prev = (q + m - 2) % m;
                    let next = (q + 2) % m;
                    let tx = (poly[next * 2] - poly[prev * 2]) as f64;
                    let ty = (poly[next * 2 + 1] - poly[prev * 2 + 1]) as f64;
                    let tlen = tx.hypot(ty).max(1e-6);
                    let nqx = ty / tlen;
                    let nqy = -tx / tlen;
                    nx[q] = nqx as f32;
                    ny[q] = nqy as f32;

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
                        if let Some(et) = ear_tip {
                            val *= 1.0 - smoothstep_f64(7.0, 15.0, (ux - et.x).hypot(uy - et.y));
                        }
                        if val > 0.0 {
                            w[q] = val as f32;
                            any = true;
                        }
                    }
                }
                if !any {
                    continue;
                }

                // Morphological close + open + 2x box blur
                let rad = ((2.6 / self.gstep).round() as isize).max(1);
                let mut tmp = vec![0.0f32; m];
                for op in [true, false, false, true] {
                    for p in 0..m {
                        let mut acc = w[p];
                        for o in -rad..=rad {
                            let idx = (p as isize + o).rem_euclid(m as isize) as usize;
                            acc = if op { acc.max(w[idx]) } else { acc.min(w[idx]) };
                        }
                        tmp[p] = acc;
                    }
                    w.copy_from_slice(&tmp);
                }
                let denom = (2 * rad + 1) as f32;
                for _ in 0..2 {
                    for (p, dst) in tmp.iter_mut().enumerate().take(m) {
                        let mut acc = 0.0f32;
                        for o in -rad..=rad {
                            let idx = (p as isize + o).rem_euclid(m as isize) as usize;
                            acc += w[idx];
                        }
                        *dst = acc / denom;
                    }
                    w.copy_from_slice(&tmp);
                }

                let mut start = 0usize;
                while start < m && w[start] > 0.04 {
                    start += 1;
                }
                if start == m {
                    start = 0;
                }

                let mut q = 0usize;
                while q < m {
                    if w[(start + q) % m] <= 0.04 {
                        q += 1;
                        continue;
                    }
                    let mut end = q;
                    let mut arc_len = 0.0f64;
                    let mut peak = 0.0f32;
                    while end < m && w[(start + end) % m] > 0.04 {
                        let u = (start + end) % m;
                        let u2 = (u + 1) % m;
                        arc_len += ((poly[u2 * 2] - poly[u * 2]) as f64)
                            .hypot((poly[u2 * 2 + 1] - poly[u * 2 + 1]) as f64);
                        peak = peak.max(w[u]);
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
                            let thick = w[d] * width as f32;
                            pb.line_to(
                                poly[d * 2] - nx[d] * thick,
                                poly[d * 2 + 1] - ny[d] * thick,
                            );
                        }
                        pb.close();
                    }
                    q = end;
                }
            }
        }

        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(rgba(rim_color));
            paint.anti_alias = true;
            pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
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
        let vol = clamp_f64((28.0 / skel.spine_len.max(8.0)).powf(0.25), 0.93, 1.13);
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
                7.4
            } else {
                mix_f64(8.6, 12.0, up)
            };
            let r1 = if leg.front {
                6.4
            } else {
                mix_f64(7.2, 9.5, up)
            };
            for u in [0.56, 0.86] {
                let om = 1.0 - u;
                let r = om * om * r0 + 2.0 * u * om * r1 + u * u * 5.1;
                let c = Vec3::quad_bezier(anchor, ctl, leg.paw, u);
                let tan = bez_tan(anchor, ctl, leg.paw, u);
                self.add_surface_band(&mut pb, cyl_band(c, tan, out, r, 1.35), 1.35, 10, 2.5, true);
            }
        }

        // 4 tail ring stripes
        let cam_up = Vec3::new(0.0, SIN_ELEV, COS_ELEV);
        for u in [2.5_f64, 4.7, 6.9, 9.1] {
            let idx = u.floor() as usize;
            let c = skel.tail[idx].lerp(skel.tail[idx + 1], u - idx as f64);
            let tan = skel.tail[idx + 1]
                .sub(skel.tail[idx])
                .norm_or(Vec3::new(0.0, 1.0, 0.0));
            self.add_surface_band(
                &mut pb,
                cyl_band(c, tan, cam_up, tail_radius(u), 1.75),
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
                pb.push_circle(p.x as f32, p.y as f32, (tail_radius(u) + 0.9) as f32);
            }
        }

        // Skull cheek & crown stripes
        let hx = skel.head_axes.x.norm_or(Vec3::new(1.0, 0.0, 0.0));
        let hy = skel.head_axes.y.norm_or(Vec3::new(0.0, 1.0, 0.0));
        let hz = skel.head_axes.z.norm_or(Vec3::new(0.0, 0.0, 1.0));
        let skull_pt = |az: f64, el: f64| -> (Vec3, Vec3) {
            let lx = SKULL_RADII[0] * az.sin();
            let ly = SKULL_RADII[1] * az.cos() * el.sin();
            let lz = SKULL_RADII[2] * az.cos() * el.cos();
            let nx = lx / (SKULL_RADII[0] * SKULL_RADII[0]);
            let ny = ly / (SKULL_RADII[1] * SKULL_RADII[1]);
            let nz = lz / (SKULL_RADII[2] * SKULL_RADII[2]);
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

    /// 3D surface-projected white tuxedo chest bib, chin/muzzle, and paw socks.
    fn draw_tuxedo_markings(
        &self,
        pixmap: &mut Pixmap,
        skel: &SolvedSkeleton,
        xf: Transform,
        mask: &Mask,
    ) {
        let mut pb = PathBuilder::new();

        // White chest bib facing forward from chest/neck
        let fwd = skel
            .xf
            .dir(Vec3::new(0.0, -0.15, 1.0))
            .norm_or(Vec3::new(0.0, 0.0, 1.0));
        let bib_c = skel.chest.add_scaled(fwd, 10.5);
        let bib_p = project_22(bib_c);
        if fwd.y * SIN_ELEV + fwd.z * COS_ELEV > -0.15
            && self.depth_at(bib_p.x, bib_p.y, 1 << PART_BODY) < bib_p.depth + 6.0
        {
            let chest_p = project_22(skel.chest.add_scaled(fwd, 8.0));
            let neck_p = project_22(skel.neck.add_scaled(fwd, 7.0));
            pb.push_circle(chest_p.x as f32, (chest_p.y + 3.0) as f32, 9.5);
            pb.push_circle(neck_p.x as f32, (neck_p.y + 2.0) as f32, 6.8);
        }

        // White chin/muzzle patch on lower skull
        let muzzle = skel.head_pt(0.0, -10.5, 17.5);
        let mp = project_22(muzzle);
        let hz = skel.head_axes.z.norm_or(Vec3::new(0.0, 0.0, 1.0));
        if hz.y * SIN_ELEV + hz.z * COS_ELEV > 0.05
            && self.depth_at(mp.x, mp.y, 1 << PART_SKULL) < mp.depth + 4.0
        {
            pb.push_circle(mp.x as f32, mp.y as f32, 7.8);
        }

        // Crisp white paw socks on all 4 feet
        for (li, leg) in skel.legs.iter().enumerate() {
            let fp = project_22(leg.foot);
            let tp = project_22(leg.foot.lerp(leg.toe, 0.45));
            let part_bit = 1u32 << (1 + li);
            if self.depth_at(fp.x, fp.y, part_bit) < fp.depth + 2.5 {
                pb.push_circle(fp.x as f32, fp.y as f32, 5.4);
                pb.push_circle(tp.x as f32, tp.y as f32, 4.4);
            }
        }

        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(rgba(STICKER_RGBA));
            paint.anti_alias = true;
            pixmap.fill_path(&path, &paint, FillRule::Winding, xf, Some(mask));
        }
    }

    /// 3D surface-projected caramel & charcoal calico patches clipped to fur silhouette.
    fn draw_calico_patches(
        &self,
        pixmap: &mut Pixmap,
        skel: &SolvedSkeleton,
        xf: Transform,
        mask: &Mask,
    ) {
        let mut pb_caramel = PathBuilder::new();
        let mut pb_charcoal = PathBuilder::new();

        let add_patch = |pb: &mut PathBuilder, pt: Vec3, radius: f32, excl: u32| {
            let pr = project_22(pt);
            if self.depth_at(pr.x, pr.y, excl) < pr.depth + 5.0 {
                pb.push_circle(pr.x as f32, pr.y as f32, radius);
            }
        };

        // Torso saddle patches (caramel left-mid, charcoal right-pelvis)
        let side_ax = skel.xf.dir(Vec3::new(1.0, 0.0, 0.0));
        let dorsal_mid = Vec3::quad_bezier(skel.pelvis, skel.mid, skel.chest, 0.55)
            .add_scaled(skel.back, 6.0)
            .add_scaled(side_ax, 6.0);
        add_patch(&mut pb_caramel, dorsal_mid, 12.0, 1 << PART_BODY);

        let dorsal_hip = Vec3::quad_bezier(skel.pelvis, skel.mid, skel.chest, 0.16)
            .add_scaled(skel.back, 5.5)
            .add_scaled(side_ax, -5.5);
        add_patch(&mut pb_charcoal, dorsal_hip, 11.5, 1 << PART_BODY);

        // Head & ear patches (caramel over left ear/temple, charcoal over right ear)
        add_patch(
            &mut pb_caramel,
            skel.head_pt(11.0, 11.0, 4.0),
            12.0,
            (1 << PART_SKULL) | (1 << PART_EAR_L),
        );
        add_patch(
            &mut pb_caramel,
            skel.ear_l.base.lerp(skel.ear_l.tip, 0.55),
            9.0,
            (1 << PART_SKULL) | (1 << PART_EAR_L),
        );
        add_patch(
            &mut pb_charcoal,
            skel.head_pt(-12.0, 10.0, 2.0),
            11.0,
            (1 << PART_SKULL) | (1 << PART_EAR_R),
        );
        add_patch(
            &mut pb_charcoal,
            skel.ear_r.base.lerp(skel.ear_r.tip, 0.55),
            9.0,
            (1 << PART_SKULL) | (1 << PART_EAR_R),
        );

        // Tail tip patches
        add_patch(&mut pb_caramel, skel.tail[7], 5.0, 1 << PART_TAIL);
        add_patch(&mut pb_charcoal, skel.tail[11], 4.6, 1 << PART_TAIL);
        add_patch(&mut pb_charcoal, skel.tail[12], 4.2, 1 << PART_TAIL);

        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        if let Some(p) = pb_caramel.finish() {
            paint.set_color(rgba([0xE5, 0x88, 0x33, 0xFF]));
            pixmap.fill_path(&p, &paint, FillRule::Winding, xf, Some(mask));
        }
        if let Some(p) = pb_charcoal.finish() {
            paint.set_color(rgba([0x25, 0x25, 0x2B, 0xFF]));
            pixmap.fill_path(&p, &paint, FillRule::Winding, xf, Some(mask));
        }
    }

    /// Organic 3D surface-conforming black-and-tan Mameshiba Urajiro markings for `皮蛋` (`builtin-pidan`):
    /// zero primitive dot blobs — smooth flowing Bézier/ribbon shapes for inner ears,
    /// full cream chest bib, outer thigh highlight, tapered warm-tan-to-cream legs & paws,
    /// plush black-outer + cream-inner curled donut tail, and heart-curved Urajiro cheeks &
    /// protruding 3D muzzle leaving a crisp black eye mask and subtle nose-bridge stripe.
    fn draw_pidan_markings(
        &self,
        pixmap: &mut Pixmap,
        skel: &SolvedSkeleton,
        xf: Transform,
        mask: &Mask,
    ) {
        const CREAM: [u8; 4] = [0xF2, 0xE5, 0xD2, 0xFF];
        const CREAM_SOFT: [u8; 4] = [0xE6, 0xD3, 0xBA, 0xFF];
        const TAN: [u8; 4] = [0xD2, 0xA0, 0x70, 0xFF];
        const INNER_EAR: [u8; 4] = [0xE8, 0xD4, 0xBE, 0xFF];
        const INNER_EAR_SHADE: [u8; 4] = [0xCE, 0xB1, 0x9F, 0xFF];
        const FUR_SHEEN: [u8; 4] = [0x33, 0x33, 0x3D, 0xFF];

        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };

        let ha_x = skel.head_axes.x;
        let ha_y = skel.head_axes.y;
        let ha_z = skel.head_axes.z;
        let fwd_body = skel
            .xf
            .dir(Vec3::new(0.0, -0.08, 1.0))
            .norm_or(Vec3::new(0.0, 0.0, 1.0));
        let side_ax = skel.xf.dir(Vec3::new(1.0, 0.0, 0.0));

        // 1. Plush curled Shiba donut tail: soft charcoal sheen on top outer arch + smooth
        //    tapered cream ribbon tucked along the inner/lower curl (never a flat banana blob!).
        let mut tail_outer_pb = PathBuilder::new();
        let mut tail_inner_pts: Vec<(f32, f32)> = Vec::new();
        let mut outer_down = false;
        for (i, &tpt) in skel.tail.iter().enumerate().skip(1) {
            let u = i as f64 / TAIL_SEGMENTS as f64;
            let o_pt = tpt.add_scaled(skel.back, 2.2);
            let op = project_22(o_pt);
            if u > 0.14 && u < 0.88 && self.depth_at(op.x, op.y, 1 << PART_TAIL) < op.depth + 4.5 {
                if !outer_down {
                    tail_outer_pb.move_to(op.x as f32, op.y as f32);
                    outer_down = true;
                } else {
                    tail_outer_pb.line_to(op.x as f32, op.y as f32);
                }
            } else {
                outer_down = false;
            }
            let in_pt = tpt.add_scaled(fwd_body, -2.0).add_scaled(skel.back, -3.2);
            let ip = project_22(in_pt);
            if u > 0.15 && self.depth_at(ip.x, ip.y, 1 << PART_TAIL) < ip.depth + 5.2 {
                tail_inner_pts.push((ip.x as f32, ip.y as f32));
            }
        }
        if let Some(outer_path) = tail_outer_pb.finish() {
            paint.set_color(rgba_alpha(FUR_SHEEN, 0.42));
            let st = Stroke {
                width: 3.4,
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&outer_path, &paint, &st, xf, Some(mask));
        }
        if tail_inner_pts.len() >= 3 {
            // Build ONE unbroken smooth closed/stroked ribbon so there are ZERO caterpillar seams!
            let mut tpb = PathBuilder::new();
            let n = tail_inner_pts.len();
            tpb.move_to(tail_inner_pts[0].0, tail_inner_pts[0].1);
            for i in 1..(n - 1) {
                let mx = (tail_inner_pts[i].0 + tail_inner_pts[i + 1].0) * 0.5;
                let my = (tail_inner_pts[i].1 + tail_inner_pts[i + 1].1) * 0.5;
                tpb.quad_to(tail_inner_pts[i].0, tail_inner_pts[i].1, mx, my);
            }
            tpb.line_to(tail_inner_pts[n - 1].0, tail_inner_pts[n - 1].1);
            if let Some(tp) = tpb.finish() {
                paint.set_color(rgba(CREAM_SOFT));
                let st_soft = Stroke {
                    width: 8.6,
                    line_cap: tiny_skia::LineCap::Round,
                    line_join: tiny_skia::LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&tp, &paint, &st_soft, xf, Some(mask));
                paint.set_color(rgba(CREAM));
                let st_core = Stroke {
                    width: 6.2,
                    line_cap: tiny_skia::LineCap::Round,
                    line_join: tiny_skia::LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&tp, &paint, &st_core, xf, Some(mask));
            }
        }

        // 2. Smooth organic Urajiro underbelly + outer thigh cream accent (matching sitting photo!)
        let belly_a = project_22(skel.pelvis.add_scaled(skel.back, -10.5));
        let belly_m = project_22(
            skel.pelvis
                .lerp(skel.chest, 0.50)
                .add_scaled(skel.back, -11.4),
        );
        let belly_b = project_22(skel.chest.add_scaled(skel.back, -9.8));
        if self.depth_at(belly_m.x, belly_m.y, 1 << PART_BODY) < belly_m.depth + 6.5 {
            let mut bpb = PathBuilder::new();
            bpb.move_to(belly_a.x as f32, belly_a.y as f32);
            bpb.quad_to(
                belly_m.x as f32,
                belly_m.y as f32,
                belly_b.x as f32,
                belly_b.y as f32,
            );
            if let Some(bp) = bpb.finish() {
                paint.set_color(rgba(CREAM_SOFT));
                let st = Stroke {
                    width: 11.5,
                    line_cap: tiny_skia::LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&bp, &paint, &st, xf, Some(mask));
            }
        }
        for side in [1.0_f64, -1.0] {
            let th_top = skel
                .pelvis
                .add_scaled(side_ax, side * 12.2)
                .add_scaled(skel.back, -1.6)
                .add_scaled(fwd_body, 3.6);
            let th_bot = skel
                .pelvis
                .add_scaled(side_ax, side * 10.6)
                .add_scaled(skel.back, -8.2)
                .add_scaled(fwd_body, 6.2);
            let p0 = project_22(th_top);
            let p1 = project_22(th_bot);
            if self.depth_at(p0.x, p0.y, 1 << PART_BODY) < p0.depth + 6.0 {
                let mut fpb = PathBuilder::new();
                fpb.move_to(p0.x as f32, p0.y as f32);
                fpb.line_to(p1.x as f32, p1.y as f32);
                if let Some(fp) = fpb.finish() {
                    paint.set_color(rgba(TAN));
                    let st_t = Stroke {
                        width: 9.2,
                        line_cap: tiny_skia::LineCap::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&fp, &paint, &st_t, xf, Some(mask));
                    paint.set_color(rgba(CREAM));
                    let st_c = Stroke {
                        width: 7.0,
                        line_cap: tiny_skia::LineCap::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&fp, &paint, &st_c, xf, Some(mask));
                }
            }
        }

        // 3. Proud plush Urajiro heart/shield chest bib cleanly below the red scarf
        if fwd_body.y * SIN_ELEV + fwd_body.z * COS_ELEV > -0.22 {
            let bib_c = skel.chest.add_scaled(fwd_body, 11.8);
            let bib_top = project_22(bib_c.add_scaled(skel.back, 6.8));
            let bib_l = project_22(bib_c.add_scaled(side_ax, -10.8).add_scaled(skel.back, 1.8));
            let bib_r = project_22(bib_c.add_scaled(side_ax, 10.8).add_scaled(skel.back, 1.8));
            let bib_bl = project_22(bib_c.add_scaled(side_ax, -6.2).add_scaled(skel.back, -9.2));
            let bib_br = project_22(bib_c.add_scaled(side_ax, 6.2).add_scaled(skel.back, -9.2));
            let bib_bot = project_22(bib_c.add_scaled(skel.back, -12.0));
            let bib_mid = project_22(bib_c);
            if self.depth_at(bib_mid.x, bib_mid.y, 1 << PART_BODY) < bib_mid.depth + 8.5 {
                let mut pb = PathBuilder::new();
                pb.move_to(bib_top.x as f32, bib_top.y as f32);
                pb.quad_to(
                    bib_r.x as f32,
                    bib_r.y as f32,
                    bib_br.x as f32,
                    bib_br.y as f32,
                );
                pb.quad_to(
                    bib_bot.x as f32,
                    bib_bot.y as f32,
                    bib_bl.x as f32,
                    bib_bl.y as f32,
                );
                pb.quad_to(
                    bib_l.x as f32,
                    bib_l.y as f32,
                    bib_top.x as f32,
                    bib_top.y as f32,
                );
                pb.close();
                if let Some(p) = pb.finish() {
                    paint.set_color(rgba(CREAM));
                    pixmap.fill_path(&p, &paint, FillRule::Winding, xf, Some(mask));
                }
            }
        }

        // 4. Smooth continuous tapered leg ribbons: warm Shiba tan flowing into plush cream paws
        for (li, leg) in skel.legs.iter().enumerate() {
            let excl = (1u32 << (1 + li)) | (1u32 << PART_BODY);
            let s0 = leg.knee.lerp(leg.paw, 0.08);
            let s1 = leg.knee.lerp(leg.paw, 0.62);
            let s2 = leg.paw;
            let s3 = leg.foot.lerp(leg.toe, 0.58);
            let p0 = project_22(s0);
            let p1 = project_22(s1);
            let p2 = project_22(s2);
            let p3 = project_22(s3);
            if self.depth_at(p1.x, p1.y, excl) < p1.depth + 6.5 {
                let mut tpb = PathBuilder::new();
                tpb.move_to(p0.x as f32, p0.y as f32);
                tpb.quad_to(p1.x as f32, p1.y as f32, p2.x as f32, p2.y as f32);
                if let Some(tp) = tpb.finish() {
                    paint.set_color(rgba(TAN));
                    let st = Stroke {
                        width: 8.6,
                        line_cap: tiny_skia::LineCap::Round,
                        line_join: tiny_skia::LineJoin::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&tp, &paint, &st, xf, Some(mask));
                }
            }
            if self.depth_at(p2.x, p2.y, excl) < p2.depth + 6.0 {
                let mut cpb = PathBuilder::new();
                cpb.move_to(p2.x as f32, p2.y as f32);
                cpb.line_to(p3.x as f32, p3.y as f32);
                if let Some(cp) = cpb.finish() {
                    paint.set_color(rgba(CREAM));
                    let st = Stroke {
                        width: 9.2,
                        line_cap: tiny_skia::LineCap::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&cp, &paint, &st, xf, Some(mask));
                }
            }
        }

        // 5. Layered organic inner ear hollow (warm cream rim + soft rosy-taupe center)
        let ear_front = ha_z.y * SIN_ELEV + ha_z.z * COS_ELEV;
        if ear_front > -0.10 {
            for (ear, side, part_bit) in [
                (&skel.ear_l, 1.0_f64, 1u32 << PART_EAR_L),
                (&skel.ear_r, -1.0_f64, 1u32 << PART_EAR_R),
            ] {
                let fwd_off = ha_z.scale(3.6);
                let base_c = ear.base.lerp(ear.tip, 0.14).add(fwd_off);
                let tip_p = ear.base.lerp(ear.tip, 0.78).add(fwd_off);
                let excl = part_bit | (1u32 << PART_SKULL);
                let bc = project_22(base_c);
                if self.depth_at(bc.x, bc.y, excl) < bc.depth + 8.5 {
                    let axis = ear.tip.sub(ear.base).norm_or(Vec3::new(0.0, 1.0, 0.0));
                    let lat = axis.cross(ha_z).norm_or(ha_x.scale(side));
                    let mut draw_ear_teardrop = |w_mul: f64, h_mul: f64, col: [u8; 4]| {
                        let tp = project_22(base_c.lerp(tip_p, h_mul));
                        let bl = project_22(base_c.add_scaled(lat, -5.0 * w_mul));
                        let br = project_22(base_c.add_scaled(lat, 5.0 * w_mul));
                        let ml = project_22(
                            base_c
                                .lerp(tip_p, 0.45 * h_mul)
                                .add_scaled(lat, -4.6 * w_mul),
                        );
                        let mr = project_22(
                            base_c
                                .lerp(tip_p, 0.45 * h_mul)
                                .add_scaled(lat, 4.6 * w_mul),
                        );
                        let bot = project_22(base_c.add_scaled(axis, -2.0 * w_mul));
                        let mut epb = PathBuilder::new();
                        epb.move_to(bl.x as f32, bl.y as f32);
                        epb.quad_to(ml.x as f32, ml.y as f32, tp.x as f32, tp.y as f32);
                        epb.quad_to(mr.x as f32, mr.y as f32, br.x as f32, br.y as f32);
                        epb.quad_to(bot.x as f32, bot.y as f32, bl.x as f32, bl.y as f32);
                        epb.close();
                        if let Some(ep) = epb.finish() {
                            paint.set_color(rgba(col));
                            pixmap.fill_path(&ep, &paint, FillRule::Winding, xf, Some(mask));
                        }
                    };
                    draw_ear_teardrop(1.0, 1.0, INNER_EAR);
                    draw_ear_teardrop(0.62, 0.78, INNER_EAR_SHADE);
                }
            }
        }

        // 6. Authentic heart-curved Shiba Urajiro face mask & protruding 3D muzzle
        //    (clean black forehead + eye sockets + subtle black nose-bridge stripe!)
        let head_facing = ha_z.y * SIN_ELEV + ha_z.z * COS_ELEV;
        if head_facing > -0.35 {
            let hp = |lx: f64, ly: f64, lz: f64| {
                let p = project_22(skel.head_pt(lx, ly, lz));
                (p.x as f32, p.y as f32)
            };
            let mut draw_face_urajiro = |grow: f64, col: [u8; 4]| {
                let g = grow;
                // Continuous organic sweep: left cheek outer -> chin -> right cheek outer ->
                // right eye dip -> right muzzle wing -> bridge dip -> left muzzle wing -> left eye dip
                let pts = [
                    hp(-19.5 - g, -6.5, 4.0),            // 0: left outer cheek edge
                    hp(-17.8 - g, -13.0 - g, 11.5),      // 1: left jaw curve
                    hp(-9.5, -15.4 - g, 20.0),           // 2: left chin
                    hp(0.0, -14.8 - g, 25.0),            // 3: center chin underside
                    hp(9.5, -15.4 - g, 20.0),            // 4: right chin
                    hp(17.8 + g, -13.0 - g, 11.5),       // 5: right jaw curve
                    hp(19.5 + g, -6.5, 4.0),             // 6: right outer cheek edge
                    hp(15.2 + g, -1.6 + g * 0.5, 11.5),  // 7: right cheek puff peak
                    hp(10.2, -3.2 + g * 0.4, 21.0),      // 8: right under-eye sweep
                    hp(6.2, -1.2 + g * 0.4, 28.5),       // 9: right muzzle flank
                    hp(0.0, -2.6 + g * 0.3, 33.0), // 10: nose bridge tip dip (keeps black top bridge!)
                    hp(-6.2, -1.2 + g * 0.4, 28.5), // 11: left muzzle flank
                    hp(-10.2, -3.2 + g * 0.4, 21.0), // 12: left under-eye sweep
                    hp(-15.2 - g, -1.6 + g * 0.5, 11.5), // 13: left cheek puff peak
                ];
                let mut fpb = PathBuilder::new();
                let n = pts.len();
                fpb.move_to(
                    (pts[n - 1].0 + pts[0].0) * 0.5,
                    (pts[n - 1].1 + pts[0].1) * 0.5,
                );
                for k in 0..n {
                    let nx = (k + 1) % n;
                    fpb.quad_to(
                        pts[k].0,
                        pts[k].1,
                        (pts[k].0 + pts[nx].0) * 0.5,
                        (pts[k].1 + pts[nx].1) * 0.5,
                    );
                }
                fpb.close();
                if let Some(fp) = fpb.finish() {
                    paint.set_color(rgba(col));
                    pixmap.fill_path(&fp, &paint, FillRule::Winding, xf, Some(mask));
                }
            };
            // Warm apricot-tan halo transition edge beneath crisp warm ivory-cream Urajiro
            draw_face_urajiro(2.0, TAN);
            draw_face_urajiro(0.0, CREAM);

            // Subtle glossy charcoal top nose-bridge stripe running smoothly down snout top
            let nb_a = hp(0.0, 2.2, 20.5);
            let nb_b = hp(0.0, -0.4, 29.0);
            let mut npb = PathBuilder::new();
            npb.move_to(nb_a.0, nb_a.1);
            npb.line_to(nb_b.0, nb_b.1);
            if let Some(np) = npb.finish() {
                paint.set_color(rgba([0x1A, 0x1A, 0x20, 0xFF]));
                let st = Stroke {
                    width: 4.8,
                    line_cap: tiny_skia::LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&np, &paint, &st, xf, Some(mask));
            }
            let _ = ha_y;
        }
    }

    /// Slim, softly draped cherry-crimson knitted scarf (`#BD1C3A`) with organic curved knot
    /// and tapered, rounded knitted ends swaying smoothly via `ScarfPhysics` — zero boxy strips
    /// and zero white sticker double-halo.
    fn draw_pidan_scarf(
        &self,
        pixmap: &mut Pixmap,
        skel: &SolvedSkeleton,
        pose: &CatPose,
        _outline: bool,
        xf: Transform,
    ) {
        const SCARF_MAIN: [u8; 4] = [0xC0, 0x1C, 0x3B, 0xFF];
        const SCARF_RIB_DARK: [u8; 4] = [0x8E, 0x11, 0x28, 0xFF];
        const SCARF_RIB_HI: [u8; 4] = [0xDC, 0x38, 0x57, 0xFF];
        const SCARF_SEAM: [u8; 4] = [0x6A, 0x0B, 0x1E, 0xFF];

        // Hug snugly right beneath the chin/cheeks & cleanly ABOVE the cream bow-tie chest bib
        let upright = clamp_f64((skel.head.y - skel.chest.y) / 14.0, 0.0, 1.0);
        let mut neck_c = skel
            .chest
            .lerp(skel.head, 0.44 * upright + 0.28 * (1.0 - upright));
        neck_c.y -= 1.8 * upright + 1.0 * (1.0 - upright);
        if upright > 0.35 {
            neck_c.y = neck_c.y.min(skel.head.y - 10.6);
        }
        let head_to_chest = skel.head.sub(skel.chest).norm_or(Vec3::new(0.0, 1.0, 0.0));
        let neck_axis = Vec3::new(0.0, 1.0, 0.0)
            .lerp(head_to_chest, 0.14 * upright)
            .norm_or(Vec3::new(0.0, 1.0, 0.0));
        let fwd_raw = skel
            .head_axes
            .z
            .lerp(skel.xf.dir(Vec3::new(0.0, 0.0, 1.0)), 0.50)
            .norm_or(Vec3::new(0.0, 0.0, 1.0));
        let front = fwd_raw
            .add_scaled(neck_axis, -fwd_raw.dot(neck_axis))
            .norm_or(Vec3::new(0.0, 0.0, 1.0));
        let side = neck_axis.cross(front).norm_or(Vec3::new(1.0, 0.0, 0.0));

        let rx = 12.2;
        let rz = 9.0;
        let segs = 28usize;
        let view_dir = Vec3::new(0.0, SIN_ELEV, COS_ELEV);
        let cam_angle = view_dir.dot(side).atan2(view_dir.dot(front));
        let only_skull = !(1u32 << PART_SKULL);

        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };

        // 1. Slim continuous knitted collar band (NO thick white double-halo!)
        let half_span = std::f64::consts::PI * 0.46;
        let mut arc_pb = PathBuilder::new();
        let mut arc_samples: Vec<(f64, f64)> = Vec::with_capacity(segs + 1);
        let mut pen_down = false;
        for i in 0..=segs {
            let t = (i as f64 / segs as f64) * 2.0 - 1.0;
            let a = cam_angle + t * half_span;
            let p = neck_c
                .add_scaled(side, a.sin() * rx)
                .add_scaled(front, a.cos() * rz);
            let q = project_22(p);
            let skull_d = self.depth_at(q.x, q.y, only_skull);
            let covered_by_face = skull_d > q.depth + (1.8 + 3.2 * upright);
            if !covered_by_face {
                if !pen_down {
                    arc_pb.move_to(q.x as f32, q.y as f32);
                    pen_down = true;
                } else {
                    arc_pb.line_to(q.x as f32, q.y as f32);
                }
                arc_samples.push((q.x, q.y));
            } else {
                pen_down = false;
            }
        }
        if let Some(arc_path) = arc_pb.finish() {
            // Subtle contact shadow right beneath collar
            paint.set_color(rgba_alpha([0x10, 0x06, 0x0A, 0xFF], 0.28));
            let st_sh = Stroke {
                width: 7.4,
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&arc_path, &paint, &st_sh, xf.pre_translate(0.0, 1.2), None);

            paint.set_color(rgba(SCARF_SEAM));
            let st_e = Stroke {
                width: 6.4,
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&arc_path, &paint, &st_e, xf, None);

            paint.set_color(rgba(SCARF_MAIN));
            let st_m = Stroke {
                width: 5.0,
                line_cap: tiny_skia::LineCap::Round,
                line_join: tiny_skia::LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&arc_path, &paint, &st_m, xf, None);
        }

        // Delicate diagonal knit stitch ticks along the collar
        if arc_samples.len() >= 3 {
            for idx in (1..arc_samples.len() - 1).step_by(2) {
                let (cx, cy) = arc_samples[idx];
                let (px, py) = arc_samples[idx - 1];
                let (nx, ny) = arc_samples[idx + 1];
                let tx = nx - px;
                let ty = ny - py;
                let tlen = tx.hypot(ty).max(1e-5);
                if tlen > 9.0 {
                    continue;
                }
                let ox = (-ty / tlen) * 2.0 + (tx / tlen) * 0.55;
                let oy = (tx / tlen) * 2.0 + (ty / tlen) * 0.55;
                let mut tpb = PathBuilder::new();
                tpb.move_to((cx - ox) as f32, (cy - oy) as f32);
                tpb.line_to((cx + ox) as f32, (cy + oy) as f32);
                if let Some(tpath) = tpb.finish() {
                    let col = if (idx / 2) % 2 == 0 {
                        SCARF_RIB_DARK
                    } else {
                        SCARF_RIB_HI
                    };
                    paint.set_color(rgba_alpha(col, 0.72));
                    let st_t = Stroke {
                        width: 1.0,
                        line_cap: tiny_skia::LineCap::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&tpath, &paint, &st_t, xf, None);
                }
            }
        }

        // 2. Compact organic oval knot + two softly draped, tapered curved fabric tails
        let front_vis = front.y * SIN_ELEV + front.z * COS_ELEV;
        if front_vis <= -0.35 {
            return;
        }
        let knot_w = neck_c
            .add_scaled(front, rz + 2.2)
            .add_scaled(side, 0.6)
            .add_scaled(neck_axis, -2.6);
        let knot_p = project_22(knot_w);
        if self.depth_at(knot_p.x, knot_p.y, only_skull) > knot_p.depth + (4.5 + 3.5 * upright) {
            return;
        }
        if self.depth_at(knot_p.x, knot_p.y, (1 << PART_BODY) | (1 << PART_SKULL))
            > knot_p.depth + 14.0
        {
            return;
        }

        let idle_flutter = (pose.tail.phase * 1.1).sin() * 0.55 + pose.fx.purr * 0.9;
        let sway_x =
            (self.scarf_phys.sway_x * 0.65 + idle_flutter + pose.root.roll * 3.0).clamp(-7.5, 7.5);
        let sway_y = (self.scarf_phys.sway_y * 0.6 + self.scarf_phys.flap * -1.2).clamp(-4.5, 5.5);

        // Smooth curved tapered knitted scarf end (soft cubic/quadratic S-flow, plush rounded tip)
        let mut draw_draped_tail = |origin: (f64, f64),
                                    side_splay: f64,
                                    length: f64,
                                    w_root: f64,
                                    w_tip: f64,
                                    sway_mul: f64,
                                    bend_phase: f64| {
            let tip_x = origin.0 + side_splay * length * 0.42 + sway_x * sway_mul;
            let tip_y = origin.1 + length + sway_y * 0.48;
            let c1_x = origin.0 + side_splay * length * 0.14 + sway_x * sway_mul * 0.30;
            let c1_y = origin.1 + length * 0.36 + sway_y * 0.18;
            let c2_x = origin.0
                + side_splay * length * 0.36
                + sway_x * sway_mul * 0.72
                + bend_phase.sin() * 1.1;
            let c2_y = origin.1 + length * 0.74 + sway_y * 0.36;

            let steps = 10usize;
            let mut left_pts = Vec::with_capacity(steps + 1);
            let mut right_pts = Vec::with_capacity(steps + 1);
            let mut center_pts = Vec::with_capacity(steps + 1);
            let eval_bez = |t: f64| -> (f64, f64) {
                let u = 1.0 - t;
                let x = u * u * u * origin.0
                    + 3.0 * u * u * t * c1_x
                    + 3.0 * u * t * t * c2_x
                    + t * t * t * tip_x;
                let y = u * u * u * origin.1
                    + 3.0 * u * u * t * c1_y
                    + 3.0 * u * t * t * c2_y
                    + t * t * t * tip_y;
                (x, y)
            };
            for i in 0..=steps {
                let t = i as f64 / steps as f64;
                center_pts.push(eval_bez(t));
            }
            for i in 0..=steps {
                let t = i as f64 / steps as f64;
                let p_prev = center_pts[i.saturating_sub(1)];
                let p_next = center_pts[(i + 1).min(steps)];
                let dx = p_next.0 - p_prev.0;
                let dy = p_next.1 - p_prev.1;
                let dlen = dx.hypot(dy).max(1e-5);
                let nx = -dy / dlen;
                let ny = dx / dlen;
                let hw = 0.5 * mix_f64(w_root, w_tip, t.powf(0.85));
                left_pts.push((center_pts[i].0 + nx * hw, center_pts[i].1 + ny * hw));
                right_pts.push((center_pts[i].0 - nx * hw, center_pts[i].1 - ny * hw));
            }

            let mut pb = PathBuilder::new();
            pb.move_to(left_pts[0].0 as f32, left_pts[0].1 as f32);
            for p in &left_pts[1..] {
                pb.line_to(p.0 as f32, p.1 as f32);
            }
            let last_c = center_pts[steps];
            let prev_c = center_pts[steps - 1];
            let td = (last_c.0 - prev_c.0).hypot(last_c.1 - prev_c.1).max(1e-5);
            let round_x = last_c.0 + ((last_c.0 - prev_c.0) / td) * (w_tip * 0.42);
            let round_y = last_c.1 + ((last_c.1 - prev_c.1) / td) * (w_tip * 0.42);
            pb.quad_to(
                round_x as f32,
                round_y as f32,
                right_pts[steps].0 as f32,
                right_pts[steps].1 as f32,
            );
            for p in right_pts[..steps].iter().rev() {
                pb.line_to(p.0 as f32, p.1 as f32);
            }
            pb.close();
            if let Some(path) = pb.finish() {
                paint.set_color(rgba(SCARF_SEAM));
                let st_e = Stroke {
                    width: 1.0,
                    line_join: tiny_skia::LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &st_e, xf, None);
                paint.set_color(rgba(SCARF_MAIN));
                pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
            }

            // Soft longitudinal knitted ribbing curves inside the tapered drape
            for (rf, col, w) in [
                (-0.46_f64, SCARF_RIB_DARK, 0.9_f32),
                (0.08, SCARF_RIB_HI, 0.85),
            ] {
                let mut rpb = PathBuilder::new();
                for i in 0..=steps {
                    let cx = mix_f64(right_pts[i].0, left_pts[i].0, 0.5 + rf * 0.5);
                    let cy = mix_f64(right_pts[i].1, left_pts[i].1, 0.5 + rf * 0.5);
                    if i == 0 {
                        rpb.move_to(cx as f32, cy as f32);
                    } else {
                        rpb.line_to(cx as f32, cy as f32);
                    }
                }
                if let Some(rp) = rpb.finish() {
                    paint.set_color(rgba_alpha(col, 0.72));
                    let st = Stroke {
                        width: w,
                        line_cap: tiny_skia::LineCap::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&rp, &paint, &st, xf, None);
                }
            }
        };

        let kx = knot_p.x;
        let ky = knot_p.y;
        // Shorter gently tucked inner end + longer hero draped front end hanging naturally downward
        draw_draped_tail(
            (kx + 1.2, ky + 1.0),
            0.26,
            9.2,
            4.6,
            5.6,
            0.45,
            pose.tail.phase * 1.3 + 0.8,
        );
        // Longer hero draped front end (slim, curved, plush tip draping gently across chest!)
        draw_draped_tail(
            (kx - 0.6, ky + 1.2),
            -0.22,
            13.2,
            5.4,
            7.2,
            1.1,
            pose.tail.phase * 1.15,
        );

        // Soft organic tilted oval knit knot (never a boxy rectangle!)
        let mut kpb = PathBuilder::new();
        let seg_k = 18usize;
        let tilt = -0.18_f64;
        let ct = tilt.cos();
        let st = tilt.sin();
        for i in 0..seg_k {
            let a = (i as f64 / seg_k as f64) * TWO_PI;
            let lx = a.cos() * 4.8;
            let ly = a.sin() * 3.1;
            let px = kx + lx * ct - ly * st;
            let py = ky + lx * st + ly * ct;
            if i == 0 {
                kpb.move_to(px as f32, py as f32);
            } else {
                kpb.line_to(px as f32, py as f32);
            }
        }
        kpb.close();
        if let Some(kpath) = kpb.finish() {
            paint.set_color(rgba(SCARF_SEAM));
            let st_e = Stroke {
                width: 1.0,
                line_join: tiny_skia::LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&kpath, &paint, &st_e, xf, None);
            paint.set_color(rgba(SCARF_MAIN));
            pixmap.fill_path(&kpath, &paint, FillRule::Winding, xf, None);

            // Soft diagonal knit fold highlight on the knot
            let mut gpb = PathBuilder::new();
            gpb.move_to((kx - 2.6) as f32, (ky - 1.2) as f32);
            gpb.quad_to(
                kx as f32,
                (ky + 0.6) as f32,
                (kx + 2.8) as f32,
                (ky - 0.8) as f32,
            );
            if let Some(gp) = gpb.finish() {
                paint.set_color(rgba_alpha(SCARF_RIB_HI, 0.78));
                let st_h = Stroke {
                    width: 1.15,
                    line_cap: tiny_skia::LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&gp, &paint, &st_h, xf, None);
            }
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
        let palette = opts.coat.palette();
        let dpi = opts.dpi_scale.max(1.0);
        let eff_scale = (opts.scale * dpi) as f64;
        let hi_detail = eff_scale > 3.0;
        let dir_step = if hi_detail { 1 } else { 2 };

        let species = opts.coat.species();
        let skel = solve_skeleton_for_species(pose, species);
        let debug = skel.to_debug();

        if opts.coat == ProceduralCoat::Pidan {
            self.scarf_phys.step(
                opts.x as f64 + pose.root.x,
                opts.y as f64 + pose.root.z,
                pose,
            );
        }

        // Physical transform: rig-space -> physical pixmap pixels
        let xf = Transform::from_translate(opts.x * dpi, opts.y * dpi)
            .pre_scale(opts.scale * dpi, opts.scale * dpi);

        // Coarse ellipsoid assembly for shadow
        self.assemble_ellipsoids(&skel, pose, false);
        if opts.shadow {
            self.draw_shadow(pixmap, pose, xf, hi_detail);
        }

        // Back FX layer (back orbiting stars, purr arcs, rear paw impact)
        if opts.fx {
            draw_fx_layer(pixmap, pose, &skel, FxLayer::Back, xf, None, None);
        }

        // Upgrade ellipsoid assembly for high-DPI LOD
        if hi_detail {
            self.assemble_ellipsoids(&skel, pose, true);
        }
        self.compute_support(dir_step);
        self.build_sdf(eff_scale, dir_step, &skel, pose);

        let full = [0, 0, self.gw - 1, self.gh - 1];

        let is_shiba = opts.coat == ProceduralCoat::Pidan;
        // Sticker outline (`#F6F6F3`, iso = +3.1 for cats, sleeker +2.35 for Pidan, smooth passes)
        if opts.outline {
            let outline_c = Self::extract_contours(
                &mut self.ms_edges,
                &self.fused_sdf,
                self.gw,
                self.gh,
                self.gx0,
                self.gy0,
                self.gstep,
                if is_shiba {
                    2.35
                } else {
                    OUTLINE_OFFSET as f32
                },
                if is_shiba { 8 } else { 6 },
                full,
            );
            if let Some(path) = Self::contours_to_path(&outline_c) {
                let mut paint = Paint::default();
                paint.set_color(rgba(STICKER_RGBA));
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
            }
        }

        // Fur silhouette (`iso = 0.0`, 4 smoothing passes for Shiba silky curves, 1 for cats)
        let fur_c = Self::extract_contours(
            &mut self.ms_edges,
            &self.fused_sdf,
            self.gw,
            self.gh,
            self.gx0,
            self.gy0,
            self.gstep,
            0.0,
            if is_shiba { 4 } else { 1 },
            full,
        );
        let fur_path = Self::contours_to_path(&fur_c);
        if let Some(path) = &fur_path {
            let mut paint = Paint::default();
            paint.set_color(rgba(palette.fur));
            paint.anti_alias = true;
            pixmap.fill_path(path, &paint, FillRule::Winding, xf, None);
        }

        // Clipped 3D surface coat patterns (Orange tabby stripes / Tuxedo bib / Calico patches / Pidan Urajiro)
        if let Some(path) = &fur_path {
            let needs_pattern = palette.stripe.is_some()
                || matches!(
                    opts.coat,
                    ProceduralCoat::Tuxedo | ProceduralCoat::Calico | ProceduralCoat::Pidan
                );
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
                    if let Some(stripe_col) = palette.stripe {
                        self.draw_orange_stripes(
                            pixmap, &skel, pose, stripe_col, hi_detail, xf, mask,
                        );
                    } else if opts.coat == ProceduralCoat::Tuxedo {
                        self.draw_tuxedo_markings(pixmap, &skel, xf, mask);
                    } else if opts.coat == ProceduralCoat::Calico {
                        self.draw_calico_patches(pixmap, &skel, xf, mask);
                    } else if opts.coat == ProceduralCoat::Pidan {
                        self.draw_pidan_markings(pixmap, &skel, xf, mask);
                    }
                }
                self.clip_mask = mask_opt;
            }
        }

        // 3D skull facial decals (cats stay pixel-identical; Pidan adds creases/scarf beneath face)
        if opts.coat == ProceduralCoat::Pidan {
            if opts.rim {
                self.draw_internal_creases(pixmap, eff_scale, &skel, palette.rim, xf);
            }
            self.draw_pidan_scarf(pixmap, &skel, pose, opts.outline, xf);
            draw_shiba_face_decals(
                pixmap,
                &skel,
                pose,
                &palette,
                eff_scale,
                hi_detail,
                xf,
                |x, y, excl| self.depth_at(x, y, excl),
            );
        } else {
            draw_face_decals(
                pixmap,
                &skel,
                pose,
                &palette,
                eff_scale,
                hi_detail,
                xf,
                |x, y, excl| self.depth_at(x, y, excl),
            );
            // Depth-tested tapered internal depth creases
            if opts.rim {
                self.draw_internal_creases(pixmap, eff_scale, &skel, palette.rim, xf);
            }
        }

        // Front FX layer (front orbiting stars, Zzz, amber hearts, front paw impact, boiling speech bubble)
        if opts.fx {
            let rig_view = opts.view_bounds.map(|[vx0, vy0, vx1, vy1]| {
                [
                    ((vx0 - opts.x) / opts.scale) as f64,
                    ((vy0 - opts.y) / opts.scale) as f64,
                    ((vx1 - opts.x) / opts.scale) as f64,
                    ((vy1 - opts.y) / opts.scale) as f64,
                ]
            });
            let bubble_word = if opts.coat == ProceduralCoat::Pidan {
                let loud = pose.fx.loud > 0.5;
                Some(match (opts.bubble_zh, loud) {
                    (true, true) => "汪!",
                    (true, false) => "汪",
                    (false, true) => "WOOF!",
                    (false, false) => "WOOF",
                })
            } else {
                None
            };
            draw_fx_layer(
                pixmap,
                pose,
                &skel,
                FxLayer::Front,
                xf,
                rig_view,
                bubble_word,
            );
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
