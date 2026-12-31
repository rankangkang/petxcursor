//! Full real-time 3D cat simulation controller (`JA.CatController`) and stroke-chain
//! shake detector (`Wq`):
//! - 22° orthographic ground plane mapping
//! - <= 6ms sub-stepped steering, critically damped yaw turning, bounded fast-run chase, backing & sidestepping
//! - Stride-coupled walk/run gait with hysteresis & high-speed airborne hop
//! - World-space foot-locking + opposite-leg corrective stepping
//! - 4x sub-stepped secondary inertia springs (body + tail whip) & cursor head/eye look-at
//! - C² quintic Hermite 70-channel pose blending with 1.6x tail follow-through lag
//! - 3-click combo queue, additive walk-swat & paw target reach
//! - Stroke-chain ShakeDetector (soft -> purr360, hard -> spinFall, midpoint cursor anchoring)
//! - Velocity-coupled scroll roll with upright 0.9-phase landing
//! - Dual-speed wake + startled hop, additive drag stretch, additive meow, loading spinner
//! - Smart cursor dodge with body geometry exposure for occlusion handling.

use std::collections::VecDeque;
use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::clips::{
    apply_scream, eval_clip_for_rig_shape, meow_envelope, stretch_at, ClipId, MEOW_DOWN, MEOW_UP,
    PAW_HIT_PHASE, PAW_REACH_Z, RUN_STRIDE, WALK_STRIDE,
};
use crate::clips_critter::{
    CRITTER_PAW_METRIC_REACH_Z, CRITTER_RUN_STRIDE_BIPED, CRITTER_RUN_STRIDE_SCURRY,
    CRITTER_WALK_STRIDE_BIPED, CRITTER_WALK_STRIDE_SCURRY,
};
use crate::clips_floater::{
    FLOATER_RUN_STRIDE_BOUNCE, FLOATER_RUN_STRIDE_FLOAT, FLOATER_WALK_STRIDE_BOUNCE,
    FLOATER_WALK_STRIDE_FLOAT,
};
use crate::pose::{
    clamp_f64, exp_alpha, mix_f64, smoothstep_f64, wrap_angle_f64, CatPose, LegId, PoseBlender,
    RigArchetype, TorsoShape, WalkStance, DEG, TAU,
};
use crate::state_machine::PetAction;
use crate::Vec2;

/// 22° orthographic camera pitch sine (`Math.sin(22 * PI / 180)`).
pub const SIN_ELEV: f64 = 0.374_606_593_415_912;
/// 22° orthographic camera pitch cosine (`Math.cos(22 * PI / 180)`).
pub const COS_ELEV: f64 = 0.927_183_854_566_787_4;
/// Vertical-axis metric distortion (`SIN_ELEV.powf(0.62)`).
pub const GROUND_Z_METRIC: f64 = 0.544_056_180_805_852;
/// Default resting heading (`-35°` three-quarter pose).
pub const DEFAULT_HEADING: f64 = -35.0 * DEG;

const BODY_Y_OFFSET: f64 = 24.0;
const BODY_RADIUS: f64 = 32.0;
const BASE_CLEARANCE: f64 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArchetypeMetrics {
    pub body_y_offset: f64,
    pub body_radius: f64,
    pub base_clearance: f64,
    pub walk_stride: f64,
    pub run_stride: f64,
    pub paw_reach_z: f64,
    pub paw_hit_phase: f64,
    /// Which limbs (`[FL, FR, BL, BR]`) participate in world-space foot-locking during Idle/Sit/Loading.
    /// Quadruped locks all 4 (`[true, true, true, true]`); Critter upright locks only hind feet (`[false, false, true, true]`).
    pub idle_foot_lock_mask: [bool; 4],
}

impl ArchetypeMetrics {
    pub fn for_archetype(archetype: RigArchetype, stance: WalkStance) -> Self {
        match archetype {
            RigArchetype::Quadruped => Self {
                body_y_offset: BODY_Y_OFFSET,
                body_radius: BODY_RADIUS,
                base_clearance: BASE_CLEARANCE,
                walk_stride: WALK_STRIDE,
                run_stride: RUN_STRIDE,
                paw_reach_z: PAW_REACH_Z,
                paw_hit_phase: PAW_HIT_PHASE,
                idle_foot_lock_mask: [true, true, true, true],
            },
            RigArchetype::Critter => {
                let (walk_stride, run_stride) = match stance {
                    WalkStance::Biped => (CRITTER_WALK_STRIDE_BIPED, CRITTER_RUN_STRIDE_BIPED),
                    _ => (CRITTER_WALK_STRIDE_SCURRY, CRITTER_RUN_STRIDE_SCURRY),
                };
                Self {
                    body_y_offset: 20.0,
                    body_radius: 27.0,
                    base_clearance: 15.0,
                    walk_stride,
                    run_stride,
                    paw_reach_z: CRITTER_PAW_METRIC_REACH_Z,
                    paw_hit_phase: PAW_HIT_PHASE,
                    idle_foot_lock_mask: [false, false, true, true],
                }
            }
            RigArchetype::Floater => {
                let bounce = matches!(stance, WalkStance::Bounce);
                Self {
                    body_y_offset: if bounce { 17.0 } else { 24.0 },
                    body_radius: 26.0,
                    base_clearance: 15.0,
                    walk_stride: if bounce {
                        FLOATER_WALK_STRIDE_BOUNCE
                    } else {
                        FLOATER_WALK_STRIDE_FLOAT
                    },
                    run_stride: if bounce {
                        FLOATER_RUN_STRIDE_BOUNCE
                    } else {
                        FLOATER_RUN_STRIDE_FLOAT
                    },
                    paw_reach_z: 26.0,
                    paw_hit_phase: PAW_HIT_PHASE,
                    idle_foot_lock_mask: [false, false, false, false],
                }
            }
        }
    }
}

#[inline]
fn soft_sat(v: f64, limit: f64) -> f64 {
    limit * (v / limit).tanh()
}

#[inline]
fn frac(v: f64) -> f64 {
    let f = v % 1.0;
    if f < 0.0 {
        f + 1.0
    } else {
        f
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PawSide {
    Left,
    Right,
    Both,
}

impl PawSide {
    pub const fn clip(self) -> ClipId {
        match self {
            Self::Left => ClipId::PawLeft,
            Self::Right => ClipId::PawRight,
            Self::Both => ClipId::PawBoth,
        }
    }

    pub const fn legs(self) -> &'static [LegId] {
        match self {
            Self::Left => &[LegId::FL],
            Self::Right => &[LegId::FR],
            Self::Both => &[LegId::FL, LegId::FR],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShakeKind {
    Soft,
    Hard,
}

#[derive(Debug, Clone, Copy, Default)]
struct ShakeRead {
    kind: Option<ShakeKind>,
    count: usize,
    x: f64,
    y: f64,
    len: f64,
}

#[derive(Debug, Clone, Copy)]
struct Stroke {
    len: f64,
    dur: f64,
    path: f64,
    ux: f64,
    uy: f64,
    t0: f64,
    t: f64,
    mx: f64,
    my: f64,
}

#[derive(Debug, Clone, Copy)]
struct CurStroke {
    px: f64,
    py: f64,
    pt: f64,
    ex: f64,
    ey: f64,
    et: f64,
    path: f64,
    path_e: f64,
}

/// Stroke-chain back-and-forth shake detector (`Wq` in `app.js`).
#[derive(Debug, Clone, Default)]
pub struct ShakeDetector {
    strokes: Vec<Stroke>,
    last: Option<(f64, f64, f64)>,
    cur: Option<CurStroke>,
}

impl ShakeDetector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.strokes.clear();
        self.last = None;
        self.cur = None;
    }

    /// Feeds a pointer position in logical pixels and monotonic time in milliseconds.
    /// Returns `true` whenever a stroke reversal is recorded.
    pub fn add(&mut self, x: f64, y: f64, t_ms: f64) -> bool {
        let Some((lx, ly, _)) = self.last else {
            self.last = Some((x, y, t_ms));
            self.cur = Some(CurStroke {
                px: x,
                py: y,
                pt: t_ms,
                ex: x,
                ey: y,
                et: t_ms,
                path: 0.0,
                path_e: 0.0,
            });
            return false;
        };

        let dist = (x - lx).hypot(y - ly);
        let cur = self.cur.as_mut().expect("cur initialized with last");
        if dist < 2.5 {
            if (cur.ex - cur.px).hypot(cur.ey - cur.py) < 4.0 {
                cur.pt = t_ms;
            }
            return false;
        }

        self.last = Some((x, y, t_ms));
        cur.path += dist;
        let dx = cur.ex - cur.px;
        let dy = cur.ey - cur.py;
        let span = dx.hypot(dy);
        if span < 4.0 {
            cur.ex = x;
            cur.ey = y;
            cur.et = t_ms;
            cur.path_e = cur.path;
            return false;
        }

        let proj = ((x - cur.ex) * dx + (y - cur.ey) * dy) / span;
        if proj >= 0.0 {
            cur.ex = x;
            cur.ey = y;
            cur.et = t_ms;
            cur.path_e = cur.path;
            return false;
        }

        if -proj < 5.0_f64.max(0.1 * span) {
            return false;
        }

        let stroke = Stroke {
            len: span,
            dur: 0.004_f64.max((cur.et - cur.pt) / 1000.0),
            path: cur.path_e,
            ux: dx / span,
            uy: dy / span,
            t0: cur.pt,
            t: cur.et,
            mx: (cur.ex + cur.px) * 0.5,
            my: (cur.ey + cur.py) * 0.5,
        };
        self.strokes.push(stroke);
        if self.strokes.len() > 24 {
            self.strokes.remove(0);
        }

        let step = (x - cur.ex).hypot(y - cur.ey);
        *cur = CurStroke {
            px: cur.ex,
            py: cur.ey,
            pt: cur.et,
            ex: x,
            ey: y,
            et: t_ms,
            path: step,
            path_e: step,
        };
        true
    }

    fn chain(&self, len_min: f64, dur_max: f64) -> Vec<Stroke> {
        let mut out: Vec<Stroke> = Vec::new();
        for s in self.strokes.iter().rev() {
            let straight_limit = 1.27 + (if s.len < 32.0 { 4.5 } else { 1.5 }) / s.len;
            if s.len < len_min || s.dur > dur_max || s.path / s.len > straight_limit {
                break;
            }
            if let Some(prev) = out.last() {
                if s.ux * prev.ux + s.uy * prev.uy > -0.78 || prev.t0 - s.t > 60.0 {
                    break;
                }
            }
            out.push(*s);
        }
        out
    }

    fn read(&self, now_ms: f64) -> ShakeRead {
        const HARD_STROKES: usize = 4;
        const HARD_WITHIN: f64 = 1.0;
        const HARD_LEN: f64 = 55.0;
        const HARD_SPEED: f64 = 1100.0;
        const HARD_EACH: f64 = 420.0;
        const HARD_EVEN: f64 = 0.25;

        const SOFT_STROKES: usize = 3;
        const SOFT_MIN: f64 = 0.45;
        const SOFT_WITHIN: f64 = 2.6;
        const SOFT_LEN_MIN: f64 = 7.0;
        const SOFT_LEN_MAX: f64 = 200.0;
        const SOFT_DUR_MIN: f64 = 0.06;
        const SOFT_DUR: f64 = 0.36;
        const SOFT_SPEED_MIN: f64 = 40.0;
        const SOFT_SPEED: f64 = 1100.0;
        const SOFT_EVEN: f64 = 0.30;
        const SOFT_GROW: f64 = 1.5;

        let raw = self.chain(SOFT_LEN_MIN, 0.6);
        let chain = if !raw.is_empty() && now_ms - raw[0].t < 420.0 {
            raw
        } else {
            Vec::new()
        };

        let mut res = ShakeRead {
            kind: None,
            count: chain.len(),
            x: 0.0,
            y: 0.0,
            len: 0.0,
        };
        if chain.is_empty() {
            return res;
        }

        let top_n = chain.len().min(2);
        for s in &chain[..top_n] {
            res.x += s.mx / top_n as f64;
            res.y += s.my / top_n as f64;
            res.len = res.len.max(s.len);
        }

        let evenness = |slice: &[Stroke]| -> f64 {
            let lo = slice.iter().map(|s| s.len).fold(f64::INFINITY, f64::min);
            let hi = slice.iter().map(|s| s.len).fold(0.0_f64, f64::max);
            if hi <= 1e-9 {
                0.0
            } else {
                lo / hi
            }
        };

        // Hard shake -> spinFall
        if chain.len() >= HARD_STROKES {
            let sub = &chain[..HARD_STROKES];
            let sum_len: f64 = sub.iter().map(|s| s.len).sum();
            let sum_dur: f64 = sub.iter().map(|s| s.dur).sum();
            if sum_dur <= HARD_WITHIN
                && sum_len / sub.len() as f64 >= HARD_LEN
                && sum_len / sum_dur >= HARD_SPEED
                && sub.iter().all(|s| s.len / s.dur >= HARD_EACH)
                && evenness(sub) >= HARD_EVEN
            {
                res.kind = Some(ShakeKind::Hard);
                return res;
            }
        }

        // Soft shake -> purr360
        let mut soft_len = 0usize;
        for s in &chain {
            if now_ms - s.t0 < SOFT_WITHIN * 1000.0
                && s.len <= SOFT_LEN_MAX
                && s.dur >= SOFT_DUR_MIN
            {
                soft_len += 1;
            } else {
                break;
            }
        }
        if soft_len >= SOFT_STROKES {
            let pq = &chain[..soft_len];
            let sum_len: f64 = pq.iter().map(|s| s.len).sum();
            let sum_dur: f64 = pq.iter().map(|s| s.dur).sum();
            let avg_speed = sum_len / sum_dur;
            let spd_slice = |sl: &[Stroke]| -> f64 {
                let l: f64 = sl.iter().map(|s| s.len).sum();
                let d: f64 = sl.iter().map(|s| s.dur).sum();
                if d <= 1e-9 {
                    0.0
                } else {
                    l / d
                }
            };
            let top_soft = &pq[..SOFT_STROKES];
            let drift = (top_soft[0].mx - top_soft[SOFT_STROKES - 1].mx)
                .hypot(top_soft[0].my - top_soft[SOFT_STROKES - 1].my);
            let escalating_in_cur = if let Some(cur) = self.cur {
                let cur_dur = 0.03_f64.max((cur.et - cur.pt) / 1000.0);
                let cur_len = (cur.ex - cur.px).hypot(cur.ey - cur.py);
                cur_len > 0.6 * pq[0].len && cur_len / cur_dur > SOFT_GROW * 1.25 * avg_speed
            } else {
                false
            };
            let escalating = (pq.len() > 2
                && spd_slice(&pq[..2]) > SOFT_GROW * spd_slice(&pq[2..]))
                || escalating_in_cur;

            if (now_ms - pq[soft_len - 1].t0) / 1000.0 >= SOFT_MIN
                && sum_dur / soft_len as f64 <= SOFT_DUR
                && (SOFT_SPEED_MIN..SOFT_SPEED).contains(&avg_speed)
                && spd_slice(&pq[..2]) < SOFT_SPEED
                && evenness(top_soft) >= SOFT_EVEN
                && drift < 1.1 * sum_len / soft_len as f64
                && !escalating
            {
                res.kind = Some(ShakeKind::Soft);
            }
        }

        res
    }
}

// --- Precomputed clip facts (`aq()` in `app.js`) ---

struct GaitFacts {
    stride: f64,
    mid: [f64; 4],
    air: [f64; 72],
}

impl GaitFacts {
    fn air_at(&self, phase: f64) -> f64 {
        let idx = ((frac(phase) * 72.0).floor() as usize) % 72;
        self.air[idx]
    }
}

struct ClipFacts {
    sit_at: f64,
    rise_at: f64,
    walk: GaitFacts,
    run: GaitFacts,
    hit: f64,
    reach: f64,
    spin: f64,
    spin0: f64,
}

#[cfg(test)]
fn clip_facts_for(archetype: RigArchetype, stance: WalkStance) -> &'static ClipFacts {
    clip_facts_for_shape(archetype, stance, TorsoShape::Default)
}

fn clip_facts_for_shape(
    archetype: RigArchetype,
    stance: WalkStance,
    torso_shape: TorsoShape,
) -> &'static ClipFacts {
    static FACTS: [OnceLock<ClipFacts>; 24] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    let archetype_idx = match archetype {
        RigArchetype::Quadruped => 0usize,
        RigArchetype::Critter => 1usize,
        RigArchetype::Floater => 2usize,
    };
    let stance_idx = match stance {
        WalkStance::Scurry => 0usize,
        WalkStance::Biped => 1usize,
        WalkStance::Float => 2usize,
        WalkStance::Bounce => 3usize,
    };
    let torso_idx = match torso_shape {
        TorsoShape::Default => 0usize,
        TorsoShape::Egg => 1usize,
    };
    let idx = (archetype_idx * 4 + stance_idx) * 2 + torso_idx;
    FACTS[idx].get_or_init(|| {
        let metrics = ArchetypeMetrics::for_archetype(archetype, stance);
        let eval = |clip, phase, seed| {
            eval_clip_for_rig_shape(archetype, stance, torso_shape, clip, phase, seed)
        };
        // sit_at: phase in lieDown closest to sit(0)
        let sit0 = eval(ClipId::Sit, 0.0, 0.0);
        let mut sit_at = 0.0;
        let mut best = f64::INFINITY;
        for i in 0..=80 {
            let t = 0.6 * i as f64 / 80.0;
            let p = eval(ClipId::LieDown, t, 0.0);
            let d = (p.pelvis.x - sit0.pelvis.x).powi(2)
                + (p.pelvis.y - sit0.pelvis.y).powi(2)
                + (p.pelvis.z - sit0.pelvis.z).powi(2)
                + (p.chest.x - sit0.chest.x).powi(2)
                + (p.chest.y - sit0.chest.y).powi(2)
                + (p.chest.z - sit0.chest.z).powi(2)
                + (p.head.x - sit0.head.x).powi(2)
                + (p.head.y - sit0.head.y).powi(2)
                + (p.head.z - sit0.head.z).powi(2);
            if d < best {
                best = d;
                sit_at = t;
            }
        }

        // rise_at: first phase in wake where pelvis.y > 0.8 * idle.pelvis.y
        let idle0 = eval(ClipId::Idle, 0.0, 0.0);
        let mut rise_at = 0.35;
        for i in 0..=100 {
            let t = i as f64 / 100.0;
            if eval(ClipId::Wake, t, 0.0).pelvis.y > 0.8 * idle0.pelvis.y {
                rise_at = t;
                break;
            }
        }

        let build_gait = |clip: ClipId, stride: f64| -> GaitFacts {
            let mut min_z = [f64::INFINITY; 4];
            let mut max_z = [f64::NEG_INFINITY; 4];
            let mut all_air = [false; 72];
            for (i, air_slot) in all_air.iter_mut().enumerate() {
                let p = eval(clip, i as f64 / 72.0, 0.0);
                let mut min_y = f64::INFINITY;
                for (li, id) in LegId::ALL.iter().enumerate() {
                    let leg = p.leg(*id);
                    min_y = min_y.min(leg.y);
                    min_z[li] = min_z[li].min(leg.z);
                    max_z[li] = max_z[li].max(leg.z);
                }
                *air_slot = min_y > 0.4;
            }
            let mut mid = [0.0; 4];
            for li in 0..4 {
                mid[li] = 0.5 * (min_z[li] + max_z[li]);
            }
            let mut air = [-1.0; 72];
            for i in 0..72 {
                if !all_air[i] {
                    continue;
                }
                let mut before = 0usize;
                let mut after = 0usize;
                while before < 72 && all_air[(i + 72 - before - 1) % 72] {
                    before += 1;
                }
                while after < 72 && all_air[(i + after + 1) % 72] {
                    after += 1;
                }
                air[i] = (before as f64 + 0.5) / (before + after + 1) as f64;
            }
            GaitFacts { stride, mid, air }
        };

        let load0 = eval(ClipId::Loading, 0.0, 0.0);
        let load2 = eval(ClipId::Loading, 0.02, 0.0);
        let spin = frac(load2.spinner.phase - load0.spinner.phase)
            / 0.02
            / ClipId::Loading.spec().duration;

        ClipFacts {
            sit_at,
            rise_at,
            walk: build_gait(ClipId::Walk, metrics.walk_stride),
            run: build_gait(ClipId::Run, metrics.run_stride),
            hit: metrics.paw_hit_phase,
            reach: metrics.paw_reach_z + 1.8,
            spin,
            spin0: load0.spinner.phase,
        }
    })
}

// --- Controller internal state types ---

#[derive(Debug, Clone, Copy)]
struct TurnGoal {
    to: f64,
    w: f64,
}

#[derive(Debug, Clone, Copy)]
struct DemoOrbit {
    t: f64,
    dur: f64,
    r: f64,
    s: f64,
    yaw: f64,
    x: f64,
    z: f64,
    px: f64,
    py: f64,
}

#[derive(Debug, Clone, Copy)]
struct ClipState {
    clip: ClipId,
    t: f64,
    full: bool,
    hx: f64,
    hz: f64,
    len: f64,
    far: f64,
    roll_v: f64,
    roll_sum: f64,
}

#[derive(Debug, Clone, Copy)]
struct PawState {
    side: PawSide,
    t: f64,
    hit: bool,
    now: bool,
    chained: bool,
    hx: f64,
    hz: f64,
    mv: Option<f64>,
    cx: f64,
    cz: f64,
}

#[derive(Debug, Clone, Copy)]
struct MeowState {
    t: f64,
    clock: f64,
    loud: f64,
    to: f64,
}

