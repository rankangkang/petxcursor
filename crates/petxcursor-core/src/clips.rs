//! All 16 procedural 3D cat animation clips (`JA.CatClips`), monotone PCHIP keyframe
//! splines with `"hit"` impact tangents & bone lag, directional paw reach, and additive
//! scream / drag-stretch layers.

use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::pose::{
    clamp_f64, mix_f64, smoothstep_f64, CatPose, LegId, RigArchetype, TorsoShape, WalkStance, DEG,
    POSE_CHANNELS, TAU,
};
use crate::state_machine::PetAction;

pub const DEFAULT_PAW_YAW: f64 = -45.0 * DEG;
pub const PAW_HIT_PHASE: f64 = 0.4;
pub const PAW_REACH_X: f64 = 5.0;
pub const PAW_REACH_Z: f64 = 40.0;
pub const WALK_STRIDE: f64 = 40.0;
pub const RUN_STRIDE: f64 = 100.0;

pub const MEOW_UP: f64 = 0.17;
pub const MEOW_DOWN: f64 = 0.72;
pub const MEOW_END: f64 = 0.95;

/// Canonical 16 procedural animation clips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipId {
    Idle,
    Walk,
    Run,
    Sit,
    Loading,
    LieDown,
    Sleep,
    Wake,
    PawLeft,
    PawRight,
    PawBoth,
    SpinFall,
    Purr360,
    Stretch,
    Meow,
    Roll,
}

#[derive(Debug, Clone, Copy)]
pub struct ClipSpec {
    pub id: ClipId,
    pub duration: f64,
    pub looping: bool,
    pub next: Option<ClipId>,
    pub stride_length: Option<f64>,
    pub hit_phase: Option<f64>,
    pub reach: Option<(f64, f64)>,
}

impl ClipId {
    pub const ALL: [Self; 16] = [
        Self::Idle,
        Self::Walk,
        Self::Run,
        Self::Sit,
        Self::Loading,
        Self::LieDown,
        Self::Sleep,
        Self::Wake,
        Self::PawLeft,
        Self::PawRight,
        Self::PawBoth,
        Self::SpinFall,
        Self::Purr360,
        Self::Stretch,
        Self::Meow,
        Self::Roll,
    ];

