//! Dedicated 16-clip animation library for the `RigArchetype::Floater` archetype.
//!
//! Floaters are legless hovering/squishy pets (ghost, slime, jellyfish, cloud). They either
//! hover with a soft wave (`WalkStance::Float`) or rest and hop with jelly squash/stretch
//! (`WalkStance::Bounce`).

use std::f64::consts::PI;

use crate::clips::{bump, ccos, csin, frac, meow_envelope, win, ClipId, PAW_HIT_PHASE};
use crate::pose::{clamp_f64, smoothstep_f64, CatPose, WalkStance, DEG, TAU};

pub const FLOATER_FLOAT_IDLE_Y: f64 = 10.0;
pub const FLOATER_WALK_STRIDE_FLOAT: f64 = 34.0;
pub const FLOATER_WALK_STRIDE_BOUNCE: f64 = 26.0;
pub const FLOATER_RUN_STRIDE_FLOAT: f64 = 74.0;
pub const FLOATER_RUN_STRIDE_BOUNCE: f64 = 58.0;

fn base_float() -> CatPose {
    let mut p = CatPose::rest();
    p.root.y = FLOATER_FLOAT_IDLE_Y;
    p.pelvis.x = 0.0;
    p.pelvis.y = 14.0;
    p.pelvis.z = -1.5;
    p.pelvis.roll = 0.0;
    p.chest.x = 0.0;
    p.chest.y = 23.0;
    p.chest.z = 0.5;
    p.chest.roll = 0.0;
    p.head.x = 0.0;
    p.head.y = 32.0;
    p.head.z = 1.5;
    p.head.yaw = 0.0;
    p.head.pitch = 0.0;
    p.head.roll = 0.0;
    p.tail.lift = 0.0;
    p.tail.side = 0.0;
    p.tail.curl_up = 0.0;
    p.tail.curl_side = 0.0;
    p.tail.wave = 0.0;
    p.tail.ground = 0.0;
    p
}

fn base_float_low() -> CatPose {
    let mut p = base_float();
    p.root.y = 6.0;
    p.pelvis.y = 13.0;
    p.chest.y = 21.5;
    p.head.y = 30.0;
    p.shadow.scale = 0.94;
    p
}

/// Hovering floaters doze low and slightly slumped while keeping their shape;
/// only `Bounce` floaters melt flat.
fn base_float_sleep() -> CatPose {
    let mut p = base_float();
    p.root.y = 3.0;
    p.root.squash = 1.0 - 0.06;
    p.root.roll = 5.0 * DEG;
    p.pelvis.x = 0.0;
    p.pelvis.y = 13.0;
    p.pelvis.z = -1.5;
    p.chest.x = 0.0;
    p.chest.y = 21.0;
    p.chest.z = 0.8;
    p.head.x = 1.5;
    p.head.y = 29.0;
    p.head.z = 2.5;
    p.head.yaw = 6.0 * DEG;
    p.head.pitch = 6.0 * DEG;
    p.head.roll = 6.0 * DEG;
    p.eyes.open = 0.0;
    p.shadow.scale = 1.04;
    p.fx.zzz = 1.0;
    p
}

fn base_bounce() -> CatPose {
    let mut p = base_float();
    p.root.y = 0.0;
    p.pelvis.x = 0.0;
    p.pelvis.y = 11.0;
    p.pelvis.z = -1.0;
    p.chest.x = 0.0;
    p.chest.y = 18.0;
    p.chest.z = 0.5;
    p.head.x = 0.0;
    p.head.y = 24.5;
    p.head.z = 1.5;
    p
}

fn base_bounce_sleep() -> CatPose {
    let mut p = base_bounce();
    p.root.squash = 1.0 - 0.25;
    p.pelvis.x = 0.0;
    p.pelvis.y = 8.0;
    p.pelvis.z = 0.0;
    p.chest.x = 0.0;
    p.chest.y = 11.0;
    p.chest.z = 1.0;
    p.head.x = 2.0;
    p.head.y = 14.5;
    p.head.z = 3.0;
    p.head.yaw = 8.0 * DEG;
    p.head.pitch = 2.5 * DEG;
    p.head.roll = 7.0 * DEG;
    p.eyes.open = 0.0;
    p.shadow.scale = 1.16;
    p.fx.zzz = 1.0;
    p
}

fn base_floater(stance: WalkStance) -> CatPose {
    if matches!(stance, WalkStance::Bounce) {
        base_bounce()
    } else {
        base_float()
    }
}

