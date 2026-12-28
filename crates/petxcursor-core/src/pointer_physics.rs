use crate::config::PointerStyle;
use crate::Vec2;

const YARN_TAIL_REST: Vec2 = Vec2::new(13.5, 5.5);
const YARN_PRESS_SQUISH: Vec2 = Vec2::new(1.03, 0.96);
const YARN_CAT_PRESS_SQUISH: Vec2 = Vec2::new(1.045, 0.94);
/// Orthonormal 3x3 resting orientation showing three interlocking yarn bundles.
pub const YARN_REST_MATRIX: [f32; 9] = [0.8, 0.36, 0.48, -0.6, 0.48, 0.64, 0.0, -0.8, 0.6];
const VELOCITY_LIMIT: f32 = 2500.0;
const VELOCITY_STOP: f32 = 2.0;

/// Render-ready micro-physics state for the selected custom pointer style.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerPhysicsSnapshot {
    /// Uniform press scale (`1.0` at rest).
    pub press_scale: f32,
    /// Per-axis scale multipliers `(sx, sy)`, `(1.0, 1.0)` at rest.
    pub squish: Vec2,
    /// Smoothed logical cursor velocity in px/s.
    pub velocity: Vec2,
    /// Release pulse in `0.0..=1.0`, decaying over ~0.18s.
    pub release_pulse: f32,
    /// Laser click energy in `0.0..=1.0`.
    pub click_energy: f32,
    /// Row-major 3x3 orthonormal orientation matrix for true 3D spherical yarn rolling.
    pub yarn_matrix: [f32; 9],
    /// Yarn tail endpoint relative to the ball center in logical pixels.
    pub tail_offset: Vec2,
    /// Bone tilt offset from its resting `-22°` angle in radians.
    pub bone_tilt: f32,
}

impl Default for PointerPhysicsSnapshot {
    fn default() -> Self {
        Self {
            press_scale: 1.0,
            squish: Vec2::new(1.0, 1.0),
            velocity: Vec2::ZERO,
            release_pulse: 0.0,
            click_energy: 0.0,
            yarn_matrix: YARN_REST_MATRIX,
            tail_offset: YARN_TAIL_REST,
            bone_tilt: 0.0,
        }
    }
}

/// Fixed-substep spring state shared by all pointer styles.
#[derive(Debug, Clone)]
pub struct PointerPhysics {
    style: PointerStyle,
    last_pos: Vec2,
    initialized: bool,
    left_down: bool,
    velocity: Vec2,
    press_scale: f32,
    press_velocity: f32,
    squish: Vec2,
    squish_velocity: Vec2,
    release_pulse: f32,
    click_energy: f32,
    yarn_matrix: [f32; 9],
    tail_offset: Vec2,
    tail_velocity: Vec2,
    bone_tilt: f32,
    bone_velocity: f32,
    cat_pressing: bool,
    yarn_spin_velocity: Vec2,
    slide_phase: f32,
}

impl Default for PointerPhysics {
    fn default() -> Self {
        Self::new()
    }
}

impl PointerPhysics {
    pub fn new() -> Self {
        Self {
            style: PointerStyle::System,
            last_pos: Vec2::ZERO,
            initialized: false,
            left_down: false,
            velocity: Vec2::ZERO,
            press_scale: 1.0,
            press_velocity: 0.0,
            squish: Vec2::new(1.0, 1.0),
            squish_velocity: Vec2::ZERO,
            release_pulse: 0.0,
            click_energy: 0.0,
            yarn_matrix: YARN_REST_MATRIX,
            tail_offset: YARN_TAIL_REST,
            tail_velocity: Vec2::ZERO,
            bone_tilt: 0.0,
            bone_velocity: 0.0,
            cat_pressing: false,
            yarn_spin_velocity: Vec2::ZERO,
            slide_phase: 0.0,
        }
    }

