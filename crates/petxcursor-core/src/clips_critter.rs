//! Dedicated 16-clip animation library for the `RigArchetype::Critter` archetype.
//!
//! Critters are plump mochi-bodied pets that idle upright on a pear-shaped rump with both
//! stubby front paws tucked together at the chest ("捧手"), scurry low on all four stubby
//! paws (`WalkStance::Scurry`), or stay upright in a side-to-side waddle (`WalkStance::Biped`).

use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::clips::{
    apply_head_shake, bake_root_xz_into_body, bump, ccos, csin, frac, gait_foot, make_lags,
    meow_envelope, paw_silhouette_blend, win, ClipId, PchipSeq, PAW_HIT_PHASE,
};
use crate::pose::{clamp_f64, smoothstep_f64, CatPose, LegId, TorsoShape, WalkStance, DEG, TAU};

pub const CRITTER_WALK_STRIDE_SCURRY: f64 = 22.0;
pub const CRITTER_WALK_STRIDE_BIPED: f64 = 20.0;
pub const CRITTER_RUN_STRIDE_SCURRY: f64 = 52.0;
pub const CRITTER_RUN_STRIDE_BIPED: f64 = 44.0;
/// Controller reach metric (`26.0`); the visual paw hit pose lands around `z ~ 25.0`.
pub const CRITTER_PAW_METRIC_REACH_Z: f64 = 26.0;
pub const CRITTER_PAW_REACH_Z: f64 = 24.5;
pub const CRITTER_PAW_HIT_Y: f64 = 18.0;

#[inline]
fn set_front_pair(p: &mut CatPose, x: f64, y: f64, z: f64, curl: f64) {
    p.leg_fl.x = x;
    p.leg_fl.y = y;
    p.leg_fl.z = z;
    p.leg_fl.curl = curl;
    p.leg_fr.x = -x;
    p.leg_fr.y = y;
    p.leg_fr.z = z;
    p.leg_fr.curl = curl;
}

fn base_critter_upright() -> CatPose {
    let mut p = CatPose::rest();
    p.pelvis.x = 0.0;
    p.pelvis.y = 14.5;
    p.pelvis.z = -3.5;
    p.pelvis.roll = 0.0;
    p.chest.x = 0.0;
    p.chest.y = 29.0;
    p.chest.z = 1.5;
    p.chest.roll = 0.0;
    p.head.x = 0.0;
    p.head.y = 47.25;
    p.head.z = 4.5;
    p.head.yaw = 0.0;
    p.head.pitch = 0.0;
    p.head.roll = 0.0;
    p.leg_bl.x = 10.5;
    p.leg_bl.y = 0.0;
    p.leg_bl.z = 11.5;
    p.leg_bl.curl = 0.15;
    p.leg_br.x = -10.5;
    p.leg_br.y = 0.0;
    p.leg_br.z = 11.5;
    p.leg_br.curl = 0.15;
    p.leg_fl.x = 4.6;
    p.leg_fl.y = 24.0;
    p.leg_fl.z = 13.5;
    p.leg_fl.curl = 0.85;
    p.leg_fr.x = -4.6;
    p.leg_fr.y = 24.0;
    p.leg_fr.z = 13.5;
    p.leg_fr.curl = 0.85;
    p.tail.lift = 0.55;
    p.tail.side = 0.0;
    p.tail.curl_up = 0.05;
    p.tail.curl_side = 0.0;
    p.tail.wave = 0.0;
    p.tail.phase = 0.0;
    p.tail.ground = 0.0;
    p
}

fn base_critter_sit() -> CatPose {
    let mut p = base_critter_upright();
    p.pelvis.y = 13.5;
    p.chest.y = 27.5;
    p.head.y = 45.25;
    p.leg_fl.x = 3.8;
    p.leg_fl.y = 23.0;
    p.leg_fl.z = 13.8;
    p.leg_fl.curl = 0.9;
    p.leg_fr.x = -3.8;
    p.leg_fr.y = 23.0;
    p.leg_fr.z = 13.8;
    p.leg_fr.curl = 0.9;
    p.leg_bl.x = 10.5;
    p.leg_bl.y = 0.0;
    p.leg_bl.z = 11.5;
    p.leg_bl.curl = 0.2;
    p.leg_br.x = -10.5;
    p.leg_br.y = 0.0;
    p.leg_br.z = 11.5;
    p.leg_br.curl = 0.2;
    p
}

fn base_critter_scurry() -> CatPose {
    let mut p = CatPose::rest();
    p.pelvis.x = 0.0;
    p.pelvis.y = 16.5;
    p.pelvis.z = -10.5;
    p.pelvis.roll = 0.0;
    p.chest.x = 0.0;
    p.chest.y = 17.4;
    p.chest.z = 8.5;
    p.chest.roll = 0.0;
    p.head.x = 0.0;
    p.head.y = 26.5;
    p.head.z = 19.5;
    p.head.yaw = 0.0;
    p.head.pitch = 0.0;
    p.head.roll = 0.0;
    p.leg_fl.x = 8.5;
    p.leg_fl.y = 0.0;
    p.leg_fl.z = 11.5;
    p.leg_fl.curl = 0.15;
    p.leg_fr.x = -8.5;
    p.leg_fr.y = 0.0;
    p.leg_fr.z = 11.5;
    p.leg_fr.curl = 0.15;
    p.leg_bl.x = 10.0;
    p.leg_bl.y = 0.0;
    p.leg_bl.z = -9.5;
    p.leg_bl.curl = 0.15;
    p.leg_br.x = -10.0;
    p.leg_br.y = 0.0;
    p.leg_br.z = -9.5;
    p.leg_br.curl = 0.15;
    p.tail.lift = 0.55;
    p.tail.side = 0.0;
    p.tail.curl_up = 0.05;
    p.tail.curl_side = 0.0;
    p.tail.wave = 0.0;
    p.tail.phase = 0.0;
    p.tail.ground = 0.0;
    p
}

fn base_critter_sleep() -> CatPose {
    let mut p = CatPose::rest();
    p.pelvis.x = 1.5;
    p.pelvis.y = 10.5;
    p.pelvis.z = -6.0;
    p.pelvis.roll = 0.0;
    p.chest.x = -1.0;
    p.chest.y = 11.0;
    p.chest.z = 4.5;
    p.chest.roll = 0.0;
    p.head.x = 1.5;
    p.head.y = 14.0;
    p.head.z = 13.5;
    p.head.yaw = 28.0 * DEG;
    p.head.pitch = 4.0 * DEG;
    p.head.roll = 10.0 * DEG;
    p.leg_fl.x = 7.0;
    p.leg_fl.y = 2.0;
    p.leg_fl.z = 9.0;
    p.leg_fl.curl = 1.0;
    p.leg_fr.x = -7.0;
    p.leg_fr.y = 2.0;
    p.leg_fr.z = 9.5;
    p.leg_fr.curl = 1.0;
    p.leg_bl.x = 10.0;
    p.leg_bl.y = 0.0;
    p.leg_bl.z = 1.5;
    p.leg_bl.curl = 0.55;
    p.leg_br.x = -10.0;
    p.leg_br.y = 0.0;
    p.leg_br.z = 1.5;
    p.leg_br.curl = 0.55;
    p.ear_l.pitch = 6.0 * DEG;
    p.ear_l.splay = 5.0 * DEG;
    p.ear_r.pitch = 6.0 * DEG;
    p.ear_r.splay = 4.0 * DEG;
    p.tail.lift = 0.35;
    p.tail.side = 0.25;
    p.tail.curl_up = 0.0;
    p.tail.curl_side = 0.0;
    p.tail.wave = 0.0;
    p.tail.phase = 0.0;
    p.tail.ground = 0.0;
    p.eyes.open = 0.0;
    p.shadow.scale = 1.05;
    p
}

fn base_critter_biped_walk() -> CatPose {
    let mut p = base_critter_upright();
    p.pelvis.y = 15.0;
    p.chest.y = 30.0;
    p.head.y = 47.5;
    p.leg_fl.x = 13.5;
    p.leg_fl.y = 23.0;
    p.leg_fl.z = 9.5;
    p.leg_fl.curl = 0.45;
    p.leg_fr.x = -13.5;
    p.leg_fr.y = 23.0;
    p.leg_fr.z = 9.5;
    p.leg_fr.curl = 0.45;
    p.leg_bl.x = 10.5;
    p.leg_bl.z = 11.5;
    p.leg_br.x = -10.5;
    p.leg_br.z = 11.5;
    p
}

// --- Idle, Sit, Loading ---

pub fn pose_critter_idle(q: f64) -> CatPose {
    let mut p = base_critter_upright();
    let breathe = 0.5 - 0.5 * ccos(2.0 * q);
    p.pelvis.y += 0.4 * breathe;
    p.chest.y += 0.9 * breathe;
    p.pelvis.x += 0.5 * csin(q);
    p.chest.x += 0.4 * csin(q);
    p.head.y += 1.2 * (0.5 - 0.5 * ccos(2.0 * q - 0.08));
    p.head.x += 0.6 * csin(q);
    p.head.yaw += 4.0 * DEG * bump(q, 0.62, 0.20);
    p.head.roll += 4.0 * DEG * bump(q, 0.62, 0.22) + 1.6 * DEG * csin(q);
    p.head.pitch += 1.4 * DEG * bump(q, 0.62, 0.20);

    let nibble = csin(2.0 * q);
    p.leg_fl.x += 0.6 * csin(2.0 * q + 0.3);
    p.leg_fl.y += 1.2 * nibble;
    p.leg_fl.z += 0.4 * ccos(2.0 * q);
    p.leg_fr.x += 0.6 * csin(2.0 * q + 0.3);
    p.leg_fr.y -= 1.2 * nibble;
    p.leg_fr.z += 0.4 * ccos(2.0 * q + 0.2);

    p.tail.side += 8.0 * DEG * csin(q);
    p.tail.wave = 0.06;
    p.tail.phase = -TAU * q;
    p.eyes.open = 1.0 - bump(q, 0.30, 0.035) - 0.6 * bump(q, 0.78, 0.028);
    let twitch = bump(q, 0.545, 0.022) + 0.7 * bump(q, 0.60, 0.022);
    p.ear_l.splay += 18.0 * DEG * twitch;
    p.ear_l.pitch += 9.0 * DEG * twitch;
    p
}