fn idle_blink(q: f64) -> f64 {
    1.0 - 0.9 * bump(q, 0.42, 0.035) - 0.55 * bump(q, 0.78, 0.028)
}

// --- Idle, Sit, Loading ---

pub fn pose_floater_idle_float(q: f64) -> CatPose {
    let mut p = base_float();
    let wave = csin(q);
    let breathe = 0.5 - 0.5 * ccos(q);
    let rise = 0.5 + 0.5 * wave;
    p.root.y = FLOATER_FLOAT_IDLE_Y + 3.0 * wave;
    p.root.x += 0.9 * csin(q);
    p.root.z += 0.5 * breathe;
    p.root.roll += 4.0 * DEG * wave;
    p.root.pitch += 1.0 * DEG * csin(q - 0.10);
    p.pelvis.y += 0.8 * breathe;
    p.pelvis.x += 0.8 * csin(q);
    p.chest.y += 1.2 * breathe;
    p.chest.x += 0.6 * csin(q);
    p.chest.roll += 2.2 * DEG * csin(q - 0.05);
    p.head.y += 1.4 * (0.5 - 0.5 * ccos(q - 0.06));
    p.head.x += 0.7 * csin(q);
    p.head.yaw += 1.8 * DEG * csin(q);
    p.head.roll += 2.0 * DEG * csin(q);
    p.eyes.open = idle_blink(q);
    p.shadow.scale = 1.0 - 0.07 * rise;
    p.shadow.alpha = 1.0 - 0.12 * rise;
    p
}

pub fn pose_floater_idle_bounce(q: f64) -> CatPose {
    let mut p = base_bounce();
    let breathe = 0.5 - 0.5 * ccos(q);
    p.root.squash = 1.0 + 0.06 * csin(q);
    p.root.x += 0.45 * csin(q);
    p.pelvis.y += 0.45 * breathe;
    p.chest.y += 0.8 * breathe;
    p.head.y += 1.0 * (0.5 - 0.5 * ccos(q - 0.05));
    p.head.x += 0.5 * csin(q);
    p.head.yaw += 1.5 * DEG * csin(q);
    p.head.roll += 1.8 * DEG * csin(q);
    p.head.pitch += 1.2 * DEG * csin(q);
    p.eyes.open = idle_blink(q);
    p.shadow.scale = 1.04 + 0.02 * breathe;
    p
}

pub fn pose_floater_idle(stance: WalkStance, q: f64) -> CatPose {
    if matches!(stance, WalkStance::Bounce) {
        pose_floater_idle_bounce(q)
    } else {
        pose_floater_idle_float(q)
    }
}

fn pose_floater_low(stance: WalkStance, q: f64) -> CatPose {
    let bounce = matches!(stance, WalkStance::Bounce);
    let mut p = if bounce {
        base_bounce()
    } else {
        base_float_low()
    };
    let breathe = 0.5 - 0.5 * ccos(q);
    if bounce {
        p.root.squash = 1.0 + 0.05 * csin(q);
        p.pelvis.y += 0.35 * breathe;
        p.chest.y += 0.6 * breathe;
        p.head.y += 0.8 * breathe;
        p.shadow.scale = 1.04 + 0.018 * breathe;
    } else {
        p.root.y += 1.2 * csin(q);
        p.pelvis.y += 0.45 * breathe;
        p.chest.y += 0.8 * breathe;
        p.head.y += 1.0 * breathe;
    }
    p.root.roll += (if bounce { 2.0 } else { 2.6 }) * DEG * csin(q);
    p.head.roll += 2.0 * DEG * csin(q);
    p.head.yaw += 1.6 * DEG * csin(q);
    p.eyes.open = 1.0 - bump(q, 0.42, 0.04) - 0.45 * bump(q, 0.80, 0.03);
    p
}

pub fn pose_floater_sit(stance: WalkStance, q: f64) -> CatPose {
    pose_floater_low(stance, q)
}

pub fn pose_floater_loading(stance: WalkStance, q: f64) -> CatPose {
    let mut p = pose_floater_low(stance, q);
    p.head.roll += 5.0 * DEG * csin(q);
    p.spinner.alpha = 1.0;
    p.spinner.phase = frac(0.75 + 4.0 * q);
    p
}

// --- Walk & Run ---

