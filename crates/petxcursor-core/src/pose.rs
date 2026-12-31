//! 70-channel procedural 3D cat pose model, shortest-angle wrapping, L/R mirroring,
//! and C² quintic Hermite pose blending with 1.6x tail follow-through lag.

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

pub const DEG: f64 = PI / 180.0;
pub const TAU: f64 = PI * 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigArchetype {
    #[default]
    Quadruped,
    /// Plump critter (e.g. hamster, bear, penguin) that can sit/stand upright with front paws at chest
    /// and either crawl/scurry on all fours (`WalkStance::Scurry`) or waddle upright (`WalkStance::Biped`).
    Critter,
    /// Legless hovering or squishy pet (ghost, slime, jellyfish, cloud) using `Float` or `Bounce`.
    Floater,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalkStance {
    /// Drops onto all four short paws to scurry/scamper when moving, then rears upright when idle/sitting/pawing.
    #[default]
    Scurry,
    /// Stays upright on hind legs while waddling/hopping (e.g. penguin, chibi).
    Biped,
    /// Hovers above the ground with a gentle wave (ghost, jellyfish, cloud).
    Float,
    /// Rests on the ground and hops with squishy squash/stretch arcs (slime, bouncy blob).
    Bounce,
}

/// Optional torso silhouette override for upright `Critter + Biped` rigs (PetPack v2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TorsoShape {
    /// Default archetype torso proportions and stance.
    #[default]
    Default,
    /// Sleek monotonic vertical egg torso with zero spine arch and centered planted feet.
    Egg,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RootPose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub pivot_y: f64,
    pub squash: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PelvisPose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub roll: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChestPose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub roll: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadPose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EarPose {
    pub pitch: f64,
    pub splay: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegPose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub curl: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TailPose {
    pub lift: f64,
    pub side: f64,
    pub curl_up: f64,
    pub curl_side: f64,
    pub wave: f64,
    pub phase: f64,
    pub ground: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EyePose {
    pub open: f64,
    pub look_x: f64,
    pub look_y: f64,
    pub happy: f64,
    pub dizzy: f64,
    pub phase: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouthPose {
    pub open: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpinnerPose {
    pub alpha: f64,
    pub phase: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowPose {
    pub alpha: f64,
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxPose {
    pub zzz: f64,
    pub hearts: f64,
    pub stars: f64,
    pub impact_l: f64,
    pub impact_r: f64,
    pub purr: f64,
    pub meow: f64,
    pub loud: f64,
    pub boil: f64,
    pub phase: f64,
}

/// Complete 70-scalar procedural 3D cat pose matching `JA.CatPose`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CatPose {
    pub root: RootPose,
    pub pelvis: PelvisPose,
    pub chest: ChestPose,
    pub head: HeadPose,
    pub ear_l: EarPose,
    pub ear_r: EarPose,
    pub leg_fl: LegPose,
    pub leg_fr: LegPose,
    pub leg_bl: LegPose,
    pub leg_br: LegPose,
    pub tail: TailPose,
    pub eyes: EyePose,
    pub mouth: MouthPose,
    pub spinner: SpinnerPose,
    pub shadow: ShadowPose,
    pub fx: FxPose,
}

/// Identifiers for the 4 legs in canonical order (`FL, FR, BL, BR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LegId {
    FL = 0,
    FR = 1,
    BL = 2,
    BR = 3,
}

impl LegId {
    pub const ALL: [Self; 4] = [Self::FL, Self::FR, Self::BL, Self::BR];

    #[inline]
    pub const fn opposite(self) -> Self {
        match self {
            Self::FL => Self::FR,
            Self::FR => Self::FL,
            Self::BL => Self::BR,
            Self::BR => Self::BL,
        }
    }

    #[inline]
    pub const fn is_front(self) -> bool {
        matches!(self, Self::FL | Self::FR)
    }

    #[inline]
    pub const fn side(self) -> f64 {
        match self {
            Self::FL | Self::BL => 1.0,
            Self::FR | Self::BR => -1.0,
        }
    }
}

/// Total scalar channels in `CatPose`:
/// 8 (root) + 4 (pelvis) + 4 (chest) + 6 (head) + 4 (ears) + 16 (legs)
/// + 7 (tail) + 6 (eyes) + 1 (mouth) + 2 (spinner) + 2 (shadow) + 10 (fx) = 70.
pub const POSE_CHANNELS: usize = 70;

pub const CH_ROOT_YAW: usize = 3;
pub const CH_ROOT_PITCH: usize = 4;
pub const CH_ROOT_ROLL: usize = 5;
pub const CH_HEAD_YAW: usize = 19;
pub const CH_TAIL_START: usize = 42;
pub const CH_TAIL_PHASE: usize = 47;
pub const CH_TAIL_END: usize = 49;
pub const CH_EYES_PHASE: usize = 54;
pub const CH_SPINNER_ALPHA: usize = 56;
pub const CH_SPINNER_PHASE: usize = 57;
pub const CH_FX_PHASE: usize = 69;

const IS_ANGLE_CHANNEL: [bool; POSE_CHANNELS] = {
    let mut flags = [false; POSE_CHANNELS];
    flags[CH_ROOT_YAW] = true;
    flags[CH_ROOT_PITCH] = true;
    flags[CH_ROOT_ROLL] = true;
    flags[CH_HEAD_YAW] = true;
    flags[CH_TAIL_PHASE] = true;
    flags
};

const SKIP_BLEND_CHANNEL: [bool; POSE_CHANNELS] = {
    let mut flags = [false; POSE_CHANNELS];
    flags[CH_EYES_PHASE] = true;
    flags[CH_SPINNER_ALPHA] = true;
    flags[CH_SPINNER_PHASE] = true;
    flags[CH_FX_PHASE] = true;
    flags
};

/// Wraps an angle in radians into `(-PI, PI]`.
#[inline]
pub fn wrap_angle_f64(angle: f64) -> f64 {
    angle.sin().atan2(angle.cos())
}

#[inline]
pub fn clamp_f64(v: f64, lo: f64, hi: f64) -> f64 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

#[inline]
pub fn mix_f64(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[inline]
pub fn smoothstep_f64(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = clamp_f64((x - edge0) / (edge1 - edge0), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub fn exp_alpha(dt: f64, tau: f64) -> f64 {
    1.0 - (-dt / tau).exp()
}

impl Default for CatPose {
    fn default() -> Self {
        Self::rest()
    }
}

impl CatPose {
    /// Canonical standing rest pose (`CatPose.rest()`).
    pub const fn rest() -> Self {
        Self {
            root: RootPose {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                yaw: 0.0,
                pitch: 0.0,
                roll: 0.0,
                pivot_y: 0.0,
                squash: 1.0,
            },
            pelvis: PelvisPose {
                x: 0.0,
                y: 25.0,
                z: -15.0,
                roll: 0.0,
            },
            chest: ChestPose {
                x: 0.0,
                y: 27.0,
                z: 13.0,
                roll: 0.0,
            },
            head: HeadPose {
                x: 0.0,
                y: 50.0,
                z: 22.0,
                yaw: 0.0,
                pitch: 0.0,
                roll: 0.0,
            },
            ear_l: EarPose {
                pitch: 0.0,
                splay: 0.0,
            },
            ear_r: EarPose {
                pitch: 0.0,
                splay: 0.0,
            },
            leg_fl: LegPose {
                x: 10.0,
                y: 0.0,
                z: 17.0,
                curl: 0.0,
            },
            leg_fr: LegPose {
                x: -10.0,
                y: 0.0,
                z: 17.0,
                curl: 0.0,
            },
            leg_bl: LegPose {
                x: 10.0,
                y: 0.0,
                z: -17.0,
                curl: 0.0,
            },
            leg_br: LegPose {
                x: -10.0,
                y: 0.0,
                z: -17.0,
                curl: 0.0,
            },
            tail: TailPose {
                lift: 35.0 * DEG,
                side: 0.0,
                curl_up: 40.0 * DEG,
                curl_side: 0.0,
                wave: 0.0,
                phase: 0.0,
                ground: 1.0,
            },
            eyes: EyePose {
                open: 1.0,
                look_x: 0.0,
                look_y: 0.0,
                happy: 0.0,
                dizzy: 0.0,
                phase: 0.0,
            },
            mouth: MouthPose { open: 0.0 },
            spinner: SpinnerPose {
                alpha: 0.0,
                phase: 0.0,
            },
            shadow: ShadowPose {
                alpha: 1.0,
                scale: 1.0,
            },
            fx: FxPose {
                zzz: 0.0,
                hearts: 0.0,
                stars: 0.0,
                impact_l: 0.0,
                impact_r: 0.0,
                purr: 0.0,
                meow: 0.0,
                loud: 1.0,
                boil: 0.0,
                phase: 0.0,
            },
        }
    }

    #[inline]
    pub fn leg(&self, id: LegId) -> &LegPose {
        match id {
            LegId::FL => &self.leg_fl,
            LegId::FR => &self.leg_fr,
            LegId::BL => &self.leg_bl,
            LegId::BR => &self.leg_br,
        }
    }

    #[inline]
    pub fn leg_mut(&mut self, id: LegId) -> &mut LegPose {
        match id {
            LegId::FL => &mut self.leg_fl,
            LegId::FR => &mut self.leg_fr,
            LegId::BL => &mut self.leg_bl,
            LegId::BR => &mut self.leg_br,
        }
    }

    /// Shortest-angle linear interpolation across all 70 channels (`CatPose.lerp`).
    pub fn lerp(&self, other: &Self, t: f64) -> Self {
        let a = self.to_array();
        let b = other.to_array();
        let mut out = [0.0f64; POSE_CHANNELS];
        for i in 0..POSE_CHANNELS {
            if IS_ANGLE_CHANNEL[i] {
                out[i] = a[i] + wrap_angle_f64(b[i] - a[i]) * t;
            } else {
                out[i] = a[i] + (b[i] - a[i]) * t;
            }
        }
        Self::from_array(&out)
    }

    /// Mirrors left/right symmetry across ears, legs, lateral coords, yaw/roll/side, and impacts (`YV()`).
    pub fn mirrored(&self) -> Self {
        let mut p = *self;
        std::mem::swap(&mut p.ear_l, &mut p.ear_r);
        std::mem::swap(&mut p.leg_fl, &mut p.leg_fr);
        std::mem::swap(&mut p.leg_bl, &mut p.leg_br);
        std::mem::swap(&mut p.fx.impact_l, &mut p.fx.impact_r);

        p.root.x = -p.root.x;
        p.root.yaw = -p.root.yaw;
        p.root.roll = -p.root.roll;
        p.pelvis.x = -p.pelvis.x;
        p.pelvis.roll = -p.pelvis.roll;
        p.chest.x = -p.chest.x;
        p.chest.roll = -p.chest.roll;
        p.head.x = -p.head.x;
        p.head.yaw = -p.head.yaw;
        p.head.roll = -p.head.roll;
        p.leg_fl.x = -p.leg_fl.x;
        p.leg_fr.x = -p.leg_fr.x;
        p.leg_bl.x = -p.leg_bl.x;
        p.leg_br.x = -p.leg_br.x;
        p.tail.side = -p.tail.side;
        p.tail.curl_side = -p.tail.curl_side;
        p.eyes.look_x = -p.eyes.look_x;
        p
    }

    /// Packs all 70 channels in canonical order.
    pub fn to_array(&self) -> [f64; POSE_CHANNELS] {
        [
            // root: 0..8
            self.root.x,
            self.root.y,
            self.root.z,
            self.root.yaw,
            self.root.pitch,
            self.root.roll,
            self.root.pivot_y,
            self.root.squash,
            // pelvis: 8..12
            self.pelvis.x,
            self.pelvis.y,
            self.pelvis.z,
            self.pelvis.roll,
            // chest: 12..16
            self.chest.x,
            self.chest.y,
            self.chest.z,
            self.chest.roll,
            // head: 16..22
            self.head.x,
            self.head.y,
            self.head.z,
            self.head.yaw,
            self.head.pitch,
            self.head.roll,
            // ear_l: 22..24
            self.ear_l.pitch,
            self.ear_l.splay,
            // ear_r: 24..26
            self.ear_r.pitch,
            self.ear_r.splay,
            // leg_fl: 26..30
            self.leg_fl.x,
            self.leg_fl.y,
            self.leg_fl.z,
            self.leg_fl.curl,
            // leg_fr: 30..34
            self.leg_fr.x,
            self.leg_fr.y,
            self.leg_fr.z,
            self.leg_fr.curl,
            // leg_bl: 34..38
            self.leg_bl.x,
            self.leg_bl.y,
            self.leg_bl.z,
            self.leg_bl.curl,
            // leg_br: 38..42
            self.leg_br.x,
            self.leg_br.y,
            self.leg_br.z,
            self.leg_br.curl,
            // tail: 42..49
            self.tail.lift,
            self.tail.side,
            self.tail.curl_up,
            self.tail.curl_side,
            self.tail.wave,
            self.tail.phase,
            self.tail.ground,
            // eyes: 49..55
            self.eyes.open,
            self.eyes.look_x,
            self.eyes.look_y,
            self.eyes.happy,
            self.eyes.dizzy,
            self.eyes.phase,
            // mouth: 55
            self.mouth.open,
            // spinner: 56..58
            self.spinner.alpha,
            self.spinner.phase,
            // shadow: 58..60
            self.shadow.alpha,
            self.shadow.scale,
            // fx: 60..70
            self.fx.zzz,
            self.fx.hearts,
            self.fx.stars,
            self.fx.impact_l,
            self.fx.impact_r,
            self.fx.purr,
            self.fx.meow,
            self.fx.loud,
            self.fx.boil,
            self.fx.phase,
        ]
    }

    /// Unpacks all 70 channels back into a `CatPose`.
    pub fn from_array(a: &[f64; POSE_CHANNELS]) -> Self {
        Self {
            root: RootPose {
                x: a[0],
                y: a[1],
                z: a[2],
                yaw: a[3],
                pitch: a[4],
                roll: a[5],
                pivot_y: a[6],
                squash: a[7],
            },
            pelvis: PelvisPose {
                x: a[8],
                y: a[9],
                z: a[10],
                roll: a[11],
            },
            chest: ChestPose {
                x: a[12],
                y: a[13],
                z: a[14],
                roll: a[15],
            },
            head: HeadPose {
                x: a[16],
                y: a[17],
                z: a[18],
                yaw: a[19],
                pitch: a[20],
                roll: a[21],
            },
            ear_l: EarPose {
                pitch: a[22],
                splay: a[23],
            },
            ear_r: EarPose {
                pitch: a[24],
                splay: a[25],
            },
            leg_fl: LegPose {
                x: a[26],
                y: a[27],
                z: a[28],
                curl: a[29],
            },
            leg_fr: LegPose {
                x: a[30],
                y: a[31],
                z: a[32],
                curl: a[33],
            },
            leg_bl: LegPose {
                x: a[34],
                y: a[35],
                z: a[36],
                curl: a[37],
            },
            leg_br: LegPose {
                x: a[38],
                y: a[39],
                z: a[40],
                curl: a[41],
            },
            tail: TailPose {
                lift: a[42],
                side: a[43],
                curl_up: a[44],
                curl_side: a[45],
                wave: a[46],
                phase: a[47],
                ground: a[48],
            },
            eyes: EyePose {
                open: a[49],
                look_x: a[50],
                look_y: a[51],
                happy: a[52],
                dizzy: a[53],
                phase: a[54],
            },
            mouth: MouthPose { open: a[55] },
            spinner: SpinnerPose {
                alpha: a[56],
                phase: a[57],
            },
            shadow: ShadowPose {
                alpha: a[58],
                scale: a[59],
            },
            fx: FxPose {
                zzz: a[60],
                hearts: a[61],
                stars: a[62],
                impact_l: a[63],
                impact_r: a[64],
                purr: a[65],
                meow: a[66],
                loud: a[67],
                boil: a[68],
                phase: a[69],
            },
        }
    }
}

/// C² quintic Hermite offset blender (`lV` in `app.js`).
///
/// Tracks per-channel offset `d` and velocity `v` so state transitions never snap,
/// preserving C¹ velocity continuity on transition start and applying a `1.6x`
/// follow-through lag on tail channels (`42..49`).
#[derive(Debug, Clone)]
pub struct PoseBlender {
    prev: [f64; POSE_CHANNELS],
    prev2: [f64; POSE_CHANNELS],
    prev_dt: f64,
    off_d: [f64; POSE_CHANNELS],
    off_v: [f64; POSE_CHANNELS],
    dur: [f64; POSE_CHANNELS],
    elapsed: [f64; POSE_CHANNELS],
    pending_dur: Option<f64>,
    has_prev: bool,
    active: bool,
}

impl Default for PoseBlender {
    fn default() -> Self {
        Self::new()
    }
}

impl PoseBlender {
    pub fn new() -> Self {
        Self {
            prev: [0.0; POSE_CHANNELS],
            prev2: [0.0; POSE_CHANNELS],
            prev_dt: 1.0 / 60.0,
            off_d: [0.0; POSE_CHANNELS],
            off_v: [0.0; POSE_CHANNELS],
            dur: [0.0; POSE_CHANNELS],
            elapsed: [0.0; POSE_CHANNELS],
            pending_dur: None,
            has_prev: false,
            active: false,
        }
    }

    pub fn reset(&mut self) {
        self.has_prev = false;
        self.active = false;
        self.pending_dur = None;
        self.prev_dt = 1.0 / 60.0;
        self.prev.fill(0.0);
        self.prev2.fill(0.0);
        self.off_d.fill(0.0);
        self.off_v.fill(0.0);
        self.dur.fill(0.0);
        self.elapsed.fill(0.0);
    }

    /// Seeds initial pose history so the very first scheduled transition blends smoothly.
    pub fn seed(&mut self, pose: &CatPose) {
        let arr = pose.to_array();
        self.prev = arr;
        self.prev2 = arr;
        self.prev_dt = 1.0 / 60.0;
        self.has_prev = true;
    }

    pub fn is_active(&self) -> bool {
        self.active || self.pending_dur.is_some()
    }

    /// Schedules a deferred C² quintic blend whose offsets are captured on the next `apply()`
    /// against the newly evaluated target pose (`yV` + `zq.fresh` in `app.js`).
    pub fn schedule(&mut self, duration: f64) {
        if duration > 0.001 {
            self.pending_dur = Some(duration);
        }
    }

    /// Absorbs the clip-local `root.yaw` stored in blend history into the controller's heading
    /// when exiting rotating clips (`SpinFall`, `Purr360`, `LieDown`), keeping yaw velocity intact.
    pub fn absorb_root_yaw(&mut self) -> f64 {
        if !self.has_prev {
            return 0.0;
        }
        let extra = self.prev[CH_ROOT_YAW];
        if !extra.is_finite() {
            return 0.0;
        }
        self.prev2[CH_ROOT_YAW] -= extra;
        self.prev[CH_ROOT_YAW] = 0.0;
        extra
    }

    fn capture_offsets(
        &mut self,
        tgt: &[f64; POSE_CHANNELS],
        duration: f64,
        exclude_root_yaw: bool,
    ) {
        if !self.has_prev || duration <= 0.001 {
            return;
        }
        self.active = true;
        let inv_dt = 1.0 / self.prev_dt.max(1e-4);
        for (i, &target_val) in tgt.iter().enumerate().take(POSE_CHANNELS) {
            if SKIP_BLEND_CHANNEL[i] || (exclude_root_yaw && i == CH_ROOT_YAW) {
                self.dur[i] = 0.0;
                self.off_d[i] = 0.0;
                self.off_v[i] = 0.0;
                self.elapsed[i] = 0.0;
                continue;
            }
            let diff = if IS_ANGLE_CHANNEL[i] {
                wrap_angle_f64(self.prev[i] - target_val)
            } else {
                self.prev[i] - target_val
            };
            let raw_vel = if IS_ANGLE_CHANNEL[i] {
                wrap_angle_f64(self.prev[i] - self.prev2[i]) * inv_dt
            } else {
                (self.prev[i] - self.prev2[i]) * inv_dt
            };
            let max_slope = 3.0 * diff.abs() / duration;
            let vel_limit = if raw_vel * diff > 0.0 {
                max_slope * 0.5
            } else {
                max_slope
            };
            let clamped_vel = if raw_vel == 0.0 {
                0.0
            } else {
                raw_vel.signum() * raw_vel.abs().min(vel_limit)
            };
            let d = if (CH_TAIL_START..CH_TAIL_END).contains(&i) {
                duration * 1.6
            } else {
                duration
            };
            self.off_d[i] = diff;
            self.off_v[i] = clamped_vel;
            self.dur[i] = d;
            self.elapsed[i] = 0.0;
        }
    }

    /// Starts a C² quintic transition immediately from the previously emitted pose to `target`
    /// over `duration` seconds. Prefer `schedule()` when the new target pose is evaluated later
    /// in the same tick.
    pub fn begin(&mut self, target: &CatPose, duration: f64, exclude_root_yaw: bool) {
        self.pending_dur = None;
        let tgt = target.to_array();
        self.capture_offsets(&tgt, duration, exclude_root_yaw);
    }

    /// Advances the active quintic blend by `dt` seconds and blends it into `target`.
    pub fn apply(&mut self, target: &CatPose, dt: f64) -> CatPose {
        let mut out = target.to_array();
        if let Some(duration) = self.pending_dur.take() {
            self.capture_offsets(&out, duration, false);
        }
        if self.active {
            let mut still_active = false;
            for (i, slot) in out.iter_mut().enumerate().take(POSE_CHANNELS) {
                let d = self.dur[i];
                if d <= 0.0 {
                    continue;
                }
                self.elapsed[i] += dt;
                if self.elapsed[i] >= d {
                    self.dur[i] = 0.0;
                    continue;
                }
                still_active = true;
                let s = self.elapsed[i] / d;
                let s2 = s * s;
                let s3 = s2 * s;
                let h0 = 1.0 - 10.0 * s3 + 15.0 * s3 * s - 6.0 * s3 * s2;
                let h1 = (s - 6.0 * s3 + 8.0 * s3 * s - 3.0 * s3 * s2) * d;
                *slot += self.off_d[i] * h0 + self.off_v[i] * h1;
            }
            self.active = still_active;
        }

        if self.has_prev {
            self.prev2 = self.prev;
        } else {
            self.prev2 = out;
        }
        self.prev = out;
        self.prev_dt = dt.max(1e-4);
        self.has_prev = true;
        CatPose::from_array(&out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_roundtrip_array_is_exact() {
        let mut pose = CatPose::rest();
        pose.root.yaw = 1.23;
        pose.tail.phase = -0.77;
        pose.fx.meow = 0.85;
        pose.fx.boil = 3.0;
        let arr = pose.to_array();
        let back = CatPose::from_array(&arr);
        assert_eq!(pose, back);
    }

    #[test]
    fn lerp_uses_shortest_angle_path() {
        let mut a = CatPose::rest();
        let mut b = CatPose::rest();
        a.root.yaw = 170.0 * DEG;
        b.root.yaw = -170.0 * DEG;
        let mid = a.lerp(&b, 0.5);
        assert!((wrap_angle_f64(mid.root.yaw - PI)).abs() < 1e-9);
    }

    #[test]
    fn mirror_is_involution() {
        let mut p = CatPose::rest();
        p.head.yaw = 0.4;
        p.leg_fl.x = 14.0;
        p.leg_fl.y = 9.0;
        p.fx.impact_l = 0.8;
        p.ear_l.pitch = 0.3;
        let doubled = p.mirrored().mirrored();
        assert_eq!(p, doubled);
    }

    #[test]
    fn quintic_blender_preserves_start_and_reaches_target_with_tail_lag() {
        let mut blender = PoseBlender::new();
        let start = CatPose::rest();
        let _ = blender.apply(&start, 1.0 / 60.0);

        let mut target = CatPose::rest();
        target.head.y = 60.0;
        target.tail.lift = 80.0 * DEG;

        blender.begin(&target, 0.20, false);
        assert!(blender.is_active());

        // Advance 0.20s: head should reach target, tail (1.6x = 0.32s) should still be blending.
        let mut cur = start;
        for _ in 0..12 {
            cur = blender.apply(&target, 0.20 / 12.0);
        }
        assert!((cur.head.y - 60.0).abs() < 1e-6);
        assert!(blender.is_active());
        assert!((cur.tail.lift - target.tail.lift).abs() > 1e-3);

        // Advance another 0.14s: tail finishes too.
        for _ in 0..10 {
            cur = blender.apply(&target, 0.014);
        }
        assert!(!blender.is_active());
        assert!((cur.tail.lift - target.tail.lift).abs() < 1e-6);
    }

    #[test]
    fn scheduled_blend_captures_new_target_and_clamps_slope_to_prevent_overshoot() {
        let mut blender = PoseBlender::new();
        let mut p0 = CatPose::rest();
        let mut p1 = CatPose::rest();
        p0.head.y = 40.0;
        p1.head.y = 55.0; // Large incoming velocity (~900 units/s)
        blender.seed(&p0);
        let _ = blender.apply(&p1, 1.0 / 60.0);

        let mut target = CatPose::rest();
        target.head.y = 56.0; // Small 1-unit diff despite huge incoming velocity

        blender.schedule(0.15);
        assert!(blender.is_active());

        let mut max_y = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        for _ in 0..12 {
            let cur = blender.apply(&target, 0.016);
            max_y = max_y.max(cur.head.y);
            min_y = min_y.min(cur.head.y);
        }
        // Without slope clamping, raw_vel * h1 would catapult head.y > 70; with clamping it stays tightly bounded.
        assert!(
            max_y < 57.0 && min_y >= 54.5,
            "slope clamping failed: range=[{min_y}, {max_y}]"
        );
    }

    #[test]
    fn absorb_root_yaw_clears_local_yaw_and_prevents_double_rotation() {
        let mut blender = PoseBlender::new();
        let mut p = CatPose::rest();
        p.root.yaw = 1.2;
        blender.seed(&p);
        let absorbed = blender.absorb_root_yaw();
        assert!((absorbed - 1.2).abs() < 1e-9);

        let target = CatPose::rest();
        blender.schedule(0.12);
        let out = blender.apply(&target, 1.0 / 60.0);
        assert!(
            out.root.yaw.abs() < 1e-6,
            "after absorbing extra yaw into heading, clip-local root.yaw must stay ~0, got {}",
            out.root.yaw
        );
    }
}