    pub fn reset(&mut self, pos: Vec2) {
        self.last_pos = if pos.is_finite() { pos } else { Vec2::ZERO };
        self.initialized = true;
        self.left_down = false;
        self.velocity = Vec2::ZERO;
        self.press_scale = 1.0;
        self.press_velocity = 0.0;
        self.squish = Vec2::new(1.0, 1.0);
        self.squish_velocity = Vec2::ZERO;
        self.release_pulse = 0.0;
        self.click_energy = 0.0;
        self.yarn_matrix = YARN_REST_MATRIX;
        self.tail_offset = YARN_TAIL_REST;
        self.tail_velocity = Vec2::ZERO;
        self.bone_tilt = 0.0;
        self.bone_velocity = 0.0;
        self.cat_pressing = false;
        self.yarn_spin_velocity = Vec2::ZERO;
        self.slide_phase = 0.0;
    }

    pub fn set_cat_pressing(&mut self, pressing: bool) {
        self.cat_pressing = pressing;
    }

    pub fn on_paw_hit(&mut self, style: PointerStyle, swat_dir: Vec2) {
        if style != self.style {
            return;
        }
        let dir = if swat_dir.is_finite() && swat_dir.length_sq() > 1e-4 {
            swat_dir.normalized_or_zero()
        } else {
            Vec2::new(1.0, 0.0)
        };
        let dir_x = if dir.x.abs() > 0.05 {
            dir.x.signum()
        } else {
            1.0
        };
        match style {
            PointerStyle::YarnBall => {
                self.squish_velocity.x += 1.6;
                self.squish_velocity.y -= 2.0;
                self.yarn_spin_velocity = self.yarn_spin_velocity + dir * 75.0;
                let spin_len = self.yarn_spin_velocity.length();
                if spin_len > 140.0 {
                    self.yarn_spin_velocity = self.yarn_spin_velocity * (140.0 / spin_len);
                }
                self.tail_velocity = self.tail_velocity - dir * 16.0 - Vec2::new(0.0, 6.0);
            }
            PointerStyle::Bone => {
                self.bone_velocity = (self.bone_velocity + dir_x * 9.0).clamp(-16.0, 16.0);
                self.press_velocity -= 2.6;
            }
            PointerStyle::LaserDot => {
                self.click_energy = self.click_energy.max(0.85);
            }
            PointerStyle::SoftDot => {
                self.release_pulse = self.release_pulse.max(0.65);
            }
            PointerStyle::System => {}
        }
    }

    pub fn snapshot(&self) -> PointerPhysicsSnapshot {
        PointerPhysicsSnapshot {
            press_scale: self.press_scale,
            squish: self.squish,
            velocity: self.velocity,
            release_pulse: self.release_pulse,
            click_energy: self.click_energy,
            yarn_matrix: self.yarn_matrix,
            tail_offset: self.tail_offset,
            bone_tilt: self.bone_tilt,
        }
    }

    pub fn is_active(&self) -> bool {
        if self.velocity.length_sq() > 0.0 {
            return true;
        }
        match self.style {
            PointerStyle::System => false,
            PointerStyle::SoftDot => {
                let press_target = if self.left_down { 0.84 } else { 1.0 };
                (self.press_scale - press_target).abs() > 1e-4
                    || self.press_velocity.abs() > 1e-4
                    || self.release_pulse > 1e-4
            }
            PointerStyle::LaserDot => {
                let click_target = if self.left_down { 1.0 } else { 0.0 };
                let press_target = if self.left_down { 0.90 } else { 1.0 };
                (self.click_energy - click_target).abs() > 1e-4
                    || (self.press_scale - press_target).abs() > 1e-4
                    || self.press_velocity.abs() > 1e-4
            }
            PointerStyle::YarnBall => {
                let squish_target = if self.cat_pressing {
                    YARN_CAT_PRESS_SQUISH
                } else if self.left_down {
                    YARN_PRESS_SQUISH
                } else {
                    Vec2::new(1.0, 1.0)
                };
                (self.squish - squish_target).length_sq() > 1e-8
                    || self.squish_velocity.length_sq() > 1e-8
                    || (self.tail_offset - YARN_TAIL_REST).length_sq() > 1e-8
                    || self.tail_velocity.length_sq() > 1e-8
                    || self.yarn_spin_velocity.length_sq() > 1e-4
            }
            PointerStyle::Bone => {
                let press_target = if self.cat_pressing {
                    0.89
                } else if self.left_down {
                    0.88
                } else {
                    1.0
                };
                (self.press_scale - press_target).abs() > 1e-4
                    || self.press_velocity.abs() > 1e-4
                    || self.bone_tilt.abs() > 1e-4
                    || self.bone_velocity.abs() > 1e-4
            }
        }
    }

