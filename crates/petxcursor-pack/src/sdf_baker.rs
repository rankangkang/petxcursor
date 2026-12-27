use petxcursor_core::state_machine::PetAction;
use std::f32::consts::PI;

const CAM_SIN: f32 = 0.42;
const CAM_COS: f32 = 0.9075;

#[derive(Debug, Clone, Copy, Default)]
struct V2 {
    x: f32,
    y: f32,
}

impl V2 {
    #[inline]
    const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    #[inline]
    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y
    }
    #[inline]
    fn cross(self, o: Self) -> f32 {
        self.x * o.y - self.y * o.x
    }
    #[inline]
    fn len_sq(self) -> f32 {
        self.x * self.x + self.y * self.y
    }
    #[inline]
    fn len(self) -> f32 {
        self.len_sq().sqrt()
    }
    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y)
    }
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y)
    }
    #[inline]
    fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s)
    }
    #[inline]
    fn mix(self, o: Self, t: f32) -> Self {
        Self::new(self.x + (o.x - self.x) * t, self.y + (o.y - self.y) * t)
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct V3 {
    x: f32,
    y: f32,
    z: f32,
}

impl V3 {
    #[inline]
    const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    #[inline]
    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline]
    fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    #[inline]
    fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
    #[inline]
    fn norm(self) -> Self {
        let l = self.len();
        if l > 1e-6 {
            self.mul(1.0 / l)
        } else {
            Self::new(0.0, 0.0, 1.0)
        }
    }
    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    #[inline]
    fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
    #[inline]
    fn mix(self, o: Self, t: f32) -> Self {
        Self::new(
            self.x + (o.x - self.x) * t,
            self.y + (o.y - self.y) * t,
            self.z + (o.z - self.z) * t,
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Rgb {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Rgb {
    pub const fn from_u8(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
        }
    }
    #[inline]
    fn mix(self, o: Self, t: f32) -> Self {
        let c = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (o.r - self.r) * c,
            g: self.g + (o.g - self.g) * c,
            b: self.b + (o.b - self.b) * c,
        }
    }
    #[inline]
    fn mul_rgb(self, o: Self) -> Self {
        Self {
            r: self.r * o.r,
            g: self.g * o.g,
            b: self.b * o.b,
        }
    }
    #[inline]
    fn scale(self, s: f32) -> Self {
        Self {
            r: self.r * s,
            g: self.g * s,
            b: self.b * s,
        }
    }
    #[inline]
    fn luma(self) -> f32 {
        0.299 * self.r + 0.587 * self.g + 0.114 * self.b
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoatPattern {
    Solid,
    Tabby,
    Tuxedo,
    Calico,
    ShibaBlackTan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CatAccessory {
    None,
    BowTie,
    RedScarf,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CatStyle {
    pub pattern: CoatPattern,
    pub fur_primary: Rgb,
    pub fur_secondary: Rgb,
    pub fur_tertiary: Rgb,
    pub belly_tint: Option<Rgb>,
    pub eye_iris: Rgb,
    pub eye_pupil: Rgb,
    pub pupil_ratio: f32,
    pub eye_scale: f32,
    pub inner_ear: Rgb,
    pub nose_color: Option<Rgb>,
    pub outline: Rgb,
    pub outline_width: f32,
    pub accessory: CatAccessory,
    pub accessory_color: Rgb,
    pub chub: f32,
}

impl CatStyle {
    /// Sleek velvety jet-black cat with luminous golden-amber eyes and subtle warm-rose inner ears.
    pub const fn midnight_black() -> Self {
        Self {
            pattern: CoatPattern::Solid,
            fur_primary: Rgb::from_u8(14, 15, 20),
            fur_secondary: Rgb::from_u8(36, 38, 46),
            fur_tertiary: Rgb::from_u8(26, 28, 36),
            belly_tint: None,
            eye_iris: Rgb::from_u8(244, 194, 58),
            eye_pupil: Rgb::from_u8(10, 10, 14),
            pupil_ratio: 0.66,
            eye_scale: 1.08,
            inner_ear: Rgb::from_u8(122, 72, 84),
            nose_color: None,
            outline: Rgb::from_u8(251, 251, 248),
            outline_width: 3.1,
            accessory: CatAccessory::None,
            accessory_color: Rgb::from_u8(216, 58, 52),
            chub: 1.03,
        }
    }

    /// Warm ginger tabby with organic dorsal stripes, creamy belly highlights, soft peach ears, and glossy dark eyes.
    pub const fn marmalade_orange() -> Self {
        Self {
            pattern: CoatPattern::Tabby,
            fur_primary: Rgb::from_u8(242, 142, 46),
            fur_secondary: Rgb::from_u8(186, 82, 24),
            fur_tertiary: Rgb::from_u8(253, 228, 190),
            belly_tint: Some(Rgb::from_u8(253, 234, 204)),
            eye_iris: Rgb::from_u8(255, 255, 252),
            eye_pupil: Rgb::from_u8(26, 17, 14),
            pupil_ratio: 0.78,
            eye_scale: 1.10,
            inner_ear: Rgb::from_u8(248, 176, 136),
            nose_color: Some(Rgb::from_u8(236, 126, 128)),
            outline: Rgb::from_u8(251, 251, 248),
            outline_width: 3.1,
            accessory: CatAccessory::None,
            accessory_color: Rgb::from_u8(216, 58, 52),
            chub: 1.05,
        }
    }

    /// Classic tuxedo cat with snowy bib/paws, emerald-green eyes, pink nose, and ruby bow tie.
    pub const fn tuxedo() -> Self {
        Self {
            pattern: CoatPattern::Tuxedo,
            fur_primary: Rgb::from_u8(24, 26, 33),
            fur_secondary: Rgb::from_u8(250, 248, 244),
            fur_tertiary: Rgb::from_u8(250, 248, 244),
            belly_tint: None,
            eye_iris: Rgb::from_u8(126, 202, 86),
            eye_pupil: Rgb::from_u8(14, 15, 18),
            pupil_ratio: 0.68,
            eye_scale: 1.04,
            inner_ear: Rgb::from_u8(236, 162, 168),
            nose_color: Some(Rgb::from_u8(238, 146, 154)),
            outline: Rgb::from_u8(248, 249, 251),
            outline_width: 3.1,
            accessory: CatAccessory::BowTie,
            accessory_color: Rgb::from_u8(214, 56, 50),
            chub: 1.02,
        }
    }

    /// Soft cream calico cat with warm ginger and dark cocoa patches and serene sage eyes.
    pub const fn calico() -> Self {
        Self {
            pattern: CoatPattern::Calico,
            fur_primary: Rgb::from_u8(252, 245, 234),
            fur_secondary: Rgb::from_u8(234, 136, 54),
            fur_tertiary: Rgb::from_u8(62, 44, 38),
            belly_tint: None,
            eye_iris: Rgb::from_u8(94, 164, 108),
            eye_pupil: Rgb::from_u8(22, 17, 15),
            pupil_ratio: 0.72,
            eye_scale: 1.04,
            inner_ear: Rgb::from_u8(244, 176, 168),
            nose_color: Some(Rgb::from_u8(238, 138, 144)),
            outline: Rgb::from_u8(248, 245, 240),
            outline_width: 3.1,
            accessory: CatAccessory::None,
            accessory_color: Rgb::from_u8(216, 58, 52),
            chub: 1.05,
        }
    }

    /// Black-and-tan Mameshiba (`皮蛋` / `Pidan`) with cream Urajiro markings, twin bean eyebrows, and red knitted scarf.
    pub const fn pidan() -> Self {
        Self {
            pattern: CoatPattern::ShibaBlackTan,
            fur_primary: Rgb::from_u8(22, 22, 26),
            fur_secondary: Rgb::from_u8(235, 219, 195),
            fur_tertiary: Rgb::from_u8(212, 169, 126),
            belly_tint: Some(Rgb::from_u8(235, 219, 195)),
            eye_iris: Rgb::from_u8(16, 15, 20),
            eye_pupil: Rgb::from_u8(245, 245, 250),
            pupil_ratio: 0.35,
            eye_scale: 1.06,
            inner_ear: Rgb::from_u8(233, 214, 186),
            nose_color: Some(Rgb::from_u8(18, 17, 21)),
            outline: Rgb::from_u8(248, 248, 245),
            outline_width: 3.1,
            accessory: CatAccessory::RedScarf,
            accessory_color: Rgb::from_u8(200, 30, 68),
            chub: 1.08,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BodyPart {
    Torso,
    Neck,
    Head,
    ForeUpper,
    ForeLower,
    HindUpper,
    HindLower,
    Paw,
    Ear,
    Tail,
    Accessory,
    AccessoryAccent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EyeExpression {
    Open,
    Blink,
    Sleep,
    Happy,
    Dizzy,
}

/// Precomputed 2D uneven-capsule primitive projected from the 3D articulated cat skeleton.
#[derive(Debug, Clone, Copy)]
struct CapsulePrim {
    a: V2,
    b: V2,
    ba: V2,
    ba_len_sq: f32,
    ba_len: f32,
    dir: V2,
    za: f32,
    zb: f32,
    ra: f32,
    rb: f32,
    cone_sin: f32,
    cone_cos: f32,
    degenerate: bool,
    up_view: V3,
    blend_k: f32,
    part: BodyPart,
    t0: f32,
    t1: f32,
    ear_side: f32,
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

impl CapsulePrim {
    #[allow(clippy::too_many_arguments)]
    fn new(
        a: V2,
        za: f32,
        ra: f32,
        b: V2,
        zb: f32,
        rb: f32,
        up_view: V3,
        blend_k: f32,
        part: BodyPart,
        t0: f32,
        t1: f32,
        ear_side: f32,
    ) -> Self {
        let ba = b.sub(a);
        let ba_len_sq = ba.len_sq();
        let dr = ra - rb;
        let degenerate = ba_len_sq <= dr * dr + 1e-4;
        let ba_len = ba_len_sq.sqrt().max(1e-5);
        let dir = ba.mul(1.0 / ba_len);
        let cone_sin = if degenerate {
            0.0
        } else {
            (dr / ba_len).clamp(-0.9999, 0.9999)
        };
        let cone_cos = (1.0 - cone_sin * cone_sin).max(0.0).sqrt();
        let pad = blend_k + 8.0;
        let r_max = ra.max(rb) + pad;
        Self {
            a,
            b,
            ba,
            ba_len_sq: ba_len_sq.max(1e-4),
            ba_len,
            dir,
            za,
            zb,
            ra,
            rb,
            cone_sin,
            cone_cos,
            degenerate,
            up_view,
            blend_k,
            part,
            t0,
            t1,
            ear_side,
            min_x: a.x.min(b.x) - r_max,
            max_x: a.x.max(b.x) + r_max,
            min_y: a.y.min(b.y) - r_max,
            max_y: a.y.max(b.y) + r_max,
        }
    }

    /// Exact signed distance to a 2D uneven capsule (rounded cone).
    #[inline]
    fn sd(&self, p: V2) -> f32 {
        let q = p.sub(self.a);
        if self.degenerate {
            let da = q.len() - self.ra;
            let db = p.sub(self.b).len() - self.rb;
            return da.min(db);
        }
        let wx = self.dir.cross(q).abs();
        let wy = self.dir.dot(q);
        let k = -wx * self.cone_sin + wy * self.cone_cos;
        if k < 0.0 {
            (wx * wx + wy * wy).sqrt() - self.ra
        } else if k > self.cone_cos * self.ba_len {
            let dy = wy - self.ba_len;
            (wx * wx + dy * dy).sqrt() - self.rb
        } else {
            wx * self.cone_cos + wy * self.cone_sin - self.ra
        }
    }
}

/// 3D articulated cat skeleton pose in local units (ground plane at z = 0, +X forward, +Y left, +Z up).
#[derive(Debug, Clone, Copy)]
struct SkeletonPose {
    hip: V3,
    chest: V3,
    hip_r: f32,
    chest_r: f32,
    head: V3,
    head_yaw: f32,
    head_pitch: f32,
    head_roll: f32,
    ear_back: f32,
    tuck: f32,
    fl: V3,
    fr: V3,
    hl: V3,
    hr: V3,
    tail_offset: V3,
    tail_elev: f32,
    tail_yaw: f32,
    tail_curl: f32,
    tail_side_curl: f32,
    tail_wave: f32,
    roll_x: f32,
    roll_y: f32,
    squash: f32,
    lift: f32,
    eye_expr: EyeExpression,
    eye_open: f32,
    anim_time: f32,
}

impl Default for SkeletonPose {
    fn default() -> Self {
        Self {
            hip: V3::new(-16.0, 0.0, 24.5),
            chest: V3::new(15.0, 0.0, 27.5),
            hip_r: 15.6,
            chest_r: 14.6,
            head: V3::new(26.0, 0.0, 46.5),
            head_yaw: -0.22,
            head_pitch: -0.04,
            head_roll: 0.0,
            ear_back: 0.0,
            tuck: 0.0,
            fl: V3::new(16.0, 7.6, 6.2),
            fr: V3::new(16.0, -7.6, 6.2),
            hl: V3::new(-16.0, 8.4, 6.2),
            hr: V3::new(-16.0, -8.4, 6.2),
            tail_offset: V3::new(-10.5, 0.0, 5.5),
            tail_elev: 0.62,
            tail_yaw: 0.0,
            tail_curl: 0.24,
            tail_side_curl: 0.0,
            tail_wave: 0.18,
            roll_x: 0.0,
            roll_y: 0.0,
            squash: 0.0,
            lift: 0.0,
            eye_expr: EyeExpression::Open,
            eye_open: 1.0,
            anim_time: 0.0,
        }
    }
}

struct BakedScene {
    prims: Vec<CapsulePrim>,
    head_center: V2,
    head_radius: f32,
    head_fwd: V3,
    head_left: V3,
    head_up: V3,
    style: CatStyle,
    crease_color: Rgb,
    eye_expr: EyeExpression,
    eye_open: f32,
    anim_time: f32,
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

/// Evaluates an original 3D cat pose for any of our 10 built-in animation states.
fn pose_for_action(action: PetAction, phase: f32, frame_idx: u32) -> SkeletonPose {
    let tau = phase * 2.0 * PI;
    let mut p = SkeletonPose {
        anim_time: phase * 2.0,
        ..SkeletonPose::default()
    };

    match action {
        PetAction::Idle => {
            let breath = tau.sin();
            p.chest.z += breath * 1.1;
            p.head.z += breath * 1.3;
            p.head_yaw = -0.22 + (tau * 0.5).sin() * 0.06;
            p.head_roll = breath * 0.03;
            p.tail_elev = 0.68 + breath * 0.06;
            p.tail_curl = 0.24;
            p.tail_wave = 0.22;
            p.tail_yaw = tau.sin() * 0.18;
            if frame_idx == 4 {
                p.eye_expr = EyeExpression::Blink;
                p.eye_open = 0.12;
            }
        }
        PetAction::Walk => {
            let s = tau.sin();
            let c = tau.cos();
            let bob = (tau * 2.0).sin() * 2.2;
            let stride = 12.0;
            let lift_a = (-c).max(0.0) * 9.0;
            let lift_b = c.max(0.0) * 9.0;

            p.hip = V3::new(-16.5, 0.0, 25.0 + bob * 0.65);
            p.chest = V3::new(16.0, 0.0, 28.5 + bob);
            p.head = V3::new(28.0, 0.0, 46.5 + bob * 1.15);
            p.head_yaw = -0.22 + s * 0.06;
            p.head_pitch = -0.06 + c * 0.05;
            p.ear_back = 0.06;

            p.fl = V3::new(16.0 + s * stride, 7.6, 6.2 + lift_a);
            p.fr = V3::new(16.0 - s * stride, -7.6, 6.2 + lift_b);
            p.hl = V3::new(-16.0 - s * stride, 8.4, 6.2 + lift_b);
            p.hr = V3::new(-16.0 + s * stride, -8.4, 6.2 + lift_a);

            p.tail_elev = 0.85;
            p.tail_curl = 0.18;
            p.tail_yaw = c * 0.26;
            p.tail_wave = 0.25;
        }
        PetAction::Run => {
            let s = tau.sin();
            let c = tau.cos();
            let hop = (c * 0.5 + 0.5) * 9.5;
            let reach = s * 17.5;

            p.hip = V3::new(-20.0 - s * 3.0, 0.0, 25.0 + hop * 0.8);
            p.chest = V3::new(19.0 + s * 3.0, 0.0, 27.5 + hop);
            p.hip_r = 14.8;
            p.chest_r = 14.2;
            p.head = V3::new(33.0 + s * 2.5, 0.0, 42.5 + hop * 0.85);
            p.head_yaw = -0.18;
            p.head_pitch = -0.10 + c * 0.08;
            p.ear_back = 0.40;
            p.squash = -s * 0.05;

            let front_lift = s.max(0.0) * 11.0 + 3.0;
            let back_lift = (-s).max(0.0) * 11.0 + 3.0;
            p.fl = V3::new(20.0 + reach, 7.2, 6.2 + front_lift);
            p.fr = V3::new(15.0 + reach * 0.85, -7.2, 6.2 + front_lift * 0.85);
            p.hl = V3::new(-20.0 - reach, 8.0, 6.2 + back_lift);
            p.hr = V3::new(-15.0 - reach * 0.85, -8.0, 6.2 + back_lift * 0.85);

            p.tail_elev = 0.22 + c * 0.12;
            p.tail_curl = 0.10;
            p.tail_wave = 0.32;
        }
        PetAction::Sit => {
            let breath = tau.sin();
            p.hip = V3::new(-11.0, 0.0, 17.5);
            p.chest = V3::new(7.5, 0.0, 32.0 + breath * 0.8);
            p.hip_r = 18.2;
            p.chest_r = 14.6;
            p.head = V3::new(15.5, 0.0, 52.5 + breath * 1.1);
            p.head_yaw = -0.26 + breath * 0.04;
            p.head_pitch = -0.05;
            p.head_roll = breath * 0.04;

            p.fl = V3::new(14.0, 6.2, 6.0);
            p.fr = V3::new(14.0, -6.2, 6.0);
            p.hl = V3::new(-9.0, 10.5, 6.2);
            p.hr = V3::new(-9.0, -10.5, 6.2);

            p.tail_offset = V3::new(-11.0, 0.0, -4.0);
            p.tail_elev = 0.15;
            p.tail_yaw = -0.55 + tau.sin() * 0.28;
            p.tail_curl = 0.34;
            p.tail_side_curl = -0.22;
            p.tail_wave = 0.22;

            if frame_idx == 3 {
                p.eye_expr = EyeExpression::Blink;
                p.eye_open = 0.15;
            }
        }
        PetAction::Stretch => {
            // Iconic adorable downward-dog cat stretch!
            let s = (phase * PI).sin();
            p.hip = V3::new(-19.0, 0.0, 26.5 + s * 4.5);
            p.chest = V3::new(14.0, 0.0, 17.5 - s * 4.2);
            p.hip_r = 16.0;
            p.chest_r = 13.8;
            p.head = V3::new(26.0 + s * 3.0, 0.0, 31.0 - s * 3.8);
            p.head_yaw = -0.20;
            p.head_pitch = 0.18 * s;
            p.ear_back = 0.12 * s;

            p.fl = V3::new(29.0 + s * 10.5, 6.8, 5.8);
            p.fr = V3::new(28.0 + s * 9.5, -6.8, 5.8);
            p.hl = V3::new(-21.0, 8.2, 6.2);
            p.hr = V3::new(-21.0, -8.2, 6.2);

            p.tail_offset = V3::new(-9.0, 0.0, 6.5);
            p.tail_elev = 0.88 + s * 0.12;
            p.tail_curl = 0.30;
            p.tail_wave = 0.12;
            if s > 0.7 {
                p.eye_expr = EyeExpression::Happy;
            }
        }
        PetAction::Sleep => {
            let breath = tau.sin();
            p.hip = V3::new(-11.0, 2.0, 15.0 + breath * 0.7);
            p.chest = V3::new(11.0, -1.0, 16.0 + breath * 0.9);
            p.hip_r = 18.2 + breath * 0.6;
            p.chest_r = 16.8 + breath * 0.5;
            p.head = V3::new(20.5, -5.0, 23.0 + breath * 0.6);
            p.head_yaw = -0.42;
            p.head_pitch = -0.26;
            p.head_roll = 0.14;
            p.ear_back = 0.28;
            p.tuck = 0.35;

            p.fl = V3::new(18.0, 4.5, 5.5);
            p.fr = V3::new(16.0, -7.0, 5.5);
            p.hl = V3::new(-10.0, 8.5, 5.5);
            p.hr = V3::new(-10.0, -8.5, 5.5);

            p.tail_offset = V3::new(-11.0, 2.0, -4.5);
            p.tail_elev = -0.10;
            p.tail_yaw = -0.95;
            p.tail_curl = 0.04;
            p.tail_side_curl = -0.48;
            p.tail_wave = 0.04;
            p.eye_expr = EyeExpression::Sleep;
            p.eye_open = 0.0;
        }
        PetAction::PawLeft | PetAction::PawRight => {
            let tap = (phase * PI).sin();
            p.hip = V3::new(-14.5, 0.0, 21.5);
            p.chest = V3::new(14.5 + tap * 4.5, 0.0, 28.0 + tap * 3.0);
            p.head = V3::new(25.0 + tap * 5.0, 0.0, 47.0 + tap * 2.0);
            p.head_yaw = if action == PetAction::PawLeft {
                -0.14
            } else {
                -0.30
            };
            p.head_pitch = -0.14 * tap;
            p.ear_back = 0.05;

            if action == PetAction::PawLeft {
                p.fl = V3::new(18.0 + tap * 24.0, 7.0 - tap * 2.5, 7.5 + tap * 14.0);
                p.fr = V3::new(14.0, -7.5, 6.2);
            } else {
                p.fl = V3::new(14.0, 7.5, 6.2);
                p.fr = V3::new(18.0 + tap * 24.0, -7.0 + tap * 2.5, 7.5 + tap * 14.0);
            }
            p.hl = V3::new(-15.5, 8.2, 6.2);
            p.hr = V3::new(-15.5, -8.2, 6.2);

            p.tail_elev = 0.85 + tap * 0.18;
            p.tail_curl = 0.28;
            p.tail_wave = 0.25;
        }
        PetAction::Purr => {
            let sway = tau.sin();
            p.hip = V3::new(-11.0, sway * 1.8, 18.0);
            p.chest = V3::new(9.5, sway * 2.4, 30.5 + sway.abs() * 1.5);
            p.hip_r = 17.8;
            p.chest_r = 15.2;
            p.head = V3::new(19.0, sway * 3.0, 50.0 + sway.abs() * 1.8);
            p.head_yaw = -0.26 + sway * 0.16;
            p.head_pitch = 0.06;
            p.head_roll = sway * 0.14;
            p.ear_back = -0.04;

            p.fl = V3::new(15.0, 6.5, 6.0);
            p.fr = V3::new(15.0, -6.5, 6.0);
            p.hl = V3::new(-10.0, 9.5, 6.2);
            p.hr = V3::new(-10.0, -9.5, 6.2);

            p.tail_offset = V3::new(-10.5, 0.0, 2.0);
            p.tail_elev = 0.86;
            p.tail_curl = 0.36;
            p.tail_yaw = sway * 0.42;
            p.tail_wave = 0.30;
            p.eye_expr = EyeExpression::Happy;
        }
        PetAction::Fall => {
            let wobble = (tau * 1.5).sin();
            let roll = (phase * PI).sin();
            p.hip = V3::new(-13.0, 0.0, 21.0);
            p.chest = V3::new(14.0, 0.0, 24.0);
            p.head = V3::new(25.0, 0.0, 41.0);
            p.head_yaw = -0.24 + wobble * 0.12;
            p.head_pitch = -0.08;
            p.head_roll = 0.28 + wobble * 0.16;
            p.ear_back = 0.48;
            p.roll_x = 0.48 * roll + wobble * 0.14;
            p.roll_y = -0.22 * roll;
            p.lift = 2.0 + roll * 4.0;

            p.fl = V3::new(19.0, 12.5, 9.0 + roll * 7.0);
            p.fr = V3::new(17.0, -11.5, 7.0 + roll * 4.0);
            p.hl = V3::new(-16.0, 12.5, 9.5 + roll * 6.0);
            p.hr = V3::new(-15.0, -11.0, 6.8 + roll * 3.0);

            p.tail_elev = 0.42;
            p.tail_curl = 0.35;
            p.tail_yaw = wobble * 0.45;
            p.tail_wave = 0.45;
            p.eye_expr = EyeExpression::Dizzy;
        }
        _ => {}
    }

    p
}

/// Projects a 3D skeleton pose into 2D screen-space capsule primitives ready for SDF evaluation.
fn build_scene(
    pose: SkeletonPose,
    style: CatStyle,
    heading: f32,
    origin: V2,
    unit_scale: f32,
) -> BakedScene {
    let ch = heading.cos();
    let sh = heading.sin();
    let cx = pose.roll_x.cos();
    let sx = pose.roll_x.sin();
    let cy = pose.roll_y.cos();
    let sy = pose.roll_y.sin();
    let rolling = pose.roll_x.abs() > 0.01 || pose.roll_y.abs() > 0.01;
    let pivot_z = 22.0;

    let rot = |v: V3| -> V3 {
        if !rolling {
            return v;
        }
        let a = V3::new(v.x * cy + v.z * sy, v.y, -v.x * sy + v.z * cy);
        V3::new(a.x, a.y * cx - a.z * sx, a.y * sx + a.z * cx)
    };

    let to_world = |pt: V3| -> V3 {
        let mut q = pt;
        q.z -= pivot_z;
        q = rot(q);
        q.z += pivot_z;
        q.x *= 1.0 - pose.squash * 0.45;
        q.y *= 1.0 - pose.squash * 0.45;
        q.z = q.z * (1.0 + pose.squash) + pose.lift;
        V3::new(q.x * ch - q.y * sh, q.x * sh + q.y * ch, q.z)
    };

    let to_view_dir = |d: V3| -> V3 {
        let q = rot(d);
        let w = V3::new(q.x * ch - q.y * sh, q.x * sh + q.y * ch, q.z);
        // Screen Y points DOWN, so invert Y component relative to +Z up.
        V3::new(
            w.x,
            -(w.y * CAM_SIN + w.z * CAM_COS),
            -w.y * CAM_COS + w.z * CAM_SIN,
        )
        .norm()
    };

    let proj = |w: V3| -> (V2, f32) {
        let sx_px = origin.x + w.x * unit_scale;
        let sy_px = origin.y - (w.y * CAM_SIN + w.z * CAM_COS) * unit_scale;
        let depth = (-w.y * CAM_COS + w.z * CAM_SIN) * unit_scale;
        (V2::new(sx_px, sy_px), depth)
    };

    let mut prims = Vec::with_capacity(34);
    let mut push_prim = |a: V3,
                         ra: f32,
                         b: V3,
                         rb: f32,
                         part: BodyPart,
                         blend_k: f32,
                         up: V3,
                         t0: f32,
                         t1: f32,
                         ear_side: f32| {
        let (pa, za) = proj(to_world(a));
        let (pb, zb) = proj(to_world(b));
        prims.push(CapsulePrim::new(
            pa,
            za,
            ra * unit_scale,
            pb,
            zb,
            rb * unit_scale,
            to_view_dir(up),
            blend_k * unit_scale,
            part,
            t0,
            t1,
            ear_side,
        ));
    };

    // 1. Plump torso
    let spine = pose.chest.sub(pose.hip).norm();
    let dorsal = V3::new(-spine.z, 0.0, spine.x + 0.001).norm();
    let hr = pose.hip_r * style.chub;
    let cr = pose.chest_r * style.chub;
    push_prim(
        pose.hip,
        hr,
        pose.chest,
        cr,
        BodyPart::Torso,
        0.0,
        dorsal,
        0.0,
        1.0,
        0.0,
    );

    // 2. Head basis & neck
    let cyaw = pose.head_yaw.cos();
    let syaw = pose.head_yaw.sin();
    let cp = pose.head_pitch.cos();
    let sp = pose.head_pitch.sin();
    let croll = pose.head_roll.cos();
    let sroll = pose.head_roll.sin();
    let fwd = V3::new(cyaw * cp, syaw * cp, sp).norm();
    let left0 = V3::new(-syaw, cyaw, 0.0);
    let up0 = fwd.cross(left0).norm();
    let left = left0.mul(croll).add(up0.mul(sroll)).norm();
    let up = up0.mul(croll).sub(left0.mul(sroll)).norm();

    let head_scale = 1.12;
    let head_pt = |f: f32, l: f32, u: f32| -> V3 {
        pose.head
            .add(fwd.mul(f).add(left.mul(l)).add(up.mul(u)).mul(head_scale))
    };

    let neck_end = pose.chest.mix(pose.head, 0.58);
    push_prim(
        pose.chest,
        cr * 0.92,
        neck_end,
        13.2 * head_scale,
        BodyPart::Neck,
        9.0,
        dorsal,
        0.0,
        1.0,
        0.0,
    );
    push_prim(
        head_pt(-1.5, 0.0, 2.0),
        18.2 * head_scale,
        head_pt(3.0, 0.0, -3.0),
        16.2 * head_scale,
        BodyPart::Head,
        8.0,
        up,
        0.0,
        1.0,
        0.0,
    );

    // 3. Two plump kitten ears seamlessly blended into the head
    for side in [1.0_f32, -1.0] {
        let back = pose.ear_back;
        let tall = (21.0 - 5.0 * back) * (1.0 - pose.tuck * 0.52);
        let base = head_pt(-2.0, side * 9.2, 7.5);
        let mid = head_pt(
            -2.5 - 3.6 * back,
            side * (11.2 + 1.8 * back),
            9.2 + tall * 0.5,
        );
        let tip = head_pt(-3.8 - 9.5 * back, side * (12.8 + 5.0 * back), 9.2 + tall);
        push_prim(
            base,
            10.8,
            mid,
            7.2,
            BodyPart::Ear,
            6.2,
            fwd,
            0.0,
            0.5,
            side,
        );
        push_prim(
            mid,
            7.2,
            tip,
            2.1 + pose.tuck * 2.4,
            BodyPart::Ear,
            4.8,
            fwd,
            0.5,
            1.0,
            side,
        );
    }

    // 4. Four articulated legs & soft paws
    let mut push_leg = |root: V3, paw: V3, front: bool| {
        let bend = if front { -2.2 } else { 4.0 };
        let knee = root.mix(paw, 0.52).add(V3::new(bend, 0.0, 0.0));
        let foot = paw.add(V3::new(3.2, 0.0, 0.0));
        let (upper_p, lower_p) = if front {
            (BodyPart::ForeUpper, BodyPart::ForeLower)
        } else {
            (BodyPart::HindUpper, BodyPart::HindLower)
        };
        push_prim(
            root,
            if front { 8.0 } else { 9.3 },
            knee,
            6.6,
            upper_p,
            6.0,
            V3::new(0.0, 0.0, 1.0),
            0.0,
            0.5,
            0.0,
        );
        push_prim(
            knee,
            6.6,
            paw,
            5.9,
            lower_p,
            4.0,
            V3::new(0.0, 0.0, 1.0),
            0.5,
            1.0,
            0.0,
        );
        push_prim(
            paw,
            6.1,
            foot,
            5.9,
            BodyPart::Paw,
            2.0,
            V3::new(0.0, 0.0, 1.0),
            0.0,
            1.0,
            0.0,
        );
    };
    push_leg(pose.chest.add(V3::new(0.0, 6.0, -3.0)), pose.fl, true);
    push_leg(pose.chest.add(V3::new(0.0, -6.0, -3.0)), pose.fr, true);
    push_leg(pose.hip.add(V3::new(-1.0, 7.0, -3.0)), pose.hl, false);
    push_leg(pose.hip.add(V3::new(-1.0, -7.0, -3.0)), pose.hr, false);

    // 5. Fluid 12-segment curved tapered tail
    let tail_segs = 12usize;
    let tail_len = 58.0 * (1.0 - pose.tuck * 0.45);
    let seg_len = tail_len / (tail_segs as f32);
    let mut tp = pose.hip.add(pose.tail_offset);
    let mut elev = pose.tail_elev;
    let mut yaw = pose.tail_yaw;
    for i in 0..tail_segs {
        let dir = V3::new(-elev.cos() * yaw.cos(), elev.cos() * yaw.sin(), elev.sin());
        let mut next = tp.add(dir.mul(seg_len));
        if !rolling {
            next.z = next.z.max(4.8);
        }
        let t0 = i as f32 / tail_segs as f32;
        let t1 = (i + 1) as f32 / tail_segs as f32;
        let r0 = 5.4 - 2.3 * t0 + if i == 0 { 0.8 } else { 0.0 };
        let r1 = 5.4 - 2.3 * t1;
        push_prim(
            tp,
            r0,
            next,
            r1,
            BodyPart::Tail,
            if i == 0 { 7.0 } else { 1.6 },
            V3::new(-1.0, 0.0, 0.0),
            t0,
            t1,
            0.0,
        );
        tp = next;
        let u = i as f32 / (tail_segs - 1) as f32;
        let share = (7.0 / tail_segs as f32) * (0.55 + 0.9 * u);
        elev += pose.tail_curl * 1.15 * share;
        yaw +=
            (pose.tail_side_curl + pose.tail_wave * (pose.anim_time * 3.1 - u * 3.2).sin()) * share;
    }

    // 6. Optional bow tie collar accessory (e.g. Tuxedo cat)
    if style.accessory == CatAccessory::BowTie {
        let neck_mid = pose.chest.mix(pose.head, 0.42);
        let neck_dir = pose.head.sub(pose.chest).norm();
        let front_dir = V3::new(neck_dir.z, 0.0, -neck_dir.x + 0.001).norm();
        let r_collar = 12.6 * style.chub.max(head_scale);
        let mut prev = neck_mid.add(front_dir.mul(r_collar * 0.9));
        for i in 1..=8 {
            let a = (i as f32 / 8.0) * 2.0 * PI;
            let q = neck_mid.add(front_dir.mul(a.cos() * 0.9 * r_collar).add(V3::new(
                0.0,
                a.sin() * r_collar,
                0.0,
            )));
            push_prim(
                prev,
                2.5,
                q,
                2.5,
                BodyPart::Accessory,
                0.0,
                V3::new(0.0, 0.0, 1.0),
                0.0,
                1.0,
                0.0,
            );
            prev = q;
        }
        let center = neck_mid
            .add(front_dir.mul(r_collar + 2.4))
            .sub(neck_dir.mul(1.0));
        for side in [1.0_f32, -1.0] {
            push_prim(
                center.add(V3::new(0.0, side * 1.2, 0.0)),
                1.8,
                center
                    .add(V3::new(0.0, side * 8.2, 0.0))
                    .add(neck_dir.mul(0.5)),
                4.8,
                BodyPart::Accessory,
                0.0,
                V3::new(0.0, 0.0, 1.0),
                0.0,
                1.0,
                0.0,
            );
        }
        push_prim(
            center.add(front_dir.mul(1.8)),
            2.6,
            center.add(front_dir.mul(2.1)),
            2.5,
            BodyPart::AccessoryAccent,
            0.0,
            V3::new(0.0, 0.0, 1.0),
            0.0,
            1.0,
            0.0,
        );
    } else if style.accessory == CatAccessory::RedScarf {
        let neck_mid = pose.chest.mix(pose.head, 0.42);
        let neck_dir = pose.head.sub(pose.chest).norm();
        let front_dir = V3::new(neck_dir.z, 0.0, -neck_dir.x + 0.001).norm();
        let r_collar = 13.4 * style.chub.max(head_scale);
        let mut prev = neck_mid.add(front_dir.mul(r_collar * 0.92));
        for i in 1..=10 {
            let a = (i as f32 / 10.0) * 2.0 * PI;
            let q = neck_mid.add(front_dir.mul(a.cos() * 0.92 * r_collar).add(V3::new(
                0.0,
                a.sin() * r_collar,
                0.0,
            )));
            push_prim(
                prev,
                3.6,
                q,
                3.6,
                BodyPart::Accessory,
                0.0,
                V3::new(0.0, 0.0, 1.0),
                0.0,
                1.0,
                0.0,
            );
            prev = q;
        }
        let knot = neck_mid
            .add(front_dir.mul(r_collar + 2.0))
            .sub(neck_dir.mul(2.0));
        push_prim(
            knot.add(V3::new(0.0, -2.5, 0.0)),
            4.2,
            knot.add(V3::new(0.0, 2.5, 0.0)),
            4.2,
            BodyPart::Accessory,
            0.0,
            V3::new(0.0, 0.0, 1.0),
            0.0,
            1.0,
            0.0,
        );
        push_prim(
            knot.add(V3::new(0.0, -1.2, 0.0)),
            3.6,
            knot.add(V3::new(-4.0, -3.6, -12.0)),
            4.0,
            BodyPart::AccessoryAccent,
            0.0,
            V3::new(0.0, 0.0, 1.0),
            0.0,
            1.0,
            0.0,
        );
    }

    let (head_center, _) = proj(to_world(head_pt(1.2, 0.0, 0.0)));
    let head_radius = 19.2 * head_scale * unit_scale;

    let lum = style.fur_primary.luma();
    let crease_color = if lum < 0.25 {
        style.fur_primary.mix(Rgb::from_u8(255, 255, 255), 0.28)
    } else {
        style.fur_primary.scale(0.72)
    };

    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for q in &prims {
        min_x = min_x.min(q.min_x);
        max_x = max_x.max(q.max_x);
        min_y = min_y.min(q.min_y);
        max_y = max_y.max(q.max_y);
    }

    BakedScene {
        prims,
        head_center,
        head_radius,
        head_fwd: to_view_dir(fwd),
        head_left: to_view_dir(left),
        head_up: to_view_dir(up),
        style,
        crease_color,
        eye_expr: pose.eye_expr,
        eye_open: pose.eye_open,
        anim_time: pose.anim_time,
        min_x,
        max_x,
        min_y,
        max_y,
    }
}

/// Evaluates the SDF and shades a single 2D subpixel coordinate, returning premultiplied RGBA floats.
fn shade_pixel(p: V2, scene: &BakedScene, unit_scale: f32) -> ([f32; 4], bool) {
    let aa = (1.15 * unit_scale).max(0.85);
    let ow = scene.style.outline_width * unit_scale;

    let mut d_union = 1e4_f32;
    let mut best_z = -1e5_f32;
    let mut nearest_d = 1e4_f32;
    let mut win_idx = 0usize;
    let mut near_idx = 0usize;
    let mut win_t = 0.0_f32;
    let mut near_t = 0.0_f32;
    let mut win_nrm = V3::new(0.0, 0.0, 1.0);

    let mut d_head = 1e4_f32;
    let mut head_z = -1e5_f32;
    let mut d_leg = 1e4_f32;
    let mut leg_z = -1e5_f32;
    let mut d_ear_pos = 1e4_f32;
    let mut d_ear_neg = 1e4_f32;

    for (idx, q) in scene.prims.iter().enumerate() {
        // Fast AABB rejection for primitives far from `p`.
        if p.x < q.min_x || p.x > q.max_x || p.y < q.min_y || p.y > q.max_y {
            continue;
        }
        let d = q.sd(p);
        d_union = smin_poly(d_union, d, q.blend_k);

        let t = (p.sub(q.a).dot(q.ba) / q.ba_len_sq).clamp(0.0, 1.0);
        let r = q.ra + (q.rb - q.ra) * t;
        let z = q.za + (q.zb - q.za) * t;

        if d < nearest_d {
            nearest_d = d;
            near_idx = idx;
            near_t = t;
        }
        if d < 0.0 {
            let axis_pt = q.a.mix(q.b, t);
            let off = p.sub(axis_pt);
            let h = (r * r - off.len_sq()).max(0.0).sqrt();
            let surf_z = z + h;
            if surf_z > best_z {
                best_z = surf_z;
                win_idx = idx;
                win_t = t;
                let inv_r = 1.0 / r.max(1e-4);
                win_nrm = V3::new(off.x * inv_r, off.y * inv_r, h * inv_r);
            }
        }
        match q.part {
            BodyPart::Head => {
                if d < d_head {
                    d_head = d;
                    head_z = z;
                }
            }
            BodyPart::ForeLower | BodyPart::HindLower => {
                if d > 0.0 && d < d_leg {
                    d_leg = d;
                    leg_z = z;
                }
            }
            BodyPart::Ear => {
                if q.ear_side > 0.0 {
                    d_ear_pos = d_ear_pos.min(d);
                } else {
                    d_ear_neg = d_ear_neg.min(d);
                }
            }
            _ => {}
        }
    }

    // Outside the outer readability halo -> completely transparent!
    let halo_reach = ow + 3.2 * unit_scale;
    if d_union > halo_reach + aa {
        return ([0.0, 0.0, 0.0, 0.0], false);
    }

    if best_z < -9e4 {
        win_idx = near_idx;
        win_t = near_t;
    }

    let w = &scene.prims[win_idx];
    let bone_t = w.t0 + (w.t1 - w.t0) * win_t;
    let dorsal = win_nrm.dot(w.up_view);

    // 3D spherical head coordinates (f = forward, l = left, u = up).
    let hq = p.sub(scene.head_center).mul(1.0 / scene.head_radius);
    let hh = 1.0 - hq.len_sq();
    let hv = V3::new(hq.x, hq.y, hh.max(0.0).sqrt());
    let f = hv.dot(scene.head_fwd);
    let l = hv.dot(scene.head_left);
    let u = hv.dot(scene.head_up);
    let is_head = w.part == BodyPart::Head;

    let style = &scene.style;
    let mut col = style.fur_primary;
    let mut needs_ss = d_union.abs() < (ow + 2.5 * unit_scale);

    // Coat pattern shading
    match w.part {
        BodyPart::Accessory => {
            let lit = 0.86 + 0.14 * (-win_nrm.y + 0.7).clamp(0.0, 1.0);
            col = style.accessory_color.scale(lit);
        }
        BodyPart::AccessoryAccent => {
            let lit = 0.90 + 0.10 * (-win_nrm.y + 0.8).clamp(0.0, 1.0);
            col = Rgb::from_u8(252, 250, 245).scale(lit);
        }
        _ => {
            let mut m = 0.0_f32;
            match style.pattern {
                CoatPattern::Solid => {}
                CoatPattern::Tabby => {
                    let wave = 0.04 * (dorsal * 5.0).sin();
                    match w.part {
                        BodyPart::Torso | BodyPart::Neck => {
                            let phase_off = if w.part == BodyPart::Neck { 0.1 } else { 0.0 };
                            let b = ((bone_t + phase_off + wave) * 3.3).rem_euclid(1.0);
                            let band = (b - 0.5).abs() * 2.0;
                            let dorsal_mask = (dorsal * 0.75 + 0.55).clamp(0.0, 1.0);
                            let thresh = 1.02 + (0.60 - 1.02) * dorsal_mask;
                            m = smoothstep(0.0, 0.13, band - thresh);
                            // Soft warm cream belly tint underneath.
                            if let Some(belly) = style.belly_tint {
                                let belly_m = smoothstep(0.15, 0.52, -dorsal);
                                col = col.mix(belly, belly_m * 0.72);
                            }
                        }
                        BodyPart::Tail => {
                            let band = ((bone_t * 5.2).fract() - 0.5).abs() * 2.0;
                            m = smoothstep(0.0, 0.16, band - 0.52);
                        }
                        BodyPart::ForeUpper
                        | BodyPart::ForeLower
                        | BodyPart::HindUpper
                        | BodyPart::HindLower => {
                            let band = ((bone_t * 4.0 + 0.2).fract() - 0.5).abs() * 2.0;
                            m = smoothstep(0.0, 0.15, band - 0.72) * step_fn(0.2, bone_t);
                        }
                        BodyPart::Head if hh > 0.0 => {
                            // Classic 3 curved forehead tabby stripes + subtle cheek ticks.
                            for k in -1..=1 {
                                let kf = k as f32;
                                let len = if k == 0 { 0.30 } else { 0.42 };
                                let stripe = (1.0 - smoothstep(0.03, 0.068, (l - kf * 0.20).abs()))
                                    * smoothstep(len, len + 0.08, u);
                                m = m.max(stripe);
                            }
                            if l.abs() > 0.70 {
                                let cheek_d = (u - 0.02).abs().min((u + 0.24).abs());
                                m = m.max(1.0 - smoothstep(0.03, 0.065, cheek_d));
                            }
                            // Soft cream muzzle chin glow.
                            if let Some(belly) = style.belly_tint {
                                if f > 0.1 {
                                    let chin = smoothstep(
                                        0.0,
                                        0.12,
                                        0.44 - V2::new(l * 0.9, u + 0.56).len(),
                                    );
                                    col = col.mix(belly, chin * 0.65);
                                }
                            }
                        }
                        _ => {}
                    }
                    col = col.mix(style.fur_secondary, m.clamp(0.0, 1.0));
                }
                CoatPattern::Tuxedo => {
                    match w.part {
                        BodyPart::Torso => m = smoothstep(0.10, 0.22, -dorsal - 0.08),
                        BodyPart::Neck => m = smoothstep(0.0, 0.12, -dorsal - 0.12),
                        BodyPart::Paw => m = 1.0,
                        BodyPart::ForeLower | BodyPart::HindLower => {
                            m = smoothstep(0.70, 0.76, bone_t);
                        }
                        BodyPart::Tail => m = smoothstep(0.74, 0.78, bone_t),
                        BodyPart::Head if hh > 0.0 && f > 0.0 => {
                            let bib =
                                smoothstep(0.0, 0.06, 0.48 - V2::new(l * 0.95, u + 0.52).len());
                            let blaze = smoothstep(0.0, 0.03, 0.10 - l.abs() - u.max(0.0) * 0.12)
                                * step_fn(u, 0.65)
                                * step_fn(-0.5, u);
                            m = bib.max(blaze);
                        }
                        _ => {}
                    }
                    col = col.mix(style.fur_secondary, m.clamp(0.0, 1.0));
                }
                CoatPattern::Calico => {
                    let mut m_orange = 0.0_f32;
                    let mut m_dark = 0.0_f32;
                    match w.part {
                        BodyPart::Torso => {
                            m_orange = smoothstep(
                                0.36,
                                0.44,
                                (bone_t * 6.0 + 1.1).sin() * 0.65 + dorsal * 0.75,
                            );
                            m_dark = smoothstep(
                                0.50,
                                0.58,
                                (bone_t * 5.2 - 1.4).cos() * 0.6 + dorsal * 0.72,
                            );
                        }
                        BodyPart::Head if hh > 0.0 => {
                            m_orange = smoothstep(
                                -0.04,
                                0.04,
                                l * 1.05 + u * 0.55 - 0.26 + 0.05 * (u * 8.0).sin(),
                            );
                            m_dark = smoothstep(-0.04, 0.04, -l * 0.95 + u * 0.65 - 0.48);
                        }
                        BodyPart::Ear => {
                            if w.ear_side > 0.0 {
                                m_orange = 1.0;
                            } else {
                                m_dark = 1.0;
                            }
                        }
                        BodyPart::Tail => {
                            m_orange = smoothstep(0.28, 0.36, bone_t);
                            m_dark = smoothstep(0.68, 0.76, bone_t);
                        }
                        _ => {}
                    }
                    col = col.mix(style.fur_secondary, m_orange.clamp(0.0, 1.0));
                    col = col.mix(style.fur_tertiary, m_dark.clamp(0.0, 1.0));
                }
                CoatPattern::ShibaBlackTan => {
                    let mut m_cream = 0.0_f32;
                    let mut m_tan = 0.0_f32;
                    match w.part {
                        BodyPart::Torso => {
                            m_cream = smoothstep(0.14, 0.28, -dorsal - 0.10);
                        }
                        BodyPart::Neck => {
                            m_cream = smoothstep(0.04, 0.18, -dorsal - 0.06);
                        }
                        BodyPart::Paw => m_cream = 1.0,
                        BodyPart::ForeLower | BodyPart::HindLower => {
                            m_tan = smoothstep(0.18, 0.42, bone_t);
                            m_cream = smoothstep(0.76, 0.88, bone_t);
                        }
                        BodyPart::Tail => {
                            m_cream = smoothstep(0.20, 0.45, -dorsal + 0.12);
                        }
                        BodyPart::Head if hh > 0.0 && f > 0.0 => {
                            let cheeks = smoothstep(
                                0.0,
                                0.08,
                                0.50 - V2::new(l.abs() * 0.92 - 0.14, u + 0.36).len(),
                            );
                            let muzzle =
                                smoothstep(0.0, 0.06, 0.42 - V2::new(l * 0.85, u + 0.32).len());
                            let brows = smoothstep(
                                0.0,
                                0.05,
                                0.15 - V2::new((l.abs() - 0.34) * 1.1, u - 0.42).len(),
                            );
                            m_cream = cheeks.max(muzzle);
                            m_tan = brows;
                        }
                        _ => {}
                    }
                    col = col.mix(style.fur_tertiary, m_tan.clamp(0.0, 1.0));
                    col = col.mix(style.fur_secondary, m_cream.clamp(0.0, 1.0));
                }
            }

            // Soft recessed pink/peach inner ear shading.
            if w.part == BodyPart::Ear {
                let d_e = if w.ear_side > 0.0 {
                    d_ear_pos
                } else {
                    d_ear_neg
                };
                let front_facing = smoothstep(0.10, 0.38, scene.head_fwd.z);
                let low_fade = smoothstep(0.12, 0.48, bone_t);
                let inner_cov = cover(d_e + 2.6 * unit_scale, aa * 1.8) * front_facing * low_fade;
                col = col.mix(style.inner_ear, inner_cov);
            }
        }
    }

    // Soft plush 3D top-to-bottom warm ambient shading gradient.
    let rel_y = (scene.head_center.y - p.y) / scene.head_radius;
    let grad = smoothstep(-3.0, -0.5, rel_y);
    let shade_tint = Rgb {
        r: 0.945 + 0.055 * grad,
        g: 0.925 + 0.075 * grad,
        b: 0.900 + 0.100 * grad,
    };
    col = col.mul_rgb(shade_tint);

    // Subtle 3D depth separation crease lines (head over body, near leg over body).
    if !is_head
        && w.part != BodyPart::Ear
        && w.part != BodyPart::Accessory
        && w.part != BodyPart::AccessoryAccent
        && head_z > best_z
        && d_head > 0.0
    {
        let diff = p.sub(scene.head_center);
        let diff_n = if diff.len() > 1e-4 {
            diff.mul(1.0 / diff.len())
        } else {
            V2::new(0.0, 1.0)
        };
        let crease_dir = V2::new(-scene.head_fwd.x, 0.48);
        let crease_dir_n = crease_dir.mul(1.0 / crease_dir.len().max(1e-4));
        let crease = cover((d_head - 0.55 * unit_scale).abs() - 0.35 * unit_scale, aa)
            * 0.85
            * smoothstep(0.10, 0.38, scene.head_fwd.z)
            * smoothstep(-0.35, 0.72, diff_n.dot(crease_dir_n));
        if crease > 0.01 {
            col = col.mix(scene.crease_color, crease);
            needs_ss = true;
        }
    }

    if !is_head
        && !matches!(
            w.part,
            BodyPart::Ear | BodyPart::Tail | BodyPart::Accessory | BodyPart::AccessoryAccent
        )
        && leg_z + 1.8 * unit_scale > best_z
        && d_leg < 2.2 * unit_scale
    {
        let leg_crease = cover((d_leg - 0.45 * unit_scale).abs() - 0.25 * unit_scale, aa) * 0.55;
        if leg_crease > 0.01 {
            col = col.mix(scene.crease_color, leg_crease);
            needs_ss = true;
        }
    }

    // Expressive 3D projected eyes on the front hemisphere of the head!
    if is_head && hh > 0.0 && f > 0.02 {
        let es = 0.255 * style.eye_scale;
        let ex = 0.42;
        let e = V2::new((l.abs() - ex) / es, (u - 0.01) / es);
        let fw = ((aa / scene.head_radius / es) * 1.1 / f.abs().max(0.32)).max(0.022);

        if l.abs() < 0.96 && e.len() < 1.35 {
            needs_ss = true;
            let expr = if scene.eye_expr == EyeExpression::Open && scene.eye_open < 0.25 {
                EyeExpression::Blink
            } else {
                scene.eye_expr
            };
            match expr {
                EyeExpression::Open => {
                    let y_scale = 0.4 + 0.6 * scene.eye_open;
                    let g = V2::new(e.x, e.y / y_scale);
                    let r = g.len();
                    col = col.mix(style.eye_iris, cover(r - 1.0, fw));
                    col = col.mix(style.eye_pupil, cover(r - style.pupil_ratio, fw));
                    // Crisp white specular catchlight on the upper-left of both eyes.
                    let glint_r = if style.pupil_ratio > 0.75 { 0.25 } else { 0.20 };
                    let glint = g.sub(V2::new(-0.24, 0.28)).len();
                    col = col.mix(Rgb::from_u8(255, 255, 255), cover(glint - glint_r, fw));
                }
                EyeExpression::Dizzy => {
                    let r = e.len();
                    let sign = if l > 0.0 { 1.0 } else { -1.0 };
                    let ang = e.y.atan2(e.x) / (2.0 * PI) * sign;
                    let sp = ((r * 1.65 - ang - scene.anim_time * 1.4).rem_euclid(1.0) - 0.5).abs()
                        * 2.0;
                    let disc_cov = cover(r - 1.05, fw);
                    let spiral_cov = disc_cov * smoothstep(0.42, 0.62, sp);
                    let disc_col = if style.fur_primary.luma() > 0.3 {
                        Rgb::from_u8(255, 255, 252)
                    } else {
                        style.eye_iris
                    };
                    col = col.mix(disc_col, disc_cov * 0.96);
                    col = col.mix(style.eye_pupil, spiral_cov);
                }
                EyeExpression::Happy | EyeExpression::Sleep | EyeExpression::Blink => {
                    let sg = if expr == EyeExpression::Happy {
                        1.0
                    } else {
                        -1.0
                    };
                    let g = V2::new(e.x, e.y * sg + 0.44);
                    let arc = ((g.len() - 1.0).abs() - 0.17).max(-(g.y - 0.24));
                    // Pick high-contrast closed-eye ink against the local fur patch color!
                    let final_arc_col = if col.luma() < 0.26 {
                        style.eye_iris
                    } else {
                        style.eye_pupil
                    };
                    col = col.mix(final_arc_col, cover(arc, fw));
                }
            }
        }
    }

    // Subtle petite pink nose on the muzzle tip (for cats that feature one).
    if let Some(nose_col) = style.nose_color {
        if is_head && scene.head_fwd.z > -0.25 {
            let reach = 0.94;
            let nose_c = V2::new(
                scene.head_center.x
                    + (scene.head_fwd.x * reach - scene.head_up.x * 0.25) * scene.head_radius,
                scene.head_center.y
                    + (scene.head_fwd.y * reach - scene.head_up.y * 0.25) * scene.head_radius,
            );
            let g = p.sub(nose_c).mul(1.0 / scene.head_radius);
            let nw = 0.088 * scene.head_fwd.z.abs().max(0.55);
            let nh = 0.060;
            let nd = (V2::new(g.x / nw, g.y / nh).len() - 1.0) * nh;
            let ncov = cover(nd, aa / scene.head_radius);
            if ncov > 0.01 {
                col = col.mix(nose_col, ncov);
                needs_ss = true;
            }
        }
    }

    // Composite sticker outline + subtle die-cut readability shadow (premultiplied RGBA!).
    let inside = cover(d_union, aa);
    let rim = cover(d_union - ow, aa);
    let halo_alpha = 0.22 * smoothstep(ow + 2.6 * unit_scale, ow, d_union);

    // Layer 1: subtle translucent slate outer shadow (so white sticker edges & white fur pop on light wallpapers).
    let mut out_r = 0.11 * halo_alpha;
    let mut out_g = 0.125 * halo_alpha;
    let mut out_b = 0.18 * halo_alpha;
    let mut out_a = halo_alpha;

    // Layer 2: crisp off-white sticker rim over halo.
    let inv_rim = 1.0 - rim;
    out_r = out_r * inv_rim + style.outline.r * rim;
    out_g = out_g * inv_rim + style.outline.g * rim;
    out_b = out_b * inv_rim + style.outline.b * rim;
    out_a = out_a * inv_rim + rim;

    // Layer 3: cat interior over rim.
    let inv_in = 1.0 - inside;
    out_r = out_r * inv_in + col.r * inside;
    out_g = out_g * inv_in + col.g * inside;
    out_b = out_b * inv_in + col.b * inside;
    out_a = out_a * inv_in + inside;

    ([out_r, out_g, out_b, out_a], needs_ss)
}

/// Renders one `size x size` premultiplied RGBA8 sprite frame using the 3D capsule SDF + `smin` + 4x RGSS AA baker.
pub(crate) fn bake_cat_frame(
    style: CatStyle,
    action: PetAction,
    phase: f32,
    frame_idx: u32,
    size: u32,
) -> Vec<u8> {
    let pose = pose_for_action(action, phase, frame_idx);
    // Iconic 3/4 isometric SE heading (~-48 deg): clearly faces right while showing BOTH expressive eyes,
    // both perky ears, plump 3D torso, all 4 paws, and the graceful curved tail!
    let heading = -0.84_f32;
    let unit_scale = (size as f32) / 124.0;
    let origin = V2::new((size as f32) * 0.49, (size as f32) * 0.80);
    let scene = build_scene(pose, style, heading, origin, unit_scale);
    rasterize_scene(&scene, size, unit_scale)
}

/// Renders a crisp `size x size` close-up portrait icon using the same SDF engine.
pub(crate) fn bake_cat_icon(style: CatStyle, size: u32) -> Vec<u8> {
    let mut pose = SkeletonPose {
        head_yaw: -0.32,
        head_pitch: -0.04,
        ..SkeletonPose::default()
    };
    pose.tail_elev = 0.76;
    let heading = -0.86_f32;
    let unit_scale = (size as f32) / 98.0;
    let origin = V2::new((size as f32) * 0.46, (size as f32) * 0.96);
    let scene = build_scene(pose, style, heading, origin, unit_scale);
    rasterize_scene(&scene, size, unit_scale)
}

fn rasterize_scene(scene: &BakedScene, size: u32, unit_scale: f32) -> Vec<u8> {
    let mut out = vec![0u8; (size as usize) * (size as usize) * 4];
    let pad = (scene.style.outline_width + 5.0) * unit_scale;
    let x_min = (scene.min_x - pad).floor().max(0.0) as u32;
    let x_max = (scene.max_x + pad).ceil().min(size as f32) as u32;
    let y_min = (scene.min_y - pad).floor().max(0.0) as u32;
    let y_max = (scene.max_y + pad).ceil().min(size as f32) as u32;

    // 4x Rotated Grid Super-Sampling offsets for silky-smooth anti-aliased edges.
    const RGSS: [V2; 4] = [
        V2::new(-0.125, -0.375),
        V2::new(0.375, -0.125),
        V2::new(-0.375, 0.125),
        V2::new(0.125, 0.375),
    ];

    for py in y_min..y_max {
        let row_base = (py as usize) * (size as usize) * 4;
        for px in x_min..x_max {
            let center = V2::new(px as f32 + 0.5, py as f32 + 0.5);
            let (mut rgba, needs_ss) = shade_pixel(center, scene, unit_scale);
            if needs_ss {
                let mut acc = [0.0_f32; 4];
                for off in RGSS {
                    let (s, _) = shade_pixel(center.add(off), scene, unit_scale);
                    acc[0] += s[0];
                    acc[1] += s[1];
                    acc[2] += s[2];
                    acc[3] += s[3];
                }
                rgba = [acc[0] * 0.25, acc[1] * 0.25, acc[2] * 0.25, acc[3] * 0.25];
            }

            if rgba[3] <= 0.002 {
                continue;
            }
            let a = (rgba[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            // Enforce strict premultiplied alpha invariant `rgb <= a`.
            let r = ((rgba[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8).min(a);
            let g = ((rgba[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8).min(a);
            let b = ((rgba[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8).min(a);

            let dst = row_base + (px as usize) * 4;
            out[dst] = r;
            out[dst + 1] = g;
            out[dst + 2] = b;
            out[dst + 3] = a;
        }
    }

    out
}

#[inline]
fn smin_poly(a: f32, b: f32, k: f32) -> f32 {
    if k < 0.01 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

#[inline]
fn cover(d: f32, aa: f32) -> f32 {
    (0.5 - d / aa).clamp(0.0, 1.0)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = edge1 - edge0;
    if denom.abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn step_fn(edge: f32, x: f32) -> f32 {
    if x >= edge {
        1.0
    } else {
        0.0
    }
}