pub fn pose_critter_sit(q: f64) -> CatPose {
    let mut p = base_critter_sit();
    let breathe = 0.5 - 0.5 * ccos(2.0 * q);
    p.pelvis.y += 0.35 * breathe;
    p.chest.y += 0.8 * breathe;
    p.head.y += 1.1 * (0.5 - 0.5 * ccos(2.0 * q - 0.08));
    p.head.x += 0.4 * csin(q);
    p.head.roll += 3.0 * DEG * csin(q) + 1.5 * DEG * bump(q, 0.50, 0.25);
    p.leg_fl.y += 0.4 * breathe;
    p.leg_fr.y += 0.4 * breathe;
    p.tail.side += 5.0 * DEG * csin(q);
    p.tail.wave = 0.04;
    p.tail.phase = -TAU * q;
    p.eyes.open = 1.0 - bump(q, 0.40, 0.035);
    let twitch = bump(q, 0.70, 0.025);
    p.ear_r.splay += 18.0 * DEG * twitch;
    p.ear_r.pitch += 9.0 * DEG * twitch;
    p
}

pub fn pose_critter_loading(q: f64) -> CatPose {
    let mut p = base_critter_sit();
    let breathe = 0.5 - 0.5 * ccos(2.0 * q);
    p.chest.y += 0.7 * breathe;
    p.head.y += 1.1 * (0.5 - 0.5 * ccos(2.0 * q - 0.08));
    let a = win(q, 0.12, 0.46, 0.09);
    let c = win(q, 0.58, 0.92, 0.09);
    p.head.roll += 9.0 * DEG * a - 8.0 * DEG * c;
    p.head.x += 1.6 * a - 1.4 * c;
    p.head.yaw += 3.0 * DEG * csin(q);
    p.ear_l.splay += 5.0 * DEG * a;
    p.ear_r.splay += 5.0 * DEG * c;
    p.leg_fl.y += 0.6 * breathe;
    p.leg_fr.y += 0.6 * breathe;
    p.tail.wave = 0.04;
    p.tail.phase = -TAU * q;
    p.eyes.open = 1.0 - bump(q, 0.53, 0.03);
    p.spinner.alpha = 1.0;
    p.spinner.phase = frac(0.75 + 4.0 * q);
    p
}

// --- Walk & Run ---

pub fn pose_critter_walk_scurry(q: f64) -> CatPose {
    let mut p = base_critter_scurry();
    const DUTY: f64 = 0.64;
    const STRIDE: f64 = CRITTER_WALK_STRIDE_SCURRY;
    const LIFT: f64 = 5.5;
    const OFFSETS: [(LegId, f64); 4] = [
        (LegId::BL, 0.0),
        (LegId::FL, 0.25),
        (LegId::BR, 0.5),
        (LegId::FR, 0.75),
    ];
    for (id, off) in OFFSETS {
        let g = gait_foot(q - off, STRIDE, DUTY, LIFT);
        let leg = p.leg_mut(id);
        let base_x = if id.is_front() { 8.5 } else { 10.0 };
        let base_z = if id.is_front() { 11.5 } else { -9.5 };
        leg.x = id.side() * (base_x - 0.6 * g.swing);
        leg.z = base_z + g.z;
        leg.y = g.y;
        leg.curl = 0.15 + 0.72 * g.curl;
    }

    p.pelvis.y += 0.7 * ccos(2.0 * q - 0.62);
    p.chest.y += 0.6 * ccos(2.0 * q - 1.12);
    p.pelvis.x += 1.6 * ccos(q - 0.31);
    p.chest.x += 1.2 * ccos(q - 0.56);
    p.pelvis.roll += 7.5 * DEG * ccos(q - 0.31);
    p.chest.roll += 5.0 * DEG * ccos(q - 0.56);
    p.head.y += 0.9 * ccos(2.0 * q - 1.28);
    p.head.z += 0.5 * ccos(2.0 * q - 0.30);
    p.head.x += 0.9 * ccos(q - 0.62);
    p.head.pitch += (2.0 + 1.6 * ccos(2.0 * q - 0.20)) * DEG;
    p.head.roll += -2.0 * DEG * ccos(q - 0.60);
    let ear_p = (3.0 + 2.5 * ccos(2.0 * q - 0.45)) * DEG;
    p.ear_l.pitch = ear_p;
    p.ear_r.pitch = ear_p;
    p.ear_l.splay += 2.0 * DEG;
    p.ear_r.splay += 2.0 * DEG;
    p.tail.side += 10.0 * DEG * ccos(q - 0.45);
    p.tail.wave = 0.08;
    p.tail.phase = -TAU * q;
    p.shadow.scale = 1.0 - 0.015 * (1.0 + ccos(2.0 * q - 0.62));
    p
}

pub fn pose_critter_walk_biped(q: f64) -> CatPose {
    let mut p = base_critter_biped_walk();
    const DUTY: f64 = 0.62;
    const STRIDE: f64 = CRITTER_WALK_STRIDE_BIPED;
    const LIFT: f64 = 5.0;
    for (id, off) in [(LegId::BL, 0.0), (LegId::BR, 0.5)] {
        let g = gait_foot(q - off, STRIDE, DUTY, LIFT);
        let leg = p.leg_mut(id);
        leg.x = id.side() * 10.5;
        leg.z = 11.5 + g.z;
        leg.y = g.y;
        leg.curl = 0.2 + 0.7 * g.curl;
    }

    let roll = ccos(q - 0.31);
    p.pelvis.roll += 10.0 * DEG * roll;
    p.chest.roll += 8.0 * DEG * ccos(q - 0.56);
    p.pelvis.x += 2.2 * roll;
    p.chest.x += 1.8 * ccos(q - 0.56);
    p.head.roll += -6.0 * DEG * ccos(q - 0.70);
    p.head.x += 1.4 * ccos(q - 0.70);
    p.head.yaw += 3.0 * DEG * csin(q);
    p.pelvis.y += 0.7 * ccos(2.0 * q - 0.62);
    p.chest.y += 0.6 * ccos(2.0 * q - 1.12);
    p.head.y += 0.9 * ccos(2.0 * q - 1.28);

    let swing = ccos(q - 0.12);
    p.leg_fl.x = 13.5 + 0.4 * swing;
    p.leg_fl.y = 23.0 + 0.8 * swing;
    p.leg_fl.z = 9.5 + 3.2 * swing;
    p.leg_fl.curl = 0.45 + 0.15 * swing.abs();
    p.leg_fr.x = -13.5 + 0.4 * swing;
    p.leg_fr.y = 23.0 - 0.8 * swing;
    p.leg_fr.z = 9.5 - 3.2 * swing;
    p.leg_fr.curl = 0.45 + 0.15 * swing.abs();

    let ear_p = (2.0 + 2.4 * ccos(2.0 * q - 0.45)) * DEG;
    p.ear_l.pitch = ear_p;
    p.ear_r.pitch = ear_p;
    p.ear_l.splay = 4.0 * DEG;
    p.ear_r.splay = 4.0 * DEG;
    p.tail.side += 12.0 * DEG * ccos(q - 0.45);
    p.tail.wave = 0.1;
    p.tail.phase = -TAU * q;
    p
}

pub fn pose_critter_run_scurry(q: f64) -> CatPose {
    let mut p = base_critter_scurry();
    const DUTY: f64 = 0.34;
    const STRIDE: f64 = CRITTER_RUN_STRIDE_SCURRY;
    const LIFT: f64 = 7.2;
    const OFFSETS: [(LegId, f64); 4] = [
        (LegId::BL, 0.0),
        (LegId::BR, 0.07),
        (LegId::FR, 0.43),
        (LegId::FL, 0.51),
    ];
    let c = ccos(q - 0.36);
    let a = 0.5 + 0.5 * ccos(2.0 * q - 0.74);
    for (id, off) in OFFSETS {
        let g = gait_foot(q - off, STRIDE, DUTY, LIFT);
        let front = id.is_front();
        let leg = p.leg_mut(id);
        leg.x = id.side() * if front { 8.5 } else { 10.0 };
        leg.z = if front { 11.5 } else { -9.5 } + g.z;
        leg.y = g.y;
        leg.curl = 0.2 + 0.75 * g.curl;
    }

    p.pelvis.y += 2.4 * a + 2.2 * ccos(q - 0.86);
    p.chest.y += 2.2 * a + 1.8 * ccos(q - 0.30);
    p.pelvis.z = -10.5 - 2.4 * c;
    p.chest.z = 8.5 + 2.8 * c;
    p.head.y += 2.0 * a + 1.2 * ccos(q - 0.36);
    p.head.z = 19.5 + 2.8 * c;
    p.head.pitch += (4.0 - 3.5 * ccos(q - 0.42)) * DEG;
    p.pelvis.x += 1.2 * ccos(q - 0.30);
    p.chest.x += 0.9 * ccos(q - 0.55);
    p.pelvis.roll += 5.0 * DEG * ccos(q - 0.30);
    p.chest.roll += 4.0 * DEG * ccos(q - 0.55);
    p.head.x += 0.8 * ccos(q - 0.60);
    p.head.roll += -2.0 * DEG * ccos(q - 0.60);
    let ear_p = (16.0 + 4.0 * ccos(q - 0.62)) * DEG;
    p.ear_l.pitch = ear_p;
    p.ear_r.pitch = ear_p;
    p.ear_l.splay = 5.0 * DEG;
    p.ear_r.splay = 5.0 * DEG;
    p.tail.side += 8.0 * DEG * csin(q);
    p.tail.wave = 0.12;
    p.tail.phase = -TAU * q;
    p.root.y = 1.6 * a;
    p.shadow.scale = 1.0 - 0.1 * a;
    p.shadow.alpha = 1.0 - 0.15 * a;
    p
}