    pub const fn spec(self) -> ClipSpec {
        match self {
            Self::Idle => ClipSpec {
                id: self,
                duration: 4.0,
                looping: true,
                next: None,
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
            Self::Walk => ClipSpec {
                id: self,
                duration: 0.72,
                looping: true,
                next: None,
                stride_length: Some(WALK_STRIDE),
                hit_phase: None,
                reach: None,
            },
            Self::Run => ClipSpec {
                id: self,
                duration: 0.44,
                looping: true,
                next: None,
                stride_length: Some(RUN_STRIDE),
                hit_phase: None,
                reach: None,
            },
            Self::Sit => ClipSpec {
                id: self,
                duration: 4.0,
                looping: true,
                next: None,
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
            Self::Loading => ClipSpec {
                id: self,
                duration: 3.2,
                looping: true,
                next: None,
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
            Self::LieDown => ClipSpec {
                id: self,
                duration: 2.1,
                looping: false,
                next: Some(Self::Sleep),
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
            Self::Sleep => ClipSpec {
                id: self,
                duration: 3.6,
                looping: true,
                next: None,
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
            Self::Wake => ClipSpec {
                id: self,
                duration: 2.8,
                looping: false,
                next: Some(Self::Idle),
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
            Self::PawLeft => ClipSpec {
                id: self,
                duration: 0.42,
                looping: false,
                next: Some(Self::Idle),
                stride_length: None,
                hit_phase: Some(PAW_HIT_PHASE),
                reach: Some((PAW_REACH_X, PAW_REACH_Z)),
            },
            Self::PawRight => ClipSpec {
                id: self,
                duration: 0.42,
                looping: false,
                next: Some(Self::Idle),
                stride_length: None,
                hit_phase: Some(PAW_HIT_PHASE),
                reach: Some((-PAW_REACH_X, PAW_REACH_Z)),
            },
            Self::PawBoth => ClipSpec {
                id: self,
                duration: 0.52,
                looping: false,
                next: Some(Self::Idle),
                stride_length: None,
                hit_phase: Some(PAW_HIT_PHASE),
                reach: Some((0.0, PAW_REACH_Z)),
            },
            Self::SpinFall => ClipSpec {
                id: self,
                duration: 3.6,
                looping: false,
                next: Some(Self::Idle),
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
            Self::Purr360 => ClipSpec {
                id: self,
                duration: 2.6,
                looping: false,
                next: Some(Self::Idle),
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
            Self::Stretch => ClipSpec {
                id: self,
                duration: 2.8,
                looping: true,
                next: None,
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
            Self::Meow => ClipSpec {
                id: self,
                duration: 1.1,
                looping: false,
                next: Some(Self::Idle),
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
            Self::Roll => ClipSpec {
                id: self,
                duration: 0.64,
                looping: true,
                next: None,
                stride_length: None,
                hit_phase: None,
                reach: None,
            },
        }
    }

    pub const fn to_pet_action(self) -> PetAction {
        match self {
            Self::Idle => PetAction::Idle,
            Self::Walk => PetAction::Walk,
            Self::Run => PetAction::Run,
            Self::Sit => PetAction::Sit,
            Self::Loading => PetAction::Loading,
            Self::LieDown => PetAction::LieDown,
            Self::Sleep => PetAction::Sleep,
            Self::Wake => PetAction::Wake,
            Self::PawLeft => PetAction::PawLeft,
            Self::PawRight => PetAction::PawRight,
            Self::PawBoth => PetAction::PawBoth,
            Self::SpinFall => PetAction::Fall,
            Self::Purr360 => PetAction::Purr,
            Self::Stretch => PetAction::Stretch,
            Self::Meow => PetAction::Meow,
            Self::Roll => PetAction::Roll,
        }
    }

    pub const fn from_pet_action(action: PetAction) -> Self {
        match action {
            PetAction::Idle => Self::Idle,
            PetAction::Walk => Self::Walk,
            PetAction::Run => Self::Run,
            PetAction::Sit => Self::Sit,
            PetAction::Loading => Self::Loading,
            PetAction::Stretch | PetAction::Drag => Self::Stretch,
            PetAction::LieDown => Self::LieDown,
            PetAction::Sleep => Self::Sleep,
            PetAction::Wake => Self::Wake,
            PetAction::PawLeft => Self::PawLeft,
            PetAction::PawRight => Self::PawRight,
            PetAction::PawBoth => Self::PawBoth,
            PetAction::Roll => Self::Roll,
            PetAction::Purr => Self::Purr360,
            PetAction::Fall => Self::SpinFall,
            PetAction::Meow => Self::Meow,
        }
    }
}

#[inline]
pub(crate) fn csin(t: f64) -> f64 {
    (TAU * t).sin()
}

#[inline]
pub(crate) fn ccos(t: f64) -> f64 {
    (TAU * t).cos()
}

#[inline]
pub(crate) fn frac(t: f64) -> f64 {
    let f = t % 1.0;
    if f < 0.0 {
        f + 1.0
    } else {
        f
    }
}

#[inline]
pub(crate) fn bump(t: f64, center: f64, width: f64) -> f64 {
    let d = (t - center).abs();
    if d >= width {
        0.0
    } else {
        let u = d / width;
        0.5 * (1.0 + (PI * u).cos())
    }
}

#[inline]
pub(crate) fn win(t: f64, a: f64, b: f64, edge: f64) -> f64 {
    smoothstep_f64(a, a + edge, t) * (1.0 - smoothstep_f64(b - edge, b, t))
}

#[derive(Debug, Clone)]
struct ChannelTrack {
    v: Vec<f64>,
    mi: Vec<f64>,
    mo: Vec<f64>,
}

/// Precomputed monotone PCHIP spline over 70 pose channels with optional `"hit"` tangents
/// and per-channel follow-through lag (`Iq` in `app.js`).
#[derive(Debug, Clone)]
pub(crate) struct PchipSeq {
    times: Vec<f64>,
    tracks: Vec<ChannelTrack>,
    lags: [f64; POSE_CHANNELS],
}

impl PchipSeq {
    pub(crate) fn new(keyframes: &[(f64, CatPose, bool)], lags: [f64; POSE_CHANNELS]) -> Self {
        let n = keyframes.len();
        let times: Vec<f64> = keyframes.iter().map(|(t, _, _)| *t).collect();
        let arrays: Vec<[f64; POSE_CHANNELS]> =
            keyframes.iter().map(|(_, p, _)| p.to_array()).collect();
        let is_hit: Vec<bool> = keyframes.iter().map(|(_, _, h)| *h).collect();

        let mut tracks = Vec::with_capacity(POSE_CHANNELS);
        for ch in 0..POSE_CHANNELS {
            let v: Vec<f64> = arrays.iter().map(|a| a[ch]).collect();
            let mut slope = vec![0.0; n - 1];
            for k in 0..(n - 1) {
                slope[k] = (v[k + 1] - v[k]) / (times[k + 1] - times[k]);
            }
            let mut mi = vec![0.0; n];
            let mut mo = vec![0.0; n];
            for k in 1..(n - 1) {
                if is_hit[k] {
                    mi[k] = 1.6 * slope[k - 1];
                    mo[k] = 0.0;
                } else if slope[k - 1] * slope[k] > 0.0 {
                    let h0 = times[k] - times[k - 1];
                    let h1 = times[k + 1] - times[k];
                    let w0 = 2.0 * h1 + h0;
                    let w1 = h1 + 2.0 * h0;
                    let m = (w0 + w1) / (w0 / slope[k - 1] + w1 / slope[k]);
                    mi[k] = m;
                    mo[k] = m;
                }
            }
            tracks.push(ChannelTrack { v, mi, mo });
        }

        Self {
            times,
            tracks,
            lags,
        }
    }

    fn eval_channel(&self, ch: usize, raw_t: f64) -> f64 {
        let lag = self.lags[ch];
        let t = if lag > 0.0 {
            clamp_f64(
                raw_t
                    - lag
                        * smoothstep_f64(0.0, 3.0 * lag, raw_t)
                        * (1.0 - smoothstep_f64(1.0 - 3.0 * lag, 1.0, raw_t)),
                0.0,
                1.0,
            )
        } else {
            clamp_f64(raw_t, 0.0, 1.0)
        };

        let n = self.times.len();
        let mut idx = 0usize;
        while idx < n - 2 && t > self.times[idx + 1] {
            idx += 1;
        }
        let dt = self.times[idx + 1] - self.times[idx];
        let u = (t - self.times[idx]) / dt;
        let u2 = u * u;
        let u3 = u2 * u;
        let tr = &self.tracks[ch];
        (2.0 * u3 - 3.0 * u2 + 1.0) * tr.v[idx]
            + (u3 - 2.0 * u2 + u) * dt * tr.mo[idx]
            + (3.0 * u2 - 2.0 * u3) * tr.v[idx + 1]
            + (u3 - u2) * dt * tr.mi[idx + 1]
    }

    pub(crate) fn eval(&self, t: f64) -> CatPose {
        let mut out = [0.0; POSE_CHANNELS];
        for (ch, slot) in out.iter_mut().enumerate() {
            *slot = self.eval_channel(ch, t);
        }
        CatPose::from_array(&out)
    }
}

pub(crate) fn make_lags(head: f64, ear_l: f64, ear_r: f64, tail: f64) -> [f64; POSE_CHANNELS] {
    let mut lags = [0.0; POSE_CHANNELS];
    lags[16..22].fill(head);
    lags[22..24].fill(ear_l);
    lags[24..26].fill(ear_r);
    lags[42..49].fill(tail);
    lags
}

// --- Base canonical poses ---

fn base_standing() -> CatPose {
    let mut p = CatPose::rest();
    p.pelvis.y = 28.0;
    p.pelvis.z = -16.5;
    p.chest.y = 29.5;
    p.chest.z = 14.0;
    p.head.y = 53.0;
    p.head.z = 23.0;
    p
}

fn base_idle() -> CatPose {
    let mut p = base_standing();
    p.tail.lift = 50.0 * DEG;
    p.tail.curl_up = 55.0 * DEG;
    p.tail.side = 0.0;
    p.tail.curl_side = 0.0;
    p
}

/// Canonical standing idle start pose (`Jq = wV(0)`).
pub fn idle_zero_pose() -> CatPose {
    pose_idle(0.0)
}

fn base_sit() -> CatPose {
    let mut p = CatPose::rest();
    p.pelvis.y = 14.0;
    p.pelvis.z = -6.0;
    p.chest.y = 33.0;
    p.chest.z = 3.5;
    p.head.y = 62.5;
    p.head.z = 12.0;
    p.head.yaw = 0.47;
    p.head.roll = 0.15;
    p.head.pitch = -0.04;
    p.leg_fl.x = 7.5;
    p.leg_fl.z = 18.0;
    p.leg_fr.x = -7.5;
    p.leg_fr.z = 18.0;
    p.leg_bl.x = 16.0;
    p.leg_bl.z = 8.0;
    p.leg_br.x = -16.0;
    p.leg_br.z = 8.0;
    p.tail.lift = 0.0;
    p.tail.side = 2.35;
    p.tail.curl_up = 0.0;
    p.tail.curl_side = -2.1;
    p
}

fn base_sleep() -> CatPose {
    let mut p = CatPose::rest();
    p.pelvis.x = 6.0;
    p.pelvis.y = 12.0;
    p.pelvis.z = -15.0;
    p.chest.x = -2.0;
    p.chest.y = 12.0;
    p.chest.z = 5.0;
    p.head.x = 4.0;
    p.head.y = 14.0;
    p.head.z = 22.0;
    p.head.yaw = 52.0 * DEG;
    p.head.pitch = 10.0 * DEG;
    p.head.roll = 14.0 * DEG;
    p.ear_l.pitch = 8.0 * DEG;
    p.ear_l.splay = 6.0 * DEG;
    p.ear_r.pitch = 8.0 * DEG;
    p.ear_r.splay = 4.0 * DEG;
    p.leg_fl.x = 13.0;
    p.leg_fl.z = 9.0;
    p.leg_fl.curl = 1.0;
    p.leg_fr.x = -4.0;
    p.leg_fr.z = 16.0;
    p.leg_fr.curl = 1.0;
    p.leg_bl.x = 17.0;
    p.leg_bl.z = 1.0;
    p.leg_bl.curl = 0.6;
    p.leg_br.x = -9.0;
    p.leg_br.z = -10.0;
    p.leg_br.curl = 0.6;
    p.tail.lift = -10.0 * DEG;
    p.tail.side = 84.0 * DEG;
    p.tail.curl_up = 0.0;
    p.tail.curl_side = 140.0 * DEG;
    p.eyes.open = 0.0;
    p.shadow.scale = 1.05;
    p
}

fn base_roll() -> CatPose {
    let mut p = CatPose::rest();
    p.root.pivot_y = 22.0;
    p.pelvis.y = 18.0;
    p.pelvis.z = -10.0;
    p.chest.y = 26.0;
    p.chest.z = 0.0;
    p.head.y = 21.0;
    p.head.z = 14.0;
    p.head.pitch = 32.0 * DEG;
    p.leg_fl.x = 7.0;
    p.leg_fl.y = 3.0;
    p.leg_fl.z = 6.0;
    p.leg_fl.curl = 1.0;
    p.leg_fr.x = -7.0;
    p.leg_fr.y = 3.0;
    p.leg_fr.z = 6.0;
    p.leg_fr.curl = 1.0;
    p.leg_bl.x = 9.0;
    p.leg_bl.y = 2.0;
    p.leg_bl.z = -2.0;
    p.leg_bl.curl = 1.0;
    p.leg_br.x = -9.0;
    p.leg_br.y = 2.0;
    p.leg_br.z = -2.0;
    p.leg_br.curl = 1.0;
    p.tail.lift = -115.0 * DEG;
    p.tail.curl_up = -120.0 * DEG;
    p.tail.ground = 0.0;
    p
}

// --- Clip 1: idle ---

pub fn pose_idle(q: f64) -> CatPose {
    let mut p = base_idle();
    let breathe = 0.5 - 0.5 * ccos(2.0 * q);
    p.chest.y += 0.9 * breathe;
    p.pelvis.y += 0.5 * breathe;
    p.head.y += 1.4 * (0.5 - 0.5 * ccos(2.0 * q - 0.08));
    p.head.x += 0.9 * csin(q);
    p.head.yaw += 6.0 * DEG * bump(q, 0.62, 0.2);
    p.head.roll += 4.0 * DEG * bump(q, 0.62, 0.22);
    p.pelvis.x += 0.7 * csin(q);
    p.chest.x += 0.7 * csin(q);
    p.tail.side += 14.0 * DEG * csin(q);
    p.tail.curl_side += 30.0 * DEG * csin(q - 0.14);
    p.tail.curl_up += 8.0 * DEG * csin(2.0 * q - 0.2);
    p.eyes.open = 1.0 - bump(q, 0.3, 0.035);
    let twitch = bump(q, 0.545, 0.022) + 0.7 * bump(q, 0.6, 0.022);
    p.ear_l.splay += 24.0 * DEG * twitch;
    p.ear_l.pitch += 14.0 * DEG * twitch;
    p
}

// --- Clip 2 & 3: walk & run ---

pub(crate) struct GaitFoot {
    pub(crate) z: f64,
    pub(crate) y: f64,
    pub(crate) curl: f64,
    pub(crate) swing: f64,
}

pub(crate) fn gait_foot(phase: f64, stride: f64, duty: f64, lift: f64) -> GaitFoot {
    let q = frac(phase);
    let half = stride * duty * 0.5;
    if q < duty {
        return GaitFoot {
            z: half - stride * q,
            y: 0.0,
            curl: 0.0,
            swing: 0.0,
        };
    }
    let u = (q - duty) / (1.0 - duty);
    let sw = 1.0 - duty;
    let m = -stride * sw;
    let u2 = u * u;
    let u3 = u2 * u;
    let z = (2.0 * u3 - 3.0 * u2 + 1.0) * -half
        + (u3 - 2.0 * u2 + u) * m
        + (3.0 * u2 - 2.0 * u3) * half
        + (u3 - u2) * m;
    let y = lift * (PI * u.powf(0.85)).sin().powf(1.25);
    let curl = (PI * u.powf(0.7)).sin().powi(2);
    let swing = (PI * u).sin();
    GaitFoot { z, y, curl, swing }
}

pub fn pose_walk(q: f64) -> CatPose {
    let mut p = base_standing();
    const DUTY: f64 = 0.62;
    const OFFSETS: [(LegId, f64); 4] = [
        (LegId::BL, 0.0),
        (LegId::FL, 0.25),
        (LegId::BR, 0.5),
        (LegId::FR, 0.75),
    ];
    for (id, off) in OFFSETS {
        let lift = if id.is_front() { 10.5 } else { 9.0 };
        let g = gait_foot(q - off, WALK_STRIDE, DUTY, lift);
        let leg = p.leg_mut(id);
        leg.z += g.z;
        leg.y = g.y;
        leg.curl = 0.8 * g.curl;
        leg.x = id.side() * (8.6 - 1.4 * g.swing);
    }
    p.pelvis.y = 27.4 + 1.3 * ccos(2.0 * q - 0.62);
    p.chest.y = 29.0 + 1.3 * ccos(2.0 * q - 1.12);
    p.pelvis.x = 1.6 * ccos(q - 0.31);
    p.chest.x = 1.4 * ccos(q - 0.56);
    p.pelvis.roll = 6.0 * DEG * ccos(q - 0.31);
    p.chest.roll = 5.0 * DEG * ccos(q - 0.56);
    p.head.y = 52.0 + 1.2 * ccos(2.0 * q - 1.28);
    p.head.z = 24.5 + 0.8 * ccos(2.0 * q - 0.3);
    p.head.x = 1.0 * ccos(q - 0.62);
    p.head.pitch = 3.0 * DEG + 2.2 * DEG * ccos(2.0 * q - 0.2);
    p.head.roll = -2.0 * DEG * ccos(q - 0.6);
    let ear_p = 5.0 * DEG + 3.0 * DEG * ccos(2.0 * q - 0.45);
    p.ear_l.pitch = ear_p;
    p.ear_r.pitch = ear_p;
    p.tail.lift = 48.0 * DEG + 4.0 * DEG * ccos(2.0 * q - 0.8);
    p.tail.curl_up = 62.0 * DEG + 9.0 * DEG * ccos(2.0 * q - 1.05);
    p.tail.side = 12.0 * DEG * ccos(q - 0.45);
    p.tail.curl_side = 30.0 * DEG * ccos(q - 0.68);
    p
}

pub fn pose_run(q: f64) -> CatPose {
    let mut p = base_standing();
    const DUTY: f64 = 0.27;
    const OFFSETS: [(LegId, f64); 4] = [
        (LegId::BL, 0.0),
        (LegId::BR, 0.07),
        (LegId::FR, 0.43),
        (LegId::FL, 0.51),
    ];
    let c = ccos(q - 0.36);
    let a = 0.5 + 0.5 * ccos(2.0 * q - 0.74);
    for (id, off) in OFFSETS {
        let front = id.is_front();
        let g = gait_foot(q - off, RUN_STRIDE, DUTY, if front { 13.0 } else { 12.0 });
        let leg = p.leg_mut(id);
        leg.z = (if front { 22.0 } else { -16.0 }) + g.z;
        leg.y = g.y;
        leg.curl = 0.9 * g.curl;
        leg.x = id.side() * (if front { 7.5 } else { 9.0 });
    }
    p.pelvis.y = 26.0 + 4.0 * a + 4.5 * ccos(q - 0.86);
    p.chest.y = 27.0 + 4.0 * a + 4.0 * ccos(q - 0.3);
    p.pelvis.z = -16.0 - 4.5 * c;
    p.chest.z = 14.0 + 5.0 * c;
    p.head.y = 47.0 + 4.0 * a + 2.6 * ccos(q - 0.36);
    p.head.z = 27.0 + 5.0 * c;
    p.head.pitch = 7.0 * DEG - 6.0 * DEG * ccos(q - 0.42);
    let ear_p = 18.0 * DEG + 7.0 * DEG * ccos(q - 0.62);
    p.ear_l.pitch = ear_p;
    p.ear_r.pitch = ear_p;
    p.ear_l.splay = 6.0 * DEG;
    p.ear_r.splay = 6.0 * DEG;
    p.tail.lift = 20.0 * DEG + 13.0 * DEG * ccos(q - 0.16);
    p.tail.curl_up = 12.0 * DEG + 28.0 * DEG * ccos(q - 0.42);
    p.tail.side = 5.0 * DEG * csin(q);
    p.tail.curl_side = 10.0 * DEG * csin(q - 0.15);
    p.tail.wave = 0.1;
    p.tail.phase = -TAU * q;
    p.shadow.scale = 1.0 - 0.1 * a;
    p.shadow.alpha = 1.0 - 0.15 * a;
    p
}

// --- Clip 4 & 5: sit & loading ---

pub fn pose_sit(q: f64) -> CatPose {
    let mut p = base_sit();
    let breathe = 0.5 - 0.5 * ccos(2.0 * q);
    p.chest.y += 0.9 * breathe;
    p.head.y += 1.3 * (0.5 - 0.5 * ccos(2.0 * q - 0.08));
    p.head.x += 0.5 * csin(q);
    p.head.roll += 3.0 * DEG * csin(q);
    p.tail.curl_side += 16.0 * DEG * csin(q - 0.1);
    p.tail.side += 4.0 * DEG * csin(q);
    p.tail.curl_up += 14.0 * DEG * bump(q, 0.55, 0.13);
    p.eyes.open = 1.0 - bump(q, 0.4, 0.035);
    let twitch = bump(q, 0.7, 0.025);
    p.ear_r.splay += 22.0 * DEG * twitch;
    p.ear_r.pitch += 12.0 * DEG * twitch;
    p
}

pub fn pose_loading(q: f64) -> CatPose {
    let mut p = base_sit();
    let breathe = 0.5 - 0.5 * ccos(2.0 * q);
    p.chest.y += 0.8 * breathe;
    p.head.y += 1.3 * (0.5 - 0.5 * ccos(2.0 * q - 0.08));
    let a = win(q, 0.12, 0.46, 0.09);
    let c = win(q, 0.58, 0.92, 0.09);
    p.head.roll += 9.0 * DEG * a - 8.0 * DEG * c;
    p.head.x += 1.6 * a - 1.4 * c;
    p.ear_l.splay += 5.0 * DEG * a;
    p.ear_r.splay += 5.0 * DEG * c;
    p.eyes.look_x = 0.0;
    p.eyes.open = 1.0 - bump(q, 0.53, 0.03);
    p.tail.curl_side += 16.0 * DEG * csin(q - 0.1);
    p.tail.side += 4.0 * DEG * csin(q);
    p.spinner.alpha = 1.0;
    p.spinner.phase = frac(0.75 + 4.0 * q);
    p
}

// --- Clip 6 & 7: lieDown & sleep ---

pub fn pose_sleep(q: f64) -> CatPose {
    let mut p = base_sleep();
    let breathe = 0.5 - 0.5 * ccos(q);
    p.root.squash = 1.0 + 0.035 * breathe;
    p.chest.y += 1.3 * breathe;
    p.pelvis.y += 1.0 * breathe;
    p.head.y += 0.7 * (0.5 - 0.5 * ccos(q - 0.08));
    p.tail.curl_side += 5.0 * DEG * breathe;
    let twitch = bump(q, 0.72, 0.03) + 0.6 * bump(q, 0.79, 0.03);
    p.ear_l.splay += 14.0 * DEG * twitch;
    p.fx.zzz = 1.0;
    p.fx.phase = q;
    p
}

fn lie_down_seq() -> &'static PchipSeq {
    static SEQ: OnceLock<PchipSeq> = OnceLock::new();
    SEQ.get_or_init(|| {
        let jq = idle_zero_pose();
        let ev = pose_sleep(0.0);
        let bq = base_sit();
        let pa = base_sleep();

        let mut k1 = bq;
        k1.eyes.open = 1.0;
        k1.head.pitch = 3.0 * DEG;

        let mut k2 = k1;
        k2.head.y = 61.0;

        let mut k3 = bq;
        k3.pelvis.y = 11.0;
        k3.pelvis.z = -12.0;
        k3.chest.y = 12.0;
        k3.chest.z = 6.0;
        k3.head.y = 32.0;
        k3.head.z = 16.0;
        k3.head.pitch = 6.0 * DEG;
        k3.head.yaw = 8.0 * DEG;
        k3.leg_fl.x = 8.0;
        k3.leg_fl.z = 24.0;
        k3.leg_fr.x = -8.0;
        k3.leg_fr.z = 24.0;
        k3.leg_bl.x = 13.0;
        k3.leg_bl.z = -5.0;
        k3.leg_br.x = -12.0;
        k3.leg_br.z = -6.0;
        k3.tail.side = 112.0 * DEG;
        k3.tail.curl_side = 0.0;
        k3.eyes.open = 0.78;

        let mut k4 = pa;
        k4.pelvis.y = 13.0;
        k4.head.y = 22.0;
        k4.head.x = 5.0;
        k4.head.z = 21.0;
        k4.head.yaw = 36.0 * DEG;
        k4.head.roll = 5.0 * DEG;
        k4.head.pitch = 2.0 * DEG;
        k4.chest.y = 13.0;
        k4.leg_fl.z = 19.0;
        k4.leg_fl.curl = 0.6;
        k4.leg_fr.z = 19.0;
        k4.leg_fr.curl = 0.6;
        k4.tail.curl_side = 100.0 * DEG;
        k4.eyes.open = 0.08;

        let mut k5 = ev;
        k5.root.squash = 0.95;
        k5.head.y = 13.2;
        k5.fx.zzz = 0.0;

        PchipSeq::new(
            &[
                (0.0, jq, false),
                (0.26, k1, false),
                (0.36, k2, false),
                (0.58, k3, false),
                (0.78, k4, false),
                (0.90, k5, false),
                (1.0, ev, false),
            ],
            make_lags(0.02, 0.03, 0.03, 0.05),
        )
    })
}

pub fn pose_lie_down(q: f64) -> CatPose {
    let mut p = lie_down_seq().eval(q);
    p.eyes.open *= 1.0 - bump(q, 0.33, 0.045);
    p.leg_bl.y += 3.5 * bump(q, 0.12, 0.07);
    p.leg_br.y += 3.5 * bump(q, 0.19, 0.07);
    p.leg_fl.y += 3.0 * bump(q, 0.43, 0.05);
    p.leg_fr.y += 3.0 * bump(q, 0.50, 0.05);
    p.fx.zzz = smoothstep_f64(0.92, 1.0, q);
    p.fx.phase = 0.0;
    p
}

// --- Clip 8: wake ---

pub(crate) fn apply_head_shake(p: &mut CatPose, t: f64, a: f64, b: f64, cycles: f64) {
    if t <= a || t >= b {
        return;
    }
    let u = (t - a) / (b - a);
    let env = (PI * u).sin().powf(1.2);
    let s0 = csin(cycles * u);
    let s_ear = csin(cycles * u - 0.16);
    p.head.roll += 15.0 * DEG * env * s0;
    p.head.yaw += 13.0 * DEG * env * s0;
    p.ear_l.splay += 20.0 * DEG * env * (0.6 - s_ear);
    p.ear_r.splay += 20.0 * DEG * env * (0.6 + s_ear);
    p.chest.roll += 4.0 * DEG * env * csin(cycles * u - 0.1);
    p.tail.curl_side -= 14.0 * DEG * env * csin(cycles * u - 0.3);
    p.eyes.open *= 1.0 - 0.95 * smoothstep_f64(0.0, 0.2, u) * (1.0 - smoothstep_f64(0.8, 1.0, u));
}

fn wake_seq() -> &'static PchipSeq {
    static SEQ: OnceLock<PchipSeq> = OnceLock::new();
    SEQ.get_or_init(|| {
        let jq = idle_zero_pose();
        let ev = pose_sleep(0.0);
        let pa = base_sleep();

        let mut k1 = pa;
        k1.head.y = 24.0;
        k1.head.x = 8.0;
        k1.head.yaw = 26.0 * DEG;
        k1.head.roll = 4.0 * DEG;
        k1.head.pitch = 0.0;
        k1.eyes.open = 0.55;
        k1.fx.zzz = 0.0;

        let mut k2 = k1;
        k2.head.y = 24.6;

        let mut k3 = jq;
        k3.pelvis.y = 21.0;
        k3.pelvis.z = -14.0;
        k3.chest.y = 19.0;
        k3.chest.z = 7.0;
        k3.head.y = 40.0;
        k3.head.z = 18.0;
        k3.head.pitch = 4.0 * DEG;
        k3.leg_fl.z = 20.0;
        k3.leg_fr.z = 20.0;
        k3.tail.lift = 30.0 * DEG;
        k3.tail.side = 20.0 * DEG;
        k3.tail.curl_side = 30.0 * DEG;
        k3.eyes.open = 0.6;

        let mut k4 = jq;
        k4.pelvis.y = 32.0;
        k4.pelvis.z = -18.0;
        k4.chest.y = 13.0;
        k4.chest.z = 7.0;
        k4.head.y = 27.0;
        k4.head.z = 21.0;
        k4.head.pitch = -8.0 * DEG;
        k4.leg_fl.x = 11.0;
        k4.leg_fl.z = 38.0;
        k4.leg_fr.x = -11.0;
        k4.leg_fr.z = 38.0;
        k4.leg_bl.x = 11.0;
        k4.leg_bl.z = -18.0;
        k4.leg_br.x = -11.0;
        k4.leg_br.z = -18.0;
        k4.ear_l.pitch = 13.0 * DEG;
        k4.ear_l.splay = 10.0 * DEG;
        k4.ear_r.pitch = 13.0 * DEG;
        k4.ear_r.splay = 10.0 * DEG;
        k4.tail.lift = 88.0 * DEG;
        k4.tail.curl_up = 55.0 * DEG;
        k4.eyes.open = 0.0;

        let mut k5 = k4;
        k5.pelvis.y = 33.5;
        k5.pelvis.z = -19.0;
        k5.chest.y = 11.5;
        k5.head.y = 25.0;
        k5.head.pitch = -14.0 * DEG;
        k5.leg_fl.z = 40.0;
        k5.leg_fr.z = 40.0;
        k5.tail.lift = 96.0 * DEG;
        k5.tail.curl_up = 40.0 * DEG;

        let mut k6 = jq;
        k6.pelvis.y = 27.0;
        k6.chest.y = 31.0;
        k6.chest.z = 15.0;
        k6.head.y = 55.0;
        k6.head.z = 24.0;
        k6.head.pitch = -3.0 * DEG;
        k6.eyes.open = 0.35;

        PchipSeq::new(
            &[
                (0.0, ev, false),
                (0.13, k1, false),
                (0.20, k2, false),
                (0.34, k3, false),
                (0.46, k4, false),
                (0.60, k5, false),
                (0.74, k6, false),
                (0.90, jq, false),
                (1.0, jq, false),
            ],
            make_lags(0.0, 0.025, 0.025, 0.035),
        )
    })
}

pub fn pose_wake(q: f64) -> CatPose {
    let mut p = wake_seq().eval(q);
    p.fx.zzz = 1.0 - smoothstep_f64(0.0, 0.09, q);
    p.fx.phase = 0.0;
    p.leg_fl.y += 4.0 * bump(q, 0.27, 0.05) + 3.0 * bump(q, 0.40, 0.05) + 5.0 * bump(q, 0.66, 0.05);
    p.leg_fr.y += 4.0 * bump(q, 0.31, 0.05) + 3.0 * bump(q, 0.43, 0.05) + 5.0 * bump(q, 0.70, 0.05);
    let quiver = win(q, 0.44, 0.62, 0.05) * (q * 230.0).sin();
    p.tail.curl_side += 8.0 * DEG * quiver;
    apply_head_shake(&mut p, q, 0.76, 0.93, 3.5);
    p.eyes.open *= 1.0 - bump(q, 0.17, 0.03);
    p
}

// --- Clips 9, 10, 11: pawLeft, pawRight, pawBoth ---

fn build_paw_seq(base: CatPose, wide_silhouette: bool) -> PchipSeq {
    let mut windup = base;
    if wide_silhouette {
        windup.root.yaw = 24.0 * DEG;
        windup.pelvis.x = 0.0;
        windup.pelvis.y = 21.0;
        windup.pelvis.z = -13.0;
        windup.chest.x = -4.0;
        windup.chest.y = 36.0;
        windup.chest.z = 7.0;
        windup.chest.roll = 10.0 * DEG;
        windup.head.x = -9.0;
        windup.head.y = 57.0;
        windup.head.z = 14.0;
        windup.head.yaw = 2.0 * DEG;
        windup.head.pitch = 2.0 * DEG;
        windup.head.roll = -16.0 * DEG;
        windup.leg_fl.x = 38.0;
        windup.leg_fl.y = 55.0;
        windup.leg_fl.z = 10.0;
        windup.leg_fl.curl = 0.1;
    } else {
        windup.root.yaw = 0.0;
        windup.pelvis.x = 0.0;
        windup.pelvis.y = 21.0;
        windup.pelvis.z = -15.0;
        windup.chest.x = -4.0;
        windup.chest.y = 36.0;
        windup.chest.z = 2.0;
        windup.chest.roll = 10.0 * DEG;
        windup.head.x = -9.0;
        windup.head.y = 57.0;
        windup.head.z = 6.0;
        windup.head.yaw = 4.0 * DEG;
        windup.head.pitch = 2.0 * DEG;
        windup.head.roll = -14.0 * DEG;
        windup.leg_fl.x = 27.0;
        windup.leg_fl.y = 47.0;
        windup.leg_fl.z = 26.0;
        windup.leg_fl.curl = 0.15;
    }
    windup.leg_fr.z = 16.0;
    windup.ear_l.pitch = 10.0 * DEG;
    windup.ear_r.pitch = 10.0 * DEG;
    windup.tail.side = -10.0 * DEG;
    windup.tail.curl_side = -24.0 * DEG;

    let mut hit = base;
    hit.pelvis.x = 0.0;
    hit.pelvis.y = 26.5;
    hit.pelvis.z = -12.0;
    hit.chest.x = 2.0;
    hit.chest.y = 20.5;
    hit.chest.z = 18.0;
    hit.chest.roll = 7.0 * DEG;
    hit.head.x = 0.0;
    hit.head.y = 39.0;
    hit.head.z = 25.0;
    hit.head.yaw = 6.0 * DEG;
    hit.head.pitch = 14.0 * DEG;
    hit.head.roll = 5.0 * DEG;
    hit.leg_fl.x = PAW_REACH_X;
    hit.leg_fl.y = 0.0;
    hit.leg_fl.z = PAW_REACH_Z;
    hit.leg_fl.curl = 0.0;
    hit.leg_fr.z = 16.0;
    hit.ear_l.pitch = 24.0 * DEG;
    hit.ear_l.splay = 6.0 * DEG;
    hit.ear_r.pitch = 24.0 * DEG;
    hit.ear_r.splay = 6.0 * DEG;
    hit.tail.lift = 60.0 * DEG;
    hit.tail.side = 4.0 * DEG;
    hit.tail.curl_side = 4.0 * DEG;

    let mut follow = hit;
    follow.chest.y = 19.8;
    follow.head.y = 38.0;
    follow.leg_fl.z = PAW_REACH_Z + 0.6;

    let mut recover = base;
    recover.chest.y = 28.0;
    recover.chest.z = 14.5;
    recover.head.y = 50.0;
    recover.head.z = 23.5;
    recover.head.pitch = 4.0 * DEG;
    recover.leg_fl.x = 9.0;
    recover.leg_fl.y = 7.0;
    recover.leg_fl.z = 25.0;
    recover.leg_fl.curl = 0.5;

    PchipSeq::new(
        &[
            (0.0, base, false),
            (0.24, windup, false),
            (PAW_HIT_PHASE, hit, true),
            (0.55, follow, false),
            (0.76, recover, false),
            (1.0, base, false),
        ],
        make_lags(0.0, 0.03, 0.03, 0.07),
    )
}

struct PawPair {
    narrow: PchipSeq,
    wide: PchipSeq,
}

fn paw_left_pair() -> &'static PawPair {
    static PAIR: OnceLock<PawPair> = OnceLock::new();
    PAIR.get_or_init(|| {
        let jq = idle_zero_pose();
        PawPair {
            narrow: build_paw_seq(jq, false),
            wide: build_paw_seq(jq, true),
        }
    })
}

fn paw_right_pair() -> &'static PawPair {
    static PAIR: OnceLock<PawPair> = OnceLock::new();
    PAIR.get_or_init(|| {
        let jq_mirrored = idle_zero_pose().mirrored();
        PawPair {
            narrow: build_paw_seq(jq_mirrored, false),
            wide: build_paw_seq(jq_mirrored, true),
        }
    })
}

pub(crate) fn paw_silhouette_blend(yaw: f64, side: f64) -> f64 {
    smoothstep_f64(-0.6, 0.6, -side * yaw.sin()).max(smoothstep_f64(-0.1, 0.6, -yaw.cos()))
}

fn eval_single_paw(q: f64, yaw: f64, side: f64) -> CatPose {
    let blend = paw_silhouette_blend(yaw, side);
    let pair = if side > 0.0 {
        paw_left_pair()
    } else {
        paw_right_pair()
    };
    let mut p = pair.narrow.eval(q).lerp(&pair.wide.eval(q), blend);
    let c = p.root.yaw.cos();
    let s = p.root.yaw.sin();
    for leg_id in [LegId::FR, LegId::BL, LegId::BR] {
        let leg = p.leg_mut(leg_id);
        let x = leg.x;
        let z = leg.z;
        leg.x = x * c - z * s;
        leg.z = z * c + x * s;
    }
    p.fx.impact_l = if q < PAW_HIT_PHASE {
        0.0
    } else {
        clamp_f64(1.0 - (q - PAW_HIT_PHASE) / 0.36, 0.0, 1.0).powf(1.4)
    };
    if q >= PAW_HIT_PHASE {
        p.fx.phase = if q < 1.0 {
            clamp_f64((q - PAW_HIT_PHASE) / 0.36, 0.0, 1.0)
        } else {
            0.0
        };
    }
    if side > 0.0 {
        p
    } else {
        p.mirrored()
    }
}

pub fn pose_paw_left(q: f64, yaw: f64) -> CatPose {
    eval_single_paw(q, yaw, 1.0)
}

pub fn pose_paw_right(q: f64, yaw: f64) -> CatPose {
    eval_single_paw(q, yaw, -1.0)
}

fn paw_both_seq() -> &'static PchipSeq {
    static SEQ: OnceLock<PchipSeq> = OnceLock::new();
    SEQ.get_or_init(|| {
        let jq = idle_zero_pose();

        let set_front = |p: &mut CatPose, x: f64, y: f64, z: f64, curl: f64| {
            p.leg_fl.x = x;
            p.leg_fl.y = y;
            p.leg_fl.z = z;
            p.leg_fl.curl = curl;
            p.leg_fr.x = -x;
            p.leg_fr.y = y;
            p.leg_fr.z = z;
            p.leg_fr.curl = curl;
        };

        let mut k1 = jq;
        k1.pelvis.y = 22.0;
        k1.pelvis.z = -15.0;
        k1.chest.y = 25.0;
        k1.chest.z = 9.0;
        k1.head.x = 0.0;
        k1.head.y = 46.0;
        k1.head.z = 19.0;
        k1.head.pitch = 6.0 * DEG;
        k1.ear_l.pitch = 8.0 * DEG;
        k1.ear_r.pitch = 8.0 * DEG;
        set_front(&mut k1, 11.0, 4.0, 19.0, 0.5);

        let mut k2 = jq;
        k2.pelvis.x = 0.0;
        k2.pelvis.y = 21.0;
        k2.pelvis.z = -13.0;
        k2.chest.x = 0.0;
        k2.chest.y = 43.0;
        k2.chest.z = 0.0;
        k2.head.x = 0.0;
        k2.head.y = 65.0;
        k2.head.z = 6.0;
        k2.head.yaw = 0.0;
        k2.head.pitch = -4.0 * DEG;
        k2.head.roll = 0.0;
        k2.ear_l.pitch = 10.0 * DEG;
        k2.ear_l.splay = 8.0 * DEG;
        k2.ear_r.pitch = 10.0 * DEG;
        k2.ear_r.splay = 8.0 * DEG;
        k2.tail.lift = 25.0 * DEG;
        k2.tail.curl_up = 50.0 * DEG;
        k2.tail.side = 0.0;
        k2.tail.curl_side = 0.0;
        k2.eyes.open = 1.12;
        set_front(&mut k2, 39.0, 58.0, 9.0, 0.1);

        let mut k3 = jq;
        k3.pelvis.x = 0.0;
        k3.pelvis.y = 28.0;
        k3.pelvis.z = -11.0;
        k3.chest.x = 0.0;
        k3.chest.y = 19.5;
        k3.chest.z = 18.0;
        k3.head.x = 0.0;
        k3.head.y = 37.0;
        k3.head.z = 26.0;
        k3.head.yaw = 0.0;
        k3.head.pitch = 16.0 * DEG;
        k3.head.roll = 0.0;
        k3.ear_l.pitch = 28.0 * DEG;
        k3.ear_l.splay = 10.0 * DEG;
        k3.ear_r.pitch = 28.0 * DEG;
        k3.ear_r.splay = 10.0 * DEG;
        k3.tail.lift = 72.0 * DEG;
        k3.tail.side = 0.0;
        k3.tail.curl_side = 0.0;
        set_front(&mut k3, 7.5, 0.0, PAW_REACH_Z, 0.0);

        let mut k4 = k3;
        k4.chest.y = 18.6;
        k4.head.y = 35.5;

        let mut k5 = jq;
        k5.chest.y = 28.0;
        k5.chest.z = 14.5;
        k5.head.x = 0.0;
        k5.head.y = 50.0;
        k5.head.z = 23.5;
        k5.head.pitch = 4.0 * DEG;
        set_front(&mut k5, 9.5, 6.0, 25.0, 0.5);

        PchipSeq::new(
            &[
                (0.0, jq, false),
                (0.07, k1, false),
                (0.27, k2, false),
                (PAW_HIT_PHASE, k3, true),
                (0.56, k4, false),
                (0.78, k5, false),
                (1.0, jq, false),
            ],
            make_lags(0.0, 0.03, 0.03, 0.07),
        )
    })
}

pub fn pose_paw_both(q: f64, yaw: f64) -> CatPose {
    let mut p = paw_both_seq().eval(q);
    let a = -38.0
        * DEG
        * yaw.sin()
        * smoothstep_f64(0.04, 0.24, q)
        * (1.0 - smoothstep_f64(0.28, PAW_HIT_PHASE, q));
    p.root.yaw += a;
    let ca = a.cos();
    let sa = a.sin();
    for leg_id in [LegId::BL, LegId::BR] {
        let leg = p.leg_mut(leg_id);
        let x = leg.x;
        let z = leg.z;
        leg.x = x * ca - z * sa;
        leg.z = z * ca + x * sa;
    }
    let imp = if q < PAW_HIT_PHASE {
        0.0
    } else {
        clamp_f64(1.0 - (q - PAW_HIT_PHASE) / 0.36, 0.0, 1.0).powf(1.4)
    };
    p.fx.impact_l = imp;
    p.fx.impact_r = imp;
    if q >= PAW_HIT_PHASE {
        p.fx.phase = if q < 1.0 {
            clamp_f64((q - PAW_HIT_PHASE) / 0.36, 0.0, 1.0)
        } else {
            0.0
        };
    }
    p
}

// --- Pivot footwork helper (`vq`) shared by purr360 & spinFall ---

fn apply_pivot_footwork(
    p: &mut CatPose,
    yaw: f64,
    step_ang: f64,
    duty: f64,
    lift: f64,
    weight: f64,
) {
    const PHASES: [(LegId, f64); 4] = [
        (LegId::FL, 0.0),
        (LegId::BR, 0.04),
        (LegId::FR, 0.5),
        (LegId::BL, 0.54),
    ];
    for (leg_id, ph) in PHASES {
        let u = frac(yaw / step_ang - ph);
        let leg = p.leg_mut(leg_id);
        let mut fa = 0.0;
        let mut curl_add = 0.0;
        let mut ang = if u < duty {
            step_ang * (duty * 0.5 - u)
        } else {
            let s = (u - duty) / (1.0 - duty);
            fa = (PI * s).sin();
            curl_add = fa * fa;
            step_ang * duty * (smoothstep_f64(0.0, 1.0, s) - 0.5)
        };
        ang *= weight;
        let x = leg.x;
        let z = leg.z;
        let ca = ang.cos();
        let sa = ang.sin();
        leg.x = x * ca + z * sa;
        leg.z = z * ca - x * sa;
        leg.y += lift * weight * fa;
        leg.curl = leg.curl.max(0.9 * weight * curl_add);
    }
}

// --- Clip 12: purr360 ---

fn purr360_seq() -> &'static PchipSeq {
    static SEQ: OnceLock<PchipSeq> = OnceLock::new();
    SEQ.get_or_init(|| {
        let jq = idle_zero_pose();

        let mut k1 = jq;
        k1.chest.y = 27.0;
        k1.head.y = 49.0;
        k1.head.pitch = 6.0 * DEG;
        k1.pelvis.y = 26.0;
        k1.tail.lift = 60.0 * DEG;

        let mut k2 = jq;
        k2.chest.y = 32.0;
        k2.chest.z = 14.0;
        k2.pelvis.y = 29.5;
        k2.head.y = 57.0;
        k2.head.z = 22.0;
        k2.head.pitch = -7.0 * DEG;
        k2.tail.lift = 90.0 * DEG;
        k2.tail.curl_up = 6.0 * DEG;

        let mut k3 = jq;
        k3.chest.y = 28.5;
        k3.head.y = 51.0;

        PchipSeq::new(
            &[
                (0.0, jq, false),
                (0.07, k1, false),
                (0.17, k2, false),
                (0.84, k2, false),
                (0.93, k3, false),
                (1.0, jq, false),
            ],
            make_lags(0.0, 0.02, 0.02, 0.03),
        )
    })
}

pub fn pose_purr360(q: f64) -> CatPose {
    let mut p = purr360_seq().eval(q);
    let c = win(q, 0.07, 0.95, 0.1);
    let a = clamp_f64((q - 0.09) / 0.8, 0.0, 1.0);
    let ramp = 0.16;
    let turn =
        TAU * if a < ramp {
            a * a / (2.0 * ramp)
        } else if a > 1.0 - ramp {
            1.0 - ramp - (1.0 - a) * (1.0 - a) / (2.0 * ramp)
        } else {
            a - ramp * 0.5
        } / (1.0 - ramp);
    p.root.yaw = if q >= 0.89 { TAU } else { turn };
    let yaw = p.root.yaw;
    let steps = 6.0;
    let j = yaw / TAU * steps;
    apply_pivot_footwork(
        &mut p,
        yaw,
        TAU / steps,
        0.56,
        12.0,
        win(q, 0.08, 0.92, 0.07),
    );
    let bounce = 0.5 - 0.5 * ccos(2.0 * j - 0.05);
    p.chest.y += 1.9 * c * bounce;
    p.pelvis.y += 1.6 * c * (0.5 - 0.5 * ccos(2.0 * j - 0.12));
    p.head.y += 2.0 * c * (0.5 - 0.5 * ccos(2.0 * j - 0.16));
    p.head.roll += 7.0 * DEG * c * csin(j - 0.1);
    p.head.yaw += 14.0 * DEG * c;
    p.chest.roll += 4.0 * DEG * c * csin(j);
    p.pelvis.roll -= 4.0 * DEG * c * csin(j);
    p.tail.wave += 0.1 * c;
    p.tail.phase = -TAU * 9.0 * q;
    p.tail.curl_side +=
        9.0 * DEG * c * (TAU * 17.0 * q).sin() - 10.0 * DEG * c * win(q, 0.1, 0.9, 0.15);
    p.eyes.happy = smoothstep_f64(0.09, 0.14, q) * (1.0 - smoothstep_f64(0.9, 0.95, q));
    p.fx.purr = c;
    p.fx.hearts = win(q, 0.16, 0.97, 0.1);
    p.fx.phase = if q < 1.0 { frac(q * 2.0) } else { 0.0 };
    p
}

// --- Clip 13: spinFall ---

fn spin_angle_table() -> &'static [f64; 201] {
    static TABLE: OnceLock<[f64; 201]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0; 201];
        for i in 0..200 {
            let a = (i as f64 + 0.5) / 200.0;
            let spd = (a / 0.14).min(1.0) * (1.0 - a).powf(0.75);
            t[i + 1] = t[i] + spd;
        }
        t
    })
}