pub fn pose_floater_walk_float(q: f64) -> CatPose {
    let mut p = base_float();
    let wave = csin(q);
    let double = csin(2.0 * q);
    let lift = 0.5 + 0.5 * wave;
    p.root.y = 11.5 + 2.5 * wave;
    p.root.x += 2.8 * csin(q + 0.08);
    p.root.z += 1.2 * double;
    p.root.pitch = (14.0 + 2.0 * csin(q - 0.18)) * DEG;
    p.root.roll += 4.5 * DEG * wave;
    p.root.squash = 1.0 + 0.04 * csin(2.0 * q - 0.25);
    p.pelvis.y += 1.2 * csin(2.0 * q - 0.30);
    p.pelvis.z += 0.8 * double;
    p.pelvis.x += 1.8 * wave;
    p.pelvis.roll += 4.5 * DEG * csin(q - 0.12);
    p.chest.y += 1.0 * csin(2.0 * q - 0.50);
    p.chest.z += 1.4 * csin(2.0 * q - 0.15);
    p.chest.x += 1.3 * wave;
    p.chest.roll += 3.5 * DEG * csin(q - 0.18);
    p.head.y += 1.2 * csin(2.0 * q - 0.65);
    p.head.z += 1.8 * csin(2.0 * q - 0.25);
    p.head.x += 1.0 * wave;
    p.head.yaw += 2.5 * DEG * csin(q);
    p.head.pitch += 3.0 * DEG * csin(2.0 * q - 0.40);
    p.head.roll += -2.4 * DEG * csin(q - 0.20);
    p.shadow.scale = 1.03 - 0.10 * lift;
    p.shadow.alpha = 1.0 - 0.12 * lift;
    p
}

pub fn pose_floater_run_float(q: f64) -> CatPose {
    let mut p = base_float();
    let wave = csin(q);
    let double = csin(2.0 * q);
    let lift = 0.5 + 0.5 * csin(q - 0.08);
    p.root.y = 14.5 + 4.2 * wave;
    p.root.x += 2.0 * csin(q + 0.12);
    p.root.z += 2.5 + 1.8 * double;
    p.root.pitch = (22.0 + 2.0 * csin(q - 0.15)) * DEG;
    p.root.roll += 5.2 * DEG * csin(q + 0.10);
    p.root.squash = 0.88 + 0.05 * csin(2.0 * q - 0.20);
    p.pelvis.y += 1.8 * csin(2.0 * q - 0.25);
    p.pelvis.z += 1.6 * csin(2.0 * q - 0.15);
    p.pelvis.x += 1.5 * wave;
    p.pelvis.roll += 5.0 * DEG * csin(q - 0.10);
    p.chest.y += 1.6 * csin(2.0 * q - 0.45);
    p.chest.z += 2.6 * csin(2.0 * q - 0.20);
    p.chest.x += 1.2 * wave;
    p.chest.roll += 4.0 * DEG * csin(q - 0.18);
    p.head.y += 1.8 * csin(2.0 * q - 0.60);
    p.head.z += 3.0 * csin(2.0 * q - 0.30);
    p.head.x += 0.9 * wave;
    p.head.yaw += 3.0 * DEG * csin(q);
    p.head.pitch += (5.0 - 3.0 * ccos(q - 0.30)) * DEG;
    p.head.roll += -3.0 * DEG * csin(q - 0.20);
    p.eyes.happy = 0.18;
    p.shadow.scale = 0.98 - 0.12 * lift;
    p.shadow.alpha = 1.0 - 0.14 * lift;
    p
}

pub fn pose_floater_walk_bounce(q: f64) -> CatPose {
    let mut p = base_bounce();
    let wave = csin(q);
    let antic = bump(q, 0.10, 0.10);
    let air = (PI * clamp_f64((q - 0.18) / 0.56, 0.0, 1.0)).sin();
    let flight = win(q, 0.18, 0.74, 0.10);
    let land = bump(q, 0.84, 0.12);
    p.root.y = 13.0 * air;
    p.root.x += 1.35 * wave;
    p.root.z += 1.2 * air;
    p.root.pitch = 10.0 * DEG * flight;
    p.root.squash = 1.0 - 0.16 * antic + 0.14 * flight - 0.16 * land;
    p.pelvis.x += 0.9 * wave;
    p.pelvis.y += -antic + 2.0 * air - 1.2 * land;
    p.pelvis.z += 0.9 * air;
    p.pelvis.roll += 4.0 * DEG * wave * flight;
    p.chest.x += 1.2 * wave;
    p.chest.y += -2.0 * antic + 3.2 * air - 2.2 * land;
    p.chest.z += 1.8 * flight;
    p.chest.roll += 3.0 * DEG * csin(q - 0.08) * flight;
    p.head.x += 1.5 * wave;
    p.head.y += -2.8 * antic + 4.0 * air - 2.8 * land;
    p.head.z += 2.4 * flight;
    p.head.pitch += 3.0 * DEG * csin(q - 0.10) * flight;
    p.head.roll += -2.5 * DEG * wave * flight;
    p.eyes.open = 1.0 - 0.20 * antic - 0.35 * land;
    p.eyes.happy = 0.16 * air;
    p.shadow.scale = 1.04 - 0.14 * air;
    p.shadow.alpha = 1.0 - 0.10 * air;
    p
}