pub fn pose_critter_run_biped(q: f64) -> CatPose {
    let mut p = base_critter_biped_walk();
    const DUTY: f64 = 0.32;
    const STRIDE: f64 = CRITTER_RUN_STRIDE_BIPED;
    const LIFT: f64 = 7.5;
    let a = 0.5 + 0.5 * ccos(2.0 * q - 0.74);
    for (id, off) in [(LegId::BL, 0.0), (LegId::BR, 0.5)] {
        let g = gait_foot(q - off, STRIDE, DUTY, LIFT);
        let leg = p.leg_mut(id);
        leg.x = id.side() * (10.5 + 1.0 * g.swing);
        leg.z = 11.5 + g.z;
        leg.y = g.y;
        leg.curl = 0.2 + 0.7 * g.curl;
    }

    let roll = ccos(q - 0.31);
    p.pelvis.y += 2.6 * a + 2.0 * ccos(q - 0.86);
    p.chest.y += 2.4 * a + 1.6 * ccos(q - 0.30);
    p.head.y += 1.8 * a + 1.0 * ccos(q - 0.36);
    p.pelvis.roll += 12.0 * DEG * roll;
    p.chest.roll += 9.0 * DEG * ccos(q - 0.56);
    p.pelvis.x += 2.6 * roll;
    p.chest.x += 2.0 * ccos(q - 0.56);
    p.head.roll += -7.0 * DEG * ccos(q - 0.70);
    p.head.x += 1.4 * ccos(q - 0.70);

    let flap = ccos(q - 0.18);
    p.leg_fl.x = 17.5 + 1.5 * flap;
    p.leg_fl.y = 25.8 + 2.2 * flap + 1.0 * a;
    p.leg_fl.z = 9.0 + 4.5 * flap;
    p.leg_fl.curl = 0.35;
    p.leg_fr.x = -17.5 - 1.5 * flap;
    p.leg_fr.y = 25.8 - 2.2 * flap + 1.0 * a;
    p.leg_fr.z = 9.0 - 4.5 * flap;
    p.leg_fr.curl = 0.35;

    let ear_p = (14.0 + 4.0 * ccos(q - 0.62)) * DEG;
    p.ear_l.pitch = ear_p;
    p.ear_r.pitch = ear_p;
    p.ear_l.splay = 6.0 * DEG;
    p.ear_r.splay = 6.0 * DEG;
    p.tail.side += 10.0 * DEG * roll;
    p.tail.wave = 0.14;
    p.tail.phase = -TAU * q;
    p.root.y = 2.6 * a;
    p.shadow.scale = 1.0 - 0.1 * a;
    p.shadow.alpha = 1.0 - 0.15 * a;
    p
}

// --- Paw clips ---

fn build_critter_paw_seq(base: CatPose, wide: bool) -> PchipSeq {
    let mut windup = base;
    windup.root.yaw = if wide { -20.0 * DEG } else { 0.0 };
    windup.pelvis.x = 0.0;
    windup.pelvis.y = 14.5;
    windup.pelvis.z = -4.2;
    windup.chest.x = 0.0;
    windup.chest.y = 28.8;
    windup.chest.z = 1.0;
    windup.chest.roll = 5.0 * DEG;
    windup.head.x = 0.0;
    windup.head.y = 46.6;
    windup.head.z = 4.5;
    windup.head.yaw = 2.0 * DEG;
    windup.head.pitch = -2.0 * DEG;
    windup.head.roll = -6.0 * DEG;
    windup.leg_fl.x = if wide { 10.5 } else { 6.0 };
    windup.leg_fl.y = 27.5;
    windup.leg_fl.z = 13.0;
    windup.leg_fl.curl = 0.9;
    windup.leg_fr.x = -4.4;
    windup.leg_fr.y = 24.0;
    windup.leg_fr.z = 13.6;
    windup.leg_fr.curl = 0.88;
    windup.ear_l.pitch = 8.0 * DEG;
    windup.ear_r.pitch = 8.0 * DEG;
    windup.tail.side = -8.0 * DEG;
    windup.tail.curl_side = -12.0 * DEG;

    let mut hit = base;
    hit.root.yaw = if wide { -20.0 * DEG } else { 0.0 };
    hit.pelvis.x = 0.0;
    hit.pelvis.y = 14.2;
    hit.pelvis.z = -3.5;
    hit.chest.x = if wide { 2.4 } else { 1.4 };
    hit.chest.y = 27.6;
    hit.chest.z = 4.8;
    hit.chest.roll = 7.5 * DEG;
    hit.head.x = 0.9;
    hit.head.y = 44.6;
    hit.head.z = 8.4;
    hit.head.yaw = 4.0 * DEG;
    hit.head.pitch = 6.0 * DEG;
    hit.head.roll = 4.0 * DEG;
    hit.leg_fl.x = 8.5;
    hit.leg_fl.y = CRITTER_PAW_HIT_Y;
    hit.leg_fl.z = CRITTER_PAW_REACH_Z;
    hit.leg_fl.curl = 0.0;
    hit.leg_fr.x = -4.2;
    hit.leg_fr.y = 24.2;
    hit.leg_fr.z = 13.8;
    hit.leg_fr.curl = 0.9;
    hit.ear_l.pitch = 12.0 * DEG;
    hit.ear_l.splay = 4.0 * DEG;
    hit.ear_r.pitch = 12.0 * DEG;
    hit.ear_r.splay = 4.0 * DEG;
    hit.tail.side = 6.0 * DEG;
    hit.tail.curl_side = 8.0 * DEG;

    let mut follow = hit;
    follow.chest.y = 26.8;
    follow.chest.z = 4.8;
    follow.head.y = 43.6;
    follow.leg_fl.y = CRITTER_PAW_HIT_Y + 0.6;
    follow.leg_fl.z = CRITTER_PAW_REACH_Z + 0.6;

    let mut recover = base;
    recover.root.yaw = if wide { -6.0 * DEG } else { 0.0 };
    recover.chest.y = 28.6;
    recover.chest.z = 2.2;
    recover.head.y = 46.4;
    recover.head.z = 4.8;
    recover.head.pitch = 3.0 * DEG;
    recover.leg_fl.x = 5.6;
    recover.leg_fl.y = 25.2;
    recover.leg_fl.z = 14.5;
    recover.leg_fl.curl = 0.85;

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

struct CritterPawPair {
    narrow: PchipSeq,
    wide: PchipSeq,
}

fn critter_paw_left_pair() -> &'static CritterPawPair {
    static PAIR: OnceLock<CritterPawPair> = OnceLock::new();
    PAIR.get_or_init(|| {
        let base = base_critter_upright();
        CritterPawPair {
            narrow: build_critter_paw_seq(base, false),
            wide: build_critter_paw_seq(base, true),
        }
    })
}

fn critter_paw_right_pair() -> &'static CritterPawPair {
    static PAIR: OnceLock<CritterPawPair> = OnceLock::new();
    PAIR.get_or_init(|| {
        let base = base_critter_upright().mirrored();
        CritterPawPair {
            narrow: build_critter_paw_seq(base, false),
            wide: build_critter_paw_seq(base, true),
        }
    })
}