fn eval_spin_angle(q: f64) -> f64 {
    let table = spin_angle_table();
    let u = clamp_f64((q - 0.05) / (0.40 - 0.05), 0.0, 1.0) * 200.0;
    let i = (u.floor() as usize).min(199);
    3.0 * TAU * mix_f64(table[i], table[i + 1], u - i as f64) / table[200]
}

fn spin_fall_seq() -> &'static PchipSeq {
    static SEQ: OnceLock<PchipSeq> = OnceLock::new();
    SEQ.get_or_init(|| {
        let jq = idle_zero_pose();

        let wide_stance = |mut p: CatPose| -> CatPose {
            p.leg_fl.x = 14.0;
            p.leg_fl.z = 19.0;
            p.leg_fr.x = -14.0;
            p.leg_fr.z = 19.0;
            p.leg_bl.x = 14.0;
            p.leg_bl.z = -19.0;
            p.leg_br.x = -14.0;
            p.leg_br.z = -19.0;
            p
        };

        let mut k1 = jq;
        k1.root.yaw = -26.0 * DEG;
        k1.chest.y = 22.0;
        k1.pelvis.y = 21.0;
        k1.head.y = 42.0;
        k1.head.yaw = -14.0 * DEG;
        k1.tail.side = 20.0 * DEG;
        k1.tail.curl_side = 40.0 * DEG;
        k1.ear_l.pitch = 8.0 * DEG;
        k1.ear_r.pitch = 8.0 * DEG;

        let mut k2 = wide_stance(jq);
        k2.chest.y = 26.0;
        k2.pelvis.y = 24.0;
        k2.head.y = 48.0;
        k2.head.pitch = -2.0 * DEG;
        k2.ear_l.pitch = 8.0 * DEG;
        k2.ear_l.splay = 14.0 * DEG;
        k2.ear_r.pitch = 8.0 * DEG;
        k2.ear_r.splay = 14.0 * DEG;
        k2.tail.lift = 30.0 * DEG;
        k2.tail.curl_up = 10.0 * DEG;
        k2.tail.side = -25.0 * DEG;
        k2.tail.curl_side = -95.0 * DEG;
        k2.eyes.dizzy = 0.7;

        let mut k3 = wide_stance(jq);
        k3.root.roll = -10.0 * DEG;
        k3.chest.x = 6.0;
        k3.chest.y = 24.0;
        k3.pelvis.x = 3.0;
        k3.pelvis.y = 22.0;
        k3.head.x = 12.0;
        k3.head.y = 44.0;
        k3.head.roll = -18.0 * DEG;
        k3.head.pitch = 4.0 * DEG;
        k3.tail.lift = 45.0 * DEG;
        k3.tail.side = 25.0 * DEG;
        k3.tail.curl_side = 60.0 * DEG;
        k3.eyes.dizzy = 1.0;
        k3.leg_fr.y = 9.0;
        k3.leg_fr.x = -14.0;
        k3.leg_fr.z = 21.0;
        k3.leg_fr.curl = 0.3;
        k3.leg_br.y = 4.0;

        let mut k4 = wide_stance(jq);
        k4.root.roll = 13.0 * DEG;
        k4.root.yaw = -10.0 * DEG;
        k4.chest.x = -6.0;
        k4.chest.y = 25.0;
        k4.pelvis.x = -4.0;
        k4.pelvis.y = 22.0;
        k4.head.x = -14.0;
        k4.head.y = 45.0;
        k4.head.roll = 20.0 * DEG;
        k4.head.pitch = -6.0 * DEG;
        k4.tail.lift = 60.0 * DEG;
        k4.tail.side = -20.0 * DEG;
        k4.tail.curl_side = -50.0 * DEG;
        k4.eyes.dizzy = 1.0;
        k4.leg_fl.y = 17.0;
        k4.leg_fl.x = 18.0;
        k4.leg_fl.z = 22.0;
        k4.leg_fl.curl = 0.2;
        k4.leg_bl.y = 9.0;
        k4.leg_bl.x = 17.0;

        let mut k5 = jq;
        k5.root.roll = 90.0 * DEG;
        k5.root.yaw = -30.0 * DEG;
        k5.root.x = 24.0;
        k5.root.z = 6.0;
        k5.root.y = 7.0;
        k5.chest.y = 25.0;
        k5.chest.z = 11.0;
        k5.pelvis.y = 25.0;
        k5.head.x = -2.0;
        k5.head.y = 38.0;
        k5.head.z = 27.0;
        k5.head.yaw = 8.0 * DEG;
        k5.head.pitch = 40.0 * DEG;
        k5.leg_fl.x = 12.0;
        k5.leg_fl.y = -6.0;
        k5.leg_fl.z = 18.0;
        k5.leg_fr.x = -6.0;
        k5.leg_fr.y = -8.0;
        k5.leg_fr.z = 23.0;
        k5.leg_bl.x = 12.0;
        k5.leg_bl.y = -6.0;
        k5.leg_bl.z = -18.0;
        k5.leg_br.x = -6.0;
        k5.leg_br.y = -8.0;
        k5.leg_br.z = -23.0;
        k5.tail.lift = 25.0 * DEG;
        k5.tail.side = -10.0 * DEG;
        k5.tail.curl_up = 25.0 * DEG;
        k5.tail.curl_side = 0.0;
        k5.eyes.dizzy = 1.0;

        let mut k7 = k5;
        k7.root.roll = 150.0 * DEG;
        k7.root.yaw = -35.0 * DEG;
        k7.root.x = 12.0;
        k7.root.z = 9.0;
        k7.root.y = 9.0;
        k7.head.y = 34.0;
        k7.head.yaw = -25.0 * DEG;
        k7.head.pitch = 62.0 * DEG;
        k7.leg_fl.x = 24.0;
        k7.leg_fl.y = -13.0;
        k7.leg_fl.z = 13.0;
        k7.leg_fr.x = -24.0;
        k7.leg_fr.y = -9.0;
        k7.leg_fr.z = 12.0;
        k7.leg_bl.x = 26.0;
        k7.leg_bl.y = -8.0;
        k7.leg_bl.z = -22.0;
        k7.leg_br.x = -18.0;
        k7.leg_br.y = -13.0;
        k7.leg_br.z = -22.0;
        k7.tail.side = 0.0;
        k7.tail.curl_up = -20.0 * DEG;
        k7.tail.curl_side = -55.0 * DEG;

        let mut k6 = k7;
        k6.root.roll = 162.0 * DEG;
        k6.root.y = 13.0;
        k6.head.pitch = 50.0 * DEG;
        k6.leg_fl.x = 28.0;
        k6.leg_fl.y = -14.0;
        k6.leg_fl.z = 18.0;
        k6.leg_bl.x = 30.0;
        k6.leg_bl.y = -8.0;
        k6.leg_bl.z = -28.0;
        k6.leg_fr.x = -23.0;
        k6.leg_fr.y = -10.0;
        k6.leg_br.x = -21.0;
        k6.leg_br.y = -14.0;
        k6.tail.curl_up = 20.0 * DEG;

        let mut k8 = jq;
        k8.root.roll = 34.0 * DEG;
        k8.root.yaw = -14.0 * DEG;
        k8.root.x = 8.0;
        k8.root.y = 3.0;
        k8.chest.y = 18.0;
        k8.pelvis.y = 17.0;
        k8.head.x = 5.0;
        k8.head.y = 37.0;
        k8.head.z = 21.0;
        k8.head.pitch = 14.0 * DEG;
        k8.head.roll = -16.0 * DEG;
        k8.eyes.dizzy = 0.5;
        k8.leg_fl.x = 15.0;
        k8.leg_fl.z = 20.0;
        k8.leg_fr.x = -6.0;
        k8.leg_fr.z = 17.0;
        k8.leg_bl.x = 14.0;
        k8.leg_br.x = -7.0;

        let mut k9 = wide_stance(jq);
        k9.chest.y = 25.0;
        k9.pelvis.y = 23.5;
        k9.head.y = 46.0;
        k9.head.pitch = 5.0 * DEG;

        PchipSeq::new(
            &[
                (0.0, jq, false),
                (0.05, k1, false),
                (0.13, k2, false),
                (0.34, k2, false),
                (0.43, k3, false),
                (0.51, k4, false),
                (0.57, k5, true),
                (0.61, k6, false),
                (0.65, k7, false),
                (0.82, k7, false),
                (0.885, k8, false),
                (0.925, k9, false),
                (1.0, jq, false),
            ],
            make_lags(0.0, 0.012, 0.012, 0.02),
        )
    })
}