pub fn pose_floater_run_bounce(q: f64) -> CatPose {
    let mut p = base_bounce();
    let wave = csin(q);
    let antic = bump(q, 0.08, 0.08);
    let air = (PI * clamp_f64((q - 0.16) / 0.62, 0.0, 1.0)).sin();
    let flight = win(q, 0.16, 0.78, 0.10);
    let land = bump(q, 0.88, 0.10);
    p.root.y = 19.0 * air;
    p.root.x += 1.7 * wave;
    p.root.z += 2.0 * air;
    p.root.pitch = 14.0 * DEG * flight;
    p.root.squash = 1.0 - 0.20 * antic + 0.18 * flight - 0.20 * land;
    p.pelvis.x += 1.0 * wave;
    p.pelvis.y += -1.2 * antic + 2.8 * air - 1.4 * land;
    p.pelvis.z += 1.2 * air;
    p.pelvis.roll += 4.5 * DEG * wave * flight;
    p.chest.x += 1.4 * wave;
    p.chest.y += -2.5 * antic + 4.5 * air - 2.8 * land;
    p.chest.z += 2.5 * flight;
    p.chest.roll += 3.5 * DEG * csin(q - 0.08) * flight;
    p.head.x += 1.8 * wave;
    p.head.y += -3.2 * antic + 5.2 * air - 3.4 * land;
    p.head.z += 3.4 * flight;
    p.head.pitch += 4.0 * DEG * csin(q - 0.10) * flight;
    p.head.roll += -3.0 * DEG * wave * flight;
    p.eyes.open = 1.0 - 0.25 * antic - 0.42 * land;
    p.eyes.happy = 0.24 * air;
    p.shadow.scale = 1.02 - 0.20 * air;
    p.shadow.alpha = 1.0 - 0.14 * air;
    p
}

// --- Paw clips ---