    pub fn update(
        &mut self,
        style: PointerStyle,
        pos: Vec2,
        left_down: bool,
        scale: f32,
        raw_dt: f32,
    ) -> PointerPhysicsSnapshot {
        let dt = if raw_dt.is_finite() && raw_dt > 0.0 {
            raw_dt.min(0.05)
        } else {
            0.0
        };
        let pos = if pos.is_finite() { pos } else { self.last_pos };
        let scale = if scale.is_finite() {
            scale.clamp(0.70, 1.60)
        } else {
            1.0
        };

        if !self.initialized {
            self.style = style;
            self.reset(pos);
        } else if self.style != style {
            let previous_pos = self.last_pos;
            self.style = style;
            self.reset(previous_pos);
        }

        let delta = pos - self.last_pos;
        let just_pressed = left_down && !self.left_down;
        let just_released = !left_down && self.left_down;
        self.left_down = left_down;

        if dt > 0.0 {
            let raw_velocity = delta * (1.0 / dt);
            let speed = raw_velocity.length();
            let clamped = if speed > VELOCITY_LIMIT {
                raw_velocity * (VELOCITY_LIMIT / speed)
            } else {
                raw_velocity
            };
            let alpha = 1.0 - (-dt / 0.032).exp();
            self.velocity = self.velocity + (clamped - self.velocity) * alpha;
            if self.velocity.length() < VELOCITY_STOP {
                self.velocity = Vec2::ZERO;
            }
        }

        if style == PointerStyle::SoftDot && just_released {
            self.release_pulse = 1.0;
        } else if self.release_pulse > 0.0 {
            self.release_pulse = (self.release_pulse - dt / 0.18).max(0.0);
            if self.release_pulse < 1e-3 {
                self.release_pulse = 0.0;
            }
        }

        match style {
            PointerStyle::System => {}
            PointerStyle::SoftDot => {
                let target = if left_down { 0.84 } else { 1.0 };
                let damping = if left_down { 46.0 } else { 30.0 };
                spring_scalar(
                    &mut self.press_scale,
                    &mut self.press_velocity,
                    target,
                    1400.0,
                    damping,
                    dt,
                );
                if (self.press_scale - target).abs() < 0.004 && self.press_velocity.abs() < 0.35 {
                    self.press_scale = target;
                    self.press_velocity = 0.0;
                }
            }
            PointerStyle::LaserDot => {
                if just_pressed {
                    self.click_energy = self.click_energy.max(0.10);
                }
                let target = if left_down { 1.0 } else { 0.0 };
                let tau = if left_down { 0.025 } else { 0.038 };
                let alpha = 1.0 - (-dt / tau).exp();
                self.click_energy += (target - self.click_energy) * alpha;
                if (self.click_energy - target).abs() < 0.002 {
                    self.click_energy = target;
                }

                let press_target = if left_down { 0.90 } else { 1.0 };
                spring_scalar(
                    &mut self.press_scale,
                    &mut self.press_velocity,
                    press_target,
                    1500.0,
                    64.0,
                    dt,
                );
                if (self.press_scale - press_target).abs() < 0.001
                    && self.press_velocity.abs() < 0.01
                {
                    self.press_scale = press_target;
                    self.press_velocity = 0.0;
                }
            }
            PointerStyle::YarnBall => {
                if dt > 0.0 {
                    let radius = (8.8 * scale).max(4.0);
                    let roll_mult = if self.cat_pressing { 1.18 } else { 1.0 };
                    let travel = delta * roll_mult + self.yarn_spin_velocity * dt;
                    roll_yarn_matrix(&mut self.yarn_matrix, travel.x, travel.y, radius);
                    self.yarn_spin_velocity = self.yarn_spin_velocity * (-dt / 0.14).exp();
                    if self.yarn_spin_velocity.length() < 0.5 {
                        self.yarn_spin_velocity = Vec2::ZERO;
                    }
                }

                let squish_target = if self.cat_pressing {
                    YARN_CAT_PRESS_SQUISH
                } else if left_down {
                    YARN_PRESS_SQUISH
                } else {
                    Vec2::new(1.0, 1.0)
                };
                spring_vec2(
                    &mut self.squish,
                    &mut self.squish_velocity,
                    squish_target,
                    1200.0,
                    64.0,
                    dt,
                );
                if (self.squish - squish_target).length() < 0.001
                    && self.squish_velocity.length() < 0.01
                {
                    self.squish = squish_target;
                    self.squish_velocity = Vec2::ZERO;
                }

                let mut velocity_trail = self.velocity * 0.010;
                let trail_len = velocity_trail.length();
                if trail_len > 14.0 {
                    velocity_trail = velocity_trail * (14.0 / trail_len);
                }
                let tail_target = YARN_TAIL_REST - velocity_trail;
                spring_vec2(
                    &mut self.tail_offset,
                    &mut self.tail_velocity,
                    tail_target,
                    1600.0,
                    80.0,
                    dt,
                );
                if self.velocity == Vec2::ZERO
                    && (self.tail_offset - YARN_TAIL_REST).length() < 0.05
                    && self.tail_velocity.length() < 2.0
                {
                    self.tail_offset = YARN_TAIL_REST;
                    self.tail_velocity = Vec2::ZERO;
                }
            }
            PointerStyle::Bone => {
                let press_target = if self.cat_pressing {
                    0.89
                } else if left_down {
                    0.88
                } else {
                    1.0
                };
                spring_scalar(
                    &mut self.press_scale,
                    &mut self.press_velocity,
                    press_target,
                    1500.0,
                    54.0,
                    dt,
                );
                if (self.press_scale - press_target).abs() < 0.001
                    && self.press_velocity.abs() < 0.01
                {
                    self.press_scale = press_target;
                    self.press_velocity = 0.0;
                }

                if just_pressed {
                    self.bone_tilt += 0.22;
                }
                let drag_chatter = if self.cat_pressing && self.velocity.length() > 35.0 {
                    self.slide_phase += dt * 28.0;
                    0.045 * self.slide_phase.sin()
                } else {
                    self.slide_phase = 0.0;
                    0.0
                };
                let target_tilt = (self.velocity.x * 0.00038 - self.velocity.y * 0.00014)
                    .clamp(-0.45, 0.45)
                    + drag_chatter;
                spring_scalar(
                    &mut self.bone_tilt,
                    &mut self.bone_velocity,
                    target_tilt,
                    240.0,
                    18.0,
                    dt,
                );
                self.bone_tilt = self.bone_tilt.clamp(-0.85, 0.85);
                if self.velocity == Vec2::ZERO
                    && self.bone_tilt.abs() < 0.025
                    && self.bone_velocity.abs() < 0.7
                {
                    self.bone_tilt = 0.0;
                    self.bone_velocity = 0.0;
                    self.slide_phase = 0.0;
                }
            }
        }

        self.last_pos = pos;
        self.snapshot()
    }
}