pub(crate) fn bake_root_xz_into_body(p: &mut CatPose) {
    let rx = p.root.x;
    let rz = p.root.z;
    let cr = p.root.roll.cos();
    let sr = p.root.roll.sin();
    p.root.x = 0.0;
    p.root.z = 0.0;
    p.pelvis.x += rx * cr;
    p.pelvis.y -= rx * sr;
    p.pelvis.z += rz;
    p.chest.x += rx * cr;
    p.chest.y -= rx * sr;
    p.chest.z += rz;
    p.head.x += rx * cr;
    p.head.y -= rx * sr;
    p.head.z += rz;
    for id in LegId::ALL {
        let leg = p.leg_mut(id);
        leg.x += rx * cr;
        leg.y -= rx * sr;
        leg.z += rz;
    }
}

pub fn pose_spin_fall(q: f64) -> CatPose {
    let mut p = spin_fall_seq().eval(q);
    bake_root_xz_into_body(&mut p);
    let u = clamp_f64((q - 0.05) / (0.40 - 0.05), 0.0, 1.0);
    let a = eval_spin_angle(q);
    let w = win(q, 0.07, 0.43, 0.05);
    p.root.yaw += a;
    apply_pivot_footwork(&mut p, a, TAU * 0.42, 0.5, 12.0, w);
    p.root.x += 3.5 * w * csin(a / TAU);
    p.root.z += 3.5 * w * ccos(a / TAU);
    p.root.roll += 6.0 * DEG * w * csin(u * 3.0);
    p.head.roll += 9.0 * DEG * w * csin(u * 3.0 - 0.12);

    let kick = win(q, 0.64, 0.85, 0.05);
    let kp = (q - 0.64) / 0.115;
    p.leg_fl.z += 3.5 * kick * csin(kp);
    p.leg_bl.z += 3.0 * kick * csin(kp - 0.3);
    p.leg_fr.z += 2.0 * kick * csin(kp - 0.5);
    p.leg_br.y += 2.0 * kick * csin(kp - 0.2);
    p.head.roll += 7.0 * DEG * kick * csin(kp * 0.5);
    p.tail.curl_up += 40.0 * DEG * bump(q, 0.745, 0.05);
    p.eyes.dizzy = smoothstep_f64(0.12, 0.20, q) * (1.0 - smoothstep_f64(0.885, 0.90, q));
    apply_head_shake(&mut p, q, 0.885, 0.985, 3.0);
    p.eyes.phase = if q < 0.92 { 3.0 * q * TAU } else { 0.0 };
    p.fx.stars = smoothstep_f64(0.52, 0.60, q) * (1.0 - smoothstep_f64(0.85, 0.90, q));
    p.fx.phase = if q < 0.95 { frac(q * 3.0) } else { 0.0 };
    p
}