fn floater_paw_pose(stance: WalkStance, q: f64, yaw: f64, side: f64, both: bool) -> CatPose {
    let bounce = matches!(stance, WalkStance::Bounce);
    let mut p = base_floater(stance);
    let antic = bump(q, 0.18, 0.18);
    let strike =
        smoothstep_f64(0.18, PAW_HIT_PHASE, q) * (1.0 - smoothstep_f64(PAW_HIT_PHASE, 0.82, q));
    let pop = bump(q, PAW_HIT_PHASE, 0.11);
    let recoil = bump(q, 0.58, 0.14);
    let aim = -10.0
        * DEG
        * yaw.sin()
        * smoothstep_f64(0.04, 0.30, q)
        * (1.0 - smoothstep_f64(PAW_HIT_PHASE, 0.80, q));
    let surge = if both { 16.0 } else { 13.0 };

    p.root.yaw += aim;
    p.root.z += surge * strike - 3.5 * antic;
    p.root.roll += 5.0 * DEG * side * strike;
    p.root.pitch += (11.0 * strike - 3.0 * antic) * DEG;
    p.root.squash = if bounce {
        1.0 - 0.16 * antic + 0.14 * strike - 0.20 * pop
    } else {
        1.0 - 0.10 * antic + 0.10 * strike - 0.18 * pop
    };
    p.root.y = if bounce {
        6.8 * strike + 2.0 * recoil
    } else {
        FLOATER_FLOAT_IDLE_Y - 1.2 * antic + 2.2 * strike + 1.1 * recoil
    };

    p.pelvis.x += 0.8 * side * strike;
    p.pelvis.y += -1.5 * antic + (if bounce { 1.2 } else { 1.8 }) * strike - 1.0 * pop;
    p.pelvis.z += 3.0 * strike - 1.5 * antic;
    p.pelvis.roll += 3.0 * DEG * side * strike;
    p.chest.x += 1.2 * side * strike;
    p.chest.y += -1.8 * antic + 2.4 * strike - 1.2 * pop;
    p.chest.z += 6.0 * strike - 2.0 * antic;
    p.chest.roll += 4.0 * DEG * side * strike;
    p.head.x += 2.0 * side * strike;
    p.head.y += -2.2 * antic + 2.8 * strike - 1.4 * pop;
    p.head.z += 8.0 * strike - 2.5 * antic;
    p.head.yaw += -4.0 * DEG * yaw.sin() * 0.5 * strike;
    p.head.roll += -3.0 * DEG * side * strike;
    p.eyes.open = 1.0 - 0.45 * pop;
    p.eyes.happy = 0.65 * pop;
    p.mouth.open = 0.30 * strike;

    let imp = if q < PAW_HIT_PHASE {
        0.0
    } else {
        clamp_f64(1.0 - (q - PAW_HIT_PHASE) / 0.36, 0.0, 1.0).powf(1.4)
    };
    if both {
        p.fx.impact_l = imp;
        p.fx.impact_r = imp;
    } else if side > 0.0 {
        p.fx.impact_l = imp;
    } else {
        p.fx.impact_r = imp;
    }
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

pub fn pose_floater_lie_down(stance: WalkStance, q: f64) -> CatPose {
    let bounce = matches!(stance, WalkStance::Bounce);
    let sit = if bounce {
        base_bounce()
    } else {
        base_float_low()
    };
    let sleep = if bounce {
        base_bounce_sleep()
    } else {
        base_float_sleep()
    };
    let down = smoothstep_f64(0.0, 0.82, q);
    let settle = bump(q, 0.88, 0.08);
    let mut p = sit.lerp(&sleep, down);
    p.eyes.open = (1.0 - smoothstep_f64(0.28, 0.52, q)) * (1.0 - bump(q, 0.33, 0.045));
    p.fx.zzz = smoothstep_f64(0.78, 1.0, q);
    p.fx.phase = 0.0;
    if bounce {
        p.root.squash -= 0.02 * settle;
        p.pelvis.y -= 0.35 * settle;
    } else {
        p.root.squash += 0.015 * (0.5 - 0.5 * ccos(q)) * down - 0.025 * settle;
    }
    p
}

pub fn pose_floater_sleep(stance: WalkStance, q: f64) -> CatPose {
    let bounce = matches!(stance, WalkStance::Bounce);
    let mut p = if bounce {
        base_bounce_sleep()
    } else {
        base_float_sleep()
    };
    let breathe = 0.5 - 0.5 * ccos(q);
    p.root.squash += if bounce { 0.02 } else { 0.025 } * breathe;
    p.pelvis.y += 0.55 * breathe;
    p.chest.y += 0.75 * breathe;
    p.head.y += 0.55 * (0.5 - 0.5 * ccos(q - 0.06));
    p.head.roll += 1.5 * DEG * csin(q) * breathe;
    p.shadow.scale += 0.015 * breathe;
    p.eyes.open = 0.0;
    p.fx.zzz = 1.0;
    p.fx.phase = q;
    p
}

pub fn pose_floater_wake(stance: WalkStance, q: f64) -> CatPose {
    let bounce = matches!(stance, WalkStance::Bounce);
    let sleep = if bounce {
        base_bounce_sleep()
    } else {
        base_float_sleep()
    };
    let idle = if bounce {
        pose_floater_idle_bounce(0.0)
    } else {
        pose_floater_idle_float(0.0)
    };
    let up = smoothstep_f64(0.02, 0.62, q);
    let pop = win(q, 0.10, 0.68, 0.16);
    let mut p = sleep.lerp(&idle, up);
    if bounce {
        let hop = bump(q, 0.46, 0.24);
        p.root.y = 5.5 * hop;
        p.root.squash += 0.14 * pop - 0.10 * bump(q, 0.78, 0.10);
        p.pelvis.y += 1.6 * hop;
        p.chest.y += 2.2 * pop;
        p.head.y += 2.8 * pop;
    } else {
        p.root.y += 2.5 * pop;
        p.root.squash += 0.18 * pop;
        p.pelvis.y += 1.2 * pop;
        p.chest.y += 2.0 * pop;
        p.head.y += 2.8 * pop;
    }
    p.eyes.open = smoothstep_f64(0.08, 0.30, q) * (1.0 - bump(q, 0.72, 0.04));
    p.fx.zzz = 1.0 - smoothstep_f64(0.0, 0.08, q);
    p.fx.phase = 0.0;
    p.head.roll += 4.0 * DEG * bump(q, 0.72, 0.12);
    p
}

// --- Stretch, Meow, Purr360 ---

pub fn floater_stretch_at(stance: WalkStance, q: f64, height: f64) -> CatPose {
    let bounce = matches!(stance, WalkStance::Bounce);
    let mut p = base_floater(stance);
    let squish = bump(q, 0.20, 0.20);
    let tall = smoothstep_f64(0.24, 0.46, q) * (1.0 - smoothstep_f64(0.72, 0.94, q));
    let bounce_env = bump(q, 0.56, 0.18);
    let hb = clamp_f64(height, 0.0, 34.0) / 34.0;
    let base_y = if bounce { 0.0 } else { FLOATER_FLOAT_IDLE_Y };
    let base_pelvis_y = if bounce { 11.0 } else { 14.0 };
    let base_chest_y = if bounce { 18.0 } else { 23.0 };
    let base_head_y = if bounce { 24.5 } else { 32.0 };

    p.root.squash = 1.0 - (if bounce { 0.16 } else { 0.14 }) * squish
        + (0.22 + 0.06 * hb) * tall
        + 0.03 * csin(2.0 * q) * tall;
    p.root.y = base_y
        + if bounce {
            4.8 * bounce_env
        } else {
            1.4 * bounce_env
        }
        + 0.15 * height * tall;
    p.root.pitch += -3.0 * DEG * squish + 4.0 * DEG * tall;
    p.pelvis.x += 0.6 * csin(q) * tall;
    p.pelvis.y = base_pelvis_y - 1.8 * squish + 1.2 * tall;
    p.chest.x += 0.8 * csin(q) * tall;
    p.chest.y = base_chest_y - 1.6 * squish + (2.4 + 0.4 * hb) * tall;
    p.chest.z += 0.8 * tall;
    p.chest.roll += 2.0 * DEG * csin(q);
    p.head.x += 1.0 * csin(q) * tall;
    p.head.y = base_head_y - 2.0 * squish + (4.0 + 0.6 * hb) * tall;
    p.head.z += 1.2 * tall;
    p.head.pitch += -5.0 * DEG * tall;
    p.head.roll += 2.5 * DEG * csin(q);
    p.eyes.happy = tall;
    p.eyes.open = 1.0 - 0.55 * tall;
    p.mouth.open = 0.35 * tall;
    p.shadow.scale = if bounce {
        1.04 - 0.08 * bounce_env
    } else {
        1.0
    };
    p
}

pub fn pose_floater_stretch(stance: WalkStance, q: f64) -> CatPose {
    floater_stretch_at(stance, q, 0.0)
}

pub fn pose_floater_meow(stance: WalkStance, q: f64) -> CatPose {
    let bounce = matches!(stance, WalkStance::Bounce);
    let mut p = base_floater(stance);
    let env = meow_envelope(q).max(0.0);
    let c = clamp_f64(env, 0.0, 1.0);
    let hop = bump(q, 0.27, 0.22) + 0.45 * bump(q, 0.62, 0.16);
    p.root.y += (if bounce { 6.0 } else { 5.0 }) * hop;
    p.root.squash = 1.0 + 0.10 * hop;
    p.root.pitch += -6.0 * DEG * c;
    p.root.roll += 2.5 * DEG * csin(2.0 * q) * c;
    p.pelvis.y += 0.8 * c;
    p.chest.y += 1.8 * c;
    p.chest.z += 1.0 * c;
    p.head.y += 2.5 * c;
    p.head.z += 1.2 * c;
    p.head.pitch += -10.0 * DEG * c;
    p.head.roll += 2.0 * DEG * csin(2.0 * q) * c;
    p.eyes.happy = smoothstep_f64(0.30, 0.70, env);
    p.mouth.open = env * (0.82 + 0.18 * (q * 41.0).sin().abs());
    p.fx.meow = env;
    p.fx.loud = 1.0;
    p.fx.phase = frac(q * 2.0);
    p
}

pub fn pose_floater_purr360(stance: WalkStance, q: f64) -> CatPose {
    let bounce = matches!(stance, WalkStance::Bounce);
    let mut p = base_floater(stance);
    let wave = csin(q);
    let bob = csin(2.0 * q);
    p.root.yaw = TAU * q;
    if bounce {
        let hop = 0.5 - 0.5 * ccos(2.0 * q);
        p.root.y = 4.5 * hop;
        p.root.squash = 1.0 + 0.08 * csin(2.0 * q);
        p.root.x += 1.2 * csin(2.0 * q);
        p.root.roll += 4.0 * DEG * wave;
        p.pelvis.y += 1.0 * hop;
        p.chest.y += 1.6 * hop;
        p.head.y += 2.0 * hop;
    } else {
        p.root.y = FLOATER_FLOAT_IDLE_Y + 2.2 * bob + 1.4 * bump(q, 0.45, 0.30);
        p.root.squash = 1.0 + 0.06 * bob;
        p.root.x += 1.5 * wave;
        p.root.roll += 5.0 * DEG * wave;
        p.pelvis.y += 1.0 * bob;
        p.chest.y += 1.5 * bob;
        p.head.y += 2.0 * (0.5 - 0.5 * ccos(2.0 * q));
    }
    p.head.roll += 4.0 * DEG * wave;
    p.head.yaw += 3.0 * DEG * wave;
    p.eyes.open = 1.0;
    p.eyes.happy = 1.0;
    p.fx.purr = 1.0;
    p.fx.hearts = 1.0;
    p.fx.phase = if q < 1.0 { frac(q * 2.0) } else { 0.0 };
    p
}

// --- SpinFall & Roll ---

pub fn pose_floater_spin_fall(stance: WalkStance, q: f64) -> CatPose {
    let bounce = matches!(stance, WalkStance::Bounce);
    let mut p = base_floater(stance);
    p.root.pivot_y = if bounce { 13.0 } else { 18.0 };
    if bounce {
        let hop = (PI * q).sin();
        let wobble = win(q, 0.05, 0.90, 0.12);
        p.root.y = 7.5 * hop;
        p.root.roll = TAU * q;
        p.root.pitch = 14.0 * DEG * hop * csin(q);
        p.root.x += 3.0 * csin(3.0 * q) * wobble;
        p.root.squash = 1.0 + 0.10 * csin(2.0 * q);
        p.pelvis.y += 1.4 * hop;
        p.chest.y += 2.0 * hop;
        p.head.y += 2.4 * hop;
    } else {
        let c = TAU * q;
        p.root.pitch = c;
        p.root.y = 14.0 + 2.5 * csin(2.0 * q) + 2.0 * bump(q, 0.40, 0.35);
        p.root.roll = 10.0 * DEG * csin(2.0 * q);
        p.root.x += 3.0 * csin(3.0 * q);
        p.root.squash = 1.0 + 0.05 * csin(2.0 * q);
        p.pelvis.y += 1.2 * csin(2.0 * q);
        p.chest.y += 1.8 * csin(2.0 * q - 0.10);
        p.head.y += 2.0 * csin(2.0 * q - 0.15);
    }
    p.head.roll += 8.0 * DEG * csin(4.0 * q);
    p.eyes.open = 1.0;
    p.eyes.dizzy = 1.0;
    p.eyes.phase = if q < 0.92 { 3.0 * q * TAU } else { 0.0 };
    p.fx.stars = 1.0;
    p.fx.phase = if q < 0.95 { frac(q * 3.0) } else { 0.0 };
    p.shadow.scale = if bounce {
        1.02 - 0.10 * (PI * q).sin()
    } else {
        0.94
    };
    p
}

pub fn pose_floater_roll(stance: WalkStance, q: f64) -> CatPose {
    let bounce = matches!(stance, WalkStance::Bounce);
    let mut p = base_floater(stance);
    p.root.pivot_y = if bounce { 13.0 } else { 18.0 };
    p.root.pitch = TAU * q;
    if bounce {
        let hop = (PI * q).sin();
        p.root.y = 4.2 * hop;
        p.root.x += 1.2 * csin(q);
        p.root.squash = 1.0 + 0.06 * csin(2.0 * q);
        p.pelvis.y += 0.8 * hop;
        p.chest.y += 1.2 * hop;
        p.head.y += 1.4 * hop;
    } else {
        p.root.y += 1.0 + 1.8 * csin(q);
        p.root.roll += 3.0 * DEG * csin(q);
        p.root.squash = 1.0 + 0.04 * csin(2.0 * q);
        p.pelvis.y += 0.7 * csin(q);
        p.chest.y += 1.0 * csin(q - 0.06);
        p.head.y += 1.2 * csin(q - 0.10);
    }
    p.head.pitch += 4.0 * DEG * csin(2.0 * q);
    p.eyes.open = 0.95;
    p.eyes.happy = 0.35;
    p.shadow.scale = if bounce {
        1.02 - 0.06 * (PI * q).sin()
    } else {
        0.96
    };
    p
}

/// Evaluates any of the 16 Floater clips for the requested stance and heading.
pub fn eval_floater_clip(stance: WalkStance, clip: ClipId, q: f64, yaw: f64) -> CatPose {
    match clip {
        ClipId::Idle => pose_floater_idle(stance, q),
        ClipId::Walk => {
            if matches!(stance, WalkStance::Bounce) {
                pose_floater_walk_bounce(q)
            } else {
                pose_floater_walk_float(q)
            }
        }
        ClipId::Run => {
            if matches!(stance, WalkStance::Bounce) {
                pose_floater_run_bounce(q)
            } else {
                pose_floater_run_float(q)
            }
        }
        ClipId::Sit => pose_floater_sit(stance, q),
        ClipId::Loading => pose_floater_loading(stance, q),
        ClipId::LieDown => pose_floater_lie_down(stance, q),
        ClipId::Sleep => pose_floater_sleep(stance, q),
        ClipId::Wake => pose_floater_wake(stance, q),
        ClipId::PawLeft => floater_paw_pose(stance, q, yaw, 1.0, false),
        ClipId::PawRight => floater_paw_pose(stance, q, yaw, -1.0, false),
        ClipId::PawBoth => floater_paw_pose(stance, q, yaw, 0.0, true),
        ClipId::SpinFall => pose_floater_spin_fall(stance, q),
        ClipId::Purr360 => pose_floater_purr360(stance, q),
        ClipId::Stretch => pose_floater_stretch(stance, q),
        ClipId::Meow => pose_floater_meow(stance, q),
        ClipId::Roll => pose_floater_roll(stance, q),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_16_floater_clips_are_finite_for_both_stances() {
        for stance in [WalkStance::Float, WalkStance::Bounce] {
            for clip in ClipId::ALL {
                for step in 0..=40 {
                    let q = step as f64 / 40.0;
                    let pose = eval_floater_clip(stance, clip, q, -38.0 * DEG);
                    for (ch, value) in pose.to_array().iter().enumerate() {
                        assert!(
                            value.is_finite(),
                            "non-finite Floater channel {ch} in {clip:?} ({stance:?}) at q={q}: {value}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn float_idle_hovers_and_bounce_walk_hops_with_squash_and_stretch() {
        for step in 0..=40 {
            let q = step as f64 / 40.0;
            let idle = pose_floater_idle_float(q);
            assert!(idle.root.y > 5.0, "Float Idle dipped too low at q={q}");
        }

        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut min_squash = f64::INFINITY;
        let mut max_squash = f64::NEG_INFINITY;
        for step in 0..=100 {
            let q = step as f64 / 100.0;
            let pose = pose_floater_walk_bounce(q);
            min_y = min_y.min(pose.root.y);
            max_y = max_y.max(pose.root.y);
            min_squash = min_squash.min(pose.root.squash);
            max_squash = max_squash.max(pose.root.squash);
        }
        assert!(min_y < 0.05, "Bounce Walk never touched the ground");
        assert!(max_y > 12.0, "Bounce Walk peak hop too low: {max_y}");
        assert!(
            min_squash < 0.90,
            "Bounce Walk lacks grounded squish: {min_squash}"
        );
        assert!(
            max_squash > 1.10,
            "Bounce Walk lacks takeoff stretch: {max_squash}"
        );
    }

    #[test]
    fn floater_sleep_clips_close_eyes_and_show_zzz() {
        for stance in [WalkStance::Float, WalkStance::Bounce] {
            let pose = pose_floater_sleep(stance, 0.25);
            assert_eq!(pose.eyes.open, 0.0);
            assert_eq!(pose.fx.zzz, 1.0);
        }

        let melted = pose_floater_sleep(WalkStance::Bounce, 0.25);
        assert_eq!(melted.root.y, 0.0);
        assert!(melted.root.squash < 0.9);

        let dozing = pose_floater_sleep(WalkStance::Float, 0.25);
        assert!(dozing.root.y < FLOATER_FLOAT_IDLE_Y);
        assert!(
            dozing.root.squash > 0.9,
            "hovering sleep should keep its shape"
        );
    }
}