fn eval_critter_single_paw(q: f64, yaw: f64, side: f64, torso_shape: TorsoShape) -> CatPose {
    let blend = paw_silhouette_blend(yaw, side);
    let pair = if side > 0.0 {
        critter_paw_left_pair()
    } else {
        critter_paw_right_pair()
    };
    let mut p = pair.narrow.eval(q).lerp(&pair.wide.eval(q), blend);
    if torso_shape == TorsoShape::Egg {
        // Apply egg-stance foot recentering before yaw un-rotation so planted feet stay locked.
        adjust_egg_stance(&mut p);
    }
    let c = p.root.yaw.cos();
    let s = p.root.yaw.sin();
    for leg_id in [LegId::FR, LegId::BL, LegId::BR] {
        let leg = p.leg_mut(leg_id);
        let x = leg.x;
        let z = leg.z;
        leg.x = x * c - z * s;
        leg.z = z * c + x * s;
    }
    let imp = if q < PAW_HIT_PHASE {
        0.0
    } else {
        clamp_f64(1.0 - (q - PAW_HIT_PHASE) / 0.36, 0.0, 1.0).powf(1.4)
    };
    p.fx.impact_l = imp;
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

fn critter_paw_both_seq() -> &'static PchipSeq {
    static SEQ: OnceLock<PchipSeq> = OnceLock::new();
    SEQ.get_or_init(|| {
        let jq = base_critter_upright();

        let mut k1 = jq;
        k1.pelvis.y = 14.1;
        k1.chest.y = 28.0;
        k1.chest.z = 1.6;
        k1.head.y = 45.9;
        k1.head.z = 4.8;
        k1.head.pitch = 4.0 * DEG;
        k1.ear_l.pitch = 6.0 * DEG;
        k1.ear_r.pitch = 6.0 * DEG;
        set_front_pair(&mut k1, 5.4, 26.5, 13.0, 0.85);

        let mut k2 = jq;
        k2.pelvis.y = 14.4;
        k2.pelvis.z = -3.8;
        k2.chest.y = 30.4;
        k2.chest.z = 0.6;
        k2.head.y = 48.8;
        k2.head.z = 3.8;
        k2.head.pitch = -4.0 * DEG;
        k2.ear_l.pitch = 9.0 * DEG;
        k2.ear_l.splay = 8.0 * DEG;
        k2.ear_r.pitch = 9.0 * DEG;
        k2.ear_r.splay = 8.0 * DEG;
        k2.eyes.open = 1.12;
        k2.tail.lift = 0.62;
        set_front_pair(&mut k2, 5.8, 29.0, 11.0, 0.85);

        let mut k3 = jq;
        k3.pelvis.y = 14.1;
        k3.pelvis.z = -3.5;
        k3.chest.y = 27.0;
        k3.chest.z = 4.8;
        k3.head.y = 44.0;
        k3.head.z = 8.4;
        k3.head.pitch = 8.0 * DEG;
        k3.ear_l.pitch = 16.0 * DEG;
        k3.ear_l.splay = 4.0 * DEG;
        k3.ear_r.pitch = 16.0 * DEG;
        k3.ear_r.splay = 4.0 * DEG;
        k3.tail.lift = 0.70;
        set_front_pair(&mut k3, 8.0, CRITTER_PAW_HIT_Y, CRITTER_PAW_REACH_Z, 0.0);

        let mut k4 = k3;
        k4.chest.y = 26.2;
        k4.head.y = 42.8;
        set_front_pair(
            &mut k4,
            8.0,
            CRITTER_PAW_HIT_Y + 0.8,
            CRITTER_PAW_REACH_Z + 0.5,
            0.0,
        );

        let mut k5 = jq;
        k5.chest.y = 28.4;
        k5.chest.z = 2.1;
        k5.head.y = 46.2;
        k5.head.z = 4.8;
        k5.head.pitch = 3.0 * DEG;
        set_front_pair(&mut k5, 4.9, 25.0, 14.5, 0.85);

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

fn eval_critter_paw_both_with_torso(q: f64, yaw: f64, torso_shape: TorsoShape) -> CatPose {
    let mut p = critter_paw_both_seq().eval(q);
    if torso_shape == TorsoShape::Egg {
        // Apply egg-stance foot recentering before yaw un-rotation so planted feet stay locked.
        adjust_egg_stance(&mut p);
    }
    let a = -24.0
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

// --- LieDown, Sleep, Wake ---

fn critter_lie_down_seq() -> &'static PchipSeq {
    static SEQ: OnceLock<PchipSeq> = OnceLock::new();
    SEQ.get_or_init(|| {
        let sit = base_critter_sit();
        let sleep = base_critter_sleep();

        let mut k1 = sit;
        k1.eyes.open = 1.0;
        k1.chest.y = 26.8;
        k1.head.pitch = 3.0 * DEG;
        k1.head.roll = 2.0 * DEG;

        let mut k2 = sit;
        k2.pelvis.y = 12.4;
        k2.pelvis.z = -5.5;
        k2.chest.y = 20.2;
        k2.chest.z = 2.8;
        k2.head.y = 33.5;
        k2.head.z = 9.5;
        k2.head.pitch = 8.0 * DEG;
        k2.head.yaw = 4.0 * DEG;
        k2.head.roll = 4.0 * DEG;
        k2.leg_fl.x = 6.5;
        k2.leg_fl.y = 14.0;
        k2.leg_fl.z = 15.5;
        k2.leg_fl.curl = 0.75;
        k2.leg_fr.x = -6.5;
        k2.leg_fr.y = 14.0;
        k2.leg_fr.z = 15.5;
        k2.leg_fr.curl = 0.75;
        k2.leg_bl.x = 11.5;
        k2.leg_bl.z = 3.5;
        k2.leg_bl.curl = 0.35;
        k2.leg_br.x = -11.5;
        k2.leg_br.z = 3.5;
        k2.leg_br.curl = 0.35;
        k2.eyes.open = 0.7;

        let mut k3 = sleep;
        k3.pelvis.y = 10.8;
        k3.chest.y = 12.0;
        k3.chest.z = 4.8;
        k3.head.x = 1.4;
        k3.head.y = 16.0;
        k3.head.z = 13.0;
        k3.head.yaw = 20.0 * DEG;
        k3.head.pitch = 3.0 * DEG;
        k3.head.roll = 7.0 * DEG;
        k3.leg_fl.y = 4.0;
        k3.leg_fl.z = 11.0;
        k3.leg_fl.curl = 0.95;
        k3.leg_fr.y = 4.0;
        k3.leg_fr.z = 11.0;
        k3.leg_fr.curl = 0.95;
        k3.eyes.open = 0.12;

        let mut ev = sleep;
        ev.root.squash = 0.96;
        ev.head.y = 13.2;
        ev.fx.zzz = 0.0;

        PchipSeq::new(
            &[
                (0.0, sit, false),
                (0.18, k1, false),
                (0.45, k2, false),
                (0.76, k3, false),
                (0.92, ev, false),
                (1.0, sleep, false),
            ],
            make_lags(0.02, 0.03, 0.03, 0.05),
        )
    })
}

pub fn pose_critter_lie_down(q: f64) -> CatPose {
    let mut p = critter_lie_down_seq().eval(q);
    p.eyes.open *= 1.0 - bump(q, 0.34, 0.045);
    p.leg_bl.y += 1.2 * bump(q, 0.16, 0.07);
    p.leg_br.y += 1.2 * bump(q, 0.23, 0.07);
    p.leg_fl.y += 1.4 * bump(q, 0.55, 0.06);
    p.leg_fr.y += 1.4 * bump(q, 0.62, 0.06);
    p.fx.zzz = smoothstep_f64(0.92, 1.0, q);
    p.fx.phase = 0.0;
    p
}

pub fn pose_critter_sleep(q: f64) -> CatPose {
    let mut p = base_critter_sleep();
    let breathe = 0.5 - 0.5 * ccos(q);
    p.root.squash = 1.0 + 0.035 * breathe;
    p.pelvis.y += 0.7 * breathe;
    p.chest.y += 0.9 * breathe;
    p.head.y += 0.6 * (0.5 - 0.5 * ccos(q - 0.08));
    p.tail.side += 0.05 * breathe;
    let twitch = bump(q, 0.72, 0.03) + 0.6 * bump(q, 0.79, 0.03);
    p.ear_l.splay += 12.0 * DEG * twitch;
    p.ear_r.splay += 4.0 * DEG * twitch;
    p.fx.zzz = 1.0;
    p.fx.phase = q;
    p
}

/// Real penguins and many upright birds sleep standing in short "microsleeps" rather than
/// lying flat on their bellies: feet planted, neck tucked low for warmth, head gently nodding,
/// and wings relaxed alongside the body.
fn base_critter_biped_sleep() -> CatPose {
    let mut p = base_critter_sit();
    p.pelvis.y -= 1.0;
    p.chest.y -= 1.8;
    p.head.y -= 3.2;
    p.head.z += 0.6;
    p.head.yaw = 8.0 * DEG;
    p.head.pitch = 16.0 * DEG;
    p.head.roll = 7.0 * DEG;
    p.leg_fl.x = 13.0;
    p.leg_fl.y = 21.8;
    p.leg_fl.z = 9.0;
    p.leg_fl.curl = 0.5;
    p.leg_fr.x = -13.0;
    p.leg_fr.y = 21.8;
    p.leg_fr.z = 9.0;
    p.leg_fr.curl = 0.5;
    p.eyes.open = 0.0;
    p.tail.side = 0.0;
    p.tail.wave = 0.0;
    p.shadow.scale = 1.0;
    p
}

fn pose_critter_biped_lie_down(q: f64) -> CatPose {
    let sit = base_critter_sit();
    let sleep = base_critter_biped_sleep();
    let settle = smoothstep_f64(0.0, 0.86, q);
    let mut p = sit.lerp(&sleep, settle);
    // Drowsy blink before eyes stay closed for the nap.
    let blink = bump(q, 0.34, 0.06);
    p.eyes.open = ((1.0 - smoothstep_f64(0.45, 0.82, q)) * (1.0 - 0.85 * blink)).clamp(0.0, 1.0);
    p.head.pitch += 4.0 * DEG * bump(q, 0.65, 0.16);
    p.fx.zzz = smoothstep_f64(0.86, 1.0, q);
    p.fx.phase = 0.0;
    p
}

fn pose_critter_biped_sleep(q: f64) -> CatPose {
    let mut p = base_critter_biped_sleep();
    let breathe = 0.5 - 0.5 * ccos(q);
    let sway = csin(q);
    // Subtle microsleep head nod that drifts down then gently steadies upright.
    let nod = bump(q, 0.52, 0.14);
    p.root.squash = 1.0 + 0.025 * breathe;
    p.pelvis.y += 0.45 * breathe;
    p.pelvis.x += 0.6 * sway;
    p.pelvis.roll += 2.2 * DEG * sway;
    p.chest.y += 0.65 * breathe;
    p.chest.x += 0.8 * sway;
    p.chest.roll += 2.8 * DEG * sway;
    p.head.y += 0.45 * (0.5 - 0.5 * ccos(q - 0.08)) - 0.8 * nod;
    p.head.x += 0.9 * sway;
    p.head.pitch += 7.5 * DEG * nod;
    p.head.roll += 3.5 * DEG * sway + 2.0 * DEG * nod;
    p.fx.zzz = 1.0;
    p.fx.phase = q;
    p
}

fn pose_critter_biped_wake(q: f64) -> CatPose {
    let sleep = base_critter_biped_sleep();
    let idle = base_critter_upright();
    let rise = smoothstep_f64(0.08, 0.52, q);
    let mut p = sleep.lerp(&idle, rise);
    // Quick startled upright perk before settling back into idle.
    let perk = bump(q, 0.46, 0.12);
    p.pelvis.y += 0.8 * perk;
    p.chest.y += 1.6 * perk;
    p.head.y += 2.2 * perk;
    p.head.pitch += -7.0 * DEG * perk;
    p.eyes.open = smoothstep_f64(0.06, 0.28, q);
    p.fx.zzz = 1.0 - smoothstep_f64(0.0, 0.10, q);
    p.fx.phase = 0.0;
    apply_head_shake(&mut p, q, 0.72, 0.90, 2.5);
    p
}

fn critter_wake_seq() -> &'static PchipSeq {
    static SEQ: OnceLock<PchipSeq> = OnceLock::new();
    SEQ.get_or_init(|| {
        let sleep = base_critter_sleep();
        let idle = base_critter_upright();

        let mut k1 = sleep;
        k1.head.x = 1.0;
        k1.head.y = 17.0;
        k1.head.yaw = 16.0 * DEG;
        k1.head.roll = 4.0 * DEG;
        k1.head.pitch = 0.0;
        k1.eyes.open = 0.55;
        k1.fx.zzz = 0.0;

        let mut k2 = k1;
        k2.head.y = 17.8;

        let mut k3 = idle;
        k3.pelvis.y = 13.2;
        k3.pelvis.z = -4.5;
        k3.chest.y = 21.0;
        k3.chest.z = 2.0;
        k3.head.y = 35.0;
        k3.head.z = 8.0;
        k3.head.pitch = 4.0 * DEG;
        k3.leg_fl.x = 7.5;
        k3.leg_fl.y = 12.0;
        k3.leg_fl.z = 16.0;
        k3.leg_fl.curl = 0.75;
        k3.leg_fr.x = -7.5;
        k3.leg_fr.y = 12.0;
        k3.leg_fr.z = 16.0;
        k3.leg_fr.curl = 0.75;
        k3.leg_bl.x = 11.0;
        k3.leg_bl.z = 3.5;
        k3.leg_br.x = -11.0;
        k3.leg_br.z = 3.5;
        k3.eyes.open = 0.55;

        let mut k4 = idle;
        k4.pelvis.y = 15.2;
        k4.pelvis.z = -3.5;
        k4.chest.y = 32.0;
        k4.chest.z = 2.0;
        k4.head.y = 48.5;
        k4.head.z = 5.5;
        k4.head.pitch = -5.0 * DEG;
        k4.leg_fl.x = 5.4;
        k4.leg_fl.y = 29.0;
        k4.leg_fl.z = 15.5;
        k4.leg_fl.curl = 0.55;
        k4.leg_fr.x = -5.4;
        k4.leg_fr.y = 29.0;
        k4.leg_fr.z = 15.5;
        k4.leg_fr.curl = 0.55;
        k4.ear_l.pitch = 8.0 * DEG;
        k4.ear_l.splay = 6.0 * DEG;
        k4.ear_r.pitch = 8.0 * DEG;
        k4.ear_r.splay = 6.0 * DEG;
        k4.eyes.open = 1.0;

        let mut k5 = k4;
        k5.pelvis.y = 15.5;
        k5.chest.y = 30.5;
        k5.head.y = 46.5;
        k5.leg_fl.y = 26.5;
        k5.leg_fr.y = 26.5;
        k5.eyes.open = 0.15;

        let mut k6 = idle;
        k6.pelvis.y = 14.2;
        k6.chest.y = 29.4;
        k6.head.y = 45.8;
        k6.leg_fl.y = 24.6;
        k6.leg_fr.y = 24.6;
        k6.eyes.open = 0.55;

        PchipSeq::new(
            &[
                (0.0, sleep, false),
                (0.12, k1, false),
                (0.18, k2, false),
                (0.34, k3, false),
                (0.50, k4, false),
                (0.66, k5, false),
                (0.84, k6, false),
                (1.0, idle, false),
            ],
            make_lags(0.0, 0.025, 0.025, 0.035),
        )
    })
}

pub fn pose_critter_wake(q: f64) -> CatPose {
    let mut p = critter_wake_seq().eval(q);
    p.fx.zzz = 1.0 - smoothstep_f64(0.0, 0.09, q);
    p.fx.phase = 0.0;
    p.leg_fl.y += 2.0 * bump(q, 0.26, 0.05) + 1.6 * bump(q, 0.40, 0.05) + 2.0 * bump(q, 0.66, 0.05);
    p.leg_fr.y += 2.0 * bump(q, 0.29, 0.05) + 1.6 * bump(q, 0.43, 0.05) + 2.0 * bump(q, 0.69, 0.05);
    let quiver = win(q, 0.44, 0.62, 0.05) * (q * 230.0).sin();
    p.tail.side += 0.06 * quiver;
    apply_head_shake(&mut p, q, 0.78, 0.93, 3.0);
    p.eyes.open *= 1.0 - bump(q, 0.17, 0.03);
    p
}

// --- Stretch, Meow, Purr360 ---

pub fn critter_stretch_at(q: f64, height: f64) -> CatPose {
    let mut p = base_critter_upright();
    let env = 0.5 - 0.5 * ccos(q);
    let h = clamp_f64(height, 0.0, 34.0);
    let hb = h / 34.0;
    p.pelvis.y = 14.5 - 0.6 * env;
    p.chest.y = 29.0 + 3.2 * env + 0.4 * hb;
    p.chest.z = 1.5 + 0.6 * env;
    p.head.y = 47.25 + 2.2 * env + 0.4 * hb;
    p.head.z = 4.5 + 0.6 * env;
    p.head.pitch = -8.0 * DEG * env;
    p.head.roll = 2.0 * DEG * csin(q);
    p.head.yaw = 3.0 * DEG * csin(q);
    p.ear_l.pitch = -4.0 * DEG * env;
    p.ear_r.pitch = -4.0 * DEG * env;
    p.ear_l.splay = 8.0 * DEG * env;
    p.ear_r.splay = 8.0 * DEG * env;
    p.tail.lift = 0.55 + 0.12 * env;
    p.tail.side = 0.10 * csin(q);
    p.tail.wave = 0.06;
    p.tail.phase = -TAU * q;

    let reach_y = 24.0 + 6.5 * env + 0.25 * h;
    let reach_z = 13.5 - 2.0 * env + 0.08 * h;
    let reach_x = 4.6 + 4.9 * env;
    p.leg_fl.x = reach_x;
    p.leg_fl.y = reach_y + 0.5 * csin(2.0 * q);
    p.leg_fl.z = reach_z;
    p.leg_fl.curl = 0.85 * (1.0 - env) + 0.35 * env;
    p.leg_fr.x = -reach_x;
    p.leg_fr.y = reach_y - 0.5 * csin(2.0 * q);
    p.leg_fr.z = reach_z;
    p.leg_fr.curl = 0.85 * (1.0 - env) + 0.35 * env;
    p.eyes.happy = smoothstep_f64(0.25, 0.60, env);
    p.eyes.open = 1.0 - 0.35 * env;
    p.mouth.open = 0.65 * env;
    p
}

/// Evaluates the Critter stretch/grab overlay while respecting `Biped` + `TorsoShape::Egg`.
pub fn critter_stretch_at_for_torso(
    stance: WalkStance,
    torso_shape: TorsoShape,
    q: f64,
    height: f64,
) -> CatPose {
    let mut p = critter_stretch_at(q, height);
    if stance == WalkStance::Biped && torso_shape == TorsoShape::Egg {
        adjust_egg_stance(&mut p);
    }
    p
}

pub fn pose_critter_stretch(q: f64) -> CatPose {
    critter_stretch_at(q, 0.0)
}

pub fn pose_critter_meow(q: f64) -> CatPose {
    let mut p = base_critter_upright();
    let env = meow_envelope(q).max(0.0);
    let c = clamp_f64(env, 0.0, 1.0);
    p.pelvis.y += -0.8 * c;
    p.chest.y += 2.2 * c;
    p.chest.z += 1.0 * c;
    p.head.y += 3.0 * c;
    p.head.z += 1.2 * c;
    p.head.pitch += -12.0 * DEG * c;
    p.head.roll += 2.0 * DEG * csin(2.0 * q) * c;
    p.ear_l.pitch += 8.0 * DEG * c;
    p.ear_l.splay += 6.0 * DEG * c;
    p.ear_r.pitch += 8.0 * DEG * c;
    p.ear_r.splay += 6.0 * DEG * c;
    p.leg_fl.x = 4.6 - 1.0 * c;
    p.leg_fr.x = -4.6 + 1.0 * c;
    let lift = 5.0 * c + 0.6 * csin(4.0 * q) * c;
    p.leg_fl.y = 24.0 + lift;
    p.leg_fr.y = 24.0 + 5.0 * c - 0.6 * csin(4.0 * q) * c;
    p.leg_fl.z = 13.5 + 2.0 * c;
    p.leg_fr.z = 13.5 + 2.0 * c;
    p.leg_fl.curl = 0.85 - 0.25 * c;
    p.leg_fr.curl = 0.85 - 0.25 * c;
    p.tail.lift += 0.12 * c;
    p.tail.wave = 0.08;
    p.tail.phase = -TAU * q;
    p.mouth.open = env * (0.82 + 0.18 * (q * 41.0).sin().abs());
    p.eyes.happy = p.eyes.happy.max(smoothstep_f64(0.30, 0.70, env));
    p.fx.meow = env;
    p.fx.loud = 1.0;
    p.fx.phase = frac(q * 2.0);
    p
}

fn critter_purr_seq() -> &'static PchipSeq {
    static SEQ: OnceLock<PchipSeq> = OnceLock::new();
    SEQ.get_or_init(|| {
        let jq = base_critter_upright();
        let mut k1 = jq;
        k1.pelvis.y = 13.8;
        k1.chest.y = 27.8;
        k1.head.y = 44.5;
        k1.head.pitch = 4.0 * DEG;
        let mut k2 = jq;
        k2.pelvis.y = 15.4;
        k2.chest.y = 30.8;
        k2.head.y = 47.5;
        k2.head.pitch = -5.0 * DEG;
        let mut k3 = jq;
        k3.pelvis.y = 14.8;
        k3.chest.y = 29.4;
        k3.head.y = 46.0;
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

fn apply_critter_hind_pivot(
    p: &mut CatPose,
    yaw: f64,
    step_ang: f64,
    duty: f64,
    lift: f64,
    weight: f64,
) {
    for (leg_id, ph) in [(LegId::BL, 0.0), (LegId::BR, 0.5)] {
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
        leg.curl = leg.curl.max(0.8 * weight * curl_add);
    }
}

pub fn pose_critter_purr360(q: f64) -> CatPose {
    let mut p = critter_purr_seq().eval(q);
    let c = win(q, 0.07, 0.95, 0.10);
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
    let steps = 6.0;
    let spin_yaw = p.root.yaw;
    let j = spin_yaw / TAU * steps;
    apply_critter_hind_pivot(
        &mut p,
        spin_yaw,
        TAU / steps,
        0.56,
        4.0,
        win(q, 0.08, 0.92, 0.07),
    );
    let bounce = 0.5 - 0.5 * ccos(2.0 * j - 0.05);
    p.chest.y += 1.4 * c * bounce;
    p.pelvis.y += 1.1 * c * (0.5 - 0.5 * ccos(2.0 * j - 0.12));
    p.head.y += 1.2 * c * (0.5 - 0.5 * ccos(2.0 * j - 0.16));
    p.head.roll += 6.0 * DEG * c * csin(j - 0.1);
    p.head.yaw += 8.0 * DEG * c;
    p.chest.roll += 4.0 * DEG * c * csin(j);
    p.pelvis.roll -= 4.0 * DEG * c * csin(j);

    let clap = (TAU * 6.0 * q).sin();
    let wiggle = csin(2.0 * q);
    p.leg_fl.x = 4.6 - 1.5 * clap * c;
    p.leg_fr.x = -4.6 + 1.5 * clap * c;
    p.leg_fl.y = 24.0 + 1.2 * clap * c + 0.4 * wiggle;
    p.leg_fr.y = 24.0 - 1.2 * clap * c - 0.4 * wiggle;
    p.leg_fl.z = 13.5 + 0.8 * wiggle * c;
    p.leg_fr.z = 13.5 - 0.8 * wiggle * c;

    p.tail.wave += 0.15 * c;
    p.tail.phase = -TAU * 9.0 * q;
    p.tail.side += 10.0 * DEG * c * csin(j * 2.0);
    p.eyes.happy = c;
    p.fx.purr = c;
    p.fx.hearts = win(q, 0.16, 0.97, 0.10);
    p.fx.phase = if q < 1.0 { frac(q * 2.0) } else { 0.0 };
    p
}

// --- SpinFall & Roll ---

fn critter_spin_fall_seq() -> &'static PchipSeq {
    static SEQ: OnceLock<PchipSeq> = OnceLock::new();
    SEQ.get_or_init(|| {
        let jq = base_critter_upright();

        let mut k1 = jq;
        k1.root.yaw = -18.0 * DEG;
        k1.pelvis.y = 14.1;
        k1.chest.y = 27.4;
        k1.chest.z = 1.8;
        k1.head.y = 43.8;
        k1.head.yaw = -10.0 * DEG;
        k1.head.roll = -6.0 * DEG;
        k1.leg_fl.x = 8.0;
        k1.leg_fl.y = 25.0;
        k1.leg_fl.z = 12.5;
        k1.leg_fl.curl = 0.65;
        k1.leg_fr.x = -8.0;
        k1.leg_fr.y = 25.0;
        k1.leg_fr.z = 12.5;
        k1.leg_fr.curl = 0.65;
        k1.ear_l.pitch = 5.0 * DEG;
        k1.ear_r.pitch = 5.0 * DEG;
        k1.tail.side = 10.0 * DEG;

        let mut k2 = jq;
        k2.pelvis.y = 14.2;
        k2.chest.y = 27.0;
        k2.head.y = 44.5;
        k2.head.pitch = -3.0 * DEG;
        k2.head.roll = 4.0 * DEG;
        k2.leg_fl.x = 12.0;
        k2.leg_fl.y = 24.5;
        k2.leg_fl.z = 11.5;
        k2.leg_fl.curl = 0.45;
        k2.leg_fr.x = -12.0;
        k2.leg_fr.y = 24.5;
        k2.leg_fr.z = 11.5;
        k2.leg_fr.curl = 0.45;
        k2.leg_bl.x = 11.8;
        k2.leg_bl.z = 4.5;
        k2.leg_br.x = -11.8;
        k2.leg_br.z = 4.5;
        k2.ear_l.pitch = 8.0 * DEG;
        k2.ear_l.splay = 10.0 * DEG;
        k2.ear_r.pitch = 8.0 * DEG;
        k2.ear_r.splay = 10.0 * DEG;
        k2.tail.side = -15.0 * DEG;
        k2.eyes.dizzy = 0.7;

        let mut k3 = k2;
        k3.root.roll = -14.0 * DEG;
        k3.chest.x = 4.5;
        k3.chest.y = 26.5;
        k3.chest.z = 2.5;
        k3.pelvis.x = 2.5;
        k3.pelvis.y = 14.0;
        k3.head.x = 6.0;
        k3.head.y = 43.0;
        k3.head.z = 5.0;
        k3.head.roll = -14.0 * DEG;
        k3.head.pitch = 3.0 * DEG;
        k3.leg_fl.x = 11.5;
        k3.leg_fl.y = 26.0;
        k3.leg_fl.z = 12.5;
        k3.leg_fl.curl = 0.4;
        k3.leg_fr.x = -7.0;
        k3.leg_fr.y = 22.0;
        k3.leg_fr.z = 12.0;
        k3.eyes.dizzy = 1.0;

        let mut k4 = k2;
        k4.root.roll = 16.0 * DEG;
        k4.chest.x = -4.5;
        k4.chest.y = 26.5;
        k4.chest.z = 2.5;
        k4.pelvis.x = -2.5;
        k4.pelvis.y = 14.0;
        k4.head.x = -6.0;
        k4.head.y = 43.0;
        k4.head.z = 5.0;
        k4.head.roll = 14.0 * DEG;
        k4.head.pitch = -4.0 * DEG;
        k4.leg_fl.x = 7.0;
        k4.leg_fl.y = 22.0;
        k4.leg_fl.z = 12.0;
        k4.leg_fr.x = -11.5;
        k4.leg_fr.y = 26.0;
        k4.leg_fr.z = 12.5;
        k4.leg_fr.curl = 0.4;
        k4.eyes.dizzy = 1.0;

        let mut k5 = jq;
        k5.root.roll = 85.0 * DEG;
        k5.root.x = 8.0;
        k5.root.z = 2.0;
        k5.root.y = 5.0;
        k5.pelvis.x = 4.0;
        k5.pelvis.y = 25.0;
        k5.pelvis.z = -2.5;
        k5.chest.x = 5.0;
        k5.chest.y = 26.5;
        k5.chest.z = 3.0;
        k5.head.x = 4.0;
        k5.head.y = 29.5;
        k5.head.z = 7.5;
        k5.head.yaw = 8.0 * DEG;
        k5.head.pitch = 12.0 * DEG;
        k5.leg_fl.x = 9.0;
        k5.leg_fl.y = 24.0;
        k5.leg_fl.z = 8.0;
        k5.leg_fl.curl = 0.4;
        k5.leg_fr.x = -4.0;
        k5.leg_fr.y = 22.0;
        k5.leg_fr.z = 12.0;
        k5.leg_fr.curl = 0.5;
        k5.leg_bl.x = 8.5;
        k5.leg_bl.y = 2.0;
        k5.leg_bl.z = 4.0;
        k5.leg_bl.curl = 0.7;
        k5.leg_br.x = -6.0;
        k5.leg_br.y = 1.0;
        k5.leg_br.z = 9.0;
        k5.leg_br.curl = 0.7;
        k5.ear_l.pitch = 20.0 * DEG;
        k5.ear_r.pitch = 20.0 * DEG;
        k5.ear_l.splay = 8.0 * DEG;
        k5.ear_r.splay = 8.0 * DEG;
        k5.tail.side = 0.0;
        k5.tail.curl_up = 0.2;
        k5.eyes.dizzy = 1.0;

        let mut k7 = k5;
        k7.root.roll = 138.0 * DEG;
        k7.root.x = 11.0;
        k7.root.z = 3.0;
        k7.root.y = 7.0;
        k7.pelvis.x = 5.0;
        k7.pelvis.y = 26.0;
        k7.pelvis.z = -2.0;
        k7.chest.x = 5.5;
        k7.chest.y = 27.5;
        k7.chest.z = 3.0;
        k7.head.x = 4.0;
        k7.head.y = 29.0;
        k7.head.z = 6.5;
        k7.head.yaw = -10.0 * DEG;
        k7.head.pitch = 6.0 * DEG;
        k7.head.roll = 6.0 * DEG;
        k7.leg_fl.x = 9.0;
        k7.leg_fl.y = 28.0;
        k7.leg_fl.z = 6.0;
        k7.leg_fl.curl = 0.35;
        k7.leg_fr.x = -7.0;
        k7.leg_fr.y = 26.0;
        k7.leg_fr.z = 9.0;
        k7.leg_fr.curl = 0.45;
        k7.leg_bl.x = 9.5;
        k7.leg_bl.y = 6.0;
        k7.leg_bl.z = 3.0;
        k7.leg_bl.curl = 0.8;
        k7.leg_br.x = -7.0;
        k7.leg_br.y = 5.0;
        k7.leg_br.z = 6.0;
        k7.leg_br.curl = 0.8;
        k7.tail.side = -5.0 * DEG;
        k7.tail.curl_up = 0.1;
        k7.eyes.dizzy = 1.0;

        let mut k6 = k7;
        k6.root.y = 7.6;
        k6.head.pitch = 6.0 * DEG;

        let mut k8 = jq;
        k8.root.roll = 30.0 * DEG;
        k8.root.x = 4.0;
        k8.root.y = 2.5;
        k8.pelvis.x = 2.0;
        k8.pelvis.y = 14.5;
        k8.pelvis.z = -3.5;
        k8.chest.x = 2.5;
        k8.chest.y = 26.0;
        k8.chest.z = 1.5;
        k8.head.x = 2.0;
        k8.head.y = 40.0;
        k8.head.z = 6.5;
        k8.head.pitch = 10.0 * DEG;
        k8.head.roll = -12.0 * DEG;
        k8.leg_fl.x = 10.0;
        k8.leg_fl.y = 21.0;
        k8.leg_fl.z = 11.0;
        k8.leg_fl.curl = 0.55;
        k8.leg_fr.x = -10.0;
        k8.leg_fr.y = 21.0;
        k8.leg_fr.z = 11.0;
        k8.leg_fr.curl = 0.55;
        k8.eyes.dizzy = 0.5;

        let mut k9 = jq;
        k9.root.roll = -8.0 * DEG;
        k9.pelvis.y = 14.3;
        k9.chest.y = 27.5;
        k9.chest.z = 1.8;
        k9.head.y = 44.0;
        k9.head.pitch = 4.0 * DEG;
        k9.head.roll = 6.0 * DEG;
        k9.leg_fl.x = 11.0;
        k9.leg_fl.y = 24.0;
        k9.leg_fl.z = 12.0;
        k9.leg_fl.curl = 0.55;
        k9.leg_fr.x = -11.0;
        k9.leg_fr.y = 24.0;
        k9.leg_fr.z = 12.0;
        k9.leg_fr.curl = 0.55;
        k9.leg_bl.x = 11.4;
        k9.leg_bl.z = 5.5;
        k9.leg_br.x = -11.4;
        k9.leg_br.z = 5.5;
        k9.eyes.dizzy = 0.15;

        PchipSeq::new(
            &[
                (0.0, jq, false),
                (0.05, k1, false),
                (0.13, k2, false),
                (0.34, k2, false),
                (0.43, k3, false),
                (0.51, k4, false),
                (0.57, k5, true),
                (0.65, k6, false),
                (0.70, k7, false),
                (0.82, k7, false),
                (0.885, k8, false),
                (0.925, k9, false),
                (1.0, jq, false),
            ],
            make_lags(0.0, 0.012, 0.012, 0.02),
        )
    })
}

pub fn pose_critter_spin_fall(q: f64) -> CatPose {
    let mut p = critter_spin_fall_seq().eval(q);
    bake_root_xz_into_body(&mut p);
    let u = clamp_f64((q - 0.05) / 0.35, 0.0, 1.0);
    let spin = 3.0 * TAU * smoothstep_f64(0.0, 1.0, u);
    let w = win(q, 0.07, 0.43, 0.05);
    p.root.yaw += spin;
    apply_critter_hind_pivot(&mut p, spin, TAU * 0.42, 0.5, 4.0, w);
    p.root.x += 1.8 * w * csin(u * 3.0);
    p.root.roll += 6.0 * DEG * w * csin(u * 3.0);
    p.head.roll += 9.0 * DEG * w * csin(u * 3.0 - 0.12);

    let wave = win(q, 0.54, 0.84, 0.05);
    p.leg_fl.y += 2.8 * wave * csin(q * 5.0 - 0.10);
    p.leg_fr.y -= 2.8 * wave * csin(q * 5.0);
    p.leg_bl.y += 1.8 * wave * csin(q * 5.0 - 0.30);
    p.leg_br.y -= 1.8 * wave * csin(q * 5.0 - 0.40);
    p.leg_fl.z += 1.6 * wave * csin(q * 5.0 - 0.20);
    p.head.roll += 6.0 * DEG * wave * csin(q * 2.5);
    p.tail.side += 0.10 * wave * csin(q * 5.0);

    p.eyes.dizzy = smoothstep_f64(0.12, 0.20, q) * (1.0 - smoothstep_f64(0.885, 0.90, q));
    apply_head_shake(&mut p, q, 0.885, 0.985, 3.0);
    p.eyes.phase = if q < 0.92 { 3.0 * q * TAU } else { 0.0 };
    p.fx.stars = smoothstep_f64(0.50, 0.58, q) * (1.0 - smoothstep_f64(0.85, 0.90, q));
    p.fx.phase = if q < 0.95 { frac(q * 3.0) } else { 0.0 };
    p
}

fn base_critter_roll() -> CatPose {
    let mut p = CatPose::rest();
    p.root.pivot_y = 20.0;
    p.pelvis.x = 0.0;
    p.pelvis.y = 18.0;
    p.pelvis.z = -3.5;
    p.chest.x = 0.0;
    p.chest.y = 19.5;
    p.chest.z = 2.5;
    p.head.x = 0.0;
    p.head.y = 22.0;
    p.head.z = 7.0;
    p.head.yaw = 0.0;
    p.head.pitch = 4.0 * DEG;
    p.head.roll = 0.0;
    p.leg_fl.x = 7.5;
    p.leg_fl.y = 11.0;
    p.leg_fl.z = 8.5;
    p.leg_fl.curl = 1.0;
    p.leg_fr.x = -7.5;
    p.leg_fr.y = 11.0;
    p.leg_fr.z = 8.5;
    p.leg_fr.curl = 1.0;
    p.leg_bl.x = 9.8;
    p.leg_bl.y = 3.0;
    p.leg_bl.z = 1.0;
    p.leg_bl.curl = 0.85;
    p.leg_br.x = -9.8;
    p.leg_br.y = 3.0;
    p.leg_br.z = 1.0;
    p.leg_br.curl = 0.85;
    p.tail.lift = 0.45;
    p.tail.side = 0.15;
    p.tail.curl_up = 0.0;
    p.tail.curl_side = 0.0;
    p.tail.wave = 0.0;
    p.tail.phase = 0.0;
    p.tail.ground = 0.0;
    p.eyes.open = 0.9;
    p.eyes.happy = 0.2;
    p
}

pub fn pose_critter_roll(q: f64) -> CatPose {
    let mut p = base_critter_roll();
    let c = TAU * q;
    p.root.pitch = c;
    let a = (0.5 + 0.5 * (c - 130.0 * DEG).cos()).powf(1.5);
    let ear_p = (8.0 + 50.0 * a) * DEG;
    p.ear_l.pitch = ear_p;
    p.ear_r.pitch = ear_p;
    p.ear_l.splay = 10.0 * DEG * a;
    p.ear_r.splay = 10.0 * DEG * a;
    p.root.y = 1.8 * a;
    p.shadow.scale = 1.0 - 0.06 * a;
    p
}

/// Refines upright Critter poses for `WalkStance::Biped` + `TorsoShape::Egg` (penguins, birds):
/// aligns pelvis/chest/head vertically into a sleek egg silhouette with zero hunched rump and
/// plants both hind feet cleanly beneath the body instead of kicked forward like a seated hamster.
fn adjust_egg_stance(p: &mut CatPose) {
    let upright = smoothstep_f64(4.0, 12.0, p.chest.y - p.pelvis.y);
    if upright <= 1e-4 {
        return;
    }
    p.pelvis.y += 2.5 * upright;
    p.pelvis.z += 3.5 * upright;
    p.chest.y += 1.0 * upright;
    p.chest.z -= 1.5 * upright;
    p.head.y -= 3.25 * upright;
    p.head.z -= 4.0 * upright;

    p.leg_bl.x *= 1.0 - 0.14 * upright;
    p.leg_br.x *= 1.0 - 0.14 * upright;
    p.leg_bl.z -= 9.0 * upright;
    p.leg_br.z -= 9.0 * upright;
}

/// Evaluates any of the 16 Critter clips for the requested movement stance, torso shape, and heading.
pub fn eval_critter_clip_with_torso(
    stance: WalkStance,
    torso_shape: TorsoShape,
    clip: ClipId,
    q: f64,
    yaw: f64,
) -> CatPose {
    let use_egg = stance == WalkStance::Biped && torso_shape == TorsoShape::Egg;
    let egg_shape = if use_egg {
        TorsoShape::Egg
    } else {
        TorsoShape::Default
    };
    let mut pose = match clip {
        ClipId::Idle => pose_critter_idle(q),
        ClipId::Walk => match stance {
            WalkStance::Scurry => pose_critter_walk_scurry(q),
            WalkStance::Biped => pose_critter_walk_biped(q),
            WalkStance::Float | WalkStance::Bounce => pose_critter_walk_scurry(q),
        },
        ClipId::Run => match stance {
            WalkStance::Scurry => pose_critter_run_scurry(q),
            WalkStance::Biped => pose_critter_run_biped(q),
            WalkStance::Float | WalkStance::Bounce => pose_critter_run_scurry(q),
        },
        ClipId::Sit => pose_critter_sit(q),
        ClipId::Loading => pose_critter_loading(q),
        ClipId::LieDown => match stance {
            WalkStance::Biped => pose_critter_biped_lie_down(q),
            _ => pose_critter_lie_down(q),
        },
        ClipId::Sleep => match stance {
            WalkStance::Biped => pose_critter_biped_sleep(q),
            _ => pose_critter_sleep(q),
        },
        ClipId::Wake => match stance {
            WalkStance::Biped => pose_critter_biped_wake(q),
            _ => pose_critter_wake(q),
        },
        ClipId::PawLeft => return eval_critter_single_paw(q, yaw, 1.0, egg_shape),
        ClipId::PawRight => return eval_critter_single_paw(q, yaw, -1.0, egg_shape),
        ClipId::PawBoth => return eval_critter_paw_both_with_torso(q, yaw, egg_shape),
        ClipId::SpinFall => pose_critter_spin_fall(q),
        ClipId::Purr360 => pose_critter_purr360(q),
        ClipId::Stretch => pose_critter_stretch(q),
        ClipId::Meow => pose_critter_meow(q),
        ClipId::Roll => pose_critter_roll(q),
    };
    if use_egg {
        adjust_egg_stance(&mut pose);
    }
    pose
}

/// Evaluates any of the 16 Critter clips using the default torso shape.
#[cfg(test)]
pub fn eval_critter_clip(stance: WalkStance, clip: ClipId, q: f64, yaw: f64) -> CatPose {
    eval_critter_clip_with_torso(stance, TorsoShape::Default, clip, q, yaw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_16_critter_clips_are_finite_for_both_stances() {
        for stance in [WalkStance::Scurry, WalkStance::Biped] {
            for clip in ClipId::ALL {
                for step in 0..=40 {
                    let q = step as f64 / 40.0;
                    let pose = eval_critter_clip(stance, clip, q, -38.0 * DEG);
                    for (ch, value) in pose.to_array().iter().enumerate() {
                        assert!(
                            value.is_finite(),
                            "non-finite Critter channel {ch} in {clip:?} ({stance:?}) at q={q}: {value}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn critter_idle_is_upright_with_chest_paws_and_scurry_walk_is_low_and_grounded() {
        let upright = base_critter_upright();
        assert_eq!(upright.head.y, 47.25);
        assert_eq!((upright.leg_bl.x, upright.leg_bl.z), (10.5, 11.5));
        let scurry = base_critter_scurry();
        assert_eq!(
            (scurry.pelvis.y, scurry.chest.y, scurry.head.y),
            (16.5, 17.4, 26.5)
        );

        for step in 0..=24 {
            let q = step as f64 / 24.0;
            let idle = eval_critter_clip(WalkStance::Scurry, ClipId::Idle, q, 0.0);
            assert!(
                idle.chest.y > idle.pelvis.y + 10.0,
                "idle spine should be upright at q={q}: pelvis={} chest={}",
                idle.pelvis.y,
                idle.chest.y
            );
            assert!(idle.leg_fl.y > 15.0, "idle left chest paw raised at q={q}");
            assert!(idle.leg_fr.y > 15.0, "idle right chest paw raised at q={q}");

            let walk = eval_critter_clip(WalkStance::Scurry, ClipId::Walk, q, 0.0);
            assert!(
                (walk.chest.y - walk.pelvis.y).abs() < 6.0,
                "scurry spine should stay low at q={q}: pelvis={} chest={}",
                walk.pelvis.y,
                walk.chest.y
            );
            let grounded = [walk.leg_fl, walk.leg_fr, walk.leg_bl, walk.leg_br]
                .iter()
                .filter(|leg| leg.y <= 0.05)
                .count();
            assert!(
                grounded >= 2,
                "scurry walk should keep stubby paws grounded at q={q}, got {grounded}"
            );
        }
        let lifts = (0..=48)
            .map(|step| {
                let walk =
                    eval_critter_clip(WalkStance::Scurry, ClipId::Walk, step as f64 / 48.0, 0.0);
                [walk.leg_fl, walk.leg_fr, walk.leg_bl, walk.leg_br]
                    .iter()
                    .map(|leg| leg.y)
                    .fold(0.0_f64, f64::max)
            })
            .fold(0.0_f64, f64::max);
        assert!(
            lifts > 3.5,
            "scurry walk should visibly lift stepping paws, max lift={lifts}"
        );
    }

    #[test]
    fn critter_biped_walk_stays_upright_and_swings_front_arms() {
        let mut min_spine = f64::INFINITY;
        let mut min_arm = f64::INFINITY;
        let mut max_arm = f64::NEG_INFINITY;
        let mut max_waddle = 0.0_f64;
        for step in 0..=24 {
            let q = step as f64 / 24.0;
            let walk = eval_critter_clip(WalkStance::Biped, ClipId::Walk, q, 0.0);
            min_spine = min_spine.min(walk.chest.y - walk.pelvis.y);
            min_arm = min_arm.min(walk.leg_fl.z);
            max_arm = max_arm.max(walk.leg_fl.z);
            max_waddle = max_waddle.max(walk.pelvis.roll.abs());
        }
        assert!(
            min_spine > 10.0,
            "biped walk must remain upright: {min_spine}"
        );
        assert!(
            max_arm - min_arm > 4.0,
            "front arms should swing: {min_arm}..{max_arm}"
        );
        assert!(
            max_waddle > 8.0 * DEG,
            "biped walk should have pronounced waddle roll: {max_waddle}"
        );
    }

    #[test]
    fn critter_paw_clips_hit_with_expected_impact_side() {
        let left = eval_critter_clip(
            WalkStance::Scurry,
            ClipId::PawLeft,
            PAW_HIT_PHASE,
            -38.0 * DEG,
        );
        let right = eval_critter_clip(
            WalkStance::Biped,
            ClipId::PawRight,
            PAW_HIT_PHASE,
            -38.0 * DEG,
        );
        let both = eval_critter_clip(
            WalkStance::Scurry,
            ClipId::PawBoth,
            PAW_HIT_PHASE,
            -38.0 * DEG,
        );
        assert!(left.fx.impact_l > 0.99 && left.fx.impact_r == 0.0);
        assert!(right.fx.impact_r > 0.99 && right.fx.impact_l == 0.0);
        assert!(both.fx.impact_l > 0.99 && both.fx.impact_r > 0.99);
        assert!(
            left.pelvis.y > 12.0,
            "critter should rear upright on hind feet"
        );
        assert!(
            left.leg_fl.z > 22.0 && left.leg_fl.y > 15.0,
            "active stubby paw should reach forward at hit"
        );
        assert_eq!(
            (left.leg_fl.z, left.leg_fl.y),
            (CRITTER_PAW_REACH_Z, CRITTER_PAW_HIT_Y)
        );
        assert!(
            left.leg_fr.y > 20.0 && left.leg_fr.z < 18.0,
            "inactive paw should remain tucked at the chest"
        );
        assert!(
            right.leg_fr.z > 22.0 && right.leg_fr.y > 15.0,
            "PawRight should reach with the mirrored right front paw"
        );
        assert!(both.leg_fl.z > CRITTER_PAW_REACH_Z - 0.01);
        assert!(both.leg_fr.z > CRITTER_PAW_REACH_Z - 0.01);
    }

    #[test]
    fn critter_stretch_raises_both_open_paws_and_spin_fall_keeps_face_clear() {
        let stretch = pose_critter_stretch(0.5);
        assert!((stretch.leg_fl.x - 9.5).abs() < 1e-9);
        assert!((stretch.leg_fr.x + 9.5).abs() < 1e-9);
        assert!((stretch.leg_fl.y - 30.5).abs() < 1e-9);
        assert!((stretch.leg_fl.z - 11.5).abs() < 1e-9);
        assert!((stretch.leg_fl.curl - 0.35).abs() < 1e-9);

        let fall = pose_critter_spin_fall(0.72);
        let seq = critter_spin_fall_seq().eval(0.72);
        assert!((seq.pelvis.y - 26.0).abs() < 0.2);
        assert!((seq.chest.y - 27.5).abs() < 0.2);
        assert!((seq.head.y - 28.8).abs() < 0.4);
        assert!(fall.head.pitch < 8.0 * DEG);
        assert!(fall.head.roll.abs() < 8.0 * DEG);
    }

    #[test]
    fn egg_torso_is_opt_in_and_preserves_stretch_and_paw_foot_locking() {
        let default_biped = eval_critter_clip(WalkStance::Biped, ClipId::Idle, 0.0, 0.0);
        let scurry_idle = eval_critter_clip(WalkStance::Scurry, ClipId::Idle, 0.0, 0.0);
        assert_eq!(
            default_biped.head.y, scurry_idle.head.y,
            "default biped must stay untouched when torso_shape is default"
        );

        let egg_idle = eval_critter_clip_with_torso(
            WalkStance::Biped,
            TorsoShape::Egg,
            ClipId::Idle,
            0.0,
            0.0,
        );
        assert!(
            egg_idle.leg_bl.z < default_biped.leg_bl.z - 8.0,
            "egg torso should center hind feet beneath the body"
        );
        assert!(
            egg_idle.head.y < default_biped.head.y - 3.0,
            "egg torso should tuck the skull closer to the scarf line"
        );

        let egg_stretch_clip = eval_critter_clip_with_torso(
            WalkStance::Biped,
            TorsoShape::Egg,
            ClipId::Stretch,
            0.5,
            0.0,
        );
        let egg_stretch_overlay =
            critter_stretch_at_for_torso(WalkStance::Biped, TorsoShape::Egg, 0.5, 0.0);
        assert!((egg_stretch_clip.head.y - egg_stretch_overlay.head.y).abs() < 1e-9);
        assert!((egg_stretch_clip.head.z - egg_stretch_overlay.head.z).abs() < 1e-9);
        assert!((egg_stretch_clip.pelvis.y - egg_stretch_overlay.pelvis.y).abs() < 1e-9);
        assert!((egg_stretch_clip.pelvis.z - egg_stretch_overlay.pelvis.z).abs() < 1e-9);

        // Verify PawLeft applies egg stance before yaw un-rotation: rotated foot matches unrotated egg foot.
        let paw = eval_critter_clip_with_torso(
            WalkStance::Biped,
            TorsoShape::Egg,
            ClipId::PawLeft,
            PAW_HIT_PHASE,
            -38.0 * DEG,
        );
        let base_paw = eval_critter_clip_with_torso(
            WalkStance::Biped,
            TorsoShape::Default,
            ClipId::PawLeft,
            PAW_HIT_PHASE,
            -38.0 * DEG,
        );
        let c = paw.root.yaw.cos();
        let s = paw.root.yaw.sin();
        let dx = paw.leg_bl.x - base_paw.leg_bl.x;
        let dz = paw.leg_bl.z - base_paw.leg_bl.z;
        let unrot_dx = dx * c + dz * s;
        let unrot_dz = -dx * s + dz * c;
        assert!(
            unrot_dz < -8.0 && unrot_dx.abs() < 2.0,
            "egg paw foot offset should happen in pre-rotation local frame: ({unrot_dx}, {unrot_dz})"
        );
    }

    #[test]
    fn biped_sleeps_standing_upright_while_scurry_sleeps_curled_flat() {
        for clip in [ClipId::LieDown, ClipId::Sleep, ClipId::Wake] {
            for step in 0..=20 {
                let q = step as f64 / 20.0;
                let biped =
                    eval_critter_clip_with_torso(WalkStance::Biped, TorsoShape::Egg, clip, q, 0.0);
                assert!(
                    biped.chest.y - biped.pelvis.y > 10.0,
                    "biped {clip:?} must stay standing upright at q={q}: pelvis={} chest={}",
                    biped.pelvis.y,
                    biped.chest.y
                );
            }
        }
        let biped_sleep = eval_critter_clip(WalkStance::Biped, ClipId::Sleep, 0.52, 0.0);
        assert_eq!(biped_sleep.eyes.open, 0.0);
        assert!(biped_sleep.fx.zzz > 0.99);
        assert!(
            biped_sleep.head.pitch > 18.0 * DEG,
            "biped microsleep should nod head forward"
        );

        let scurry_sleep = eval_critter_clip(WalkStance::Scurry, ClipId::Sleep, 0.0, 0.0);
        assert!(
            (scurry_sleep.chest.y - scurry_sleep.pelvis.y).abs() < 2.0,
            "scurry hamster sleep should remain curled flat"
        );
    }
}