// --- Clip 14: stretch (and parameterized drag stretch `stretch_at`) ---

pub fn stretch_at(q: f64, height: f64) -> CatPose {
    let c = clamp_f64(height / 34.0, 0.0, 1.0);
    let a = 0.5 - 0.5 * ccos(2.0 * q);
    let b = 0.5 - 0.5 * ccos(q);
    let mut p = idle_zero_pose();
    p.pelvis.x = 0.0;
    p.pelvis.y = 32.0 - 2.0 * c;
    p.pelvis.z = -20.0 - 1.5 * b;
    p.chest.x = 0.0;
    p.chest.y = 15.5 + 8.0 * c + 0.6 * a;
    p.chest.z = 11.0 - b;
    p.head.x = 0.0;
    p.head.y = 32.0 + 27.0 * c + 0.8 * a;
    p.head.z = 21.0 - 9.0 * c - b;
    p.head.yaw = 0.0;
    p.head.roll = 3.0 * DEG * csin(q);
    p.head.pitch = (4.0 - 2.0 * c) * DEG;
    p.ear_l.pitch = 14.0 * DEG;
    p.ear_l.splay = 8.0 * DEG;
    p.ear_r.pitch = 14.0 * DEG;
    p.ear_r.splay = 8.0 * DEG;
    p.tail.lift = 74.0 * DEG;
    p.tail.curl_up = 34.0 * DEG;
    p.tail.side = 12.0 * DEG * csin(q);
    p.tail.curl_side = 34.0 * DEG * csin(q - 0.14);

    p.leg_fl.x = 6.5 - c;
    p.leg_fl.y = height;
    p.leg_fl.z = PAW_REACH_Z;
    p.leg_fl.curl = 0.0;
    p.leg_fr.x = -(6.5 - c);
    p.leg_fr.y = height;
    p.leg_fr.z = PAW_REACH_Z;
    p.leg_fr.curl = 0.0;
    p.leg_bl.z = -22.0;
    p.leg_br.z = -22.0;
    p.eyes.open = 1.0 - bump(q, 0.5, 0.05);
    p
}