fn spring_scalar(value: &mut f32, velocity: &mut f32, target: f32, k: f32, c: f32, dt: f32) {
    if dt <= 0.0 {
        return;
    }
    let steps = ((dt / 0.004).ceil() as usize).max(1);
    let h = dt / steps as f32;
    for _ in 0..steps {
        let acceleration = -k * (*value - target) - c * *velocity;
        *velocity += acceleration * h;
        *value += *velocity * h;
    }
}

fn spring_vec2(value: &mut Vec2, velocity: &mut Vec2, target: Vec2, k: f32, c: f32, dt: f32) {
    if dt <= 0.0 {
        return;
    }
    let steps = ((dt / 0.004).ceil() as usize).max(1);
    let h = dt / steps as f32;
    for _ in 0..steps {
        let acceleration = Vec2::new(
            -k * (value.x - target.x) - c * velocity.x,
            -k * (value.y - target.y) - c * velocity.y,
        );
        *velocity = *velocity + acceleration * h;
        *value = *value + *velocity * h;
    }
}

/// Applies true 3D spherical rolling for screen displacement `(dx, dy)` in `+X` right,
/// `+Y` down, `+Z` out-of-screen coordinates, then re-orthonormalizes to prevent drift.
fn roll_yarn_matrix(m: &mut [f32; 9], dx: f32, dy: f32, radius: f32) {
    let dist = dx.hypot(dy);
    if !dist.is_finite() || dist < 1e-4 || !radius.is_finite() || radius <= 0.0 {
        return;
    }
    let angle = dist / radius;
    let ux = -dy / dist;
    let uy = dx / dist;
    let (s, c) = angle.sin_cos();
    let k = 1.0 - c;
    let rot = [
        k * ux * ux + c,
        k * ux * uy,
        s * uy,
        k * ux * uy,
        k * uy * uy + c,
        -s * ux,
        -s * uy,
        s * ux,
        c,
    ];
    let prev = *m;
    for r in 0..3 {
        for col in 0..3 {
            m[r * 3 + col] = rot[r * 3] * prev[col]
                + rot[r * 3 + 1] * prev[3 + col]
                + rot[r * 3 + 2] * prev[6 + col];
        }
    }
    orthonormalize_3x3(m);
}