#[derive(Debug, Clone, Copy)]
struct GrabState {
    on: bool,
    g: f64,
    height: f64,
    dy: f64,
    standoff: f64,
    off: f64,
    t: f64,
    until_ms: f64,
    x: f64,
    z: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct LaserStalkState {
    active: bool,
    g: f64,
    wiggle_t: f64,
    cooldown: f64,
    speed_boost: f64,
}

#[derive(Debug, Clone, Copy)]
struct FootStep {
    u: f64,
    dur: f64,
    x: f64,
    z: f64,
    tx: Option<f64>,
    tz: Option<f64>,
    h: f64,
}

#[derive(Debug, Clone, Copy)]
struct FootLock {
    x: f64,
    z: f64,
    y: f64,
    bx: f64,
    bz: f64,
    by: f64,
    rx: f64,
    rz: f64,
    h: f64,
    curl: f64,
    step: Option<FootStep>,
    down: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct BodySpring {
    vx: f64,
    vz: f64,
    tx: f64,
    tz: f64,
    ax: f64,
    az: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct TailSpring {
    x: f64,
    v: f64,
}

#[derive(Debug, Clone, Copy)]
struct LookState {
    yaw: f64,
    ex: f64,
    ey: f64,
    w: f64,
}

impl Default for LookState {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            ex: 0.0,
            ey: 0.0,
            w: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ScrollRollState {
    d: f64,
    dir: f64,
    rate: f64,
    until_ms: f64,
    demo_ms: f64,
}

impl Default for ScrollRollState {
    fn default() -> Self {
        Self {
            d: 0.0,
            dir: 1.0,
            rate: 0.0,
            until_ms: -1e9,
            demo_ms: -1e9,
        }
    }
}

/// Optional tuning overrides for idle timing (respects user config while defaulting to demo feel).
#[derive(Debug, Clone, Copy)]
pub struct ControllerTiming {
    pub sit_after_sec: f64,
    pub sleep_after_sec: f64,
}

impl Default for ControllerTiming {
    fn default() -> Self {
        Self {
            sit_after_sec: 1.0,
            sleep_after_sec: 2.2,
        }
    }
}

/// Per-frame occlusion context supplied by the platform layer.
#[derive(Debug, Clone, Copy, Default)]
pub struct OcclusionInput {
    pub dodge_enabled: bool,
    pub interactive_cursor: bool,
    pub cursor_in_body: bool,
}

/// Events emitted on a single `CatController::update()` tick.
#[derive(Debug, Clone, Copy)]
pub struct PawHitEvent {
    pub side: PawSide,
    pub screen_pos: Vec2,
}

/// Expanding click ripple visual ring (`I` in `app.js`).
#[derive(Debug, Clone, Copy)]
pub struct ClickRipple {
    pub screen_pos: Vec2,
    /// Normalized lifetime `0.0..=1.0` over 0.36s.
    pub progress: f32,
}

/// Per-frame output produced by `CatController::update()`.
#[derive(Debug, Clone)]
pub struct ControllerTickOutput {
    pub pose: CatPose,
    pub root_screen_pos: Vec2,
    pub body_center_screen: Vec2,
    pub body_radius_px: f32,
    pub hotspot: Vec2,
    pub scale: f64,
    pub state: PetAction,
    pub clip: ClipId,
    /// Monotonic continuous animation phase in radians for smooth secondary part motion.
    pub anim_phase: f64,
    /// Normalized movement speed in `0.0..=1.0`.
    pub speed_norm: f64,
    /// Pixel distance between the cat's paw-reach hotspot and the OS cursor.
    pub away_px: f32,
    pub state_changed: Option<(PetAction, PetAction)>,
    pub paw_hit: Option<PawHitEvent>,
    pub meow_loud: Option<f32>,
    pub click_ripples: Vec<ClickRipple>,
    pub purr_active: bool,
    pub roll_active: bool,
    pub sleep_active: bool,
    pub grab_started: bool,
    pub grab_dropped: bool,
    pub grip_weight: f32,
    pub stalk_weight: f32,
    pub is_low_power: bool,
    pub petting_or_spinning: bool,
}

/// Complete procedural 3D cat controller (`JA.CatController`).
pub struct CatController {
    archetype: RigArchetype,
    walk_stance: WalkStance,
    torso_shape: TorsoShape,
    scale: f64,
    reduced_motion: bool,
    bounds_min_x: f64,
    bounds_min_y: f64,
    bounds_max_x: f64,
    bounds_max_y: f64,
    follow_distance_mult: f64,
    follow_speed_mult: f64,
    follow_responsiveness: f64,
    catchup_active: bool,
    timing: ControllerTiming,
    occlusion_input: OcclusionInput,
    safe_ring_expand: f64,
    dodge_side: f64,

    // Cursor history
    cur_x: f64,
    cur_y: f64,
    cur_t: Option<f64>,
    cur_seen: bool,
    hist: VecDeque<(f64, f64, f64)>,

    // Shake detector
    shake: ShakeDetector,
    now_ms: f64,
    shake_hold: f64,
    anchor_x: f64,
    anchor_z: f64,
    shake_read: ShakeRead,
    shake_armed: bool,
    last_shake_ms: f64,
    spin_cooldown_ms: f64,
    purr_cooldown_ms: f64,
    pending_shake: Option<ClipId>,
    shake_triggered_this_chain: bool,

    // Root body kinematics in world ground space
    pos_x: f64,
    pos_z: f64,
    vel_x: f64,
    vel_z: f64,
    yaw: f64,
    yaw_vel: f64,
    turn_dir: f64,
    target_yaw: f64,

    // Target tracking & fast-run chase / turn / demo orbit
    tgt_x: f64,
    tgt_z: f64,
    chase_speed: f64,
    reset_chase_target: bool,
    back_accum: f64,
    retreat_mode: bool,
    sidestep_dir: f64,
    turn_goal: Option<TurnGoal>,
    demo_orbit: Option<DemoOrbit>,
    queued_rest: Option<ClipId>,

    // Gait
    speed_smooth: f64,
    gait: ClipId,
    gait_phase: f64,
    idle_phase: f64,
    slow_timer: f64,
    run_timer: f64,
    overspeed: f64,
    startle_hop: f64,
    air_hop: f64,
    still_sec: f64,
    still_x: f64,
    still_y: f64,
    wake_slop: f64,

    // Active clip & overlays
    clip_state: ClipState,
    loading_flag: bool,
    loading_demo_until_ms: f64,
    spinner_phase: f64,
    spinner_alpha: f64,
    paw: Option<PawState>,
    paw_queue: VecDeque<PawSide>,
    pending_clicks: Vec<PawSide>,
    reported_state: PetAction,
    meow: Option<MeowState>,
    grab: Option<GrabState>,
    laser_stalk: LaserStalkState,
    laser_stalk_prev_active: bool,
    roll: ScrollRollState,

    // Blending & continuous FX phases
    blender: PoseBlender,
    fx_phase: f64,
    dizzy_phase: f64,
    anim_phase: f64,

    // Secondary motion springs, look-at & world-space feet
    body_spring: BodySpring,
    tail_spring: TailSpring,
    look: LookState,
    feet: [Option<FootLock>; 4],

    // Emitted events queued between external API calls and `update()`
    pending_meow_loud: Option<f32>,
    pending_grab_started: bool,
    pending_grab_dropped: bool,
    ripples: Vec<(Vec2, f64)>,

    last_pose: CatPose,
}

impl CatController {
    pub fn new(initial_cursor: Vec2, scale: f64) -> Self {
        let archetype = RigArchetype::Quadruped;
        let walk_stance = WalkStance::Scurry;
        let torso_shape = TorsoShape::Default;
        let facts = clip_facts_for_shape(archetype, walk_stance, torso_shape);
        let sc = scale.max(0.2);
        let cx = initial_cursor.x as f64;
        let cy = initial_cursor.y as f64;
        let yaw = DEFAULT_HEADING;
        let wx = cx / sc;
        let wz = cy / (sc * SIN_ELEV);
        let pos_x = wx - facts.reach * yaw.sin();
        let pos_z = wz - facts.reach * yaw.cos();
        let initial_pose =
            eval_clip_for_rig_shape(archetype, walk_stance, torso_shape, ClipId::Idle, 0.0, yaw);
        let mut blender = PoseBlender::new();
        blender.seed(&initial_pose);

        Self {
            archetype,
            walk_stance,
            torso_shape,
            scale: sc,
            reduced_motion: false,
            bounds_min_x: f64::NEG_INFINITY,
            bounds_min_y: f64::NEG_INFINITY,
            bounds_max_x: f64::INFINITY,
            bounds_max_y: f64::INFINITY,
            follow_distance_mult: 1.0,
            follow_speed_mult: 1.0,
            follow_responsiveness: 0.85,
            catchup_active: false,
            timing: ControllerTiming::default(),
            occlusion_input: OcclusionInput::default(),
            safe_ring_expand: 1.0,
            dodge_side: 0.0,
            cur_x: cx,
            cur_y: cy,
            cur_t: None,
            cur_seen: false,
            hist: VecDeque::with_capacity(64),
            shake: ShakeDetector::new(),
            now_ms: 0.0,
            shake_hold: 0.0,
            anchor_x: wx,
            anchor_z: wz,
            shake_read: ShakeRead::default(),
            shake_armed: true,
            last_shake_ms: -1e9,
            spin_cooldown_ms: -1e9,
            purr_cooldown_ms: -1e9,
            pending_shake: None,
            shake_triggered_this_chain: false,
            pos_x,
            pos_z,
            vel_x: 0.0,
            vel_z: 0.0,
            yaw,
            yaw_vel: 0.0,
            turn_dir: 0.0,
            target_yaw: yaw,
            tgt_x: wx,
            tgt_z: wz,
            chase_speed: 0.0,
            reset_chase_target: false,
            back_accum: 0.0,
            retreat_mode: false,
            sidestep_dir: 0.0,
            turn_goal: None,
            demo_orbit: None,
            queued_rest: None,
            speed_smooth: 0.0,
            gait: ClipId::Idle,
            gait_phase: 0.0,
            idle_phase: 0.0,
            slow_timer: 0.0,
            run_timer: 0.0,
            overspeed: 0.0,
            startle_hop: 0.0,
            air_hop: 0.0,
            still_sec: 0.0,
            still_x: cx,
            still_y: cy,
            wake_slop: 0.0,
            clip_state: ClipState {
                clip: ClipId::Idle,
                t: 0.0,
                full: false,
                hx: wx,
                hz: wz,
                len: 40.0,
                far: 0.0,
                roll_v: 0.0,
                roll_sum: 0.0,
            },
            loading_flag: false,
            loading_demo_until_ms: 0.0,
            spinner_phase: 0.0,
            spinner_alpha: 0.0,
            paw: None,
            paw_queue: VecDeque::new(),
            pending_clicks: Vec::new(),
            reported_state: PetAction::Idle,
            meow: None,
            grab: None,
            laser_stalk: LaserStalkState::default(),
            laser_stalk_prev_active: false,
            roll: ScrollRollState::default(),
            blender,
            fx_phase: 0.0,
            dizzy_phase: 0.0,
            anim_phase: 0.0,
            body_spring: BodySpring::default(),
            tail_spring: TailSpring::default(),
            look: LookState::default(),
            feet: [None; 4],
            pending_meow_loud: None,
            pending_grab_started: false,
            pending_grab_dropped: false,
            ripples: Vec::new(),
            last_pose: initial_pose,
        }
    }

    pub fn set_archetype(&mut self, archetype: RigArchetype, walk_stance: WalkStance) {
        self.set_rig_shape(archetype, walk_stance, TorsoShape::Default);
    }

    pub fn set_rig_shape(
        &mut self,
        archetype: RigArchetype,
        walk_stance: WalkStance,
        torso_shape: TorsoShape,
    ) {
        if self.archetype == archetype
            && self.walk_stance == walk_stance
            && self.torso_shape == torso_shape
        {
            return;
        }
        self.archetype = archetype;
        self.walk_stance = walk_stance;
        self.torso_shape = torso_shape;
        self.feet = [None; 4];
        self.begin_blend(0.2);
    }

    pub fn archetype(&self) -> RigArchetype {
        self.archetype
    }

    pub fn walk_stance(&self) -> WalkStance {
        self.walk_stance
    }

    pub fn torso_shape(&self) -> TorsoShape {
        self.torso_shape
    }

    #[inline]
    fn metrics(&self) -> ArchetypeMetrics {
        ArchetypeMetrics::for_archetype(self.archetype, self.walk_stance)
    }

    #[inline]
    fn clip_facts(&self) -> &'static ClipFacts {
        clip_facts_for_shape(self.archetype, self.walk_stance, self.torso_shape)
    }

    pub fn set_timing(&mut self, timing: ControllerTiming) {
        self.timing = timing;
    }

    /// Configures user follow distance (`0.3..=3.0`) and follow speed (`0.25..=3.0`) multipliers.
    pub fn set_follow_tuning(&mut self, distance_mult: f64, speed_mult: f64) {
        if distance_mult.is_finite() {
            self.follow_distance_mult = clamp_f64(distance_mult, 0.3, 3.0);
        }
        if speed_mult.is_finite() {
            self.follow_speed_mult = clamp_f64(speed_mult, 0.25, 3.0);
        }
    }

    /// Configures normal-motion responsiveness (`0.0..=1.0`) independently of held-state catch-up.
    pub fn set_follow_responsiveness(&mut self, responsiveness: f64) {
        if responsiveness.is_finite() {
            self.follow_responsiveness = clamp_f64(responsiveness, 0.0, 1.0);
        }
    }

    pub fn set_occlusion_input(&mut self, input: OcclusionInput) {
        self.occlusion_input = input;
    }

    #[inline]
    fn effective_reach(&self) -> f64 {
        let base = (self.clip_facts().reach * self.follow_distance_mult).max(8.0);
        if let Some(g) = self.grab {
            let grab_reach = (self.clip_facts().reach + g.standoff).max(8.0);
            if g.on {
                grab_reach
            } else {
                mix_f64(base, grab_reach, g.g)
            }
        } else {
            base
        }
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion != reduced {
            self.reduced_motion = reduced;
            self.begin_blend(0.15);
        }
    }

    pub fn set_loading(&mut self, loading: bool) {
        self.loading_flag = loading;
        if !loading {
            self.loading_demo_until_ms = 0.0;
        }
    }

    pub fn set_bounds(&mut self, width: f64, height: f64) {
        let max_x = if width.is_finite() && width > 0.0 {
            width
        } else {
            f64::INFINITY
        };
        let max_y = if height.is_finite() && height > 0.0 {
            height
        } else {
            f64::INFINITY
        };
        self.set_bounds_rect(0.0, 0.0, max_x, max_y);
    }

    /// Sets the logical virtual-desktop bounding rectangle `(min_x, min_y, max_x, max_y)`,
    /// supporting negative coordinates on displays left of or above the primary monitor.
    pub fn set_bounds_rect(&mut self, min_x: f64, min_y: f64, max_x: f64, max_y: f64) {
        if min_x.is_finite() && max_x.is_finite() && max_x > min_x {
            self.bounds_min_x = min_x;
            self.bounds_max_x = max_x;
        } else if min_x.is_finite() && max_x == f64::INFINITY {
            self.bounds_min_x = min_x;
            self.bounds_max_x = f64::INFINITY;
        } else {
            self.bounds_min_x = f64::NEG_INFINITY;
            self.bounds_max_x = f64::INFINITY;
        }
        if min_y.is_finite() && max_y.is_finite() && max_y > min_y {
            self.bounds_min_y = min_y;
            self.bounds_max_y = max_y;
        } else if min_y.is_finite() && max_y == f64::INFINITY {
            self.bounds_min_y = min_y;
            self.bounds_max_y = f64::INFINITY;
        } else {
            self.bounds_min_y = f64::NEG_INFINITY;
            self.bounds_max_y = f64::INFINITY;
        }

        let nx = clamp_f64(self.cur_x, self.bounds_min_x, self.bounds_max_x);
        let ny = clamp_f64(self.cur_y, self.bounds_min_y, self.bounds_max_y);
        if (nx - self.cur_x).abs() > 1e-6 || (ny - self.cur_y).abs() > 1e-6 {
            self.cur_x = nx;
            self.cur_y = ny;
            self.hist.clear();
            self.shake.reset();
            self.chase_speed = 0.0;
            self.catchup_active = true;
        }
    }

    pub fn set_scale(&mut self, new_scale: f64) {
        if !new_scale.is_finite() || new_scale <= 0.0 || (new_scale - self.scale).abs() < 1e-6 {
            return;
        }
        let ratio = self.scale / new_scale;
        let old_pos_x = self.pos_x;
        let old_pos_z = self.pos_z;
        self.scale = new_scale;
        self.pos_x *= ratio;
        self.pos_z *= ratio;
        self.vel_x *= ratio;
        self.vel_z *= ratio;
        self.tgt_x *= ratio;
        self.tgt_z *= ratio;
        self.anchor_x *= ratio;
        self.anchor_z *= ratio;
        self.clip_state.hx *= ratio;
        self.clip_state.hz *= ratio;
        if let Some(g) = &mut self.grab {
            g.x *= ratio;
            g.z *= ratio;
        }
        if let Some(o) = &mut self.demo_orbit {
            o.x *= ratio;
            o.z *= ratio;
        }
        if let Some(p) = &mut self.paw {
            p.hx *= ratio;
            p.hz *= ratio;
        }
        // Keep planted feet at their exact rig-relative offset from the cat's root so the cat
        // shrinks/grows gracefully in place around its ground contact without leg hyper-extension.
        let pos_dx = self.pos_x - old_pos_x;
        let pos_dz = self.pos_z - old_pos_z;
        for foot in self.feet.iter_mut().flatten() {
            foot.x += pos_dx;
            foot.z += pos_dz;
            if let Some(step) = &mut foot.step {
                step.x += pos_dx;
                step.z += pos_dz;
                if let Some(tx) = &mut step.tx {
                    *tx += pos_dx;
                }
                if let Some(tz) = &mut step.tz {
                    *tz += pos_dz;
                }
            }
        }
    }

    #[inline]
    fn px_to_wx(&self, x: f64) -> f64 {
        x / self.scale
    }

    #[inline]
    fn py_to_wz(&self, y: f64) -> f64 {
        y / (self.scale * SIN_ELEV)
    }

    #[inline]
    fn wx_to_px(&self, x: f64) -> f64 {
        x * self.scale
    }

    #[inline]
    fn wz_to_py(&self, z: f64) -> f64 {
        z * self.scale * SIN_ELEV
    }

    #[inline]
    fn is_spin_or_purr(clip: ClipId) -> bool {
        matches!(clip, ClipId::SpinFall | ClipId::Purr360)
    }

    #[inline]
    fn is_resting_clip(clip: ClipId) -> bool {
        matches!(clip, ClipId::Sit | ClipId::LieDown | ClipId::Sleep)
    }

    #[inline]
    fn holds_chase_target(clip: ClipId, wake_full: bool) -> bool {
        matches!(
            clip,
            ClipId::SpinFall
                | ClipId::Purr360
                | ClipId::Sit
                | ClipId::LieDown
                | ClipId::Sleep
                | ClipId::Loading
        ) || (clip == ClipId::Wake && wake_full)
    }

    #[inline]
    fn is_petting_or_spinning(&self) -> bool {
        Self::is_spin_or_purr(self.clip_state.clip) || self.shake_hold > 0.25
    }

    #[inline]
    fn dodge_suppressed(&self) -> bool {
        self.is_petting_or_spinning()
            || self.grab.is_some()
            || self.demo_orbit.is_some()
            || self.laser_stalk.active
            || self.laser_stalk.g > 0.02
    }

    #[inline]
    fn safe_ring_active(&self) -> bool {
        self.occlusion_input.dodge_enabled
            && !self.dodge_suppressed()
            && self.paw.is_none()
            && self.grab.is_none()
            && self.demo_orbit.is_none()
            && self.shake_hold < 0.25
            && !Self::is_spin_or_purr(self.clip_state.clip)
    }

    #[inline]
    fn paw_away_px(&self) -> f64 {
        let reach = self.effective_reach();
        let reach_sx = self.wx_to_px(self.pos_x + reach * self.yaw.sin());
        let reach_sy = self.wz_to_py(self.pos_z + reach * self.yaw.cos());
        (reach_sx - self.cur_x).hypot(reach_sy - self.cur_y)
    }

    #[inline]
    fn screen_excess_to(&self, tx: f64, tz: f64) -> f64 {
        let dx = tx - self.pos_x;
        let dz = tz - self.pos_z;
        let dist = dx.hypot(dz);
        if dist <= 1e-6 {
            return 0.0;
        }
        let px_per_world = self.scale * (dx / dist).hypot((dz / dist) * SIN_ELEV);
        ((dist - self.effective_reach()) * px_per_world).max(0.0)
    }

    fn screen_error_to(&self, tx: f64, tz: f64) -> f64 {
        let dx = tx - self.pos_x;
        let dz = tz - self.pos_z;
        let dist = dx.hypot(dz);
        if dist <= 1e-9 {
            return 0.0;
        }
        dist * (self.scale * (dx / dist).hypot((dz / dist) * SIN_ELEV))
    }

    fn safe_ring_desired_root_world(
        &mut self,
        cursor_x: f64,
        cursor_y: f64,
        cursor_vx: f64,
        cursor_vy: f64,
    ) -> (f64, f64, f64, f64) {
        let scale = self.scale;
        let metrics = self.metrics();
        let r_safe = (metrics.body_radius + metrics.base_clearance)
            * self.safe_ring_expand
            * self.follow_distance_mult.max(0.75)
            * scale;
        let body_x = self.wx_to_px(self.pos_x);
        let body_y = self.wz_to_py(self.pos_z) - metrics.body_y_offset * scale;
        let ox = body_x - cursor_x;
        let oy = body_y - cursor_y;
        let body_dist_px = ox.hypot(oy);
        let cursor_speed = cursor_vx.hypot(cursor_vy);
        if body_dist_px > r_safe * 1.45 || cursor_speed < 20.0 {
            self.dodge_side = 0.0;
        }
        let margin = (metrics.body_radius + 10.0) * scale;
        let bound_clearance = |x: f64, y: f64| -> f64 {
            let mut clearance = f64::INFINITY;
            if self.bounds_min_x.is_finite() {
                clearance = clearance.min(x - self.bounds_min_x);
            }
            if self.bounds_max_x.is_finite() {
                clearance = clearance.min(self.bounds_max_x - x);
            }
            if self.bounds_min_y.is_finite() {
                clearance = clearance.min(y - self.bounds_min_y);
            }
            if self.bounds_max_y.is_finite() {
                clearance = clearance.min(self.bounds_max_y - y);
            }
            clearance
        };

        let (mut ux_s, mut uy_s) = if body_dist_px > 2.0 {
            let mut ux = ox / body_dist_px;
            let mut uy = oy / body_dist_px;
            if cursor_speed > 40.0 && body_dist_px < r_safe * 1.25 {
                let vcx = cursor_vx / cursor_speed;
                let vcy = cursor_vy / cursor_speed;
                let dot = vcx * ux + vcy * uy;
                if dot > 0.45 {
                    let perp_x = -vcy;
                    let perp_y = vcx;
                    let deflect = smoothstep_f64(0.45, 0.92, dot) * 1.05;
                    if self.dodge_side == 0.0 {
                        let side_proj = ux * perp_x + uy * perp_y;
                        if side_proj.abs() >= 0.12 {
                            self.dodge_side = side_proj.signum();
                        } else {
                            let plus_x = ux + perp_x * deflect;
                            let plus_y = uy + perp_y * deflect;
                            let plus_len = plus_x.hypot(plus_y).max(1e-9);
                            let minus_x = ux - perp_x * deflect;
                            let minus_y = uy - perp_y * deflect;
                            let minus_len = minus_x.hypot(minus_y).max(1e-9);
                            let plus_clearance = bound_clearance(
                                cursor_x + plus_x / plus_len * r_safe,
                                cursor_y + plus_y / plus_len * r_safe,
                            );
                            let minus_clearance = bound_clearance(
                                cursor_x + minus_x / minus_len * r_safe,
                                cursor_y + minus_y / minus_len * r_safe,
                            );
                            self.dodge_side = if plus_clearance + 1e-6 >= minus_clearance {
                                1.0
                            } else {
                                -1.0
                            };
                        }
                    }
                    ux += perp_x * self.dodge_side * deflect;
                    uy += perp_y * self.dodge_side * deflect;
                    let len = ux.hypot(uy).max(1e-9);
                    ux /= len;
                    uy /= len;
                }
            }
            (ux, uy)
        } else {
            let mut ux = 0.72;
            let mut uy = 0.69;
            let target_x = cursor_x + ux * r_safe;
            let target_y = cursor_y + uy * r_safe;
            if self.bounds_max_x.is_finite() && target_x > self.bounds_max_x - margin {
                ux = -ux;
            } else if self.bounds_min_x.is_finite() && target_x < self.bounds_min_x + margin {
                ux = ux.abs();
            }
            if self.bounds_max_y.is_finite() && target_y > self.bounds_max_y - margin {
                uy = -uy;
            } else if self.bounds_min_y.is_finite() && target_y < self.bounds_min_y + margin {
                uy = uy.abs();
            }
            (ux, uy)
        };

        let clamp_x = self.bounds_min_x.is_finite()
            && self.bounds_max_x.is_finite()
            && self.bounds_max_x - self.bounds_min_x > 2.0 * margin;
        let clamp_y = self.bounds_min_y.is_finite()
            && self.bounds_max_y.is_finite()
            && self.bounds_max_y - self.bounds_min_y > 2.0 * margin;
        let clamp_target = |x: f64, y: f64| -> (f64, f64, bool, bool) {
            let cx = if clamp_x {
                clamp_f64(x, self.bounds_min_x + margin, self.bounds_max_x - margin)
            } else {
                x
            };
            let cy = if clamp_y {
                clamp_f64(y, self.bounds_min_y + margin, self.bounds_max_y - margin)
            } else {
                y
            };
            (cx, cy, (cx - x).abs() > 1e-9, (cy - y).abs() > 1e-9)
        };
        let (mut target_bx, mut target_by, clamped_x, clamped_y) =
            clamp_target(cursor_x + ux_s * r_safe, cursor_y + uy_s * r_safe);
        if (clamped_x || clamped_y)
            && (target_bx - cursor_x).hypot(target_by - cursor_y) < r_safe * 0.78
        {
            let ax = ux_s.abs().max(if clamped_x { 0.12 } else { 0.0 });
            let ay = uy_s.abs().max(if clamped_y { 0.12 } else { 0.0 });
            let norm = ax.hypot(ay).max(1e-9);
            if clamped_x {
                let center_x = 0.5 * (self.bounds_min_x + self.bounds_max_x);
                ux_s = if cursor_x <= center_x { 1.0 } else { -1.0 } * ax / norm;
            } else {
                ux_s = ux_s.signum() * ax / norm;
            }
            if clamped_y {
                let center_y = 0.5 * (self.bounds_min_y + self.bounds_max_y);
                uy_s = if cursor_y <= center_y { 1.0 } else { -1.0 } * ay / norm;
            } else {
                uy_s = uy_s.signum() * ay / norm;
            }
            (target_bx, target_by, _, _) =
                clamp_target(cursor_x + ux_s * r_safe, cursor_y + uy_s * r_safe);
        }

        let desired_root_x = target_bx;
        let desired_root_y = target_by + metrics.body_y_offset * scale;
        (
            self.px_to_wx(desired_root_x),
            self.py_to_wz(desired_root_y),
            body_dist_px,
            r_safe,
        )
    }

    fn begin_blend(&mut self, dur: f64) {
        self.blender.schedule(dur);
    }

    fn switch_clip(&mut self, clip: ClipId, blend_dur: f64, start_t: f64) {
        let was_hold = Self::holds_chase_target(self.clip_state.clip, self.clip_state.full);
        if Self::is_spin_or_purr(self.clip_state.clip) || self.clip_state.clip == ClipId::LieDown {
            let extra_yaw = self.blender.absorb_root_yaw();
            if extra_yaw.is_finite() {
                self.yaw = wrap_angle_f64(self.yaw + extra_yaw);
                self.target_yaw = wrap_angle_f64(self.target_yaw + extra_yaw);
                self.yaw_vel = 0.0;
            }
        }
        self.clip_state.clip = clip;
        self.clip_state.t = start_t;
        self.clip_state.full = false;
        if Self::holds_chase_target(clip, true) {
            self.catchup_active = false;
        }
        if was_hold && !Self::holds_chase_target(clip, false) {
            self.reset_chase_target = true;
        }
        self.blender.schedule(blend_dur);
    }

    /// Feeds cursor movement in logical pixels and optional timestamp in ms.
    pub fn pointer_move(&mut self, x: f64, y: f64, t_ms: Option<f64>) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let mut t = t_ms.unwrap_or(self.now_ms);
        let cx = clamp_f64(x, self.bounds_min_x, self.bounds_max_x);
        let cy = clamp_f64(y, self.bounds_min_y, self.bounds_max_y);
        let dist = (cx - self.cur_x).hypot(cy - self.cur_y);
        let dt = match self.cur_t {
            Some(prev) => t - prev,
            None => 1e9,
        };
        if dt < 0.0 {
            if let Some(prev) = self.cur_t {
                t = prev;
            }
        }
        // Large discontinuities after a stall clear stale smoothing history.
        let teleport = (dist > 360.0 && dt > 120.0) || (!self.cur_seen && dist > 150.0);
        self.cur_x = cx;
        self.cur_y = cy;
        self.cur_t = Some(t);
        self.cur_seen = true;
        if teleport {
            self.chase_speed = 0.0;
            self.catchup_active = true;
            self.shake.reset();
            self.hist.clear();
        }
        self.hist.push_back((cx, cy, t));
        if self.hist.len() > 400 {
            for _ in 0..200 {
                self.hist.pop_front();
            }
        }
        if let Some(o) = self.demo_orbit {
            if (cx - o.px).hypot(cy - o.py) > 18.0 {
                self.demo_orbit = None;
            }
        }
        if !(teleport || self.demo_orbit.is_some()) && self.shake.add(cx, cy, t) {
            self.check_shake(t);
        }
    }

    fn check_shake(&mut self, t_ms: f64) {
        let read = self.shake.read(t_ms);
        self.shake_read = read;
        if read.count >= 2 {
            self.last_shake_ms = t_ms;
        }
        if let Some(kind) = read.kind {
            if self.clip_state.clip == ClipId::SpinFall
                || self.grab.is_some()
                || !self.shake_armed
                || t_ms < self.spin_cooldown_ms
            {
                return;
            }
            if kind == ShakeKind::Soft
                && (self.shake_triggered_this_chain
                    || t_ms < self.purr_cooldown_ms
                    || self.clip_state.clip == ClipId::Purr360)
            {
                return;
            }
            self.pending_shake = Some(match kind {
                ShakeKind::Hard => ClipId::SpinFall,
                ShakeKind::Soft => ClipId::Purr360,
            });
            self.shake_armed = false;
        }
    }

    pub fn scroll(&mut self, dx: f64, dy: f64, t_ms: Option<f64>) {
        let delta = if dy.abs() >= dx.abs() { dy } else { dx };
        if !delta.is_finite() || delta.abs() < 1e-6 {
            return;
        }
        let t = t_ms
            .filter(|v| v.is_finite())
            .map(|v| v.min(self.now_ms + 100.0))
            .unwrap_or(self.now_ms);
        self.roll.d += clamp_f64(delta, -600.0, 600.0);
        self.roll.dir = if delta >= 0.0 { 1.0 } else { -1.0 };
        self.roll.until_ms = self.roll.until_ms.max(t + 160.0);
    }

    pub fn press(&mut self, side: PawSide, pos: Option<Vec2>, t_ms: Option<f64>) {
        if let Some(p) = pos {
            self.pointer_move(p.x as f64, p.y as f64, t_ms);
        }
        self.demo_orbit = None;
        self.queued_rest = None;
        self.still_sec = 0.0;
        self.still_x = self.cur_x;
        self.still_y = self.cur_y;
        self.wake_slop = 0.0;
        if self.clip_state.clip == ClipId::SpinFall || self.grab.as_ref().is_some_and(|g| g.on) {
            return;
        }
        if !self.pending_clicks.is_empty() {
            if self.pending_clicks.len() >= 3 {
                self.pending_clicks.remove(0);
            }
            self.pending_clicks.push(side);
            return;
        }
        if self.paw_away_px() > 56.0 * self.scale {
            self.wake_from_rest(true);
            self.pending_clicks.push(side);
            return;
        }
        self.enqueue_paw(side);
    }

    fn wake_from_rest(&mut self, fast: bool) {
        let facts = self.clip_facts();
        let cur = self.clip_state.clip;
        let to_idle = |this: &mut Self, dur: f64| {
            this.switch_clip(ClipId::Idle, dur, 0.0);
            this.gait = ClipId::Idle;
            this.idle_phase = 0.0;
        };
        if matches!(cur, ClipId::Sit | ClipId::Loading | ClipId::Roll)
            || (cur == ClipId::LieDown && self.clip_state.t < facts.sit_at + 0.12)
        {
            to_idle(self, 0.17);
        } else if cur == ClipId::Purr360 {
            to_idle(self, 0.14);
        } else if matches!(cur, ClipId::LieDown | ClipId::Sleep) {
            self.switch_clip(
                ClipId::Wake,
                if cur == ClipId::Sleep { 0.05 } else { 0.12 },
                0.0,
            );
            self.clip_state.full = !fast;
            if fast && !self.reduced_motion {
                self.startle_hop = 1.0;
            }
        } else if cur == ClipId::Wake && fast && self.clip_state.full {
            if self.clip_state.t > facts.rise_at {
                to_idle(self, 0.16);
            } else {
                self.clip_state.full = false;
                self.reset_chase_target = true;
            }
        }
    }

    fn enqueue_paw(&mut self, side: PawSide) {
        if self.clip_state.clip == ClipId::Purr360 {
            self.switch_clip(ClipId::Idle, 0.12, 0.0);
        }
        if Self::is_resting_clip(self.clip_state.clip)
            || matches!(
                self.clip_state.clip,
                ClipId::Wake | ClipId::Loading | ClipId::Roll
            )
        {
            self.switch_clip(ClipId::Idle, 0.13, 0.0);
            self.idle_phase = 0.0;
            self.gait = ClipId::Idle;
        }
        if self.paw.is_none() {
            self.paw = Some(PawState {
                side,
                t: 0.0,
                hit: false,
                now: false,
                chained: false,
                hx: self.tgt_x,
                hz: self.tgt_z,
                mv: None,
                cx: 0.0,
                cz: 0.0,
            });
            self.paw_queue.clear();
            return;
        }
        if self.paw_queue.len() < 3 {
            self.paw_queue.push_back(side);
        } else if let Some(last) = self.paw_queue.back_mut() {
            *last = side;
        }
    }

    /// Triggers an additive overlay meow (`loud in 0..=1`). Re-triggers smoothly mid-meow.
    pub fn meow(&mut self, loud: f64) {
        if self.clip_state.clip == ClipId::SpinFall {
            return;
        }
        let l = clamp_f64(if loud.is_finite() { loud } else { 1.0 }, 0.0, 1.0);
        self.still_sec = 0.0;
        self.wake_slop = 0.0;
        self.still_x = self.cur_x;
        self.still_y = self.cur_y;
        self.pending_meow_loud = Some(l as f32);

        if matches!(
            self.clip_state.clip,
            ClipId::LieDown | ClipId::Sleep | ClipId::Wake
        ) {
            self.switch_clip(ClipId::Idle, 0.16, 0.0);
            self.idle_phase = 0.0;
            self.gait = ClipId::Idle;
        }

        let Some(m) = &mut self.meow else {
            self.meow = Some(MeowState {
                t: 0.0,
                clock: 0.0,
                loud: l,
                to: l,
            });
            return;
        };

        m.to = l;
        if m.t > MEOW_DOWN {
            let cur_env = meow_envelope(m.t);
            let mut lo = 0.05;
            let mut hi = MEOW_UP;
            for _ in 0..12 {
                let mid = 0.5 * (lo + hi);
                if meow_envelope(mid) < cur_env {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            m.t = lo;
        } else if m.t > MEOW_UP {
            m.t = MEOW_UP;
        }
    }

    /// Starts drag-stretch (`grab`) with optional lift height and duration cap.
    pub fn grab(&mut self, height: f64, dy: f64, until_ms: Option<f64>) -> bool {
        self.grab_with_standoff(height, dy, 0.0, until_ms)
    }

    /// Starts or updates drag-stretch (`grab`) with a paw standoff beyond the base reach.
    pub fn grab_with_standoff(
        &mut self,
        height: f64,
        dy: f64,
        standoff: f64,
        until_ms: Option<f64>,
    ) -> bool {
        if self.clip_state.clip == ClipId::SpinFall {
            return false;
        }
        let was_on = self.grab.as_ref().is_some_and(|g| g.on);
        self.demo_orbit = None;
        self.turn_goal = None;
        self.queued_rest = None;
        self.pending_clicks.clear();
        self.paw = None;
        self.paw_queue.clear();
        self.wake_slop = 0.0;
        if self.clip_state.clip != ClipId::Idle {
            self.switch_clip(ClipId::Idle, 0.16, 0.0);
            self.idle_phase = 0.0;
            self.gait = ClipId::Idle;
        }
        let prev = self.grab;
        self.grab = Some(GrabState {
            on: true,
            g: prev.map_or(0.0, |p| p.g),
            height,
            dy,
            standoff,
            off: prev.map_or(0.0, |p| p.off),
            t: prev.map_or(0.0, |p| p.t),
            until_ms: until_ms.unwrap_or(f64::INFINITY),
            x: prev.map_or(0.0, |p| p.x),
            z: prev.map_or(0.0, |p| p.z),
        });
        if !was_on {
            self.pending_grab_started = true;
        }
        true
    }

    pub fn drop_grab(&mut self) {
        if let Some(g) = &mut self.grab {
            if g.on {
                g.on = false;
                self.pending_grab_dropped = true;
            }
        }
    }

    /// Releases only an untimed pointer-hold grab (`until_ms == INFINITY`), preserving timed
    /// preview `Stretch` grabs triggered via `trigger(PetAction::Stretch)`.
    pub fn drop_pointer_grab(&mut self) {
        if let Some(g) = &mut self.grab {
            if g.on && !g.until_ms.is_finite() {
                g.on = false;
                self.pending_grab_dropped = true;
            }
        }
    }

    pub fn is_grabbing(&self) -> bool {
        self.grab.as_ref().is_some_and(|g| g.on)
    }

    /// Starts or releases the LaserDot hunter crouch; releasing mid-stalk triggers a pounce.
    pub fn set_laser_stalk(&mut self, active: bool) {
        if active && !self.laser_stalk.active {
            self.paw = None;
            self.paw_queue.clear();
            self.pending_clicks.clear();
        }
        self.laser_stalk.active = active;
    }

    pub fn is_laser_stalking(&self) -> bool {
        self.laser_stalk.active
    }

    /// Triggers any of the 16 procedural clips directly (for settings preview, IPC, or demo).
    pub fn trigger(&mut self, action: PetAction) {
        let clip = ClipId::from_pet_action(action);
        if self.grab.as_ref().is_some_and(|g| g.until_ms.is_finite()) {
            self.drop_grab();
        }
        self.demo_orbit = None;
        self.pending_clicks.clear();
        self.turn_goal = None;
        self.queued_rest = None;

        let reset_idle = |this: &mut Self| {
            this.still_sec = 0.0;
            this.still_x = this.cur_x;
            this.still_y = this.cur_y;
            this.wake_slop = 24.0;
        };

        match clip {
            ClipId::PawLeft => {
                if self.clip_state.clip != ClipId::SpinFall {
                    self.enqueue_paw(PawSide::Left);
                    self.still_sec = 0.0;
                }
                return;
            }
            ClipId::PawRight => {
                if self.clip_state.clip != ClipId::SpinFall {
                    self.enqueue_paw(PawSide::Right);
                    self.still_sec = 0.0;
                }
                return;
            }
            ClipId::PawBoth => {
                if self.clip_state.clip != ClipId::SpinFall {
                    self.enqueue_paw(PawSide::Both);
                    self.still_sec = 0.0;
                }
                return;
            }
            _ => {}
        }

        self.paw = None;
        self.paw_queue.clear();

        if Self::is_spin_or_purr(clip) {
            self.pending_shake = Some(clip);
            self.shake_armed = false;
            reset_idle(self);
            return;
        }
        if clip == ClipId::Meow {
            self.meow(1.0);
            return;
        }
        if clip == ClipId::Stretch {
            reset_idle(self);
            self.grab(0.0, 0.0, Some(self.now_ms + 2400.0));
            return;
        }
        if clip == ClipId::Roll {
            self.roll.dir = 1.0;
            self.roll.rate = 1800.0;
            self.roll.demo_ms = self.now_ms + 1600.0;
            self.roll.until_ms = self.roll.demo_ms;
            reset_idle(self);
            return;
        }
        if clip == ClipId::Loading {
            self.loading_demo_until_ms = self.now_ms + 4000.0;
            reset_idle(self);
            return;
        }
        if matches!(clip, ClipId::Walk | ClipId::Run) {
            let is_run = clip == ClipId::Run && !self.reduced_motion;
            let radius = if is_run { 135.0 } else { 46.0 };
            let speed = if is_run { 340.0 } else { 105.0 };
            let dx = if self.bounds_min_x.is_finite() && self.bounds_max_x.is_finite() {
                self.px_to_wx((self.bounds_min_x + self.bounds_max_x) * 0.5) - self.pos_x
            } else {
                1.0
            };
            let dz = if self.bounds_min_y.is_finite() && self.bounds_max_y.is_finite() {
                self.py_to_wz((self.bounds_min_y + self.bounds_max_y) * 0.5) - self.pos_z
            } else {
                0.0
            };
            let dir = if dx * self.yaw.cos() - dz * self.yaw.sin() >= 0.0 {
                1.0
            } else {
                -1.0
            };
            self.wake_from_rest(true);
            if self.clip_state.clip == ClipId::SpinFall {
                return;
            }
            self.demo_orbit = Some(DemoOrbit {
                t: 0.0,
                dur: TAU * radius / speed,
                r: radius,
                s: dir,
                yaw: self.yaw,
                x: self.px_to_wx(self.cur_x),
                z: self.py_to_wz(self.cur_y),
                px: self.cur_x,
                py: self.cur_y,
            });
            reset_idle(self);
            return;
        }

        reset_idle(self);
        if Self::is_resting_clip(clip) {
            let rest_yaw = self.pick_rest_yaw();
            if wrap_angle_f64(rest_yaw - self.yaw).abs() > 0.05
                || self.clip_state.clip == ClipId::SpinFall
            {
                if self.clip_state.clip != ClipId::Idle {
                    self.switch_clip(ClipId::Idle, 0.16, 0.0);
                    self.idle_phase = 0.0;
                }
                self.gait = ClipId::Idle;
                self.queued_rest = Some(clip);
                if self.clip_state.clip != ClipId::SpinFall {
                    let eff_reach = self.effective_reach().max(1.0);
                    self.turn_goal = Some(TurnGoal {
                        to: rest_yaw,
                        w: 150.0 / eff_reach,
                    });
                }
                return;
            }
            self.enter_rest(clip);
        } else if clip == ClipId::Idle {
            self.switch_clip(ClipId::Idle, 0.16, 0.0);
            self.idle_phase = 0.0;
            self.gait = ClipId::Idle;
        } else {
            self.switch_clip(clip, 0.32, 0.0);
            self.clip_state.full = true;
        }
    }

    fn enter_rest(&mut self, clip: ClipId) {
        self.queued_rest = None;
        self.still_sec = if clip == ClipId::Sleep {
            self.timing.sleep_after_sec
        } else {
            self.timing.sit_after_sec
        };
        self.switch_clip(clip, if clip == ClipId::LieDown { 0.16 } else { 0.32 }, 0.0);
    }

    fn cursor_velocity(&self) -> (f64, f64) {
        if self.hist.len() < 2 {
            return (0.0, 0.0);
        }
        let last = *self.hist.back().expect("len >= 2");
        let t_now = self.now_ms.max(last.2);
        let t_win = t_now - 50.0;
        let mut idx = self.hist.len() - 1;
        while idx > 0 && self.hist[idx].2 > t_win {
            idx -= 1;
        }
        let p0 = self.hist[idx];
        let sample = if p0.2 < t_win && idx + 1 < self.hist.len() {
            let p1 = self.hist[idx + 1];
            if p1.2 - p0.2 > 120.0 {
                (p1.0, p1.1)
            } else {
                let u = clamp_f64((t_win - p0.2) / (p1.2 - p0.2).max(1.0), 0.0, 1.0);
                (mix_f64(p0.0, p1.0, u), mix_f64(p0.1, p1.1, u))
            }
        } else {
            (p0.0, p0.1)
        };
        ((last.0 - sample.0) / 0.05, (last.1 - sample.1) / 0.05)
    }

    fn pick_rest_yaw(&self) -> f64 {
        let reach = self.effective_reach();
        let cur = wrap_angle_f64(self.yaw);
        let lo = -1.35;
        let hi = -0.5;
        let penalty = |ang: f64| -> f64 {
            let sx = self.wx_to_px(self.px_to_wx(self.cur_x) - reach * ang.sin());
            let sy = self.wz_to_py(self.py_to_wz(self.cur_y) - reach * ang.cos());
            let edge_x = 0.0_f64
                .max((self.bounds_min_x - sx) / self.scale + 20.0)
                .max((sx - self.bounds_max_x) / self.scale + 20.0);
            let edge_y = if sy > self.bounds_min_y + 60.0 * self.scale && sy < self.bounds_max_y {
                0.0
            } else {
                50.0
            };
            0.06 * edge_x + edge_y
        };
        if cur > lo && cur < hi && penalty(cur) == 0.0 {
            return cur;
        }
        let mut best_ang = DEFAULT_HEADING;
        let mut best_cost = f64::INFINITY;
        for step in -20..=20 {
            let u = step as f64 * PI / 20.0;
            let clamped = clamp_f64(u, lo + 0.25, hi - 0.25);
            let cost = wrap_angle_f64(u - cur).abs()
                + 3.0 * wrap_angle_f64(u - clamped).abs()
                + penalty(u);
            if cost < best_cost {
                best_cost = cost;
                best_ang = u;
            }
        }
        best_ang
    }

    fn follow_step_px(
        &mut self,
        dt: f64,
        screen_error: f64,
        cursor_screen_v: f64,
        facing_cos: f64,
        allow_catchup: bool,
        cursor_feedforward: f64,
    ) -> f64 {
        let speed_mult = self.follow_speed_mult * (1.0 + 0.32 * self.laser_stalk.speed_boost);
        let responsiveness = self.follow_responsiveness.clamp(0.0, 1.0);
        if self.catchup_active && allow_catchup {
            let catchup_scale = 0.75 + 0.35 * responsiveness;
            let accel = 11000.0 * speed_mult;
            let decel = 9000.0 * speed_mult;
            let max_cap = 2800.0 * speed_mult * catchup_scale;
            let cruise = (1450.0 + smoothstep_f64(350.0, 1400.0, screen_error) * 1350.0)
                * speed_mult
                * catchup_scale;
            let brake_floor = 28.0 * speed_mult;
            let v_brake = (2.0 * decel * screen_error).sqrt() + brake_floor;
            let desired = cruise.min(v_brake).min(max_cap);
            let near_limit = 42.0 * self.scale;
            let step_px = if screen_error <= near_limit {
                let tau = (0.028 / speed_mult).clamp(0.010, 0.12);
                let exp_step = screen_error * (1.0 - (-dt / tau).exp());
                let step = exp_step.min(desired * dt);
                self.chase_speed = step / dt;
                step
            } else {
                self.chase_speed = if desired > self.chase_speed {
                    (self.chase_speed + accel * dt).min(desired)
                } else {
                    (self.chase_speed - decel * dt).max(desired)
                };
                (self.chase_speed * dt).min(screen_error)
            };
            let turn_scale = if screen_error > 40.0 {
                mix_f64(0.32, 1.0, smoothstep_f64(-0.3, 0.65, facing_cos))
            } else {
                1.0
            };
            step_px * turn_scale
        } else {
            let tau = (mix_f64(0.11, 0.016, responsiveness) / speed_mult).clamp(0.008, 0.20);
            let max_lag_px = mix_f64(240.0, 18.0, responsiveness.powf(0.85)) * self.scale;
            let normal_cap = (mix_f64(850.0, 5200.0, responsiveness)
                + cursor_screen_v * mix_f64(0.25, 1.35, responsiveness))
                * speed_mult;
            let exp_step = screen_error * (1.0 - (-dt / tau).exp());
            let tether_step = if screen_error > max_lag_px {
                let tether_tau = (tau * 0.65).max(1e-4);
                (screen_error - max_lag_px) * (1.0 - (-dt / tether_tau).exp())
            } else {
                0.0
            };
            let feedforward_step = cursor_screen_v * cursor_feedforward * dt;
            (exp_step + tether_step + feedforward_step)
                .min(normal_cap * dt)
                .min(screen_error)
        }
    }

    fn step_kinematics(
        &mut self,
        dt: f64,
        tx: f64,
        tz: f64,
        mvx: f64,
        mvz: f64,
        cursor_velocity: (f64, f64),
    ) {
        let (cur_vx, cur_vy) = cursor_velocity;
        let reach = self.effective_reach();
        let speed_mult = self.follow_speed_mult * (1.0 + 0.32 * self.laser_stalk.speed_boost);
        let speed_sqrt = speed_mult.sqrt();
        let mut dx = tx - self.pos_x;
        let mut dz = tz - self.pos_z;
        let mut dist = dx.hypot(dz).max(1e-6);
        let m_spd = mvx.hypot(mvz * GROUND_Z_METRIC);
        let safe_ring_active = self.safe_ring_active();
        let cursor_px = self.wx_to_px(tx);
        let cursor_py = self.wz_to_py(tz);
        let (ring_goal_x, ring_goal_z, body_dist_px, r_safe) = if safe_ring_active {
            self.safe_ring_desired_root_world(cursor_px, cursor_py, cur_vx, cur_vy)
        } else {
            (tx, tz, 0.0, 0.0)
        };
        let ring_dx = ring_goal_x - self.pos_x;
        let ring_dz = ring_goal_z - self.pos_z;
        let ring_edist = ring_dx.hypot(ring_dz);
        let ring_screen_err = if ring_edist > 1e-9 {
            let ux = ring_dx / ring_edist;
            let uz = ring_dz / ring_edist;
            ring_edist * (self.scale * ux.hypot(uz * SIN_ELEV))
        } else {
            0.0
        };

        if safe_ring_active {
            self.retreat_mode = false;
            self.back_accum = 0.0;
            self.sidestep_dir = 0.0;
        } else {
            if !self.retreat_mode
                && self.back_accum > 7.0
                && m_spd > 110.0
                && self.shake_hold == 0.0
                && self.turn_goal.is_none()
            {
                self.retreat_mode = true;
            }
            if self.retreat_mode
                && (m_spd < 70.0
                    || self.shake_hold > 0.0
                    || dx * mvx + dz * mvz > 0.3 * reach * mvx.hypot(mvz))
            {
                self.retreat_mode = false;
            }
        }

        let lead =
            mix_f64(0.045, 0.115, smoothstep_f64(150.0, 420.0, m_spd)) * (1.0 - self.shake_hold);
        let mut lx = mvx * lead;
        let mut lz = mvz * lead;
        let l_len = lx.hypot(lz);
        let l_max = 1.6 * reach;
        if l_len > l_max {
            lx *= l_max / l_len;
            lz *= l_max / l_len;
        }
        let aim_x = dx + lx;
        let aim_z = dz + lz;

        if let Some(tg) = self.turn_goal {
            self.target_yaw = wrap_angle_f64(
                self.target_yaw
                    + clamp_f64(
                        wrap_angle_f64(tg.to - self.target_yaw),
                        -tg.w * dt,
                        tg.w * dt,
                    ),
            );
        } else if safe_ring_active {
            let chasing = body_dist_px >= r_safe && mvx * dx + mvz * dz >= 0.0;
            let (face_x, face_z) = if chasing { (aim_x, aim_z) } else { (dx, dz) };
            if face_x.hypot(face_z) > 1e-9 {
                self.target_yaw = face_x.atan2(face_z);
            }
        } else if self.retreat_mode {
            self.target_yaw = mvx.atan2(mvz);
        } else if self.shake_hold < 0.3
            && aim_x.hypot(aim_z) > mix_f64(0.45, 0.2, smoothstep_f64(150.0, 420.0, m_spd)) * reach
        {
            self.target_yaw = aim_x.atan2(aim_z);
        }

        let mut dyaw = wrap_angle_f64(self.target_yaw - self.yaw);
        if dyaw.abs() > 2.6 && self.turn_dir == 0.0 {
            self.turn_dir = if self.yaw.sin() > 0.0 { -1.0 } else { 1.0 };
        }
        if dyaw.abs() > 2.4 && self.turn_dir != 0.0 && dyaw.signum() != self.turn_dir {
            dyaw += TAU * self.turn_dir;
        } else {
            self.turn_dir = if dyaw.abs() > 0.6 { dyaw.signum() } else { 0.0 };
        }

        let ux = dx / dist;
        let uz = dz / dist;
        let px_per_world = (self.scale * ux.hypot(uz * SIN_ELEV)).max(1e-6);
        let screen_dist = dist * px_per_world;
        let screen_excess = (screen_dist - reach * px_per_world).max(0.0);
        let facing_cos = dyaw.cos();
        let turn_error = if safe_ring_active {
            ring_screen_err
        } else {
            screen_excess
        };
        let turn_boost = if self.turn_goal.is_none() && turn_error > 40.0 && facing_cos < 0.35 {
            1.45
        } else {
            1.0
        };
        let turn_k = 21.0 * speed_sqrt * turn_boost;
        let turn_max = 17.0 * speed_sqrt;
        let yaw_acc = turn_k * turn_k * dyaw - 2.0 * turn_k * self.yaw_vel;
        self.yaw_vel = clamp_f64(self.yaw_vel + yaw_acc * dt, -turn_max, turn_max);
        self.yaw = wrap_angle_f64(self.yaw + self.yaw_vel * dt);

        let old_x = self.pos_x;
        let old_z = self.pos_z;

        if self.turn_goal.is_some() {
            let rx = tx - reach * self.yaw.sin() - self.pos_x;
            let rz = tz - reach * self.yaw.cos() - self.pos_z;
            let len = rx.hypot(rz).max(1.0);
            let frac_step = (700.0 * speed_mult * dt / len).min(1.0);
            self.pos_x += rx * frac_step;
            self.pos_z += rz * frac_step;
            self.chase_speed = 0.0;
        } else if safe_ring_active {
            if ring_screen_err > 0.25 && ring_edist > 1e-9 {
                let cursor_screen_v = cur_vx.hypot(cur_vy);
                let step_px = if body_dist_px < r_safe {
                    let tau_repel = (0.032 / speed_mult).clamp(0.012, 0.10);
                    let exp_step = ring_screen_err * (1.0 - (-dt / tau_repel).exp());
                    let lateral_assist = cursor_screen_v * 0.35 * dt;
                    (exp_step + lateral_assist)
                        .min(ring_screen_err)
                        .min(1500.0 * speed_mult * dt)
                } else {
                    let cursor_feedforward =
                        mix_f64(0.25, 1.35, self.follow_responsiveness.clamp(0.0, 1.0));
                    self.follow_step_px(
                        dt,
                        ring_screen_err,
                        cursor_screen_v,
                        facing_cos,
                        body_dist_px > r_safe,
                        cursor_feedforward,
                    )
                };
                self.chase_speed = step_px / dt;
                let err_px_per_world = (self.scale
                    * (ring_dx / ring_edist).hypot((ring_dz / ring_edist) * SIN_ELEV))
                .max(1e-6);
                let step_world = (step_px / err_px_per_world).min(ring_edist);
                self.pos_x += ring_dx / ring_edist * step_world;
                self.pos_z += ring_dz / ring_edist * step_world;
            } else {
                self.chase_speed = 0.0;
            }
        } else if screen_excess > 0.0 {
            let cursor_screen_v = (mvx * self.scale).hypot(mvz * self.scale * SIN_ELEV);
            let step_px =
                self.follow_step_px(dt, screen_excess, cursor_screen_v, facing_cos, true, 0.0);
            self.chase_speed = step_px / dt;
            let step_world = (step_px / px_per_world).min((dist - reach).max(0.0));
            self.pos_x += ux * step_world;
            self.pos_z += uz * step_world;
        } else {
            self.chase_speed = 0.0;
        }

        if self.turn_goal.is_none() && !safe_ring_active {
            dx = tx - self.pos_x;
            dz = tz - self.pos_z;
            dist = dx.hypot(dz).max(1e-6);
            let sy = self.yaw.sin();
            let cy = self.yaw.cos();
            let align = if dist < 0.45 * reach {
                1.0
            } else {
                smoothstep_f64(-0.1, 0.7, (dx * sy + dz * cy) / dist)
            };
            let bx = dx - reach * sy;
            let bz = dz - reach * cy;
            let blen = bx.hypot(bz);
            let back_spd = 200.0
                * speed_mult
                * (blen / bx.hypot(bz * GROUND_Z_METRIC).max(1.0))
                * align
                * (1.0 - 0.92 * smoothstep_f64(260.0, 700.0, m_spd))
                * (if dist < reach + 0.5 { 1.0 } else { 0.4 })
                * (if self.retreat_mode { 0.15 } else { 1.0 });
            let sidestep_w = smoothstep_f64(4.0, 13.0, self.back_accum)
                * (1.0 - smoothstep_f64(95.0, 125.0, m_spd));
            let fwd_m = mvx * sy + mvz * cy;
            let step_len = (1.0 - 0.85 * sidestep_w * smoothstep_f64(4.0, 25.0, -fwd_m))
                * (blen * exp_alpha(dt, 0.06)).min(back_spd * dt);
            if blen > 1e-6 {
                self.pos_x += bx / blen * step_len;
                self.pos_z += bz / blen * step_len;
            }
            if fwd_m < -4.0 {
                self.back_accum =
                    (self.back_accum - fwd_m * dt * sy.hypot(cy * GROUND_Z_METRIC)).min(60.0);
                let lat_m = mvx * cy - mvz * sy;
                if if lat_m.abs() > 0.3 * m_spd {
                    self.back_accum < 10.0
                } else {
                    self.sidestep_dir == 0.0
                } {
                    self.sidestep_dir = if lat_m.abs() > 0.3 * m_spd {
                        if lat_m > 0.0 {
                            -1.0
                        } else {
                            1.0
                        }
                    } else if sy > 0.0 {
                        1.0
                    } else {
                        -1.0
                    };
                }
                let side_step = (5.5 * sidestep_w * -fwd_m).min(430.0) * dt;
                self.pos_x += cy * side_step * self.sidestep_dir;
                self.pos_z -= sy * side_step * self.sidestep_dir;
            } else {
                self.back_accum = (self.back_accum - 40.0 * dt - fwd_m.max(0.0) * dt).max(0.0);
                if self.back_accum == 0.0 {
                    self.sidestep_dir = 0.0;
                }
            }
        }

        self.vel_x = (self.pos_x - old_x) / dt;
        self.vel_z = (self.pos_z - old_z) / dt;
    }

    fn match_gait_phase(&self, clip: ClipId) -> f64 {
        if self.archetype == RigArchetype::Floater {
            return 0.0;
        }
        let cy = self.yaw.cos();
        let sy = self.yaw.sin();
        let mut best_q = 0.0;
        let mut best_err = f64::INFINITY;
        for u in 0..24 {
            let q = u as f64 / 24.0;
            let p = eval_clip_for_rig_shape(
                self.archetype,
                self.walk_stance,
                self.torso_shape,
                clip,
                q,
                self.yaw,
            );
            let mut err = 0.0;
            for (idx, id) in LegId::ALL.iter().enumerate() {
                let Some(foot) = self.feet[idx] else {
                    return 0.0;
                };
                let fx = foot.x - self.pos_x;
                let fz = foot.z - self.pos_z;
                let local_z = fx * sy + fz * cy;
                let leg = p.leg(*id);
                err += (local_z - leg.z).powi(2) + 2.0 * (foot.y - leg.y).powi(2);
            }
            if err < best_err {
                best_err = err;
                best_q = q;
            }
        }
        best_q
    }

    fn apply_paw_overlay(&mut self, pose: &mut CatPose, dt: f64) {
        let facts = self.clip_facts();
        let Some(paw) = &mut self.paw else {
            return;
        };
        let clip = paw.side.clip();
        let mult = if !self.paw_queue.is_empty() { 1.7 } else { 1.0 };
        let rate = if paw.t < facts.hit { mult } else { mult * 1.25 };
        paw.t += dt / clip.spec().duration * rate;

        if paw.t >= facts.hit && !paw.hit {
            paw.hit = true;
            paw.now = true;
            paw.hx = self.tgt_x;
            paw.hz = self.tgt_z;
        }
        if !self.paw_queue.is_empty() && paw.hit && !paw.now && paw.t > facts.hit + 0.08 {
            let next_side = self.paw_queue.pop_front().expect("non-empty");
            self.paw = Some(PawState {
                side: next_side,
                t: 0.1,
                hit: false,
                now: false,
                chained: true,
                hx: self.tgt_x,
                hz: self.tgt_z,
                mv: paw.mv,
                cx: 0.0,
                cz: 0.0,
            });
            self.begin_blend(0.07);
            return;
        }
        if paw.t >= 1.0 {
            self.paw = None;
            self.still_sec = 0.0;
            return;
        }

        let u = eval_clip_for_rig_shape(
            self.archetype,
            self.walk_stance,
            self.torso_shape,
            clip,
            paw.t,
            self.yaw,
        );
        let d = eval_clip_for_rig_shape(
            self.archetype,
            self.walk_stance,
            self.torso_shape,
            clip,
            0.0,
            self.yaw,
        );
        let target_mv = if self.gait == ClipId::Idle { 0.0 } else { 1.0 };
        let mv = match paw.mv {
            Some(prev) => prev + (target_mv - prev) * exp_alpha(dt, 0.05),
            None => target_mv,
        };
        paw.mv = Some(mv);

        let w_paw = (if paw.chained {
            1.0
        } else {
            smoothstep_f64(0.0, 0.1, paw.t)
        }) * (1.0 - smoothstep_f64(0.76, 1.0, paw.t));

        let active_legs = paw.side.legs();
        // Keep the low scurry silhouette intact when swatting on the run: a full upright paw
        // lean would drop the bean torso into the floor instead of reading as a cute lunging swat.
        let scurrying = self.archetype == RigArchetype::Critter
            && self.walk_stance == WalkStance::Scurry
            && self.gait != ClipId::Idle;
        let w_root = if scurrying { 0.25 } else { 1.0 - 0.6 * mv };
        let w_pelvis = if scurrying { 0.25 } else { 1.0 - 0.55 * mv };
        let w_chest = if scurrying { 0.35 } else { 1.0 - 0.3 * mv };
        let w_other = if scurrying { 0.45 } else { 1.0 - 0.15 * mv };
        let w_leg = 1.0 - mv;

        // Root (additive)
        pose.root.x += (u.root.x - d.root.x) * w_root;
        pose.root.y += (u.root.y - d.root.y) * w_root;
        pose.root.z += (u.root.z - d.root.z) * w_root;
        pose.root.yaw += (u.root.yaw - d.root.yaw) * w_root;
        pose.root.pitch += (u.root.pitch - d.root.pitch) * w_root;
        pose.root.roll += (u.root.roll - d.root.roll) * w_root;
        pose.root.pivot_y += (u.root.pivot_y - d.root.pivot_y) * w_root;
        pose.root.squash += (u.root.squash - d.root.squash) * w_root;

        // Pelvis
        pose.pelvis.x += (u.pelvis.x - d.pelvis.x) * w_pelvis;
        pose.pelvis.y += (u.pelvis.y - d.pelvis.y) * w_pelvis;
        pose.pelvis.z += (u.pelvis.z - d.pelvis.z) * w_pelvis;
        pose.pelvis.roll += (u.pelvis.roll - d.pelvis.roll) * w_pelvis;

        // Chest
        pose.chest.x += (u.chest.x - d.chest.x) * w_chest;
        pose.chest.y += (u.chest.y - d.chest.y) * w_chest;
        pose.chest.z += (u.chest.z - d.chest.z) * w_chest;
        pose.chest.roll += (u.chest.roll - d.chest.roll) * w_chest;

        // Head, ears, tail, eyes, mouth
        pose.head.x += (u.head.x - d.head.x) * w_other;
        pose.head.y += (u.head.y - d.head.y) * w_other;
        pose.head.z += (u.head.z - d.head.z) * w_other;
        pose.head.yaw += (u.head.yaw - d.head.yaw) * w_other;
        pose.head.pitch += (u.head.pitch - d.head.pitch) * w_other;
        pose.head.roll += (u.head.roll - d.head.roll) * w_other;

        pose.ear_l.pitch += (u.ear_l.pitch - d.ear_l.pitch) * w_other;
        pose.ear_l.splay += (u.ear_l.splay - d.ear_l.splay) * w_other;
        pose.ear_r.pitch += (u.ear_r.pitch - d.ear_r.pitch) * w_other;
        pose.ear_r.splay += (u.ear_r.splay - d.ear_r.splay) * w_other;

        pose.tail.lift += (u.tail.lift - d.tail.lift) * w_other;
        pose.tail.side += (u.tail.side - d.tail.side) * w_other;
        pose.tail.curl_up += (u.tail.curl_up - d.tail.curl_up) * w_other;
        pose.tail.curl_side += (u.tail.curl_side - d.tail.curl_side) * w_other;
        pose.tail.wave += (u.tail.wave - d.tail.wave) * w_other;
        pose.tail.phase += (u.tail.phase - d.tail.phase) * w_other;
        pose.tail.ground += (u.tail.ground - d.tail.ground) * w_other;

        pose.eyes.open += (u.eyes.open - d.eyes.open) * w_other;
        pose.eyes.look_x += (u.eyes.look_x - d.eyes.look_x) * w_other;
        pose.eyes.look_y += (u.eyes.look_y - d.eyes.look_y) * w_other;
        pose.eyes.happy += (u.eyes.happy - d.eyes.happy) * w_other;
        pose.eyes.dizzy += (u.eyes.dizzy - d.eyes.dizzy) * w_other;
        pose.mouth.open += (u.mouth.open - d.mouth.open) * w_other;

        // Legs: active paw legs blend directly; support legs add scaled by (1 - mv)
        for id in LegId::ALL {
            let ul = *u.leg(id);
            let dl = *d.leg(id);
            let dst = pose.leg_mut(id);
            if active_legs.contains(&id) {
                dst.x = mix_f64(dst.x, ul.x, w_paw);
                dst.y = mix_f64(dst.y, ul.y, w_paw);
                dst.z = mix_f64(dst.z, ul.z, w_paw);
                dst.curl = mix_f64(dst.curl, ul.curl, w_paw);
            } else {
                dst.x += (ul.x - dl.x) * w_leg;
                dst.y += (ul.y - dl.y) * w_leg;
                dst.z += (ul.z - dl.z) * w_leg;
                dst.curl += (ul.curl - dl.curl) * w_leg;
            }
        }

        // FX (weight 1.0, skip fx.phase)
        pose.fx.zzz += u.fx.zzz - d.fx.zzz;
        pose.fx.hearts += u.fx.hearts - d.fx.hearts;
        pose.fx.stars += u.fx.stars - d.fx.stars;
        pose.fx.impact_l += u.fx.impact_l - d.fx.impact_l;
        pose.fx.impact_r += u.fx.impact_r - d.fx.impact_r;
        pose.fx.purr += u.fx.purr - d.fx.purr;
        pose.fx.meow += u.fx.meow - d.fx.meow;
        pose.fx.loud += u.fx.loud - d.fx.loud;
        pose.fx.boil += u.fx.boil - d.fx.boil;
    }

    fn apply_inertia_and_look(
        &mut self,
        pose: &mut CatPose,
        dt: f64,
        mvx: f64,
        mvz: f64,
        wx: f64,
        wz: f64,
    ) {
        let clip = self.clip_state.clip;
        let is_active_idle = clip == ClipId::Idle && !self.reduced_motion;
        let is_dodging = self.safe_ring_active() && self.occlusion_input.cursor_in_body;
        let target_w = if is_active_idle || is_dodging {
            1.0
        } else if matches!(clip, ClipId::Sit | ClipId::Loading) {
            0.25
        } else {
            0.0
        };
        self.look.w += (target_w - self.look.w) * exp_alpha(dt, 0.09);

        let velocity = self.vel_x.hypot(self.vel_z);
        let spring_scale = if velocity > 900.0 {
            900.0 / velocity
        } else {
            1.0
        };
        let spring_vx = self.vel_x * spring_scale;
        let spring_vz = self.vel_z * spring_scale;
        let sub = dt * 0.25;
        let k = &mut self.body_spring;
        let ts = &mut self.tail_spring;
        for _ in 0..4 {
            let a = exp_alpha(sub, 0.03);
            k.vx += (spring_vx - k.vx) * a;
            k.vz += (spring_vz - k.vz) * a;
            k.ax += ((k.vx - k.tx) * 300.0 - k.ax * 17.0) * sub;
            k.az += ((k.vz - k.tz) * 300.0 - k.az * 17.0) * sub;
            k.tx += k.ax * sub;
            k.tz += k.az * sub;

            ts.v +=
                ((clamp_f64(self.yaw_vel, -9.0, 9.0) * 0.075 - ts.x) * 210.0 - ts.v * 13.0) * sub;
            ts.x += ts.v * sub;
        }
        if self.reduced_motion {
            return;
        }

        let cy = self.yaw.cos();
        let sy = self.yaw.sin();
        let ox = k.tx - k.vx;
        let oz = k.tz - k.vz;
        let w = self.look.w;
        let fwd_lag = soft_sat((ox * sy + oz * cy) * 0.02, 6.0) * w;
        let lat_lag = soft_sat((ox * cy - oz * sy) * 0.016, 4.0) * w;

        pose.pelvis.z += fwd_lag * 0.4;
        pose.chest.z += fwd_lag * 0.8;
        pose.head.z += fwd_lag * 1.35;
        pose.head.y -= fwd_lag.abs() * 0.3;
        pose.chest.y -= fwd_lag.abs() * 0.15;
        pose.head.pitch += fwd_lag * 0.022;
        pose.pelvis.x += lat_lag * 0.3;
        pose.chest.x += lat_lag * 0.6;
        pose.head.x += lat_lag * 1.1;
        pose.head.roll -= lat_lag * 0.02;
        pose.ear_l.pitch += (-fwd_lag).max(0.0) * 0.02;
        pose.ear_r.pitch += (-fwd_lag).max(0.0) * 0.02;

        let tail_whip = soft_sat(ts.x, 0.75) * w;
        pose.tail.side -= tail_whip * 0.6;
        pose.tail.curl_side -= tail_whip * 1.5;
        pose.tail.curl_up += soft_sat(fwd_lag * 0.05, 0.3);

        let reach = self.effective_reach();
        let lx = wx + mvx * 0.12 - self.pos_x;
        let lz = wz + mvz * 0.12 - self.pos_z;
        let ldist = lx.hypot(lz);
        let (mut want_yaw, mut want_ex, mut want_ey) = (0.0, 0.0, 0.0);
        if (is_active_idle || is_dodging) && ldist > 0.5 * reach {
            let rel = wrap_angle_f64(lx.atan2(lz) - self.yaw);
            let rear_scale = if is_dodging { 1.0 } else { 0.3 };
            want_yaw = clamp_f64(rel, -0.85, 0.85) * if rel.abs() > 2.6 { rear_scale } else { 1.0 };
            want_ex = clamp_f64(rel * 1.4, -1.0, 1.0);
            want_ey = -clamp_f64((reach - ldist) / reach, 0.0, 0.6)
                + if self.paw.is_some() { -0.35 } else { 0.0 };
        }
        let la = exp_alpha(dt, 0.055);
        self.look.yaw += (want_yaw * 0.8 - self.look.yaw) * la;
        self.look.ex += (want_ex - self.look.ex) * la;
        self.look.ey += (want_ey - self.look.ey) * la;
        pose.head.yaw += self.look.yaw * w;
        pose.head.roll -= self.look.yaw * 0.12 * w;
        pose.eyes.look_x = clamp_f64(pose.eyes.look_x + self.look.ex * w, -1.0, 1.0);
        pose.eyes.look_y = clamp_f64(pose.eyes.look_y + self.look.ey * w, -1.0, 1.0);
    }

    fn apply_foot_locking(
        &mut self,
        pose: &mut CatPose,
        dt: f64,
        clip: ClipId,
        active_legs: &[LegId],
        air_lift: f64,
    ) {
        if self.archetype == RigArchetype::Floater {
            self.feet = [None; 4];
            return;
        }
        let facts = self.clip_facts();
        let metrics = self.metrics();
        let total_yaw = self.yaw + pose.root.yaw;
        let cy = total_yaw.cos();
        let sy = total_yaw.sin();
        let root_x = self.pos_x + pose.root.x;
        let root_z = self.pos_z + pose.root.z;
        let lockable = matches!(clip, ClipId::Idle | ClipId::Sit | ClipId::Loading);
        let skip_lock = air_lift > 1.2 || !lockable;

        let active_steps = self
            .feet
            .iter()
            .filter(|f| f.is_some_and(|fl| fl.step.is_some()))
            .count();
        let is_settled = self.speed_smooth < 14.0 && self.yaw_vel.abs() < 0.6;
        let motion_mag = self.vel_x.hypot(self.vel_z * GROUND_Z_METRIC) + self.yaw_vel.abs() * 20.0;
        let step_dur = clamp_f64(0.17 - motion_mag * 2e-4, 0.09, 0.17);

        let mut candidates: Vec<(f64, usize)> = Vec::with_capacity(4);

        for (idx, id) in LegId::ALL.iter().enumerate() {
            let leg = *pose.leg(*id);
            let wx = root_x + leg.x * cy + leg.z * sy;
            let wz = root_z - leg.x * sy + leg.z * cy;
            let foot = self.feet[idx].get_or_insert(FootLock {
                x: wx,
                z: wz,
                y: leg.y,
                bx: wx,
                bz: wz,
                by: leg.y,
                rx: 0.0,
                rz: 0.0,
                h: 0.0,
                curl: leg.curl,
                step: None,
                down: true,
            });
            foot.bx = wx;
            foot.bz = wz;
            foot.by = leg.y;
            foot.curl = leg.curl;

            if skip_lock
                || !metrics.idle_foot_lock_mask[idx]
                || leg.y > 0.9
                || active_legs.contains(id)
            {
                foot.step = None;
                foot.down = false;
                let tau = if active_legs.contains(id) {
                    0.03
                } else if skip_lock {
                    0.05
                } else {
                    0.04
                };
                let decay = (-dt / tau).exp();
                foot.rx *= decay;
                foot.rz *= decay;
                foot.h *= decay;
            } else if let Some(step) = &mut foot.step {
                step.u = (step.u + dt / step.dur).min(1.0);
                let s = smoothstep_f64(0.0, 1.0, step.u);
                let blend = if step.tx.is_none() {
                    1.0
                } else {
                    1.0 - smoothstep_f64(0.35, 0.7, step.u)
                };
                let gx = wx + clamp_f64(self.vel_x * step.dur * 0.6, -14.0, 14.0);
                let gz = wz + clamp_f64(self.vel_z * step.dur * 0.6, -14.0, 14.0);
                let tx = match step.tx {
                    Some(prev) if blend < 1.0 => mix_f64(prev, gx, blend),
                    _ => gx,
                };
                let tz = match step.tz {
                    Some(prev) if blend < 1.0 => mix_f64(prev, gz, blend),
                    _ => gz,
                };
                step.tx = Some(tx);
                step.tz = Some(tz);
                foot.rx = mix_f64(step.x, tx, s) - wx;
                foot.rz = mix_f64(step.z, tz, s) - wz;
                let arc = (PI * step.u).sin();
                foot.h = step.h * arc;
                foot.curl = foot.curl.max(0.5 * arc);
                if step.u >= 1.0 {
                    foot.step = None;
                    foot.down = true;
                    foot.h = 0.0;
                }
            } else {
                if foot.down {
                    foot.rx = foot.x - wx;
                    foot.rz = foot.z - wz;
                } else {
                    foot.down = true;
                }
                foot.h *= (-dt / 0.03).exp();
                if self.overspeed > 0.0 && self.gait != ClipId::Idle {
                    let decay = (-dt / 0.05 * self.overspeed).exp();
                    foot.rx *= decay;
                    foot.rz *= decay;
                }
                candidates.push((foot.rx.hypot(foot.rz * GROUND_Z_METRIC), idx));
            }
        }

        candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
        let trigger_dist = if is_settled && self.gait == ClipId::Idle {
            2.2
        } else {
            9.0
        };
        let force_dist = 17.0 * if self.gait == ClipId::Run { 1.4 } else { 1.0 };
        let mut step_count = active_steps;
        for (err, idx) in candidates {
            let opp_idx = LegId::ALL[idx].opposite() as usize;
            let opp_stepping = self.feet[opp_idx].is_some_and(|fl| fl.step.is_some());
            if err > force_dist || (err > trigger_dist && step_count < 2 && !opp_stepping) {
                if let Some(foot) = &mut self.feet[idx] {
                    foot.step = Some(FootStep {
                        u: 0.0,
                        dur: if err > force_dist {
                            step_dur * 0.75
                        } else {
                            step_dur
                        },
                        x: foot.x,
                        z: foot.z,
                        tx: None,
                        tz: None,
                        h: clamp_f64(3.0 + err * 0.35, 3.0, 9.0),
                    });
                    step_count += 1;
                }
            }
        }

        // Write locked & target-reaching feet back into pose-local space
        let base_cy = self.yaw.cos();
        let base_sy = self.yaw.sin();
        let eff_reach = self.effective_reach();
        for (idx, id) in LegId::ALL.iter().enumerate() {
            let Some(foot) = &mut self.feet[idx] else {
                continue;
            };
            let leg_orig = *pose.leg(*id);
            let mut nx = foot.bx + foot.rx;
            let mut nz = foot.bz + foot.rz;

            if self.grab.is_some() && self.paw.is_none() && active_legs.contains(id) {
                if let Some(g) = &mut self.grab {
                    let mut ex = self.tgt_x - (self.pos_x + eff_reach * base_sy);
                    let mut ez = self.tgt_z - (self.pos_z + eff_reach * base_cy);
                    let elen = ex.hypot(ez);
                    if elen > 26.0 {
                        ex *= 26.0 / elen;
                        ez *= 26.0 / elen;
                    }
                    g.x = self.pos_x + eff_reach * base_sy + ex;
                    g.z = self.pos_z + eff_reach * base_cy + ez;
                    nx += ex * g.g;
                    nz += ez * g.g;
                    pose.chest.x += (ex * base_cy - ez * base_sy) * 0.15 * g.g;
                    pose.chest.z += (ex * base_sy + ez * base_cy) * 0.15 * g.g;
                }
            } else if active_legs.contains(id) {
                if let Some(paw) = &mut self.paw {
                    let hit_pose = eval_clip_for_rig_shape(
                        self.archetype,
                        self.walk_stance,
                        self.torso_shape,
                        paw.side.clip(),
                        facts.hit,
                        self.yaw,
                    );
                    let hit_leg = hit_pose.leg(*id);
                    let px = if active_legs.len() > 1 {
                        0.0
                    } else {
                        hit_leg.x
                    };
                    let pz = hit_leg.z + 1.8;
                    let chest_w = 0.25 / active_legs.len() as f64;
                    let reach_w = smoothstep_f64(0.12, facts.hit, paw.t)
                        * (1.0 - smoothstep_f64(0.56, 0.86, paw.t));
                    let tx = if paw.hit { paw.hx } else { self.tgt_x };
                    let tz = if paw.hit { paw.hz } else { self.tgt_z };
                    let mut rx = tx - (self.pos_x + px * base_cy + pz * base_sy);
                    let mut rz = tz - (self.pos_z - px * base_sy + pz * base_cy);
                    let rlen = rx.hypot(rz);
                    if rlen > 26.0 {
                        rx *= 26.0 / rlen;
                        rz *= 26.0 / rlen;
                    }
                    paw.cx = rx * reach_w;
                    paw.cz = rz * reach_w;
                    nx += paw.cx;
                    nz += paw.cz;
                    pose.chest.x += (paw.cx * base_cy - paw.cz * base_sy) * chest_w;
                    pose.chest.z += (paw.cx * base_sy + paw.cz * base_cy) * chest_w;
                }
            }

            foot.x = nx;
            foot.z = nz;
            foot.y = leg_orig.y + foot.h;

            let dx = nx - root_x;
            let dz = nz - root_z;
            let leg_out = pose.leg_mut(*id);
            leg_out.x = dx * cy - dz * sy;
            leg_out.z = dx * sy + dz * cy;
            leg_out.y = foot.y;
            leg_out.curl = foot.curl;
        }
    }

    /// Advances the entire procedural 3D cat controller by `dt_sec` seconds.
    pub fn update(&mut self, dt_sec: f64, now_ms: Option<f64>) -> ControllerTickOutput {
        let facts = self.clip_facts();
        let dt = clamp_f64(if dt_sec.is_finite() { dt_sec } else { 0.0 }, 0.0, 0.05).max(1e-4);
        self.now_ms = match now_ms {
            Some(t) if t.is_finite() => t,
            _ => self.now_ms + dt * 1000.0,
        };

        // Advance expanding click ripples (0.36s lifetime)
        self.ripples.retain_mut(|(_, t)| {
            *t += dt / 0.36;
            *t < 1.0
        });

        let (cur_vx, cur_vy) = self.cursor_velocity();
        let cur_speed = cur_vx.hypot(cur_vy);
        let was_shaking = self.shake_hold > 0.0;
        let moved_since_still = (self.cur_x - self.still_x).hypot(self.cur_y - self.still_y);
        self.still_sec += dt;

        let wake_thresh = self.wake_slop.max(
            if matches!(self.clip_state.clip, ClipId::Sleep | ClipId::LieDown) {
                5.0
            } else if Self::is_resting_clip(self.clip_state.clip) {
                3.5
            } else {
                2.5
            },
        );
        let moved = moved_since_still > wake_thresh;

        if self.shake_read.count > 0 && self.now_ms - self.last_shake_ms > 350.0 {
            self.shake_read = ShakeRead::default();
        }
        if self.now_ms - self.last_shake_ms > 350.0
            && self.now_ms > self.spin_cooldown_ms
            && !Self::is_spin_or_purr(self.clip_state.clip)
        {
            self.shake_armed = true;
            self.shake_triggered_this_chain = false;
        }
        if let Some(g) = self.grab {
            self.still_sec = 0.0;
            if self.now_ms > g.until_ms {
                self.drop_grab();
            }
        }

        // Consume pending shake action
        if let Some(sh) = self.pending_shake.take() {
            if !(sh == ClipId::Purr360 && self.clip_state.clip == ClipId::SpinFall) {
                self.paw = None;
                self.paw_queue.clear();
                self.pending_clicks.clear();
                self.turn_goal = None;
                self.demo_orbit = None;
                self.switch_clip(sh, 0.1, 0.0);
                self.clip_state.hx = if self.shake_hold > 0.0 {
                    self.anchor_x
                } else {
                    self.tgt_x
                };
                self.clip_state.hz = if self.shake_hold > 0.0 {
                    self.anchor_z
                } else {
                    self.tgt_z
                };
                self.clip_state.len = self.px_to_wx(self.shake_read.len.max(40.0));
                if sh == ClipId::Purr360 {
                    self.shake_armed = true;
                    self.clip_state.far = 0.0;
                }
                self.shake_triggered_this_chain = true;
            }
        }

        // Scroll roll velocity smoothing
        let target_rate = if self.now_ms < self.roll.demo_ms {
            1800.0
        } else {
            self.roll.d.abs() / dt
        };
        self.roll.rate += (target_rate - self.roll.rate) * exp_alpha(dt, 0.14);
        self.roll.d = 0.0;
        let scrolling = self.now_ms < self.roll.until_ms;

        if scrolling
            && self.clip_state.clip != ClipId::Roll
            && self.clip_state.clip != ClipId::SpinFall
            && self.paw.is_none()
            && self.pending_clicks.is_empty()
            && self.grab.is_none()
        {
            self.demo_orbit = None;
            self.turn_goal = None;
            self.queued_rest = None;
            self.switch_clip(ClipId::Roll, 0.15, 0.0);
            self.clip_state.roll_v = 0.0;
            self.clip_state.roll_sum = 0.0;
            let side_yaw = 65.0 * DEG * if self.yaw.sin() > 0.0 { 1.0 } else { -1.0 };
            if self.speed_smooth < 20.0 {
                let eff_reach = self.effective_reach();
                self.turn_goal = Some(TurnGoal {
                    to: side_yaw,
                    w: 260.0 / eff_reach,
                });
            }
        }

        // LaserDot stalk transitions: release mid-crouch pounces immediately.
        let laser_released = self.laser_stalk_prev_active && !self.laser_stalk.active;
        self.laser_stalk_prev_active = self.laser_stalk.active;
        if laser_released
            && self.laser_stalk.g > 0.35
            && self.paw.is_none()
            && self.clip_state.clip != ClipId::SpinFall
        {
            self.enqueue_paw(PawSide::Both);
            self.startle_hop = self.startle_hop.max(0.82);
            self.laser_stalk.wiggle_t = 0.0;
            self.laser_stalk.cooldown = 0.0;
        }
        if self.laser_stalk.active
            && matches!(
                self.clip_state.clip,
                ClipId::Sit | ClipId::LieDown | ClipId::Sleep | ClipId::Loading
            )
        {
            self.switch_clip(ClipId::Idle, 0.14, 0.0);
            self.gait = ClipId::Idle;
            self.idle_phase = 0.0;
        }

        if self.safe_ring_active() && Self::is_resting_clip(self.clip_state.clip) {
            let metrics = self.metrics();
            let body_x = self.wx_to_px(self.pos_x);
            let body_y = self.wz_to_py(self.pos_z) - metrics.body_y_offset * self.scale;
            if (body_x - self.cur_x).hypot(body_y - self.cur_y) < metrics.body_radius * self.scale {
                self.wake_from_rest(false);
                if self.clip_state.clip == ClipId::Wake {
                    self.clip_state.full = false;
                }
                self.gait = ClipId::Idle;
                self.idle_phase = 0.0;
                self.turn_goal = None;
                self.queued_rest = None;
            }
        }

        // Advance active state-machine clip
        let cur_clip = self.clip_state.clip;
        let dur = if self.reduced_motion && Self::is_spin_or_purr(cur_clip) {
            1.5
        } else {
            cur_clip.spec().duration
        };

        match cur_clip {
            ClipId::SpinFall => {
                self.clip_state.t += dt / dur;
                self.still_sec = 0.0;
                self.still_x = self.cur_x;
                self.still_y = self.cur_y;
                if self.clip_state.t >= 1.0 {
                    self.switch_clip(ClipId::Idle, 0.12, 0.0);
                    self.gait = ClipId::Idle;
                    self.idle_phase = 0.0;
                    self.spin_cooldown_ms = self.now_ms + 1200.0;
                    self.shake_armed = false;
                }
            }
            ClipId::Purr360 => {
                self.clip_state.t += dt / dur;
                self.still_sec = 0.0;
                self.still_x = self.cur_x;
                self.still_y = self.cur_y;
                let far_dist = (self.px_to_wx(self.cur_x) - self.clip_state.hx)
                    .hypot(self.py_to_wz(self.cur_y) - self.clip_state.hz);
                if far_dist > 80.0_f64.max(self.clip_state.len * 1.2) {
                    self.clip_state.far += dt;
                } else {
                    self.clip_state.far = 0.0;
                }
                let broken = self.clip_state.far > 0.14;
                if self.clip_state.t >= 1.0 || broken {
                    self.switch_clip(ClipId::Idle, if broken { 0.14 } else { 0.1 }, 0.0);
                    self.gait = ClipId::Idle;
                    self.idle_phase = 0.0;
                    self.purr_cooldown_ms = self.now_ms + 1200.0;
                }
            }
            ClipId::Wake => {
                let fast = !self.clip_state.full;
                let wake_dur = if fast { 0.26 / facts.rise_at } else { dur };
                self.clip_state.t += dt / wake_dur;
                if self.clip_state.full
                    && (moved_since_still > 26.0_f64.max(self.wake_slop)
                        || (cur_speed > 260.0 && moved_since_still > self.wake_slop + 8.0))
                {
                    self.wake_from_rest(true);
                }
                let done = if fast {
                    self.clip_state.t >= facts.rise_at
                } else {
                    self.clip_state.t >= 1.0
                };
                if done {
                    self.switch_clip(ClipId::Idle, if fast { 0.18 } else { 0.05 }, 0.0);
                    self.gait = ClipId::Idle;
                    self.idle_phase = 0.0;
                    self.still_sec = 0.0;
                    self.still_x = self.cur_x;
                    self.still_y = self.cur_y;
                    self.wake_slop = 0.0;
                }
            }
            ClipId::Sit | ClipId::LieDown | ClipId::Sleep => {
                self.clip_state.t += dt / dur;
                if moved || (self.loading_flag && self.paw.is_none()) {
                    self.wake_from_rest(
                        moved_since_still > 26.0 || cur_speed > 260.0 || self.loading_flag,
                    );
                } else if cur_clip == ClipId::LieDown && self.clip_state.t >= 1.0 {
                    self.switch_clip(ClipId::Sleep, 0.05, 0.0);
                } else if cur_clip == ClipId::Sit && self.still_sec > self.timing.sleep_after_sec {
                    self.switch_clip(ClipId::LieDown, 0.12, facts.sit_at);
                }
            }
            ClipId::Loading => {
                self.clip_state.t += dt / dur;
            }
            ClipId::Roll => {
                self.still_sec = 0.0;
                let want_v = if scrolling {
                    self.roll.dir
                        * mix_f64(1.15, 3.0, smoothstep_f64(250.0, 4500.0, self.roll.rate))
                } else {
                    let sign = if self.clip_state.roll_v >= 0.0 {
                        1.0
                    } else {
                        -1.0
                    };
                    sign * self.clip_state.roll_v.abs().max(3.3)
                };
                self.clip_state.roll_v += (want_v - self.clip_state.roll_v) * exp_alpha(dt, 0.07);
                let prev_u = self.clip_state.t - 0.9;
                self.clip_state.t += self.clip_state.roll_v * dt;
                self.clip_state.roll_sum += self.clip_state.roll_v.abs() * dt;
                let next_u = self.clip_state.t - 0.9;
                let crossed_up = prev_u.floor() != next_u.floor() || self.reduced_motion;
                if !scrolling
                    && crossed_up
                    && (self.clip_state.roll_sum > 0.6 || self.reduced_motion)
                {
                    if !self.reduced_motion {
                        self.clip_state.t = 0.9;
                    }
                    self.switch_clip(ClipId::Idle, 0.26, 0.0);
                    self.gait = ClipId::Idle;
                    self.idle_phase = 0.0;
                    self.still_x = self.cur_x;
                    self.still_y = self.cur_y;
                    self.wake_slop = 0.0;
                }
            }
            _ => {}
        }

        if moved && self.clip_state.clip != ClipId::Wake {
            self.still_sec = 0.0;
            self.still_x = self.cur_x;
            self.still_y = self.cur_y;
            self.wake_slop = 0.0;
            if self.turn_goal.is_some() && moved_since_still > 0.0 {
                self.turn_goal = None;
            }
        }
        if self.paw.is_some() || !self.pending_clicks.is_empty() || self.demo_orbit.is_some() {
            self.still_sec = self.still_sec.min(0.05);
        }
        if self.laser_stalk.active {
            self.still_sec = 0.0;
        }

        let want_loading = self.loading_flag || self.now_ms < self.loading_demo_until_ms;
        let hold_anchor = self.grab.is_none()
            && self.shake_read.count >= 2
            && !Self::is_spin_or_purr(self.clip_state.clip)
            && self.demo_orbit.is_none();

        if let Some(g) = &mut self.grab {
            let target_off = if g.on { g.dy } else { 0.0 };
            g.off += (target_off - g.off) * exp_alpha(dt, 0.06);
        }
        let wx = self.px_to_wx(self.cur_x);
        let wz = self.py_to_wz(self.cur_y + self.grab.map_or(0.0, |g| g.off));
        let mut mvx = cur_vx / self.scale;
        let mut mvz = cur_vy / (self.scale * SIN_ELEV);
        let mut goal_x = wx;
        let mut goal_z = wz;

        if hold_anchor {
            let ax = self.px_to_wx(self.shake_read.x);
            let az = self.py_to_wz(self.shake_read.y);
            if self.shake_hold < 0.02 {
                self.anchor_x = ax;
                self.anchor_z = az;
            }
            let a = exp_alpha(dt, 0.1);
            self.anchor_x += (ax - self.anchor_x) * a;
            self.anchor_z += (az - self.anchor_z) * a;
            if (wx - self.anchor_x).hypot(wz - self.anchor_z)
                > self.px_to_wx(self.shake_read.len) * 1.25 + 40.0
            {
                self.shake_read = ShakeRead::default();
            }
        }
        self.shake_hold +=
            ((if hold_anchor { 1.0 } else { 0.0 }) - self.shake_hold) * exp_alpha(dt, 0.05);
        if self.shake_hold < 0.003 {
            self.shake_hold = 0.0;
        }
        if was_shaking && self.shake_hold == 0.0 {
            self.reset_chase_target = true;
        }
        if self.shake_hold > 0.0 {
            goal_x = mix_f64(goal_x, self.anchor_x, self.shake_hold);
            goal_z = mix_f64(goal_z, self.anchor_z, self.shake_hold);
            mvx *= 1.0 - self.shake_hold;
            mvz *= 1.0 - self.shake_hold;
        }
        if self.clip_state.clip == ClipId::Purr360 {
            goal_x = self.clip_state.hx;
            goal_z = self.clip_state.hz;
            mvx = 0.0;
            mvz = 0.0;
        }
        if let Some(o) = &mut self.demo_orbit {
            o.t += dt;
            let u = (o.t / o.dur).min(1.0);
            let ang = (u - (TAU * u).sin() / TAU * 0.35) * TAU;
            let cx = o.x + o.s * o.r * o.yaw.cos();
            let cz = o.z - o.s * o.r * o.yaw.sin();
            let start = o.yaw - o.s * PI * 0.5;
            let cur_a = start + o.s * ang;
            let nx = cx + o.r * cur_a.sin();
            let nz = cz + o.r * cur_a.cos();
            mvx = (nx - self.tgt_x) / dt;
            mvz = (nz - self.tgt_z) / dt;
            goal_x = nx;
            goal_z = nz;
            if u >= 1.0 {
                self.demo_orbit = None;
            }
        }

        let ring_expand_target = if self.occlusion_input.interactive_cursor {
            1.36
        } else {
            1.0
        };
        let ring_expand_tau = if ring_expand_target > self.safe_ring_expand {
            0.085
        } else {
            0.18
        };
        self.safe_ring_expand +=
            (ring_expand_target - self.safe_ring_expand) * exp_alpha(dt, ring_expand_tau);
        let safe_ring_active = self.safe_ring_active();
        let safe_ring_error = if safe_ring_active {
            let (gx, gz, _, _) = self.safe_ring_desired_root_world(
                self.wx_to_px(goal_x),
                self.wz_to_py(goal_z),
                cur_vx,
                cur_vy,
            );
            self.screen_error_to(gx, gz)
        } else {
            0.0
        };

        let holds_target = Self::holds_chase_target(self.clip_state.clip, self.clip_state.full)
            || self.shake_hold > 0.0;
        let approach_error = if safe_ring_active {
            safe_ring_error
        } else {
            self.screen_excess_to(goal_x, goal_z)
        };
        if self.reset_chase_target && !holds_target {
            self.tgt_x = goal_x;
            self.tgt_z = goal_z;
            if approach_error > 65.0 * self.scale {
                self.catchup_active = true;
            }
            self.reset_chase_target = false;
        }
        if holds_target || approach_error < 24.0 * self.scale {
            self.catchup_active = false;
        }

        if self.queued_rest.is_some() && (moved || self.clip_state.clip != ClipId::Idle) {
            self.queued_rest = None;
        }
        let eff_reach = self.effective_reach();
        if let Some(qr) = self.queued_rest {
            if self.turn_goal.is_none() {
                let rest_yaw = self.pick_rest_yaw();
                if wrap_angle_f64(rest_yaw - self.yaw).abs() > 0.05 {
                    self.turn_goal = Some(TurnGoal {
                        to: rest_yaw,
                        w: 150.0 / eff_reach.max(1.0),
                    });
                } else {
                    self.enter_rest(qr);
                }
            }
        }

        let idle_calm = self.clip_state.clip == ClipId::Idle
            && self.grab.is_none()
            && self.paw.is_none()
            && self.pending_clicks.is_empty()
            && self.shake_hold == 0.0
            && self.gait == ClipId::Idle
            && self.queued_rest.is_none();

        if idle_calm
            && !safe_ring_active
            && self.turn_goal.is_none()
            && !Self::is_spin_or_purr(self.clip_state.clip)
            && self.still_sec > if want_loading { 0.2 } else { 0.5 }
        {
            let rest_yaw = self.pick_rest_yaw();
            if wrap_angle_f64(rest_yaw - self.yaw).abs() > 0.25 {
                self.turn_goal = Some(TurnGoal {
                    to: rest_yaw,
                    w: 95.0 / eff_reach,
                });
            }
        }
        if idle_calm
            && !safe_ring_active
            && self.turn_goal.is_none()
            && self.meow.as_ref().is_some_and(|m| m.t < 0.5)
            && self.yaw.cos() < 0.45
        {
            let rest_yaw = self.pick_rest_yaw();
            self.turn_goal = Some(TurnGoal {
                to: rest_yaw,
                w: 330.0 / eff_reach,
            });
        }
        if let Some(tg) = self.turn_goal {
            if wrap_angle_f64(tg.to - self.yaw).abs() < 0.03 || self.paw.is_some() {
                self.turn_goal = None;
            }
        }

        if self.clip_state.clip == ClipId::SpinFall
            && self.clip_state.t > 0.05
            && self.clip_state.t < 0.4
        {
            let step = (dt / (0.4 - self.clip_state.t) / ClipId::SpinFall.spec().duration).min(1.0);
            self.yaw = wrap_angle_f64(self.yaw + wrap_angle_f64(DEFAULT_HEADING - self.yaw) * step);
            self.target_yaw = self.yaw;
        }

        // <= 6ms sub-stepped steering integration
        if self.clip_state.clip != ClipId::SpinFall
            && !Self::is_resting_clip(self.clip_state.clip)
            && !(self.clip_state.clip == ClipId::Wake && self.clip_state.full)
        {
            let sub_n = ((dt / 0.006).ceil() as usize).max(1);
            let sub_dt = dt / sub_n as f64;
            let start_tx = self.tgt_x;
            let start_tz = self.tgt_z;
            let mut sum_vx = 0.0;
            let mut sum_vz = 0.0;
            for step in 1..=sub_n {
                let u = step as f64 / sub_n as f64;
                self.step_kinematics(
                    sub_dt,
                    mix_f64(start_tx, goal_x, u),
                    mix_f64(start_tz, goal_z, u),
                    mvx,
                    mvz,
                    (cur_vx, cur_vy),
                );
                sum_vx += self.vel_x / sub_n as f64;
                sum_vz += self.vel_z / sub_n as f64;
            }
            self.vel_x = sum_vx;
            self.vel_z = sum_vz;
        } else {
            self.vel_x = 0.0;
            self.vel_z = 0.0;
            self.chase_speed = 0.0;
            self.yaw_vel *= (-dt / 0.05).exp();
        }
        self.tgt_x = goal_x;
        self.tgt_z = goal_z;

        // Gait selection with hysteresis & stride-coupled phase
        let cy = self.yaw.cos();
        let sy = self.yaw.sin();
        let proj_metric = sy.hypot(cy * 0.72);
        let fwd_v = self.vel_x * sy + self.vel_z * cy;
        let lat_v = self.vel_x * cy - self.vel_z * sy;
        let total_v = self.vel_x.hypot(self.vel_z);
        self.speed_smooth += (fwd_v.hypot(0.45 * lat_v) - self.speed_smooth) * exp_alpha(dt, 0.045);

        if !self.pending_clicks.is_empty() {
            let screen_excess = self.screen_excess_to(wx, wz);
            let eta = screen_excess / self.chase_speed.max(1.0);
            if screen_excess < 44.0 || eta < 0.075 {
                for side in std::mem::take(&mut self.pending_clicks) {
                    self.enqueue_paw(side);
                }
            }
        }

        let eff_speed = self.speed_smooth * proj_metric;
        let speed_norm = clamp_f64(eff_speed / 185.0, 0.0, 1.0);
        if self.clip_state.clip == ClipId::Idle {
            let prev_gait = self.gait;
            if self.grab.is_some() && self.gait == ClipId::Run {
                self.gait = ClipId::Walk;
            }
            if eff_speed < 9.0 {
                self.slow_timer += dt;
            } else {
                self.slow_timer = 0.0;
            }
            if self.reduced_motion {
                if eff_speed > 20.0 {
                    self.gait = ClipId::Walk;
                } else if self.slow_timer > 0.05 {
                    self.gait = ClipId::Idle;
                }
            } else if self.gait == ClipId::Run {
                if eff_speed < 130.0 {
                    self.gait = if eff_speed < 20.0 {
                        ClipId::Idle
                    } else {
                        ClipId::Walk
                    };
                }
            } else if eff_speed > 185.0 && self.grab.is_none() {
                self.run_timer += dt;
                if self.run_timer > 0.07 * (1.0 - smoothstep_f64(190.0, 290.0, eff_speed)) {
                    self.gait = ClipId::Run;
                }
            } else if self.gait == ClipId::Walk {
                if self.slow_timer > 0.05 {
                    self.gait = ClipId::Idle;
                }
            } else if eff_speed > 20.0 && self.turn_goal.is_none() {
                self.gait = ClipId::Walk;
            }
            if eff_speed <= 185.0 {
                self.run_timer = 0.0;
            }
            if self.gait != prev_gait {
                if self.gait == ClipId::Idle {
                    self.idle_phase = 0.0;
                    self.begin_blend(0.17);
                } else {
                    self.gait_phase = self.match_gait_phase(self.gait);
                    self.begin_blend(if prev_gait == ClipId::Idle {
                        0.13
                    } else {
                        0.11
                    });
                }
            }
            if self.gait == ClipId::Idle {
                self.idle_phase += dt / ClipId::Idle.spec().duration;
            }
        }

        let mut stride_scale = 1.0;
        self.overspeed = 0.0;
        let mut target_air_hop = 0.0;
        let mut gait_cycles_per_sec = 0.0;
        if self.clip_state.clip == ClipId::Idle && self.gait != ClipId::Idle {
            let gf = if self.gait == ClipId::Run {
                &facts.run
            } else {
                &facts.walk
            };
            let max_rate = if self.gait == ClipId::Run { 4.6 } else { 3.5 };
            let ease = if self.gait == ClipId::Run { 2.9 } else { 2.4 };
            let stretch_max = mix_f64(1.32, 1.8, cy.powi(4));
            stride_scale = clamp_f64(self.speed_smooth / (gf.stride * ease), 1.0, stretch_max);
            let mut rate = if fwd_v.abs() > 0.4 * total_v {
                fwd_v
            } else {
                0.0
            } / (gf.stride * stride_scale);
            let cap = max_rate * 1.02;
            if self.gait == ClipId::Run || self.reduced_motion {
                self.overspeed = smoothstep_f64(1.0, 1.25, rate.abs() / cap);
            }
            if self.gait == ClipId::Run && self.overspeed > 0.0 {
                let ratio = clamp_f64(rate.abs() / cap, 1.0, 4.0);
                let air = gf.air_at(self.gait_phase);
                let sign = if rate >= 0.0 { 1.0 } else { -1.0 };
                rate = sign
                    * if air >= 0.0 {
                        mix_f64(cap, 2.7, smoothstep_f64(1.0, 2.0, ratio))
                    } else {
                        cap * mix_f64(1.0, 1.45, smoothstep_f64(1.0, 2.0, ratio))
                    };
                if air >= 0.0 {
                    target_air_hop = (PI * air).sin() * 9.0 * smoothstep_f64(1.0, 2.4, ratio);
                }
            } else {
                rate = clamp_f64(rate, -cap, cap);
            }
            if self.gait == ClipId::Run && rate.abs() < 1.6 {
                rate = if rate < -0.3 { rate } else { 1.6 };
            }
            gait_cycles_per_sec = rate.abs();
            self.gait_phase = frac(self.gait_phase + rate * dt);
        }
        self.air_hop += (target_air_hop - self.air_hop) * exp_alpha(dt, 0.03);

        // Idle -> Sit / Loading transition
        if self.clip_state.clip == ClipId::Idle
            && self.paw.is_none()
            && self.pending_clicks.is_empty()
            && self.demo_orbit.is_none()
            && self.turn_goal.is_none()
            && self.shake_hold == 0.0
            && self.gait == ClipId::Idle
            && self.queued_rest.is_none()
            && (idle_calm || self.reduced_motion)
        {
            if want_loading {
                if self.still_sec > 0.22 {
                    self.switch_clip(ClipId::Loading, 0.3, 0.0);
                }
            } else if self.still_sec > self.timing.sit_after_sec {
                self.switch_clip(ClipId::Sit, 0.34, 0.0);
            }
        }
        if self.clip_state.clip == ClipId::Loading {
            if moved {
                self.switch_clip(ClipId::Idle, 0.16, 0.0);
                self.gait = ClipId::Idle;
                self.idle_phase = 0.0;
            } else if !want_loading {
                let phase = frac(self.clip_state.t);
                self.switch_clip(ClipId::Sit, 0.2, phase);
                self.still_sec = self.still_sec.max(self.timing.sit_after_sec);
            }
        }

        // Evaluate base clip pose
        let clip_now = self.clip_state.clip;
        if self.laser_stalk.active {
            self.laser_stalk.cooldown = (self.laser_stalk.cooldown - dt).max(0.0);
        }
        let can_crouch = self.laser_stalk.active
            && self.laser_stalk.cooldown <= 0.0
            && clip_now == ClipId::Idle
            && self.paw.is_none()
            && self.grab.is_none()
            && cur_speed < 140.0
            && (wx - self.pos_x).hypot(wz - self.pos_z) < eff_reach + 95.0
            && self.speed_smooth < 70.0;
        if self.laser_stalk.active {
            let target = if can_crouch { 1.0 } else { 0.0 };
            self.laser_stalk.g += (target - self.laser_stalk.g) * exp_alpha(dt, 0.075);
            if self.laser_stalk.g < 0.004 {
                self.laser_stalk.g = 0.0;
            }
            if can_crouch && self.laser_stalk.g > 0.25 {
                self.laser_stalk.wiggle_t += dt;
                if self.laser_stalk.wiggle_t >= 0.85 {
                    self.enqueue_paw(PawSide::Both);
                    self.startle_hop = self.startle_hop.max(0.85);
                    self.laser_stalk.wiggle_t = 0.0;
                    self.laser_stalk.cooldown = 0.75;
                }
            } else if !can_crouch {
                self.laser_stalk.wiggle_t = 0.0;
            }
            let boost_target = if can_crouch { 0.0 } else { 1.0 };
            self.laser_stalk.speed_boost +=
                (boost_target - self.laser_stalk.speed_boost) * exp_alpha(dt, 0.08);
            if self.laser_stalk.speed_boost < 0.004 {
                self.laser_stalk.speed_boost = 0.0;
            }
        } else {
            self.laser_stalk.g += (0.0 - self.laser_stalk.g) * exp_alpha(dt, 0.075);
            if self.laser_stalk.g < 0.004 {
                self.laser_stalk.g = 0.0;
            }
            self.laser_stalk.speed_boost +=
                (0.0 - self.laser_stalk.speed_boost) * exp_alpha(dt, 0.08);
            if self.laser_stalk.speed_boost < 0.004 {
                self.laser_stalk.speed_boost = 0.0;
            }
            self.laser_stalk.wiggle_t = 0.0;
        }

        let archetype = self.archetype;
        let walk_stance = self.walk_stance;
        let torso_shape = self.torso_shape;
        let yaw = self.yaw;
        let eval = |clip, phase| {
            eval_clip_for_rig_shape(archetype, walk_stance, torso_shape, clip, phase, yaw)
        };
        let mut pose = if clip_now == ClipId::Idle {
            if self.gait == ClipId::Idle {
                eval(
                    ClipId::Idle,
                    if self.reduced_motion {
                        0.0
                    } else {
                        frac(self.idle_phase)
                    },
                )
            } else if self.reduced_motion && self.overspeed > 0.0 {
                eval(ClipId::Idle, 0.0)
            } else {
                let mut p = eval(self.gait, self.gait_phase);
                if stride_scale > 1.0 {
                    let gf = if self.gait == ClipId::Run {
                        &facts.run
                    } else {
                        &facts.walk
                    };
                    for (li, id) in LegId::ALL.iter().enumerate() {
                        let leg = p.leg_mut(*id);
                        leg.z = gf.mid[li] + (leg.z - gf.mid[li]) * stride_scale;
                    }
                }
                p
            }
        } else if self.reduced_motion && clip_now == ClipId::Roll {
            eval(ClipId::Roll, 0.86)
        } else if self.reduced_motion && Self::is_spin_or_purr(clip_now) {
            let mut p = eval(
                clip_now,
                if clip_now == ClipId::SpinFall {
                    0.74
                } else {
                    0.5
                },
            );
            if clip_now == ClipId::Purr360 {
                p.root.yaw = 0.0;
            }
            p
        } else {
            let q = if clip_now.spec().looping {
                frac(self.clip_state.t)
            } else {
                self.clip_state.t.min(1.0)
            };
            eval(clip_now, q)
        };

        // Overlay 1: Paw click / 3-click combo / walk-swat
        if self.paw.is_some() {
            self.apply_paw_overlay(&mut pose, dt);
        }

        // Overlay 2: Grab / Drag Stretch
        let grab_near = self.screen_excess_to(wx, wz) < 42.0 * self.scale;
        if let Some(g) = &mut self.grab {
            let near = grab_near;
            g.t += dt;
            let want_g = if g.on && near && clip_now == ClipId::Idle {
                1.0
            } else {
                0.0
            };
            g.g += (want_g - g.g) * exp_alpha(dt, 0.075);
            if clip_now == ClipId::SpinFall || (!g.on && g.g < 0.01) {
                self.grab = None;
            } else {
                let stretch_phase = if self.reduced_motion {
                    0.0
                } else {
                    frac(g.t / ClipId::Stretch.spec().duration)
                };
                let sp = match self.archetype {
                    RigArchetype::Critter => crate::clips_critter::critter_stretch_at_for_torso(
                        self.walk_stance,
                        self.torso_shape,
                        stretch_phase,
                        g.height,
                    ),
                    RigArchetype::Floater => crate::clips_floater::floater_stretch_at(
                        self.walk_stance,
                        stretch_phase,
                        g.height,
                    ),
                    RigArchetype::Quadruped => stretch_at(stretch_phase, g.height),
                };
                let gg = g.g;
                if self.archetype == RigArchetype::Floater {
                    pose.root.x = mix_f64(pose.root.x, sp.root.x, gg * 0.85);
                    pose.root.y = mix_f64(pose.root.y, sp.root.y, gg * 0.9);
                    pose.root.z = mix_f64(pose.root.z, sp.root.z, gg * 0.85);
                    pose.root.pitch = mix_f64(pose.root.pitch, sp.root.pitch, gg * 0.85);
                    pose.root.roll = mix_f64(pose.root.roll, sp.root.roll, gg * 0.85);
                    pose.root.squash = mix_f64(pose.root.squash, sp.root.squash, gg * 0.9);
                }
                pose.pelvis.x = mix_f64(pose.pelvis.x, sp.pelvis.x, gg * 0.85);
                pose.pelvis.y = mix_f64(pose.pelvis.y, sp.pelvis.y, gg * 0.85);
                pose.pelvis.z = mix_f64(pose.pelvis.z, sp.pelvis.z, gg * 0.85);
                pose.pelvis.roll = mix_f64(pose.pelvis.roll, sp.pelvis.roll, gg * 0.85);

                pose.chest.x = mix_f64(pose.chest.x, sp.chest.x, gg * 0.9);
                pose.chest.y = mix_f64(pose.chest.y, sp.chest.y, gg * 0.9);
                pose.chest.z = mix_f64(pose.chest.z, sp.chest.z, gg * 0.9);
                pose.chest.roll = mix_f64(pose.chest.roll, sp.chest.roll, gg * 0.9);

                pose.head.x = mix_f64(pose.head.x, sp.head.x, gg * 0.9);
                pose.head.y = mix_f64(pose.head.y, sp.head.y, gg * 0.9);
                pose.head.z = mix_f64(pose.head.z, sp.head.z, gg * 0.9);
                pose.head.yaw = mix_f64(pose.head.yaw, sp.head.yaw, gg * 0.9);
                pose.head.pitch = mix_f64(pose.head.pitch, sp.head.pitch, gg * 0.9);
                pose.head.roll = mix_f64(pose.head.roll, sp.head.roll, gg * 0.9);

                pose.ear_l.pitch = mix_f64(pose.ear_l.pitch, sp.ear_l.pitch, gg);
                pose.ear_l.splay = mix_f64(pose.ear_l.splay, sp.ear_l.splay, gg);
                pose.ear_r.pitch = mix_f64(pose.ear_r.pitch, sp.ear_r.pitch, gg);
                pose.ear_r.splay = mix_f64(pose.ear_r.splay, sp.ear_r.splay, gg);

                pose.tail.lift = mix_f64(pose.tail.lift, sp.tail.lift, gg * 0.9);
                pose.tail.side = mix_f64(pose.tail.side, sp.tail.side, gg * 0.9);
                pose.tail.curl_up = mix_f64(pose.tail.curl_up, sp.tail.curl_up, gg * 0.9);
                pose.tail.curl_side = mix_f64(pose.tail.curl_side, sp.tail.curl_side, gg * 0.9);

                if self.archetype != RigArchetype::Floater {
                    pose.leg_bl.z += -5.0 * gg;
                    pose.leg_br.z += -5.0 * gg;
                    for id in [LegId::FL, LegId::FR] {
                        let sleg = *sp.leg(id);
                        let dleg = pose.leg_mut(id);
                        dleg.x = mix_f64(dleg.x, sleg.x, gg);
                        dleg.y = mix_f64(dleg.y, sleg.y, gg);
                        dleg.z = mix_f64(dleg.z, sleg.z, gg);
                        dleg.curl = mix_f64(dleg.curl, sleg.curl, gg);
                    }
                }
            }
        }

        // Overlay 2b: LaserDot hunter crouch & butt-wiggle
        if self.laser_stalk.g > 0.01 && self.grab.is_none() {
            let sg = self.laser_stalk.g;
            let wiggle_amp = smoothstep_f64(0.12, 0.32, self.laser_stalk.wiggle_t);
            let wiggle = if self.reduced_motion {
                0.0
            } else {
                (self.laser_stalk.wiggle_t * 16.0).sin() * wiggle_amp
            };
            let tail_flick = if self.reduced_motion {
                0.0
            } else {
                (self.laser_stalk.wiggle_t * 11.0).sin()
            };
            let tail_flick_tip = if self.reduced_motion {
                0.0
            } else {
                (self.laser_stalk.wiggle_t * 11.0 - 0.5).sin()
            };

            if self.archetype == RigArchetype::Floater {
                let bounce = self.walk_stance == WalkStance::Bounce;
                let crouch_y = if bounce { 0.0 } else { 4.5 };
                pose.root.y = mix_f64(pose.root.y, crouch_y, sg);
                pose.root.squash = mix_f64(pose.root.squash, if bounce { 0.86 } else { 0.90 }, sg);
                pose.pelvis.x = mix_f64(pose.pelvis.x, 2.2 * wiggle, sg);
                pose.pelvis.y -= 1.2 * sg;
                pose.chest.x = mix_f64(pose.chest.x, 1.2 * wiggle, sg);
                pose.chest.y -= 1.8 * sg;
                pose.chest.z += 1.5 * sg;
                pose.head.x = mix_f64(pose.head.x, 2.0 * wiggle, sg);
                pose.head.y -= 2.2 * sg;
                pose.head.z += 2.5 * sg;
                pose.head.pitch += 5.0 * DEG * sg;
            } else {
                pose.pelvis.x = mix_f64(pose.pelvis.x, 2.8 * wiggle, sg);
                pose.pelvis.y = mix_f64(pose.pelvis.y, 25.5, sg);
                pose.pelvis.z = mix_f64(pose.pelvis.z, -18.5, sg);
                pose.pelvis.roll = mix_f64(pose.pelvis.roll, 7.0 * DEG * wiggle, sg);

                pose.chest.x = mix_f64(pose.chest.x, 0.5 * wiggle, sg);
                pose.chest.y = mix_f64(pose.chest.y, 17.5, sg);
                pose.chest.z = mix_f64(pose.chest.z, 13.5, sg);

                pose.head.y = mix_f64(pose.head.y, 33.5, sg);
                pose.head.z = mix_f64(pose.head.z, 24.5, sg);
                pose.head.pitch = mix_f64(pose.head.pitch, 6.0 * DEG, sg);

                pose.ear_l.pitch = mix_f64(pose.ear_l.pitch, -6.0 * DEG, sg);
                pose.ear_l.splay = mix_f64(pose.ear_l.splay, 4.0 * DEG, sg);
                pose.ear_r.pitch = mix_f64(pose.ear_r.pitch, -6.0 * DEG, sg);
                pose.ear_r.splay = mix_f64(pose.ear_r.splay, 4.0 * DEG, sg);

                pose.tail.lift = mix_f64(pose.tail.lift, -10.0 * DEG, sg);
                pose.tail.curl_up = mix_f64(pose.tail.curl_up, 18.0 * DEG, sg);
                pose.tail.side = mix_f64(pose.tail.side, 20.0 * DEG * tail_flick, sg);
                pose.tail.curl_side = mix_f64(pose.tail.curl_side, 46.0 * DEG * tail_flick_tip, sg);

                pose.leg_fl.x = mix_f64(pose.leg_fl.x, 10.5, sg);
                pose.leg_fl.z = mix_f64(pose.leg_fl.z, 21.0, sg);
                pose.leg_fr.x = mix_f64(pose.leg_fr.x, -10.5, sg);
                pose.leg_fr.z = mix_f64(pose.leg_fr.z, 21.0, sg);
                pose.leg_bl.z = mix_f64(pose.leg_bl.z, -19.5, sg);
                pose.leg_br.z = mix_f64(pose.leg_br.z, -19.5, sg);
            }
        }

        if self.laser_stalk.speed_boost > 0.05 && clip_now == ClipId::Idle {
            let boost = self.laser_stalk.speed_boost;
            pose.ear_l.pitch -= 8.0 * DEG * boost;
            pose.ear_r.pitch -= 8.0 * DEG * boost;
            pose.head.y -= 2.5 * boost;
        }

        // Overlay 3: Additive Meow
        if let Some(m) = &mut self.meow {
            m.t += dt / ClipId::Meow.spec().duration;
            m.clock += dt;
            m.loud += (m.to - m.loud) * exp_alpha(dt, 0.05);
            self.still_sec = self.still_sec.min(0.1);
            if m.t >= 1.0 || clip_now == ClipId::SpinFall {
                self.meow = None;
            } else {
                apply_scream(
                    &mut pose,
                    meow_envelope(m.t),
                    m.loud,
                    if self.reduced_motion { 0.0 } else { m.clock },
                );
            }
        }

        // C² Quintic Hermite pose blend across all 70 channels
        pose = self.blender.apply(&pose, dt);
        pose.fx.zzz = clamp_f64(pose.fx.zzz, 0.0, 1.0);
        pose.fx.hearts = clamp_f64(pose.fx.hearts, 0.0, 1.0);
        pose.fx.stars = clamp_f64(pose.fx.stars, 0.0, 1.0);
        pose.fx.impact_l = clamp_f64(pose.fx.impact_l, 0.0, 1.0);
        pose.fx.impact_r = clamp_f64(pose.fx.impact_r, 0.0, 1.0);
        pose.fx.purr = clamp_f64(pose.fx.purr, 0.0, 1.0);
        pose.fx.meow = clamp_f64(pose.fx.meow, 0.0, 1.0);
        pose.fx.loud = clamp_f64(pose.fx.loud, 0.0, 1.0);
        pose.eyes.open = clamp_f64(pose.eyes.open, 0.0, 1.0);
        pose.eyes.happy = clamp_f64(pose.eyes.happy, 0.0, 1.0);
        pose.eyes.dizzy = clamp_f64(pose.eyes.dizzy, 0.0, 1.0);
        let root_roll = pose.root.roll;
        for id in LegId::ALL {
            let leg = pose.leg_mut(id);
            leg.curl = clamp_f64(leg.curl, 0.0, 1.0);
            if root_roll == 0.0 {
                leg.y = leg.y.max(0.0);
            }
        }

        // Continuous FX & spinner phases
        if matches!(clip_now, ClipId::Sleep | ClipId::SpinFall | ClipId::Purr360) {
            self.fx_phase = pose.fx.phase;
        } else {
            self.fx_phase = frac(self.fx_phase + dt * 0.35);
            pose.fx.phase = self.fx_phase;
        }
        if clip_now == ClipId::SpinFall {
            self.dizzy_phase = pose.eyes.phase;
        } else {
            pose.eyes.phase = self.dizzy_phase;
        }

        self.spinner_alpha +=
            ((if want_loading { 1.0 } else { 0.0 }) - self.spinner_alpha) * exp_alpha(dt, 0.06);
        if self.spinner_alpha < 0.004 {
            self.spinner_alpha = 0.0;
            self.spinner_phase = 0.0;
        } else {
            self.spinner_phase += dt * facts.spin;
        }
        pose.spinner.alpha = (self.spinner_alpha * 1.02).min(1.0);
        pose.spinner.phase = frac(facts.spin0 + self.spinner_phase);

        // Secondary inertia springs + head/eye look-at
        self.apply_inertia_and_look(&mut pose, dt, mvx, mvz, wx, wz);

        // Startle hop + turn hop + run air hop
        self.startle_hop = (self.startle_hop - dt / 0.3).max(0.0);
        let turn_hop = if self.reduced_motion || clip_now != ClipId::Idle {
            0.0
        } else {
            4.5 * smoothstep_f64(9.0, 15.0, self.yaw_vel.abs())
        };
        let total_hop = if self.reduced_motion {
            0.0
        } else {
            self.air_hop + 11.0 * (PI * self.startle_hop).sin() + turn_hop
        };
        if total_hop > 0.0 {
            pose.root.y += total_hop;
            pose.shadow.scale *= 1.0 - 0.012 * total_hop;
            pose.shadow.alpha *= 1.0 - 0.015 * total_hop;
        }

        // World-space foot-locking & paw target reach
        let active_legs: &[LegId] = if let Some(paw) = self.paw {
            paw.side.legs()
        } else if self.grab.as_ref().is_some_and(|g| g.g > 0.02) {
            PawSide::Both.legs()
        } else {
            &[]
        };
        self.apply_foot_locking(&mut pose, dt, clip_now, active_legs, total_hop);

        pose.root.yaw += self.yaw;
        self.last_pose = pose;

        // Compute canonical reported PetAction
        let reported_clip = if clip_now == ClipId::SpinFall {
            ClipId::SpinFall
        } else if let Some(paw) = self.paw {
            paw.side.clip()
        } else if self.grab.as_ref().is_some_and(|g| g.on) {
            ClipId::Stretch
        } else if self.meow.is_some() {
            ClipId::Meow
        } else if matches!(clip_now, ClipId::Purr360 | ClipId::Roll) {
            clip_now
        } else if want_loading {
            ClipId::Loading
        } else if clip_now == ClipId::Idle {
            if self.turn_goal.is_some() {
                ClipId::Walk
            } else {
                self.gait
            }
        } else {
            clip_now
        };
        let new_state = reported_clip.to_pet_action();
        let state_changed = if new_state != self.reported_state {
            let prev = self.reported_state;
            self.reported_state = new_state;
            Some((prev, new_state))
        } else {
            None
        };

        let paw_hit = if let Some(paw) = &mut self.paw {
            if paw.now {
                paw.now = false;
                let pos = Vec2::new(self.cur_x as f32, self.cur_y as f32);
                self.ripples.push((pos, 0.0));
                Some(PawHitEvent {
                    side: paw.side,
                    screen_pos: pos,
                })
            } else {
                None
            }
        } else {
            None
        };

        let root_sx = self.wx_to_px(self.pos_x);
        let root_sy = self.wz_to_py(self.pos_z);
        let metrics = self.metrics();
        let body_center_screen = Vec2::new(
            root_sx as f32,
            (root_sy - metrics.body_y_offset * self.scale) as f32,
        );
        let body_radius_px = (metrics.body_radius * self.scale) as f32;
        let petting_or_spinning = self.is_petting_or_spinning();
        let output_reach = self.effective_reach();
        let reach_sx = self.wx_to_px(self.pos_x + output_reach * self.yaw.sin());
        let reach_sy = self.wz_to_py(self.pos_z + output_reach * self.yaw.cos());
        let away_px = (reach_sx - self.cur_x).hypot(reach_sy - self.cur_y) as f32;

        let click_ripples = self
            .ripples
            .iter()
            .map(|(pos, progress)| ClickRipple {
                screen_pos: *pos,
                progress: *progress as f32,
            })
            .collect();
        let anim_rate = if clip_now == ClipId::Idle {
            if self.gait == ClipId::Idle {
                if self.reduced_motion {
                    0.0
                } else {
                    1.0 / ClipId::Idle.spec().duration
                }
            } else {
                gait_cycles_per_sec.max(0.25)
            }
        } else if clip_now == ClipId::Roll {
            self.clip_state.roll_v.abs()
        } else {
            1.0 / dur
        };
        self.anim_phase += dt * TAU * anim_rate;

        ControllerTickOutput {
            pose,
            root_screen_pos: Vec2::new(root_sx as f32, root_sy as f32),
            body_center_screen,
            body_radius_px,
            hotspot: Vec2::new(self.cur_x as f32, self.cur_y as f32),
            scale: self.scale,
            state: new_state,
            clip: reported_clip,
            anim_phase: self.anim_phase,
            speed_norm,
            away_px,
            state_changed,
            paw_hit,
            meow_loud: self.pending_meow_loud.take(),
            click_ripples,
            purr_active: new_state == PetAction::Purr,
            roll_active: new_state == PetAction::Roll,
            sleep_active: new_state == PetAction::Sleep,
            grab_started: std::mem::take(&mut self.pending_grab_started),
            grab_dropped: std::mem::take(&mut self.pending_grab_dropped),
            grip_weight: self.grab.map_or(0.0, |g| g.g as f32),
            stalk_weight: self.laser_stalk.g as f32,
            is_low_power: matches!(new_state, PetAction::Sleep | PetAction::Sit)
                && !self.blender.is_active()
                && self.meow.is_none()
                && self.paw.is_none()
                && self.grab.is_none()
                && !self.laser_stalk.active
                && self.laser_stalk.g <= 0.01,
            petting_or_spinning,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archetype_switch_updates_metrics_and_clears_foot_locks_while_preserving_quadruped_defaults()
    {
        let quadruped =
            ArchetypeMetrics::for_archetype(RigArchetype::Quadruped, WalkStance::Scurry);
        assert_eq!(
            quadruped,
            ArchetypeMetrics {
                body_y_offset: 24.0,
                body_radius: 32.0,
                base_clearance: 18.0,
                walk_stride: WALK_STRIDE,
                run_stride: RUN_STRIDE,
                paw_reach_z: PAW_REACH_Z,
                paw_hit_phase: PAW_HIT_PHASE,
                idle_foot_lock_mask: [true, true, true, true],
            }
        );
        let critter = ArchetypeMetrics::for_archetype(RigArchetype::Critter, WalkStance::Scurry);
        assert_eq!(
            critter,
            ArchetypeMetrics {
                body_y_offset: 20.0,
                body_radius: 27.0,
                base_clearance: 15.0,
                walk_stride: 22.0,
                run_stride: 52.0,
                paw_reach_z: 26.0,
                paw_hit_phase: PAW_HIT_PHASE,
                idle_foot_lock_mask: [false, false, true, true],
            }
        );
        let biped = ArchetypeMetrics::for_archetype(RigArchetype::Critter, WalkStance::Biped);
        assert_eq!(
            biped,
            ArchetypeMetrics {
                walk_stride: 20.0,
                run_stride: 44.0,
                ..critter
            }
        );
        assert_eq!(
            clip_facts_for(RigArchetype::Critter, WalkStance::Scurry)
                .walk
                .stride,
            critter.walk_stride
        );
        assert_eq!(
            clip_facts_for(RigArchetype::Critter, WalkStance::Biped)
                .run
                .stride,
            biped.run_stride
        );
        assert_eq!(
            clip_facts_for(RigArchetype::Critter, WalkStance::Biped).reach,
            critter.paw_reach_z + 1.8
        );
        let floater_float =
            ArchetypeMetrics::for_archetype(RigArchetype::Floater, WalkStance::Float);
        assert_eq!(
            floater_float,
            ArchetypeMetrics {
                body_y_offset: 24.0,
                body_radius: 26.0,
                base_clearance: 15.0,
                walk_stride: 34.0,
                run_stride: 74.0,
                paw_reach_z: 26.0,
                paw_hit_phase: PAW_HIT_PHASE,
                idle_foot_lock_mask: [false, false, false, false],
            }
        );
        let floater_bounce =
            ArchetypeMetrics::for_archetype(RigArchetype::Floater, WalkStance::Bounce);
        assert_eq!(
            floater_bounce,
            ArchetypeMetrics {
                body_y_offset: 17.0,
                walk_stride: 26.0,
                run_stride: 58.0,
                ..floater_float
            }
        );
        assert_eq!(
            clip_facts_for(RigArchetype::Floater, WalkStance::Float)
                .walk
                .stride,
            floater_float.walk_stride
        );
        assert_eq!(
            clip_facts_for(RigArchetype::Floater, WalkStance::Bounce)
                .run
                .stride,
            floater_bounce.run_stride
        );
        let mut fact_slots = std::collections::HashSet::new();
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
                fact_slots.insert(clip_facts_for(archetype, stance) as *const ClipFacts as usize);
            }
        }
        assert_eq!(
            fact_slots.len(),
            12,
            "expected 12 distinct archetype/stance slots"
        );

        let mut egg_ctrl = CatController::new(Vec2::new(400.0, 300.0), 1.0);
        egg_ctrl.set_rig_shape(RigArchetype::Critter, WalkStance::Biped, TorsoShape::Egg);
        assert_eq!(egg_ctrl.torso_shape(), TorsoShape::Egg);
        let egg_idle =
            clip_facts_for_shape(RigArchetype::Critter, WalkStance::Biped, TorsoShape::Egg);
        let def_idle = clip_facts_for_shape(
            RigArchetype::Critter,
            WalkStance::Biped,
            TorsoShape::Default,
        );
        assert_ne!(
            egg_idle as *const ClipFacts as usize, def_idle as *const ClipFacts as usize,
            "egg torso should have its own ClipFacts slot"
        );
        for i in 0..30 {
            let _ = egg_ctrl.update(1.0 / 60.0, Some((i + 1) as f64 * 16.0));
        }
        egg_ctrl.grab = Some(GrabState {
            on: true,
            g: 1.0,
            height: 0.0,
            dy: 0.0,
            standoff: 0.0,
            off: 0.0,
            t: 0.0,
            until_ms: 1000.0,
            x: egg_ctrl.pos_x,
            z: egg_ctrl.pos_z,
        });
        let out = egg_ctrl.update(1.0 / 60.0, Some(500.0));
        let egg_pose = out.pose;
        let sp_egg = crate::clips_critter::critter_stretch_at_for_torso(
            WalkStance::Biped,
            TorsoShape::Egg,
            0.0,
            0.0,
        );
        let sp_default = crate::clips_critter::critter_stretch_at(0.0, 0.0);
        assert!(
            (egg_pose.head.y - sp_egg.head.y).abs() < 0.8
                && (egg_pose.head.y - sp_egg.head.y).abs()
                    < (egg_pose.head.y - sp_default.head.y).abs(),
            "grab/stretch overlay must stay on egg torso pose, got head.y={} vs egg={} default={}",
            egg_pose.head.y,
            sp_egg.head.y,
            sp_default.head.y
        );

        let mut ctrl = CatController::new(Vec2::new(400.0, 300.0), 1.0);
        assert_eq!(ctrl.archetype(), RigArchetype::Quadruped);
        assert_eq!(ctrl.walk_stance(), WalkStance::Scurry);
        ctrl.feet[0] = Some(FootLock {
            x: 1.0,
            z: 2.0,
            y: 3.0,
            bx: 1.0,
            bz: 2.0,
            by: 3.0,
            rx: 0.0,
            rz: 0.0,
            h: 0.0,
            curl: 0.0,
            step: None,
            down: true,
        });
        ctrl.set_archetype(RigArchetype::Quadruped, WalkStance::Scurry);
        assert!(ctrl.feet[0].is_some());
        assert!(!ctrl.blender.is_active());

        ctrl.set_archetype(RigArchetype::Critter, WalkStance::Biped);
        assert_eq!(ctrl.archetype(), RigArchetype::Critter);
        assert_eq!(ctrl.walk_stance(), WalkStance::Biped);
        assert!(ctrl.feet.iter().all(Option::is_none));
        assert!(ctrl.blender.is_active());

        let out = ctrl.update(1.0 / 60.0, Some(16.0));
        assert!((out.body_radius_px - 27.0).abs() < 1e-6);
        assert!(((out.root_screen_pos.y - out.body_center_screen.y) - 20.0).abs() < 1e-5);
    }

    #[test]
    fn floater_controller_hops_paws_drags_and_keeps_continuous_secondary_phase() {
        for stance in [WalkStance::Float, WalkStance::Bounce] {
            let mut ctrl = CatController::new(Vec2::new(400.0, 400.0), 1.0);
            ctrl.set_archetype(RigArchetype::Floater, stance);
            let mut t = 0.0;
            let mut cursor_x = 400.0;
            let mut last_phase = 0.0;
            let mut saw_motion_speed = false;
            let mut saw_paw_hit = false;

            for _ in 0..48 {
                t += 16.0;
                cursor_x += 6.0;
                ctrl.pointer_move(cursor_x, 400.0, Some(t));
                let out = ctrl.update(0.016, Some(t));
                assert!(
                    out.anim_phase >= last_phase,
                    "Floater anim_phase must be monotonic ({stance:?})"
                );
                assert!((0.0..=1.0).contains(&out.speed_norm));
                saw_motion_speed |= out.speed_norm > 0.01;
                last_phase = out.anim_phase;
                assert!(ctrl.feet.iter().all(Option::is_none));
                assert!(out.pose.to_array().iter().all(|v| v.is_finite()));
            }
            assert!(
                saw_motion_speed,
                "Floater speed_norm did not rise while walking"
            );
            assert!(last_phase > 0.0, "Floater anim_phase did not advance");

            // Paw lunge + hit event.
            ctrl.trigger(PetAction::PawLeft);
            for _ in 0..50 {
                t += 16.0;
                ctrl.pointer_move(cursor_x, 400.0, Some(t));
                let out = ctrl.update(0.016, Some(t));
                saw_paw_hit |= out.paw_hit.is_some();
                assert!(ctrl.feet.iter().all(Option::is_none));
                assert!(out.pose.to_array().iter().all(|v| v.is_finite()));
            }
            assert!(
                saw_paw_hit,
                "Floater PawLeft did not emit a hit event ({stance:?})"
            );

            // Grab/drag stretch uses Floater body squash and never updates fake paw locks.
            assert!(ctrl.grab_with_standoff(10.0, 3.0, 4.0, Some(t + 900.0)));
            let mut max_grip = 0.0_f32;
            for _ in 0..30 {
                t += 16.0;
                ctrl.pointer_move(cursor_x, 405.0, Some(t));
                let out = ctrl.update(0.016, Some(t));
                max_grip = max_grip.max(out.grip_weight);
                assert!(out.pose.to_array().iter().all(|v| v.is_finite()));
                assert!(ctrl.feet.iter().all(Option::is_none));
            }
            assert!(max_grip > 0.05, "Floater grab did not engage");
            ctrl.drop_grab();

            // Laser stalk blends a gentle crouch and still releases cleanly.
            ctrl.set_laser_stalk(true);
            for _ in 0..24 {
                t += 16.0;
                ctrl.pointer_move(cursor_x + 12.0, 400.0, Some(t));
                let out = ctrl.update(0.016, Some(t));
                assert!(out.pose.to_array().iter().all(|v| v.is_finite()));
                assert!(ctrl.feet.iter().all(Option::is_none));
            }
            ctrl.set_laser_stalk(false);
            let out = ctrl.update(0.016, Some(t + 16.0));
            assert!(out.pose.to_array().iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn critter_controller_walks_idles_paws_sleeps_and_purrs_with_short_reach() {
        let quadruped = CatController::new(Vec2::new(400.0, 400.0), 1.0);
        let mut ctrl = CatController::new(Vec2::new(400.0, 400.0), 1.0);
        ctrl.set_archetype(RigArchetype::Critter, WalkStance::Scurry);
        assert!(
            ctrl.effective_reach() < quadruped.effective_reach(),
            "critter reach {} should be shorter than quadruped reach {}",
            ctrl.effective_reach(),
            quadruped.effective_reach()
        );
        assert!((ctrl.effective_reach() - 27.8).abs() < 1e-9);

        let mut t = 0.0;
        let mut cursor_x = 400.0;
        let assert_finite = |out: &ControllerTickOutput, label: &str| {
            for (ch, value) in out.pose.to_array().iter().enumerate() {
                assert!(
                    value.is_finite(),
                    "non-finite critter controller channel {ch} during {label}: {value}"
                );
            }
        };

        // Walk → Idle.
        let mut saw_walk = false;
        let mut saw_idle_after_walk = false;
        for _ in 0..36 {
            t += 16.0;
            cursor_x += 5.0;
            ctrl.pointer_move(cursor_x, 400.0, Some(t));
            let out = ctrl.update(0.016, Some(t));
            assert_finite(&out, "critter walk");
            saw_walk |= out.state == PetAction::Walk;
        }
        for _ in 0..80 {
            t += 16.0;
            ctrl.pointer_move(cursor_x, 400.0, Some(t));
            let out = ctrl.update(0.016, Some(t));
            assert_finite(&out, "critter walk-to-idle");
            if saw_walk && out.state == PetAction::Idle {
                saw_idle_after_walk = true;
                break;
            }
        }
        assert!(saw_walk, "critter should enter Walk");
        assert!(saw_idle_after_walk, "critter should return to Idle");

        // PawLeft hit.
        ctrl.trigger(PetAction::PawLeft);
        let mut saw_paw_hit = false;
        for _ in 0..50 {
            t += 16.0;
            ctrl.pointer_move(cursor_x, 400.0, Some(t));
            let out = ctrl.update(0.016, Some(t));
            assert_finite(&out, "critter paw");
            saw_paw_hit |= out.paw_hit.is_some();
            if saw_paw_hit && out.pose.fx.impact_l <= 0.0 {
                break;
            }
        }
        assert!(saw_paw_hit, "PawLeft should emit a hit event for Critter");

        // Sleep.
        ctrl.trigger(PetAction::Sleep);
        let mut saw_sleep = false;
        for _ in 0..260 {
            t += 16.0;
            ctrl.pointer_move(cursor_x, 400.0, Some(t));
            let out = ctrl.update(0.016, Some(t));
            assert_finite(&out, "critter sleep");
            if out.state == PetAction::Sleep {
                saw_sleep = true;
                break;
            }
        }
        assert!(saw_sleep, "critter controller should reach Sleep");

        // Purr360.
        ctrl.trigger(PetAction::Purr);
        let mut saw_purr = false;
        let mut max_happy = 0.0_f64;
        for _ in 0..120 {
            t += 16.0;
            ctrl.pointer_move(cursor_x, 400.0, Some(t));
            let out = ctrl.update(0.016, Some(t));
            assert_finite(&out, "critter purr");
            if out.state == PetAction::Purr {
                saw_purr = true;
                max_happy = max_happy.max(out.pose.eyes.happy);
            }
        }
        assert!(saw_purr, "critter controller should enter Purr360");
        assert!(max_happy > 0.8, "critter purr should show happy eyes");
    }

    #[test]
    fn critter_foot_lock_mask_keeps_idle_front_paws_free_while_quadruped_locks_all() {
        for (archetype, stance, front_locked) in [
            (RigArchetype::Quadruped, WalkStance::Scurry, true),
            (RigArchetype::Critter, WalkStance::Biped, false),
        ] {
            let mut ctrl = CatController::new(Vec2::new(400.0, 300.0), 1.0);
            ctrl.set_archetype(archetype, stance);
            ctrl.pos_x = 0.0;
            ctrl.pos_z = 0.0;
            ctrl.yaw = 0.0;
            ctrl.yaw_vel = 0.0;
            ctrl.speed_smooth = 0.0;
            ctrl.gait = ClipId::Idle;

            let initial = eval_clip_for_rig_shape(
                archetype,
                stance,
                TorsoShape::Default,
                ClipId::Idle,
                0.0,
                0.0,
            );
            let mut first = initial;
            ctrl.apply_foot_locking(&mut first, 1.0 / 60.0, ClipId::Idle, &[], 0.0);

            ctrl.pos_x = 10.0;
            let mut moved = initial;
            ctrl.apply_foot_locking(&mut moved, 1.0 / 60.0, ClipId::Idle, &[], 0.0);

            if front_locked {
                assert!(
                    (moved.leg_fl.x - initial.leg_fl.x).abs() > 9.0,
                    "quadruped front paw should stay pinned to its world-space plant"
                );
            } else {
                assert!(
                    (moved.leg_fl.x - initial.leg_fl.x).abs() < 1e-9,
                    "critter front paw should follow the pose instead of locking"
                );
                assert!(
                    (moved.leg_bl.x - initial.leg_bl.x).abs() > 9.0,
                    "critter hind paw should remain world-space locked"
                );
            }
        }
    }

    #[test]
    fn hard_shake_triggers_spin_fall_and_soft_shake_triggers_purr360() {
        let mut ctrl = CatController::new(Vec2::new(400.0, 400.0), 1.0);
        // Simulate fast hard back-and-forth shake (4+ strokes, >1100 px/s, >55px each)
        let mut t = 0.0;
        let xs = [400.0, 510.0, 390.0, 515.0, 385.0, 520.0];
        let mut saw_fall = false;
        for &target_x in &xs {
            for step in 1..=3 {
                t += 16.0;
                let prev = ctrl.cur_x;
                let x = mix_f64(prev, target_x, step as f64 / 3.0);
                ctrl.pointer_move(x, 400.0, Some(t));
                let out = ctrl.update(0.016, Some(t));
                if out.state == PetAction::Fall {
                    saw_fall = true;
                }
            }
        }
        assert!(saw_fall, "expected hard shake to trigger spinFall");

        // Now test gentle soft shake on fresh controller -> purr360
        let mut ctrl2 = CatController::new(Vec2::new(400.0, 400.0), 1.0);
        let mut t2 = 0.0;
        let mut saw_purr = false;
        let soft_xs = [400.0, 445.0, 395.0, 445.0, 395.0, 445.0];
        for &target_x in &soft_xs {
            for step in 1..=10 {
                t2 += 20.0;
                let prev = ctrl2.cur_x;
                let x = mix_f64(prev, target_x, step as f64 / 10.0);
                ctrl2.pointer_move(x, 400.0, Some(t2));
                let out = ctrl2.update(0.020, Some(t2));
                if out.state == PetAction::Purr {
                    saw_purr = true;
                }
            }
        }
        assert!(saw_purr, "expected soft shake to trigger purr360");
    }

    #[test]
    fn idle_progresses_through_sit_lie_down_sleep_and_wakes_on_move() {
        let mut ctrl = CatController::new(Vec2::new(300.0, 300.0), 1.0);
        let mut states = Vec::new();
        for _ in 0..350 {
            let out = ctrl.update(0.016, None);
            if states.last().copied() != Some(out.state) {
                states.push(out.state);
            }
        }
        assert!(states.contains(&PetAction::Sit), "states: {:?}", states);
        assert!(states.contains(&PetAction::LieDown), "states: {:?}", states);
        assert!(states.contains(&PetAction::Sleep), "states: {:?}", states);

        // Move cursor gently -> wakes up with Wake clip
        ctrl.pointer_move(312.0, 300.0, None);
        let out = ctrl.update(0.016, None);
        assert_eq!(out.state, PetAction::Wake);
    }

    #[test]
    fn scroll_triggers_roll_and_returns_upright_to_idle() {
        let mut ctrl = CatController::new(Vec2::new(300.0, 300.0), 1.0);
        ctrl.scroll(0.0, 240.0, None);
        let out = ctrl.update(0.016, None);
        assert_eq!(out.state, PetAction::Roll);

        let mut returned = false;
        for _ in 0..120 {
            let out = ctrl.update(0.016, None);
            if out.state == PetAction::Idle {
                returned = true;
                break;
            }
        }
        assert!(returned, "roll should land upright and return to idle");
    }

    #[test]
    fn additive_meow_layers_mouth_and_fx_on_top_of_current_pose() {
        let mut ctrl = CatController::new(Vec2::new(300.0, 300.0), 1.0);
        ctrl.meow(1.0);
        let mut peak_mouth = 0.0_f64;
        let mut peak_fx = 0.0_f64;
        for _ in 0..25 {
            let out = ctrl.update(0.016, None);
            peak_mouth = peak_mouth.max(out.pose.mouth.open);
            peak_fx = peak_fx.max(out.pose.fx.meow);
        }
        assert!(peak_mouth > 0.8);
        assert!(peak_fx > 0.9);
    }

    #[test]
    fn gait_transitions_preserve_nonzero_root_yaw_without_snap_to_zero() {
        let mut ctrl = CatController::new(Vec2::new(400.0, 400.0), 1.0);
        let mut t = 0.0;
        let mut x = 400.0;

        // First settle heading firmly eastward (~+PI/2).
        for _ in 0..30 {
            t += 16.0;
            x += 5.0;
            ctrl.pointer_move(x, 400.0, Some(t));
            let _ = ctrl.update(0.016, Some(t));
        }

        // Now drive Idle -> Walk -> Run -> Walk -> Idle while tracking yaw continuity every frame.
        let mut prev_yaw = ctrl.last_pose.root.yaw;
        let mut prev_state = ctrl.reported_state;
        let mut state_sequence = vec![prev_state];
        let mut gait_switches = 0usize;
        let mut max_yaw_step = 0.0_f64;
        let mut min_abs_yaw = f64::INFINITY;

        // Stop briefly to reach Idle facing east
        for _ in 0..25 {
            t += 16.0;
            let out = ctrl.update(0.016, Some(t));
            let step = wrap_angle_f64(out.pose.root.yaw - prev_yaw).abs();
            max_yaw_step = max_yaw_step.max(step);
            min_abs_yaw = min_abs_yaw.min(out.pose.root.yaw.abs());
            if out.state != prev_state {
                gait_switches += 1;
                prev_state = out.state;
                state_sequence.push(prev_state);
            }
            prev_yaw = out.pose.root.yaw;
        }

        // Accelerate Idle -> Walk -> Run -> Walk -> Idle eastward
        let speeds = [
            (20, 3.0),  // Idle -> Walk
            (30, 11.0), // Walk -> Run
            (20, 3.0),  // Run -> Walk
            (25, 0.0),  // Walk -> Idle
        ];
        for (frames, dx) in speeds {
            for _ in 0..frames {
                t += 16.0;
                x += dx;
                ctrl.pointer_move(x, 400.0, Some(t));
                let out = ctrl.update(0.016, Some(t));
                let step = wrap_angle_f64(out.pose.root.yaw - prev_yaw).abs();
                max_yaw_step = max_yaw_step.max(step);
                min_abs_yaw = min_abs_yaw.min(out.pose.root.yaw.abs());
                if out.state != prev_state {
                    gait_switches += 1;
                    prev_state = out.state;
                    state_sequence.push(prev_state);
                }
                prev_yaw = out.pose.root.yaw;
            }
        }

        assert!(
            gait_switches >= 3,
            "expected multiple gait transitions, got {gait_switches}"
        );
        assert!(
            state_sequence.windows(5).any(|states| states
                == [
                    PetAction::Idle,
                    PetAction::Walk,
                    PetAction::Run,
                    PetAction::Walk,
                    PetAction::Idle
                ]),
            "expected Idle -> Walk -> Run -> Walk -> Idle, got {state_sequence:?}"
        );
        assert!(
            max_yaw_step < 0.35,
            "root.yaw snapped during gait transition: max_yaw_step={max_yaw_step:.3} rad"
        );
        assert!(
            min_abs_yaw > 0.8,
            "root.yaw snapped toward 0 during eastward gait transitions: min_abs_yaw={min_abs_yaw:.3} rad"
        );
    }

    #[test]
    fn negative_multimonitor_bounds_allow_left_and_upper_display_tracking() {
        let mut ctrl = CatController::new(Vec2::new(200.0, 200.0), 1.0);
        ctrl.set_bounds_rect(-1920.0, -1080.0, 1920.0, 1080.0);

        let mut t = 0.0;
        let mut last = ctrl.update(0.016, Some(t));
        for i in 1..=90 {
            t += 16.0;
            let frac = i as f64 / 90.0;
            let cx = mix_f64(200.0, -640.0, frac);
            let cy = mix_f64(200.0, -300.0, frac);
            ctrl.pointer_move(cx, cy, Some(t));
            last = ctrl.update(0.016, Some(t));
        }

        assert!((last.hotspot.x - (-640.0)).abs() < 1e-2);
        assert!((last.hotspot.y - (-300.0)).abs() < 1e-2);
        assert!(
            last.root_screen_pos.x < -550.0 && last.root_screen_pos.y < -220.0,
            "cat failed to follow into negative multi-monitor coordinates: {:?}",
            last.root_screen_pos
        );
    }

    #[test]
    fn discontinuous_pointer_jumps_clear_history_without_teleporting() {
        let mut ctrl = CatController::new(Vec2::new(400.0, 400.0), 1.0);
        ctrl.pointer_move(400.0, 400.0, Some(0.0));
        let first = ctrl.update(0.016, Some(0.0));

        // A quick flick after an 85ms low-power gap stays in the continuous chase path.
        ctrl.pointer_move(620.0, 400.0, Some(85.0));
        assert_eq!(ctrl.hist.len(), 2);
        let after_flick = ctrl.update(0.016, Some(85.0));
        let flick_step = (after_flick.root_screen_pos - first.root_screen_pos).length();
        assert!(
            flick_step < 90.0,
            "quick flick teleported {flick_step:.1}px"
        );

        // A true discontinuity clears stale history and still accelerates smoothly from rest.
        ctrl.pointer_move(1100.0, 400.0, Some(300.0));
        assert_eq!(ctrl.hist.len(), 1);
        assert_eq!(ctrl.chase_speed, 0.0);
        let after_jump = ctrl.update(0.016, Some(300.0));
        let jump_step = (after_jump.root_screen_pos - after_flick.root_screen_pos).length();
        assert!(jump_step < 60.0, "pointer jump teleported {jump_step:.1}px");
    }

    #[test]
    fn follow_tuning_scales_reach_and_tracking_tightness() {
        let mut close_ctrl = CatController::new(Vec2::new(400.0, 400.0), 1.0);
        close_ctrl.set_follow_tuning(0.5, 2.0);
        let mut far_ctrl = CatController::new(Vec2::new(400.0, 400.0), 1.0);
        far_ctrl.set_follow_tuning(2.0, 0.5);

        let mut t = 0.0;
        let mut x = 400.0;
        let mut last_close = close_ctrl.update(0.016, Some(t));
        let mut last_far = far_ctrl.update(0.016, Some(t));
        for _ in 0..40 {
            t += 16.0;
            x += 6.0;
            close_ctrl.pointer_move(x, 400.0, Some(t));
            far_ctrl.pointer_move(x, 400.0, Some(t));
            last_close = close_ctrl.update(0.016, Some(t));
            last_far = far_ctrl.update(0.016, Some(t));
        }
        let d_close = (last_close.root_screen_pos - last_close.hotspot).length();
        let d_far = (last_far.root_screen_pos - last_far.hotspot).length();
        assert!(
            d_close + 25.0 < d_far,
            "expected follow_distance/follow_speed tuning to tighten tracking: close={d_close:.1}, far={d_far:.1}"
        );
    }

    #[test]
    fn purr_exit_runs_to_distant_cursor_without_teleport() {
        let mut ctrl = CatController::new(Vec2::new(300.0, 300.0), 1.0);
        ctrl.set_follow_responsiveness(0.95);
        let mut t = 0.0;
        ctrl.pointer_move(300.0, 300.0, Some(t));
        let mut previous_root = ctrl.update(0.016, Some(t)).root_screen_pos;

        ctrl.trigger(PetAction::Purr);
        t += 16.0;
        let purr = ctrl.update(0.016, Some(t));
        assert_eq!(purr.state, PetAction::Purr);
        assert!(purr.petting_or_spinning);

        let target = Vec2::new(900.0, 300.0);
        t += 16.0;
        ctrl.pointer_move(target.x as f64, target.y as f64, Some(t));
        let moved_at = t;
        let mut max_step = 0.0_f32;
        let mut saw_run = false;
        let mut saw_catchup = false;
        let mut arrived = None;

        for _ in 0..70 {
            t += 16.0;
            let out = ctrl.update(0.016, Some(t));
            max_step = max_step.max((out.root_screen_pos - previous_root).length());
            previous_root = out.root_screen_pos;
            saw_run |= out.state == PetAction::Run;
            saw_catchup |= ctrl.catchup_active;
            if out.away_px < 12.0 && arrived.is_none() {
                arrived = Some((t - moved_at) / 1000.0);
            }
        }

        assert!(max_step < 60.0, "Purr exit teleported by {max_step:.1}px");
        assert!(saw_run, "distant chase should transition into Run gait");
        assert!(saw_catchup, "Purr exit should enter catch-up regime");
        let elapsed = arrived.expect("cat should arrive near the distant cursor");
        assert!(
            (0.3..=0.85).contains(&elapsed),
            "distant chase arrived in {elapsed:.3}s"
        );
    }

    fn normal_sweep_max_gap(responsiveness: f64) -> f32 {
        let mut ctrl = CatController::new(Vec2::new(200.0, 400.0), 1.0);
        ctrl.set_follow_responsiveness(responsiveness);
        let mut t = 0.0;
        let mut x = 200.0;
        ctrl.pointer_move(x, 400.0, Some(t));
        let _ = ctrl.update(0.016, Some(t));
        let mut max_gap = 0.0_f32;
        for _ in 0..90 {
            t += 16.0;
            x += 28.8;
            ctrl.pointer_move(x, 400.0, Some(t));
            let _ = ctrl.update(0.016, Some(t));
            let gap = ctrl.screen_excess_to(ctrl.px_to_wx(x), ctrl.py_to_wz(400.0)) as f32;
            max_gap = max_gap.max(gap);
        }
        max_gap
    }

    #[test]
    fn normal_fast_sweep_tracks_tightly_at_high_responsiveness_and_lags_more_at_low() {
        let high_gap = normal_sweep_max_gap(0.90);
        let low_gap = normal_sweep_max_gap(0.15);
        assert!(
            high_gap < 70.0,
            "high-responsiveness sweep lagged {high_gap:.1}px"
        );
        assert!(
            low_gap > high_gap + 60.0,
            "low responsiveness should trail further: high={high_gap:.1}px low={low_gap:.1}px"
        );
    }

    fn place_body_center(ctrl: &mut CatController, center: Vec2) {
        let scale = ctrl.scale;
        ctrl.pos_x = center.x as f64 / scale;
        ctrl.pos_z = (center.y as f64 + BODY_Y_OFFSET * scale) / (scale * SIN_ELEV);
        ctrl.feet = [None; 4];
    }

    fn snap_cursor_for_test(ctrl: &mut CatController, cursor: Vec2, t: f64) {
        ctrl.pointer_move(cursor.x as f64, cursor.y as f64, Some(t));
        ctrl.tgt_x = ctrl.px_to_wx(cursor.x as f64);
        ctrl.tgt_z = ctrl.py_to_wz(cursor.y as f64);
    }

    fn face_cursor_for_test(ctrl: &mut CatController, cursor: Vec2) {
        let yaw = (ctrl.px_to_wx(cursor.x as f64) - ctrl.pos_x)
            .atan2(ctrl.py_to_wz(cursor.y as f64) - ctrl.pos_z);
        ctrl.yaw = yaw;
        ctrl.target_yaw = yaw;
        ctrl.yaw_vel = 0.0;
        ctrl.turn_dir = 0.0;
    }

    #[test]
    fn safe_ring_approaches_cleanly_in_all_8_directions_without_overshoot_or_arc() {
        let inv_sqrt2 = 0.5_f32.sqrt();
        let directions = [
            (0.0, -1.0),
            (0.0, 1.0),
            (-1.0, 0.0),
            (1.0, 0.0),
            (-inv_sqrt2, -inv_sqrt2),
            (inv_sqrt2, -inv_sqrt2),
            (-inv_sqrt2, inv_sqrt2),
            (inv_sqrt2, inv_sqrt2),
        ];
        let center = Vec2::new(800.0, 600.0);
        let r_safe = (BODY_RADIUS + BASE_CLEARANCE) as f32;

        for (dx, dy) in directions {
            let mut ctrl = CatController::new(center, 1.0);
            ctrl.set_bounds(1600.0, 1200.0);
            place_body_center(
                &mut ctrl,
                Vec2::new(center.x - dx * r_safe, center.y - dy * r_safe),
            );
            ctrl.pointer_move(center.x as f64, center.y as f64, Some(0.0));
            face_cursor_for_test(&mut ctrl, center);
            ctrl.set_occlusion_input(OcclusionInput {
                dodge_enabled: true,
                interactive_cursor: false,
                cursor_in_body: false,
            });

            let mut t = 0.0;
            let mut cursor = center;
            let mut last = ctrl.update(0.016, Some(t));
            let mut max_step = 0.0_f32;
            let mut max_backtrack = 0.0_f32;
            let mut min_body_dist = last.body_center_screen.distance(cursor);

            for _ in 0..60 {
                let previous = last.body_center_screen;
                t += 16.0;
                cursor = Vec2::new(cursor.x + dx * 8.0, cursor.y + dy * 8.0);
                ctrl.pointer_move(cursor.x as f64, cursor.y as f64, Some(t));
                last = ctrl.update(0.016, Some(t));
                let delta = last.body_center_screen - previous;
                max_step = max_step.max(delta.length());
                max_backtrack = max_backtrack.max(-(delta.x * dx + delta.y * dy));
                min_body_dist = min_body_dist.min(last.body_center_screen.distance(cursor));
            }
            for _ in 0..50 {
                let previous = last.body_center_screen;
                t += 16.0;
                last = ctrl.update(0.016, Some(t));
                let delta = last.body_center_screen - previous;
                max_step = max_step.max(delta.length());
                max_backtrack = max_backtrack.max(-(delta.x * dx + delta.y * dy));
                min_body_dist = min_body_dist.min(last.body_center_screen.distance(cursor));
            }

            let final_dist = last.body_center_screen.distance(cursor);
            assert!(
                max_step < 24.0,
                "direction ({dx:.2}, {dy:.2}) jumped {max_step:.1}px"
            );
            assert!(
                max_backtrack < 0.2,
                "direction ({dx:.2}, {dy:.2}) bounced backwards {max_backtrack:.2}px"
            );
            assert!(
                min_body_dist >= last.body_radius_px,
                "direction ({dx:.2}, {dy:.2}) entered body radius: {min_body_dist:.1}px"
            );
            assert!(
                (final_dist - r_safe).abs() < 2.0,
                "direction ({dx:.2}, {dy:.2}) settled at {final_dist:.1}px, expected {r_safe:.1}px"
            );
        }
    }

    #[test]
    fn safe_ring_magnetic_repulsion_slides_out_radially_while_facing_cursor() {
        let body = Vec2::new(800.0, 600.0);
        let cases = [
            (Vec2::new(-12.0, 0.0), Vec2::new(1.0, 0.0)),
            (Vec2::new(12.0, 0.0), Vec2::new(-1.0, 0.0)),
            (Vec2::new(0.0, -12.0), Vec2::new(0.0, 1.0)),
            (Vec2::new(0.0, 12.0), Vec2::new(0.0, -1.0)),
        ];
        let r_safe = (BODY_RADIUS + BASE_CLEARANCE) as f32;

        for (offset, expected_dir) in cases {
            let cursor = Vec2::new(body.x + offset.x, body.y + offset.y);
            let mut ctrl = CatController::new(body, 1.0);
            ctrl.set_bounds(1600.0, 1200.0);
            place_body_center(&mut ctrl, body);
            snap_cursor_for_test(&mut ctrl, cursor, 0.0);
            face_cursor_for_test(&mut ctrl, cursor);
            ctrl.set_occlusion_input(OcclusionInput {
                dodge_enabled: true,
                interactive_cursor: false,
                cursor_in_body: true,
            });

            let mut t = 0.0;
            let mut previous = body;
            let mut last = ctrl.update(0.016, Some(t));
            let mut max_step = 0.0_f32;
            let mut settled_window = 0.0_f32;
            for frame in 0..55 {
                let delta = last.body_center_screen - previous;
                max_step = max_step.max(delta.length());
                if frame >= 40 {
                    settled_window = settled_window.max(delta.length());
                }
                previous = last.body_center_screen;
                t += 16.0;
                last = ctrl.update(0.016, Some(t));
            }

            let displacement = last.body_center_screen - body;
            let along = displacement.x * expected_dir.x + displacement.y * expected_dir.y;
            let lateral = (displacement.x * expected_dir.y - displacement.y * expected_dir.x).abs();
            let distance = last.body_center_screen.distance(cursor);
            let expected_travel = r_safe - body.distance(cursor);
            let to_cursor_x = ctrl.px_to_wx(cursor.x as f64) - ctrl.pos_x;
            let to_cursor_z = ctrl.py_to_wz(cursor.y as f64) - ctrl.pos_z;
            let to_cursor_len = to_cursor_x.hypot(to_cursor_z).max(1e-9);
            let facing_dot = (last.pose.root.yaw.sin() * to_cursor_x
                + last.pose.root.yaw.cos() * to_cursor_z)
                / to_cursor_len;

            assert!(max_step < 25.0, "offset {offset:?} jumped {max_step:.1}px");
            assert!(
                settled_window < 0.25,
                "offset {offset:?} kept oscillating by {settled_window:.2}px"
            );
            assert!(
                along >= expected_travel - 4.0 && lateral < 2.0,
                "offset {offset:?} took a curved path: along={along:.1}px lateral={lateral:.1}px"
            );
            assert!(
                distance >= r_safe - 4.0,
                "offset {offset:?} stopped too close: {distance:.1}px"
            );
            assert!(
                facing_dot > 0.95,
                "offset {offset:?} did not face cursor: dot={facing_dot:.3}"
            );

            let mut saw_sit = false;
            let mut saw_sleep = false;
            for _ in 0..260 {
                t += 16.0;
                let out = ctrl.update(0.016, Some(t));
                saw_sit |= out.state == PetAction::Sit;
                saw_sleep |= out.state == PetAction::Sleep;
                if saw_sleep {
                    break;
                }
            }
            assert!(
                saw_sit,
                "offset {offset:?} could not settle into Sit outside the ring"
            );
            assert!(
                saw_sleep,
                "offset {offset:?} could not settle into Sleep outside the ring"
            );
        }
    }

    #[test]
    fn safe_ring_handles_screen_bounds_and_interactive_expansion() {
        let mut ctrl = CatController::new(Vec2::new(400.0, 300.0), 1.0);
        ctrl.set_bounds(800.0, 600.0);

        // A cursor inside the right safety margin must push the body back into the screen.
        place_body_center(&mut ctrl, Vec2::new(780.0, 300.0));
        let (gx, gz, body_dist, r_safe) = ctrl.safe_ring_desired_root_world(770.0, 300.0, 0.0, 0.0);
        let target_bx = ctrl.wx_to_px(gx);
        let target_by = ctrl.wz_to_py(gz) - BODY_Y_OFFSET;
        assert!((body_dist - 10.0).abs() < 1e-6);
        assert!((r_safe - 50.0).abs() < 1e-6);
        assert!(
            (720.0 - 1e-6..758.0).contains(&target_bx)
                && (target_bx - 770.0).hypot(target_by - 300.0) >= 49.0,
            "corner fallback failed to turn inward: target=({target_bx:.2}, {target_by:.2})"
        );

        // A head-on cursor near the top edge gets the perpendicular nudge toward open space.
        place_body_center(&mut ctrl, Vec2::new(440.0, 100.0));
        let (gx, gz, body_dist, r_safe) =
            ctrl.safe_ring_desired_root_world(400.0, 100.0, 300.0, 0.0);
        let target_bx = ctrl.wx_to_px(gx);
        let target_by = ctrl.wz_to_py(gz) - BODY_Y_OFFSET;
        assert!((body_dist - 40.0).abs() < 1e-6);
        assert!((r_safe - 50.0).abs() < 1e-6);
        assert!(
            target_by > 100.5 && (target_bx - 400.0).hypot(target_by - 100.0) <= 50.001,
            "head-on nudge should deflect into the screen: target=({target_bx:.2}, {target_by:.2})"
        );

        ctrl.set_occlusion_input(OcclusionInput {
            dodge_enabled: true,
            interactive_cursor: true,
            cursor_in_body: false,
        });
        let mut t = 0.0;
        for _ in 0..40 {
            t += 16.0;
            let _ = ctrl.update(0.016, Some(t));
        }
        assert!(
            (ctrl.safe_ring_expand - 1.36).abs() < 0.005,
            "interactive cursor did not expand the ring: {}",
            ctrl.safe_ring_expand
        );
        let (_, _, _, expanded_r) = ctrl.safe_ring_desired_root_world(400.0, 300.0, 0.0, 0.0);
        assert!((expanded_r - 68.0).abs() < 0.4);

        let expanded = ctrl.safe_ring_expand;
        ctrl.set_occlusion_input(OcclusionInput {
            dodge_enabled: true,
            interactive_cursor: false,
            cursor_in_body: false,
        });
        t += 16.0;
        let _ = ctrl.update(0.016, Some(t));
        assert!(
            ctrl.safe_ring_expand < expanded && ctrl.safe_ring_expand > 1.0,
            "ring did not relax smoothly after leaving the interactive cursor"
        );
    }

    #[test]
    fn safe_ring_catchup_engages_after_purr_exit_to_distant_cursor() {
        let mut ctrl = CatController::new(Vec2::new(300.0, 300.0), 1.0);
        ctrl.set_follow_responsiveness(0.95);
        ctrl.set_bounds(1600.0, 1200.0);
        let mut t = 0.0;
        ctrl.pointer_move(300.0, 300.0, Some(t));
        let _ = ctrl.update(0.016, Some(t));
        ctrl.set_occlusion_input(OcclusionInput {
            dodge_enabled: true,
            interactive_cursor: false,
            cursor_in_body: false,
        });
        ctrl.trigger(PetAction::Purr);
        t += 16.0;
        assert_eq!(ctrl.update(0.016, Some(t)).state, PetAction::Purr);

        let target = Vec2::new(1000.0, 300.0);
        t += 16.0;
        ctrl.pointer_move(target.x as f64, target.y as f64, Some(t));
        let mut previous = ctrl.update(0.016, Some(t)).root_screen_pos;
        let mut saw_catchup = false;
        let mut max_step = 0.0_f32;
        let mut last = None;
        for _ in 0..120 {
            t += 16.0;
            let out = ctrl.update(0.016, Some(t));
            max_step = max_step.max((out.root_screen_pos - previous).length());
            previous = out.root_screen_pos;
            saw_catchup |= ctrl.catchup_active;
            last = Some(out);
        }
        assert!(saw_catchup, "Purr exit did not engage safe-ring catch-up");
        assert!(max_step < 90.0, "safe-ring catch-up jumped {max_step:.1}px");
        let final_dist = last
            .expect("updated controller")
            .body_center_screen
            .distance(target);
        assert!(
            (final_dist - 50.0).abs() < 3.0,
            "safe-ring catch-up settled at {final_dist:.1}px from cursor"
        );
    }

    #[test]
    fn sleep_wake_fast_run_is_smooth_and_reaches_cursor() {
        let mut ctrl = CatController::new(Vec2::new(300.0, 300.0), 1.0);
        let mut t = 0.0;
        let mut slept = false;
        for _ in 0..350 {
            t += 16.0;
            let out = ctrl.update(0.016, Some(t));
            if out.state == PetAction::Sleep {
                slept = true;
                break;
            }
        }
        assert!(slept, "controller should reach Sleep before wake test");
        let sleep_root = ctrl.update(0.016, Some(t + 16.0)).root_screen_pos;

        let target = Vec2::new(800.0, 300.0);
        t += 32.0;
        ctrl.pointer_move(target.x as f64, target.y as f64, Some(t));
        let moved_at = t;
        let mut previous_root = sleep_root;
        let mut max_step = 0.0_f32;
        let mut saw_run = false;
        let mut arrived = None;

        for _ in 0..70 {
            t += 16.0;
            let out = ctrl.update(0.016, Some(t));
            max_step = max_step.max((out.root_screen_pos - previous_root).length());
            previous_root = out.root_screen_pos;
            saw_run |= out.state == PetAction::Run;
            if out.away_px < 12.0 && arrived.is_none() {
                arrived = Some((t - moved_at) / 1000.0);
            }
        }

        assert!(max_step < 60.0, "Sleep wake teleported by {max_step:.1}px");
        assert!(saw_run, "Sleep wake should transition into Run gait");
        let elapsed = arrived.expect("cat should reach cursor after waking");
        assert!(
            (0.25..=0.85).contains(&elapsed),
            "Sleep wake chase arrived in {elapsed:.3}s"
        );
        assert!(
            (previous_root - target).length() < 65.0,
            "cat did not settle near distant target: {:?}",
            previous_root
        );
    }

    #[test]
    fn remote_click_queues_until_cat_reaches_cursor() {
        let mut ctrl = CatController::new(Vec2::new(300.0, 300.0), 1.0);
        let mut t = 0.0;
        ctrl.pointer_move(300.0, 300.0, Some(t));
        let _ = ctrl.update(0.016, Some(t));
        ctrl.trigger(PetAction::Purr);
        t += 16.0;
        assert_eq!(ctrl.update(0.016, Some(t)).state, PetAction::Purr);

        let target = Vec2::new(900.0, 300.0);
        t += 16.0;
        ctrl.press(PawSide::Left, Some(target), Some(t));
        for side in [PawSide::Right, PawSide::Both, PawSide::Left] {
            ctrl.press(side, None, Some(t));
        }
        assert_eq!(ctrl.pending_clicks.len(), 3);
        assert!(ctrl.paw.is_none());

        let clicked_at = t;
        let mut first_hit = None;
        for _ in 0..80 {
            t += 16.0;
            let out = ctrl.update(0.016, Some(t));
            if out.paw_hit.is_some() {
                first_hit = Some(((t - clicked_at) / 1000.0, out.away_px));
                break;
            }
        }

        let (elapsed, away_px) = first_hit.expect("queued click should eventually paw-hit");
        assert!(ctrl.pending_clicks.is_empty());
        assert!(
            elapsed > 0.35,
            "far click hit too early after {elapsed:.3}s"
        );
        assert!(
            away_px < 60.0,
            "paw hit fired while {away_px:.1}px away from cursor"
        );
    }

    #[test]
    fn smart_dodge_steps_aside_but_stays_put_while_purring() {
        let mut ctrl = CatController::new(Vec2::new(400.0, 300.0), 1.0);
        let mut t = 0.0;
        let initial = ctrl.update(0.016, Some(t));
        let dodge_cursor = initial.body_center_screen;
        t += 16.0;
        snap_cursor_for_test(&mut ctrl, dodge_cursor, t);
        ctrl.set_occlusion_input(OcclusionInput {
            dodge_enabled: true,
            interactive_cursor: false,
            cursor_in_body: true,
        });

        let initial_distance = initial.body_center_screen.distance(dodge_cursor);
        let mut previous_center = initial.body_center_screen;
        let mut max_step = 0.0_f32;
        let mut last = initial;
        for _ in 0..40 {
            t += 16.0;
            last = ctrl.update(0.016, Some(t));
            max_step = max_step.max((last.body_center_screen - previous_center).length());
            previous_center = last.body_center_screen;
        }

        let distance = last.body_center_screen.distance(dodge_cursor);
        assert!(
            distance > initial_distance + 30.0,
            "dodge should move body clear of cursor: {initial_distance:.1} -> {distance:.1}"
        );
        assert!(max_step < 60.0, "dodge teleported by {max_step:.1}px");
        assert!(
            last.body_center_screen.x > dodge_cursor.x
                && last.body_center_screen.y > dodge_cursor.y,
            "open-space dodge should prefer down-right: {:?}",
            last.body_center_screen
        );
        assert!((last.body_radius_px - 32.0).abs() < 1e-3);

        // Once clear of the cursor, turning off cursor_in_body while cursor stays still must NOT bounce back.
        ctrl.set_occlusion_input(OcclusionInput {
            dodge_enabled: true,
            interactive_cursor: false,
            cursor_in_body: false,
        });
        let settled_pos = last.body_center_screen;
        for _ in 0..25 {
            t += 16.0;
            last = ctrl.update(0.016, Some(t));
        }
        let settled_distance = last.body_center_screen.distance(dodge_cursor);
        assert!(
            (settled_distance - (BODY_RADIUS + BASE_CLEARANCE) as f32).abs() < 2.0
                && last.body_center_screen.distance(settled_pos) < 0.25,
            "safe ring must hold clear of stationary cursor: {settled_distance:.1}px (was {:?}, now {:?})",
            settled_pos,
            last.body_center_screen
        );

        let mut purr = CatController::new(Vec2::new(400.0, 300.0), 1.0);
        let mut t2 = 0.0;
        let _ = purr.update(0.016, Some(t2));
        purr.trigger(PetAction::Purr);
        t2 += 16.0;
        let purr_out = purr.update(0.016, Some(t2));
        assert_eq!(purr_out.state, PetAction::Purr);
        assert!(purr_out.petting_or_spinning);

        // Move into the body without straying past Purr's stroke anchor radius.
        let cursor = Vec2::new(408.0, 286.0);
        assert!(purr_out.body_center_screen.distance(cursor) < purr_out.body_radius_px);
        t2 += 16.0;
        purr.pointer_move(cursor.x as f64, cursor.y as f64, Some(t2));
        purr.set_occlusion_input(OcclusionInput {
            dodge_enabled: true,
            interactive_cursor: false,
            cursor_in_body: true,
        });
        let mut previous_root = purr_out.root_screen_pos;
        let mut max_move = 0.0_f32;
        for _ in 0..30 {
            t2 += 16.0;
            let out = purr.update(0.016, Some(t2));
            assert_eq!(out.state, PetAction::Purr);
            assert!(out.petting_or_spinning);
            max_move = max_move.max((out.root_screen_pos - previous_root).length());
            previous_root = out.root_screen_pos;
        }
        assert!(
            max_move < 1.0,
            "cat dodged while Purr360 was active: {max_move:.2}px"
        );
    }

    #[test]
    fn downward_swipe_dodges_laterally_without_overtake_flip() {
        let start = Vec2::new(500.0, 200.0);
        let mut ctrl = CatController::new(start, 1.0);
        ctrl.set_bounds(1600.0, 1200.0);
        place_body_center(&mut ctrl, Vec2::new(500.0, 280.0));
        ctrl.pointer_move(start.x as f64, start.y as f64, Some(0.0));
        face_cursor_for_test(&mut ctrl, start);
        ctrl.set_occlusion_input(OcclusionInput {
            dodge_enabled: true,
            interactive_cursor: true,
            cursor_in_body: false,
        });

        let mut t = 0.0;
        let mut last = ctrl.update(0.016, Some(t));
        let mut previous_center = last.body_center_screen;
        let mut previous_yaw = last.pose.root.yaw;
        let mut previous_target_yaw = ctrl.target_yaw;
        let mut max_step = 0.0_f32;
        let mut max_yaw_step = 0.0_f64;
        let mut max_target_yaw_step = 0.0_f64;
        let mut min_body_dist = last.body_center_screen.distance(start);
        let mut max_lateral = 0.0_f32;
        let mut saw_dodge = false;

        for frame in 1..=80 {
            t += 16.0;
            let cursor = Vec2::new(500.0, 200.0 + frame as f32 * 5.0);
            ctrl.pointer_move(cursor.x as f64, cursor.y as f64, Some(t));
            last = ctrl.update(0.016, Some(t));
            saw_dodge |= ctrl.dodge_side != 0.0;
            min_body_dist = min_body_dist.min(last.body_center_screen.distance(cursor));
            max_lateral = max_lateral.max((last.body_center_screen.x - start.x).abs());
            max_step = max_step.max((last.body_center_screen - previous_center).length());
            previous_center = last.body_center_screen;
            max_yaw_step = max_yaw_step.max((last.pose.root.yaw - previous_yaw).abs());
            previous_yaw = last.pose.root.yaw;
            max_target_yaw_step = max_target_yaw_step
                .max(wrap_angle_f64(ctrl.target_yaw - previous_target_yaw).abs());
            previous_target_yaw = ctrl.target_yaw;
        }

        assert!(saw_dodge, "downward swipe never committed to a dodge side");
        assert!(
            max_lateral > last.body_radius_px * 1.5,
            "cat did not sidestep far enough: lateral={max_lateral:.1}px"
        );
        assert!(
            min_body_dist >= last.body_radius_px - 1.0,
            "cursor overtook the body radius: min_dist={min_body_dist:.1}px"
        );
        assert!(max_step < 30.0, "dodge jumped {max_step:.1}px in a frame");
        assert!(
            max_target_yaw_step < 1.2,
            "dodge target heading snapped by {max_target_yaw_step:.2}rad"
        );
        assert!(
            max_yaw_step < 0.35,
            "dodge yaw reversed violently by {max_yaw_step:.2}rad"
        );
    }

    #[test]
    fn grab_standoff_controls_reach_and_updates_without_restarting_grip() {
        let pos = Vec2::new(400.0, 400.0);
        let mut near = CatController::new(pos, 1.0);
        near.set_follow_tuning(3.0, 1.0);
        let mut far = CatController::new(pos, 1.0);
        far.set_follow_tuning(0.3, 1.0);
        let mut baseline = CatController::new(pos, 1.0);
        baseline.set_follow_tuning(0.3, 1.0);

        assert!(near.grab_with_standoff(12.0, 4.0, 9.0, None));
        assert!(far.grab_with_standoff(12.0, 4.0, 9.0, None));
        let facts = clip_facts_for(RigArchetype::Quadruped, WalkStance::Scurry);
        let grab_reach = (facts.reach + 9.0).max(8.0);
        assert!((near.effective_reach() - grab_reach).abs() < 1e-9);
        assert!((far.effective_reach() - grab_reach).abs() < 1e-9);
        assert!(baseline.effective_reach() < grab_reach);

        let mut t = 0.0;
        let mut max_grip = 0.0_f32;
        let mut out = near.update(0.016, Some(t));
        for _ in 0..24 {
            t += 16.0;
            near.pointer_move(pos.x as f64, pos.y as f64, Some(t));
            out = near.update(0.016, Some(t));
            max_grip = max_grip.max(out.grip_weight);
        }
        assert!(max_grip > 0.5, "grip only reached {max_grip}");
        assert!(!out.is_low_power);
        let before = near.grab.expect("active grab");

        assert!(near.grab_with_standoff(20.0, 2.0, 13.0, None));
        let after = near.grab.expect("updated grab");
        assert_eq!(after.g, before.g);
        assert_eq!(after.t, before.t);
        assert_eq!(after.height, 20.0);
        assert_eq!(after.dy, 2.0);
        assert_eq!(after.standoff, 13.0);
        assert!(!near.pending_grab_started);
        assert!((near.effective_reach() - (facts.reach + 13.0).max(8.0)).abs() < 1e-9);

        let mut compat = CatController::new(pos, 1.0);
        assert!(compat.grab(8.0, 0.0, None));
        assert_eq!(compat.grab.expect("grab").standoff, 0.0);
    }

    #[test]
    fn laser_stalk_wiggles_auto_pounces_and_release_pounces_mid_crouch() {
        let pos = Vec2::new(400.0, 300.0);
        let mut ctrl = CatController::new(pos, 1.0);
        let mut t = 0.0;
        ctrl.pointer_move(pos.x as f64, pos.y as f64, Some(t));
        let _ = ctrl.update(0.016, Some(t));
        ctrl.set_laser_stalk(true);
        assert!(ctrl.is_laser_stalking());

        let mut max_stalk = 0.0_f32;
        let mut saw_wiggle = false;
        let mut auto_pounce = None;
        for _ in 0..80 {
            t += 16.0;
            ctrl.pointer_move(pos.x as f64, pos.y as f64, Some(t));
            let out = ctrl.update(0.016, Some(t));
            max_stalk = max_stalk.max(out.stalk_weight);
            saw_wiggle |= ctrl.laser_stalk.wiggle_t > 0.2;
            assert!(!out.is_low_power);
            if out.state == PetAction::PawBoth {
                auto_pounce = Some((out, ctrl.startle_hop, ctrl.paw, ctrl.laser_stalk.cooldown));
                break;
            }
        }
        assert!(max_stalk > 0.7, "crouch weight only reached {max_stalk}");
        assert!(saw_wiggle, "auto-pounce fired before a visible butt wiggle");
        let (out, startle_hop, paw, cooldown) =
            auto_pounce.expect("stationary laser target should trigger auto-pounce");
        assert_eq!(out.state, PetAction::PawBoth);
        assert!(startle_hop > 0.7);
        assert!(matches!(
            paw,
            Some(PawState {
                side: PawSide::Both,
                ..
            })
        ));
        assert!((cooldown - 0.75).abs() < 1e-9);

        let mut release = CatController::new(pos, 1.0);
        let mut t2 = 0.0;
        release.pointer_move(pos.x as f64, pos.y as f64, Some(t2));
        let _ = release.update(0.016, Some(t2));
        release.set_laser_stalk(true);
        let mut held = release.update(0.016, Some(t2));
        for _ in 0..9 {
            t2 += 16.0;
            release.pointer_move(pos.x as f64, pos.y as f64, Some(t2));
            held = release.update(0.016, Some(t2));
        }
        assert!(held.stalk_weight > 0.35);
        assert!(release.paw.is_none());
        assert!(
            held.stalk_weight < 0.95,
            "should release before auto-pounce"
        );

        release.set_laser_stalk(false);
        t2 += 16.0;
        let pounced = release.update(0.016, Some(t2));
        assert_eq!(pounced.state, PetAction::PawBoth);
        assert!(release.startle_hop > 0.7);
        assert_eq!(release.laser_stalk.wiggle_t, 0.0);
        assert_eq!(release.laser_stalk.cooldown, 0.0);
        assert!(matches!(
            release.paw,
            Some(PawState {
                side: PawSide::Both,
                ..
            })
        ));
    }

    #[test]
    fn moving_laser_breaks_crouch_and_boosts_chase_speed() {
        let start = Vec2::new(300.0, 300.0);
        let target = Vec2::new(900.0, 300.0);
        let mut stalk = CatController::new(start, 1.0);
        let mut normal = CatController::new(start, 1.0);
        for ctrl in [&mut stalk, &mut normal] {
            ctrl.set_follow_tuning(1.0, 0.4);
            ctrl.set_follow_responsiveness(0.15);
        }
        let mut t = 0.0;
        let mut stalk_start = stalk.update(0.016, Some(t)).root_screen_pos;
        let mut normal_start = normal.update(0.016, Some(t)).root_screen_pos;
        stalk.set_laser_stalk(true);
        for _ in 0..8 {
            t += 16.0;
            stalk.pointer_move(start.x as f64, start.y as f64, Some(t));
            normal.pointer_move(start.x as f64, start.y as f64, Some(t));
            stalk_start = stalk.update(0.016, Some(t)).root_screen_pos;
            normal_start = normal.update(0.016, Some(t)).root_screen_pos;
        }
        assert!(stalk.laser_stalk.g > 0.5);

        let mut stalk_end = stalk_start;
        let mut normal_end = normal_start;
        for _ in 0..16 {
            t += 16.0;
            stalk.pointer_move(target.x as f64, target.y as f64, Some(t));
            normal.pointer_move(target.x as f64, target.y as f64, Some(t));
            stalk_end = stalk.update(0.016, Some(t)).root_screen_pos;
            normal_end = normal.update(0.016, Some(t)).root_screen_pos;
        }
        assert!(stalk.laser_stalk.g < 0.2);
        assert!(stalk.laser_stalk.speed_boost > 0.5);

        let stalk_moved = stalk_end.distance(stalk_start);
        let normal_moved = normal_end.distance(normal_start);
        assert!(
            stalk_moved > normal_moved * 1.05,
            "boosted chase should travel farther: stalk={stalk_moved:.3} normal={normal_moved:.3}"
        );
    }

    #[test]
    fn vertical_fast_drag_tracks_within_thirty_five_pixels() {
        let mut ctrl = CatController::new(Vec2::new(500.0, 200.0), 1.0);
        let mut t = 0.0;
        let mut max_y_error = 0.0_f32;
        for step in 0..=40 {
            t += 16.0;
            let cursor_y = 200.0 + step as f32 * 10.0;
            ctrl.pointer_move(500.0, cursor_y as f64, Some(t));
            let out = ctrl.update(0.016, Some(t));
            max_y_error = max_y_error.max((out.root_screen_pos.y - cursor_y).abs());
        }
        assert!(
            max_y_error < 35.0,
            "vertical fast drag diverged by {max_y_error:.1}px"
        );
    }

    #[test]
    fn set_scale_shrinks_cat_in_place_without_sliding_toward_cursor() {
        let mut ctrl = CatController::new(Vec2::new(620.0, 400.0), 1.0);
        // Move cursor 140px away so cat and cursor are separated on screen.
        ctrl.pointer_move(480.0, 400.0, Some(16.0));
        let before_screen = Vec2::new(
            ctrl.wx_to_px(ctrl.pos_x) as f32,
            ctrl.wz_to_py(ctrl.pos_z) as f32,
        );

        ctrl.set_scale(0.62);
        let after_screen = Vec2::new(
            ctrl.wx_to_px(ctrl.pos_x) as f32,
            ctrl.wz_to_py(ctrl.pos_z) as f32,
        );
        assert!(
            before_screen.distance(after_screen) < 1e-3,
            "set_scale should preserve cat root screen position: before={before_screen:?} after={after_screen:?}"
        );
    }

    #[test]
    fn drop_pointer_grab_preserves_timed_stretch_preview_and_releases_hold_grab() {
        let mut ctrl = CatController::new(Vec2::new(500.0, 400.0), 1.0);
        ctrl.trigger(PetAction::Stretch);
        assert!(ctrl.is_grabbing());
        ctrl.drop_pointer_grab();
        assert!(
            ctrl.is_grabbing(),
            "timed Stretch preview grab must survive drop_pointer_grab"
        );

        ctrl.grab_with_standoff(8.0, 4.0, 2.0, None);
        assert!(ctrl.is_grabbing());
        ctrl.drop_pointer_grab();
        assert!(
            !ctrl.is_grabbing(),
            "untimed pointer-hold grab must be released by drop_pointer_grab"
        );
    }

    #[test]
    fn trigger_sit_and_sleep_after_off_yaw_motion_reaches_rest_without_stalling() {
        let mut ctrl = CatController::new(Vec2::new(500.0, 400.0), 1.0);
        let mut t = 0.0;
        // Move cursor leftward so the cat faces away from rest yaw and stops at an arbitrary offset.
        for step in 1..=20 {
            t += 16.0;
            ctrl.pointer_move(
                500.0 - step as f64 * 8.0,
                400.0 + step as f64 * 2.0,
                Some(t),
            );
            let _ = ctrl.update(0.016, Some(t));
        }

        ctrl.trigger(PetAction::Sit);
        let mut entered_sit = false;
        for _ in 0..90 {
            t += 16.0;
            let out = ctrl.update(0.016, Some(t));
            if out.state == PetAction::Sit {
                entered_sit = true;
                break;
            }
        }
        assert!(
            entered_sit,
            "trigger(Sit) should rotate and enter Sit cleanly"
        );

        // Turn away again and verify trigger(Sleep) also completes.
        for step in 1..=20 {
            t += 16.0;
            ctrl.pointer_move(
                340.0 + step as f64 * 10.0,
                440.0 - step as f64 * 3.0,
                Some(t),
            );
            let _ = ctrl.update(0.016, Some(t));
        }
        ctrl.trigger(PetAction::Sleep);
        let mut entered_sleep = false;
        for _ in 0..90 {
            t += 16.0;
            let out = ctrl.update(0.016, Some(t));
            if out.state == PetAction::Sleep {
                entered_sleep = true;
                break;
            }
        }
        assert!(
            entered_sleep,
            "trigger(Sleep) should rotate and enter Sleep cleanly"
        );
    }
}