pub fn pose_stretch(q: f64) -> CatPose {
    stretch_at(q, 0.0)
}

// --- Clip 15: meow + additive `apply_scream` ---

pub fn meow_envelope(q: f64) -> f64 {
    smoothstep_f64(0.03, MEOW_UP, q) * (1.0 - smoothstep_f64(MEOW_DOWN, MEOW_END, q))
        - 0.16 * bump(q, 0.03, 0.05)
}

/// Additive meow layer (`CatClips.scream`) that layers cleanly on top of any active clip.
pub fn apply_scream(p: &mut CatPose, envelope: f64, loud: f64, clock_sec: f64) {
    let c = envelope * (0.6 + 0.4 * loud);
    let i = clamp_f64(envelope, 0.0, 1.0);
    let l = envelope.max(0.0) * loud;

    p.pelvis.y += -1.5 * c;
    p.chest.y += 3.0 * c;
    p.chest.z += 1.5 * c;
    p.head.y += 6.0 * c;
    p.head.z += 3.0 * c;
    p.head.pitch += -19.0 * DEG * c;
    p.ear_l.pitch += 20.0 * DEG * c;
    p.ear_l.splay += 16.0 * DEG * c;
    p.ear_r.pitch += 20.0 * DEG * c;
    p.ear_r.splay += 16.0 * DEG * c;
    p.tail.lift += 16.0 * DEG * c;
    p.tail.curl_up += -22.0 * DEG * c;

    p.mouth.open = p
        .mouth
        .open
        .max(i * (0.62 + 0.38 * loud) * (1.0 + 0.07 * (clock_sec * 41.0).sin()));
    p.head.x += 0.5 * l * (clock_sec * 67.0).sin();
    p.head.roll += 1.6 * DEG * l * (clock_sec * 53.0).sin();
    p.eyes.happy = p.eyes.happy.max(smoothstep_f64(0.3, 0.7, envelope));
    p.fx.meow = p.fx.meow.max(i);
    p.fx.loud = loud;
    p.fx.boil = ((clock_sec * 7.0).floor() as i64).rem_euclid(3) as f64;
}