fn orthonormalize_3x3(m: &mut [f32; 9]) {
    let r0 = [m[0], m[1], m[2]];
    let len0 = (r0[0] * r0[0] + r0[1] * r0[1] + r0[2] * r0[2]).sqrt();
    if !len0.is_finite() || len0 < 1e-5 {
        *m = YARN_REST_MATRIX;
        return;
    }
    let u0 = [r0[0] / len0, r0[1] / len0, r0[2] / len0];

    let r1 = [m[3], m[4], m[5]];
    let dot01 = r1[0] * u0[0] + r1[1] * u0[1] + r1[2] * u0[2];
    let o1 = [
        r1[0] - dot01 * u0[0],
        r1[1] - dot01 * u0[1],
        r1[2] - dot01 * u0[2],
    ];
    let len1 = (o1[0] * o1[0] + o1[1] * o1[1] + o1[2] * o1[2]).sqrt();
    if !len1.is_finite() || len1 < 1e-5 {
        *m = YARN_REST_MATRIX;
        return;
    }
    let u1 = [o1[0] / len1, o1[1] / len1, o1[2] / len1];

    // Cross product u0 x u1 guarantees right-handed det = +1.
    let u2 = [
        u0[1] * u1[2] - u0[2] * u1[1],
        u0[2] * u1[0] - u0[0] * u1[2],
        u0[0] * u1[1] - u0[1] * u1[0],
    ];
    *m = [
        u0[0], u0[1], u0[2], u1[0], u1[1], u1[2], u2[0], u2[1], u2[2],
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    fn equilibrium_snapshot(snapshot: PointerPhysicsSnapshot) {
        assert_eq!(snapshot.press_scale, 1.0);
        assert_eq!(snapshot.squish, Vec2::new(1.0, 1.0));
        assert_eq!(snapshot.velocity, Vec2::ZERO);
        assert_eq!(snapshot.release_pulse, 0.0);
        assert_eq!(snapshot.click_energy, 0.0);
        assert_eq!(snapshot.tail_offset, YARN_TAIL_REST);
        assert_eq!(snapshot.bone_tilt, 0.0);
    }

    #[test]
    fn all_custom_styles_settle_to_exact_equilibrium_and_become_inactive() {
        for style in [
            PointerStyle::SoftDot,
            PointerStyle::LaserDot,
            PointerStyle::YarnBall,
            PointerStyle::Bone,
        ] {
            let mut physics = PointerPhysics::new();
            physics.reset(Vec2::new(100.0, 100.0));
            let mut pos = 100.0;
            for _ in 0..8 {
                pos += 12.0;
                physics.update(
                    style,
                    Vec2::new(pos, 100.0 + pos * 0.15),
                    true,
                    1.0,
                    1.0 / 60.0,
                );
            }
            for _ in 0..15 {
                physics.update(
                    style,
                    Vec2::new(pos, 100.0 + pos * 0.15),
                    false,
                    1.0,
                    1.0 / 60.0,
                );
            }
            equilibrium_snapshot(physics.snapshot());
            assert!(!physics.is_active(), "style {style:?} failed to settle");
        }
    }

    #[test]
    fn held_press_becomes_inactive_once_the_active_spring_reaches_target() {
        for (style, frames) in [
            (PointerStyle::SoftDot, 36),
            (PointerStyle::LaserDot, 36),
            (PointerStyle::YarnBall, 30),
            (PointerStyle::Bone, 36),
        ] {
            let mut physics = PointerPhysics::new();
            let pos = Vec2::new(100.0, 100.0);
            physics.reset(pos);
            for _ in 0..frames {
                physics.update(style, pos, true, 1.0, 1.0 / 60.0);
            }
            assert!(
                !physics.is_active(),
                "held {style:?} should stop redrawing after reaching its pressed equilibrium"
            );
        }
    }

    #[test]
    fn yarn_ball_rolls_in_true_3d_across_all_directions_and_stays_orthonormal() {
        let front_after_roll = |dx: f32, dy: f32| -> [f32; 3] {
            let mut m = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
            roll_yarn_matrix(&mut m, dx, dy, 8.8);
            // Image of the front pole (0, 0, 1) is the third column of m.
            [m[2], m[5], m[8]]
        };

        let right = front_after_roll(4.0, 0.0);
        assert!(right[0] > 0.3 && right[1].abs() < 1e-5, "right={right:?}");

        let left = front_after_roll(-4.0, 0.0);
        assert!(left[0] < -0.3 && left[1].abs() < 1e-5, "left={left:?}");

        let down = front_after_roll(0.0, 4.0);
        assert!(down[1] > 0.3 && down[0].abs() < 1e-5, "down={down:?}");

        let up = front_after_roll(0.0, -4.0);
        assert!(up[1] < -0.3 && up[0].abs() < 1e-5, "up={up:?}");

        let diag = front_after_roll(3.0, -3.0);
        assert!(
            diag[0] > 0.25 && diag[1] < -0.25 && (diag[0] + diag[1]).abs() < 1e-5,
            "diag={diag:?}"
        );

        let mut physics = PointerPhysics::new();
        physics.reset(Vec2::new(100.0, 100.0));
        let mut p = Vec2::new(100.0, 100.0);
        for i in 0..200 {
            let a = (i as f32) * 0.23;
            p = p + Vec2::new(a.cos() * 5.0, a.sin() * 5.0);
            physics.update(PointerStyle::YarnBall, p, false, 1.0, 1.0 / 60.0);
        }
        let m = physics.snapshot().yarn_matrix;
        for row in 0..3 {
            let norm = m[row * 3].powi(2) + m[row * 3 + 1].powi(2) + m[row * 3 + 2].powi(2);
            assert!((norm - 1.0).abs() < 1e-4, "row {row} norm={norm}");
        }
        let dot01 = m[0] * m[3] + m[1] * m[4] + m[2] * m[5];
        let dot02 = m[0] * m[6] + m[1] * m[7] + m[2] * m[8];
        let dot12 = m[3] * m[6] + m[4] * m[7] + m[5] * m[8];
        assert!(dot01.abs() < 1e-4 && dot02.abs() < 1e-4 && dot12.abs() < 1e-4);
    }

    #[test]
    fn bone_tilt_reacts_to_motion_and_left_press_impulse() {
        let mut physics = PointerPhysics::new();
        physics.reset(Vec2::ZERO);
        let mut snapshot = physics.snapshot();
        for step in 1..=12 {
            snapshot = physics.update(
                PointerStyle::Bone,
                Vec2::new(step as f32 * 12.0, 0.0),
                false,
                1.0,
                1.0 / 60.0,
            );
        }
        assert!(snapshot.velocity.x > 0.0);
        assert!(snapshot.bone_tilt > 0.0);
        assert!(snapshot.bone_tilt <= 0.45);

        physics.reset(Vec2::new(200.0, 100.0));
        physics.update(PointerStyle::Bone, Vec2::new(200.0, 100.0), false, 1.0, 0.0);
        let pressed = physics.update(
            PointerStyle::Bone,
            Vec2::new(200.0, 100.0),
            true,
            1.0,
            1.0 / 60.0,
        );
        assert!(pressed.bone_tilt >= 0.20);
        assert!(physics.is_active());
        let mut held = pressed;
        for _ in 0..10 {
            held = physics.update(
                PointerStyle::Bone,
                Vec2::new(200.0, 100.0),
                true,
                1.0,
                1.0 / 60.0,
            );
        }
        assert!(
            (held.press_scale - 0.88).abs() < 0.04,
            "held press_scale={}",
            held.press_scale
        );
    }

    #[test]
    fn soft_dot_press_release_pulses_and_rebounds_with_subtle_overshoot() {
        let mut physics = PointerPhysics::new();
        physics.reset(Vec2::new(50.0, 50.0));
        let mut pressed = physics.snapshot();
        for _ in 0..10 {
            pressed = physics.update(
                PointerStyle::SoftDot,
                Vec2::new(50.0, 50.0),
                true,
                1.0,
                1.0 / 60.0,
            );
        }
        assert!(pressed.press_scale < 0.90);
        assert_eq!(pressed.release_pulse, 0.0);

        let released = physics.update(
            PointerStyle::SoftDot,
            Vec2::new(50.0, 50.0),
            false,
            1.0,
            1.0 / 60.0,
        );
        assert!(released.release_pulse > 0.9);

        let mut max_scale = released.press_scale;
        let mut pulse = released.release_pulse;
        for _ in 0..24 {
            let snap = physics.update(
                PointerStyle::SoftDot,
                Vec2::new(50.0, 50.0),
                false,
                1.0,
                1.0 / 60.0,
            );
            max_scale = max_scale.max(snap.press_scale);
            assert!(snap.release_pulse <= pulse);
            pulse = snap.release_pulse;
        }
        assert!(max_scale > 1.01 && max_scale < 1.07);
        assert_eq!(pulse, 0.0);
        assert_eq!(physics.snapshot().press_scale, 1.0);
        assert!(!physics.is_active());
    }

    #[test]
    fn laser_dot_click_energy_ramps_fast_and_decays_cleanly() {
        let mut physics = PointerPhysics::new();
        physics.reset(Vec2::new(50.0, 50.0));
        let mut pressed = physics.snapshot();
        for _ in 0..8 {
            pressed = physics.update(
                PointerStyle::LaserDot,
                Vec2::new(50.0, 50.0),
                true,
                1.0,
                1.0 / 60.0,
            );
        }
        assert!(pressed.click_energy > 0.9);
        assert!(pressed.press_scale < 0.93 && pressed.press_scale > 0.86);

        let released = physics.update(
            PointerStyle::LaserDot,
            Vec2::new(50.0, 50.0),
            false,
            1.0,
            1.0 / 60.0,
        );
        assert!(released.click_energy > 0.5 && released.click_energy < pressed.click_energy);
        assert!(released.press_scale > pressed.press_scale);
        for _ in 0..24 {
            physics.update(
                PointerStyle::LaserDot,
                Vec2::new(50.0, 50.0),
                false,
                1.0,
                1.0 / 60.0,
            );
        }
        assert_eq!(physics.snapshot().press_scale, 1.0);
        assert_eq!(physics.snapshot().click_energy, 0.0);
        assert!(!physics.is_active());
    }

    #[test]
    fn paw_hit_impulses_are_style_specific_and_settle_to_exact_equilibrium() {
        let pos = Vec2::new(100.0, 100.0);

        let mut yarn = PointerPhysics::new();
        yarn.reset(pos);
        yarn.update(PointerStyle::YarnBall, pos, false, 1.0, 0.0);
        yarn.on_paw_hit(PointerStyle::Bone, Vec2::new(-1.0, 0.0));
        assert_eq!(yarn.yarn_spin_velocity, Vec2::ZERO);
        yarn.on_paw_hit(PointerStyle::YarnBall, Vec2::new(-1.0, -1.0));
        assert!(yarn.yarn_spin_velocity.x < -40.0 && yarn.yarn_spin_velocity.y < -40.0);
        assert!(yarn.squish_velocity.y < -1.5);
        assert!(yarn.tail_velocity.x > 10.0);

        let mut bone = PointerPhysics::new();
        bone.reset(pos);
        bone.update(PointerStyle::Bone, pos, false, 1.0, 0.0);
        bone.on_paw_hit(PointerStyle::Bone, Vec2::new(-1.0, 0.0));
        assert!(bone.bone_velocity < -8.0);
        assert!(bone.press_velocity < -2.5);

        let mut laser = PointerPhysics::new();
        laser.reset(pos);
        laser.update(PointerStyle::LaserDot, pos, false, 1.0, 0.0);
        laser.on_paw_hit(PointerStyle::LaserDot, Vec2::new(1.0, 0.0));
        assert!(laser.click_energy >= 0.85);

        let mut soft = PointerPhysics::new();
        soft.reset(pos);
        soft.update(PointerStyle::SoftDot, pos, false, 1.0, 0.0);
        soft.on_paw_hit(PointerStyle::SoftDot, Vec2::new(1.0, 0.0));
        assert!(soft.release_pulse >= 0.65);

        let mut system = PointerPhysics::new();
        system.reset(pos);
        system.update(PointerStyle::System, pos, false, 1.0, 0.0);
        let before = system.snapshot();
        system.on_paw_hit(PointerStyle::System, Vec2::new(1.0, 0.0));
        assert_eq!(system.snapshot(), before);
        assert!(!system.is_active());

        for (physics, style) in [
            (&mut yarn, PointerStyle::YarnBall),
            (&mut bone, PointerStyle::Bone),
            (&mut laser, PointerStyle::LaserDot),
            (&mut soft, PointerStyle::SoftDot),
        ] {
            let mut last = physics.snapshot();
            for _ in 0..600 {
                last = physics.update(style, pos, false, 1.0, 1.0 / 60.0);
                if !physics.is_active() {
                    break;
                }
            }
            assert!(!physics.is_active(), "{style:?} did not become inactive");
            equilibrium_snapshot(last);
        }
    }

    #[test]
    fn cat_pressing_deepens_yarn_squish_and_release_settles_cleanly() {
        let pos = Vec2::new(100.0, 100.0);
        let mut physics = PointerPhysics::new();
        physics.reset(pos);
        physics.update(PointerStyle::YarnBall, pos, false, 1.0, 0.0);
        physics.set_cat_pressing(true);

        let mut pressed = physics.snapshot();
        for _ in 0..45 {
            pressed = physics.update(PointerStyle::YarnBall, pos, false, 1.0, 1.0 / 60.0);
        }
        assert_eq!(pressed.squish, YARN_CAT_PRESS_SQUISH);
        assert!(!physics.is_active());

        physics.set_cat_pressing(false);
        assert!(physics.is_active());
        let mut released = physics.snapshot();
        for _ in 0..240 {
            released = physics.update(PointerStyle::YarnBall, pos, false, 1.0, 1.0 / 60.0);
            if !physics.is_active() {
                break;
            }
        }
        assert!(!physics.is_active());
        equilibrium_snapshot(released);
    }
}