pub fn pose_meow(q: f64) -> CatPose {
    let mut p = idle_zero_pose();
    apply_scream(&mut p, meow_envelope(q), 1.0, q * 1.1);
    p
}

// --- Clip 16: roll ---

pub fn pose_roll(q: f64) -> CatPose {
    let mut p = base_roll();
    let c = TAU * q;
    p.root.pitch = c;
    let a = (0.5 + 0.5 * (c - 130.0 * DEG).cos()).powf(1.5);
    let ear_p = (10.0 + 85.0 * a) * DEG;
    p.ear_l.pitch = ear_p;
    p.ear_r.pitch = ear_p;
    p.root.y = 2.0 * a;
    p.shadow.scale = 1.0 - 0.06 * a;
    p
}

/// Evaluates any of the 16 procedural clips at normalized phase `q in [0, 1]` and heading `yaw`.
pub fn eval_clip(clip: ClipId, q: f64, yaw: f64) -> CatPose {
    match clip {
        ClipId::Idle => pose_idle(q),
        ClipId::Walk => pose_walk(q),
        ClipId::Run => pose_run(q),
        ClipId::Sit => pose_sit(q),
        ClipId::Loading => pose_loading(q),
        ClipId::LieDown => pose_lie_down(q),
        ClipId::Sleep => pose_sleep(q),
        ClipId::Wake => pose_wake(q),
        ClipId::PawLeft => pose_paw_left(q, yaw),
        ClipId::PawRight => pose_paw_right(q, yaw),
        ClipId::PawBoth => pose_paw_both(q, yaw),
        ClipId::SpinFall => pose_spin_fall(q),
        ClipId::Purr360 => pose_purr360(q),
        ClipId::Stretch => pose_stretch(q),
        ClipId::Meow => pose_meow(q),
        ClipId::Roll => pose_roll(q),
    }
}

/// Evaluates a clip through the active rig archetype, movement stance, and optional torso shape.
pub fn eval_clip_for_rig_shape(
    archetype: RigArchetype,
    stance: WalkStance,
    torso_shape: TorsoShape,
    clip: ClipId,
    phase: f64,
    seed: f64,
) -> CatPose {
    match archetype {
        RigArchetype::Quadruped => eval_clip(clip, phase, seed),
        RigArchetype::Critter => crate::clips_critter::eval_critter_clip_with_torso(
            stance,
            torso_shape,
            clip,
            phase,
            seed,
        ),
        RigArchetype::Floater => crate::clips_floater::eval_floater_clip(stance, clip, phase, seed),
    }
}

/// Evaluates a clip through the active rig archetype and movement stance using the default torso shape.
pub fn eval_clip_for_archetype(
    archetype: RigArchetype,
    stance: WalkStance,
    clip: ClipId,
    phase: f64,
    seed: f64,
) -> CatPose {
    eval_clip_for_rig_shape(archetype, stance, TorsoShape::Default, clip, phase, seed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archetype_dispatch_preserves_quadruped_and_routes_critter_clips() {
        for archetype in [
            RigArchetype::Quadruped,
            RigArchetype::Critter,
            RigArchetype::Floater,
        ] {
            for stance in [
                WalkStance::Scurry,
                WalkStance::Biped,
                WalkStance::Float,
                WalkStance::Bounce,
            ] {
                for clip in ClipId::ALL {
                    for phase in [0.0, 0.37, 1.0] {
                        let got = eval_clip_for_archetype(
                            archetype,
                            stance,
                            clip,
                            phase,
                            DEFAULT_PAW_YAW,
                        );
                        match archetype {
                            RigArchetype::Quadruped => {
                                assert_eq!(got, eval_clip(clip, phase, DEFAULT_PAW_YAW));
                            }
                            RigArchetype::Critter => {
                                assert_eq!(
                                    got,
                                    crate::clips_critter::eval_critter_clip(
                                        stance,
                                        clip,
                                        phase,
                                        DEFAULT_PAW_YAW
                                    )
                                );
                            }
                            RigArchetype::Floater => {
                                assert_eq!(
                                    got,
                                    crate::clips_floater::eval_floater_clip(
                                        stance,
                                        clip,
                                        phase,
                                        DEFAULT_PAW_YAW
                                    )
                                );
                            }
                        }
                    }
                }
            }
        }
        let quadruped_idle = eval_clip_for_archetype(
            RigArchetype::Quadruped,
            WalkStance::Scurry,
            ClipId::Idle,
            0.0,
            0.0,
        );
        let critter_idle = eval_clip_for_archetype(
            RigArchetype::Critter,
            WalkStance::Scurry,
            ClipId::Idle,
            0.0,
            0.0,
        );
        assert_ne!(critter_idle, quadruped_idle);
    }

    #[test]
    fn all_16_clips_evaluate_finitely_across_full_cycle() {
        for clip in ClipId::ALL {
            for step in 0..=20 {
                let q = step as f64 / 20.0;
                let pose = eval_clip(clip, q, DEFAULT_PAW_YAW);
                for ch in pose.to_array() {
                    assert!(
                        ch.is_finite(),
                        "non-finite channel in {:?} at q={}",
                        clip,
                        q
                    );
                }
            }
        }
    }

    #[test]
    fn paw_left_and_paw_right_hit_at_impact_phase() {
        let left_before = pose_paw_left(0.35, DEFAULT_PAW_YAW);
        let left_at = pose_paw_left(PAW_HIT_PHASE, DEFAULT_PAW_YAW);
        assert_eq!(left_before.fx.impact_l, 0.0);
        assert!(left_at.fx.impact_l > 0.99);
        assert_eq!(left_at.fx.impact_r, 0.0);

        let right_at = pose_paw_right(PAW_HIT_PHASE, DEFAULT_PAW_YAW);
        assert!(right_at.fx.impact_r > 0.99);
        assert_eq!(right_at.fx.impact_l, 0.0);

        let both_at = pose_paw_both(PAW_HIT_PHASE, DEFAULT_PAW_YAW);
        assert!(both_at.fx.impact_l > 0.99);
        assert!(both_at.fx.impact_r > 0.99);
    }

    #[test]
    fn spin_fall_reaches_belly_up_and_orbits_stars() {
        let p = pose_spin_fall(0.61);
        assert!(p.root.roll > 140.0 * DEG);
        assert!(p.fx.stars > 0.8);
        assert!(p.eyes.dizzy > 0.8);
    }

    #[test]
    fn purr360_completes_full_turn_with_happy_eyes_and_hearts() {
        let mid = pose_purr360(0.5);
        assert!(mid.eyes.happy > 0.9);
        assert!(mid.fx.hearts > 0.8);
        assert!(mid.fx.purr > 0.8);
        let end = pose_purr360(0.95);
        assert!((end.root.yaw - TAU).abs() < 1e-6);
    }

    #[test]
    fn loading_activates_forehead_spinner() {
        let p = pose_loading(0.25);
        assert_eq!(p.spinner.alpha, 1.0);
    }
}
