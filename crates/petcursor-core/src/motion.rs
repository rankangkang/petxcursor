use crate::{wrap_angle, Direction8, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Tuning parameters for pet following dynamics and shake detection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionConfig {
    /// Desired resting distance between pet anchor and cursor hotspot (logical px).
    pub paw_reach: f32,
    /// Speed threshold (px/s) above which the pet enters Walk.
    pub walk_speed_threshold: f32,
    /// Speed threshold (px/s) above which the pet enters Run.
    pub run_speed_threshold: f32,
    /// Exponential smoothing rate (1/s) for following target anchor.
    pub follow_stiffness: f32,
    /// Exponential smoothing rate (1/s) for leash facing-angle steering.
    pub turn_stiffness: f32,
    /// Maximum chase speed cap (px/s) to avoid teleporting spikes.
    pub max_speed: f32,
    /// Rolling time window (seconds) used to count rapid cursor reversals.
    pub shake_window_secs: f32,
    /// Minimum direction reversals within the window for a gentle shake (`purr`).
    pub gentle_shake_reversals: usize,
    /// Minimum average cursor speed (px/s) for a gentle shake.
    pub gentle_shake_min_speed: f32,
    /// Minimum direction reversals within the window for a vigorous shake (`fall`).
    pub vigorous_shake_reversals: usize,
    /// Minimum average cursor speed (px/s) for a vigorous shake.
    pub vigorous_shake_min_speed: f32,
    /// Cooldown (seconds) after emitting a shake event.
    pub shake_cooldown_secs: f32,
}

impl Default for MotionConfig {
    fn default() -> Self {
        Self {
            paw_reach: 24.0,
            walk_speed_threshold: 24.0,
            run_speed_threshold: 220.0,
            follow_stiffness: 11.0,
            turn_stiffness: 14.0,
            max_speed: 2200.0,
            shake_window_secs: 0.55,
            gentle_shake_reversals: 3,
            gentle_shake_min_speed: 320.0,
            vigorous_shake_reversals: 5,
            vigorous_shake_min_speed: 900.0,
            shake_cooldown_secs: 1.2,
        }
    }
}

/// Discretized movement speed regime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpeedClass {
    #[default]
    Still,
    Walk,
    Run,
}

/// Cursor shake gesture classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ShakeKind {
    #[default]
    None,
    Gentle,
    Vigorous,
}

#[derive(Debug, Clone, Copy)]
struct ReversalSample {
    time: f32,
    speed: f32,
}

/// Snapshot produced on each motion update step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionStep {
    pub pet_pos: Vec2,
    pub pet_vel: Vec2,
    pub cursor_pos: Vec2,
    pub cursor_vel: Vec2,
    pub facing_angle: f32,
    pub facing_dir: Direction8,
    pub facing_left: bool,
    pub speed_class: SpeedClass,
    pub shake: ShakeKind,
    pub cursor_moved: bool,
    pub distance_to_cursor: f32,
}

/// Tracks cursor-following leash physics, facing direction, speed class, and shake gestures.
#[derive(Debug, Clone)]
pub struct MotionTracker {
    config: MotionConfig,
    pet_pos: Vec2,
    pet_vel: Vec2,
    cursor_pos: Vec2,
    cursor_vel: Vec2,
    smoothed_pet_speed: f32,
    facing_angle: f32,
    facing_left: bool,
    speed_class: SpeedClass,
    elapsed_time: f32,
    last_move_dir: Vec2,
    reversals: VecDeque<ReversalSample>,
    shake_cooldown: f32,
    initialized: bool,
}

impl MotionTracker {
    pub fn new(config: MotionConfig, initial_cursor: Vec2) -> Self {
        let safe_cursor = if initial_cursor.is_finite() {
            initial_cursor
        } else {
            Vec2::ZERO
        };
        let initial_pet = Vec2::new(safe_cursor.x - config.paw_reach.max(0.0), safe_cursor.y);
        Self {
            config,
            pet_pos: initial_pet,
            pet_vel: Vec2::ZERO,
            cursor_pos: safe_cursor,
            cursor_vel: Vec2::ZERO,
            smoothed_pet_speed: 0.0,
            facing_angle: 0.0,
            facing_left: false,
            speed_class: SpeedClass::Still,
            elapsed_time: 0.0,
            last_move_dir: Vec2::ZERO,
            reversals: VecDeque::new(),
            shake_cooldown: 0.0,
            initialized: true,
        }
    }

    pub fn config(&self) -> &MotionConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: MotionConfig) {
        self.config = config;
    }

    pub fn pet_pos(&self) -> Vec2 {
        self.pet_pos
    }

    pub fn facing_left(&self) -> bool {
        self.facing_left
    }

    pub fn facing_dir(&self) -> Direction8 {
        Direction8::from_angle(self.facing_angle)
    }

    /// Advances the following simulation by `dt` seconds given the latest logical cursor position.
    pub fn update(&mut self, raw_cursor_pos: Vec2, raw_dt: f32) -> MotionStep {
        let cursor_pos = if raw_cursor_pos.is_finite() {
            raw_cursor_pos
        } else {
            self.cursor_pos
        };
        let dt = if raw_dt.is_finite() && raw_dt > 0.0 {
            raw_dt.min(0.25)
        } else {
            0.0
        };

        if !self.initialized {
            self.cursor_pos = cursor_pos;
            self.pet_pos = Vec2::new(cursor_pos.x - self.config.paw_reach.max(0.0), cursor_pos.y);
            self.initialized = true;
        }

        if dt == 0.0 {
            return self.current_step(ShakeKind::None, false);
        }

        self.elapsed_time += dt;
        if self.shake_cooldown > 0.0 {
            self.shake_cooldown = (self.shake_cooldown - dt).max(0.0);
        }

        let cursor_delta = cursor_pos - self.cursor_pos;
        let cursor_dist = cursor_delta.length();
        let cursor_moved = cursor_dist > 0.35;
        let cursor_vel = cursor_delta * (1.0 / dt);
        self.cursor_vel = cursor_vel;
        self.cursor_pos = cursor_pos;

        let shake = self.detect_shake(cursor_delta, cursor_vel.length());

        // Leash target: maintain `paw_reach` distance behind the cursor along the current pet-to-cursor axis.
        let to_cursor = cursor_pos - self.pet_pos;
        let dist = to_cursor.length();
        let reach = self.config.paw_reach.max(0.0);
        let target_pos = if dist > reach && dist > 1e-4 {
            let dir = to_cursor * (1.0 / dist);
            cursor_pos - dir * reach
        } else {
            self.pet_pos
        };

        // Exponential smoothing toward leash target with max-speed clamping.
        let alpha = 1.0 - (-self.config.follow_stiffness.max(0.1) * dt).exp();
        let mut step_delta = (target_pos - self.pet_pos) * alpha;
        let max_step = self.config.max_speed.max(10.0) * dt;
        let step_len = step_delta.length();
        if step_len > max_step && step_len > 1e-6 {
            step_delta = step_delta * (max_step / step_len);
        }

        self.pet_pos = self.pet_pos + step_delta;
        self.pet_vel = step_delta * (1.0 / dt);

        // Smooth facing angle along movement direction (or toward cursor when chasing).
        let steer_vec = if step_delta.length() > 0.15 {
            step_delta
        } else if dist > reach * 0.5 && cursor_moved {
            to_cursor
        } else {
            Vec2::ZERO
        };

        if steer_vec.length_sq() > 1e-4 {
            let desired_angle = steer_vec.y.atan2(steer_vec.x);
            let angle_diff = wrap_angle(desired_angle - self.facing_angle);
            let turn_alpha = 1.0 - (-self.config.turn_stiffness.max(0.1) * dt).exp();
            self.facing_angle = wrap_angle(self.facing_angle + angle_diff * turn_alpha);

            // Hysteresis on horizontal flip so near-vertical motion does not flicker left/right.
            if steer_vec.x.abs() > 0.4 && steer_vec.x.abs() > steer_vec.y.abs() * 0.2 {
                self.facing_left = steer_vec.x < 0.0;
            }
        }

        // Smooth speed classification with hysteresis to prevent rapid Walk/Still flicker.
        let instant_speed = self.pet_vel.length();
        let speed_alpha = 1.0 - (-12.0 * dt).exp();
        self.smoothed_pet_speed += (instant_speed - self.smoothed_pet_speed) * speed_alpha;

        let walk_t = self.config.walk_speed_threshold.max(1.0);
        let run_t = self.config.run_speed_threshold.max(walk_t + 1.0);
        self.speed_class = match self.speed_class {
            SpeedClass::Still => {
                if self.smoothed_pet_speed >= run_t {
                    SpeedClass::Run
                } else if self.smoothed_pet_speed >= walk_t {
                    SpeedClass::Walk
                } else {
                    SpeedClass::Still
                }
            }
            SpeedClass::Walk => {
                if self.smoothed_pet_speed >= run_t {
                    SpeedClass::Run
                } else if self.smoothed_pet_speed < walk_t * 0.65 {
                    SpeedClass::Still
                } else {
                    SpeedClass::Walk
                }
            }
            SpeedClass::Run => {
                if self.smoothed_pet_speed < walk_t * 0.65 {
                    SpeedClass::Still
                } else if self.smoothed_pet_speed < run_t * 0.8 {
                    SpeedClass::Walk
                } else {
                    SpeedClass::Run
                }
            }
        };

        self.current_step(shake, cursor_moved)
    }

    fn detect_shake(&mut self, cursor_delta: Vec2, cursor_speed: f32) -> ShakeKind {
        let cutoff = self.elapsed_time - self.config.shake_window_secs.max(0.1);
        while let Some(front) = self.reversals.front() {
            if front.time < cutoff {
                self.reversals.pop_front();
            } else {
                break;
            }
        }

        if cursor_delta.length() > 3.0 {
            let dir = cursor_delta.normalized_or_zero();
            if self.last_move_dir.length_sq() > 0.5 && dir.dot(self.last_move_dir) < -0.45 {
                self.reversals.push_back(ReversalSample {
                    time: self.elapsed_time,
                    speed: cursor_speed,
                });
            }
            self.last_move_dir = dir;
        }

        if self.shake_cooldown > 0.0 || self.reversals.is_empty() {
            return ShakeKind::None;
        }

        let count = self.reversals.len();
        let avg_speed = self.reversals.iter().map(|s| s.speed).sum::<f32>() / (count as f32);

        if count >= self.config.vigorous_shake_reversals
            && avg_speed >= self.config.vigorous_shake_min_speed
        {
            self.reversals.clear();
            self.shake_cooldown = self.config.shake_cooldown_secs;
            return ShakeKind::Vigorous;
        }

        if count >= self.config.gentle_shake_reversals
            && avg_speed >= self.config.gentle_shake_min_speed
        {
            self.reversals.clear();
            self.shake_cooldown = self.config.shake_cooldown_secs;
            return ShakeKind::Gentle;
        }

        ShakeKind::None
    }

    fn current_step(&self, shake: ShakeKind, cursor_moved: bool) -> MotionStep {
        MotionStep {
            pet_pos: self.pet_pos,
            pet_vel: self.pet_vel,
            cursor_pos: self.cursor_pos,
            cursor_vel: self.cursor_vel,
            facing_angle: self.facing_angle,
            facing_dir: self.facing_dir(),
            facing_left: self.facing_left,
            speed_class: self.speed_class,
            shake,
            cursor_moved,
            distance_to_cursor: self.pet_pos.distance(self.cursor_pos),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leash_follow_converges_to_paw_reach_without_nan() {
        let cfg = MotionConfig::default();
        let mut tracker = MotionTracker::new(cfg.clone(), Vec2::new(100.0, 100.0));

        // Move cursor 200px to the right and let the pet chase over 1 second.
        let mut last = tracker.update(Vec2::new(300.0, 100.0), 0.016);
        for _ in 0..80 {
            last = tracker.update(Vec2::new(300.0, 100.0), 0.016);
            assert!(last.pet_pos.is_finite());
            assert!(last.pet_vel.is_finite());
            assert!(last.facing_angle.is_finite());
        }

        assert!((last.distance_to_cursor - cfg.paw_reach).abs() < 1.5);
        assert!(!last.facing_left);
        assert_eq!(last.speed_class, SpeedClass::Still);
    }

    #[test]
    fn speed_classification_distinguishes_walk_and_run() {
        let mut tracker = MotionTracker::new(MotionConfig::default(), Vec2::ZERO);

        // Slow steady movement (~90 px/s) -> Walk.
        let mut pos = Vec2::ZERO;
        let mut saw_walk = false;
        for _ in 0..45 {
            pos.x += 1.5;
            let step = tracker.update(pos, 1.0 / 60.0);
            if step.speed_class == SpeedClass::Walk {
                saw_walk = true;
            }
        }
        assert!(saw_walk, "expected Walk speed class for moderate movement");

        // Fast steady movement (~600 px/s) -> Run.
        let mut saw_run = false;
        for _ in 0..45 {
            pos.x += 10.0;
            let step = tracker.update(pos, 1.0 / 60.0);
            if step.speed_class == SpeedClass::Run {
                saw_run = true;
            }
        }
        assert!(saw_run, "expected Run speed class for fast movement");
    }

    #[test]
    fn angle_wraparound_steering_turns_smoothly() {
        let mut tracker = MotionTracker::new(MotionConfig::default(), Vec2::new(0.0, 0.0));
        // Move left so facing flips left (~PI).
        let mut pos = Vec2::ZERO;
        for _ in 0..30 {
            pos.x -= 6.0;
            tracker.update(pos, 1.0 / 60.0);
        }
        assert!(tracker.facing_left());
        // Cross across +-PI boundary downward-left and upward-left.
        for i in 0..20 {
            pos.x -= 5.0;
            pos.y += if i < 10 { 2.0 } else { -2.0 };
            let step = tracker.update(pos, 1.0 / 60.0);
            assert!(step.facing_angle.is_finite());
            assert!(step.facing_angle >= -std::f32::consts::PI);
            assert!(step.facing_angle <= std::f32::consts::PI);
        }
    }

    #[test]
    fn detects_gentle_and_vigorous_shakes() {
        let mut tracker = MotionTracker::new(MotionConfig::default(), Vec2::new(200.0, 200.0));

        // Gentle oscillation: ~500 px/s back and forth.
        let mut gentle_seen = false;
        let mut x = 200.0;
        for i in 0..10 {
            x += if i % 2 == 0 { 16.0 } else { -16.0 };
            let step = tracker.update(Vec2::new(x, 200.0), 0.03);
            if step.shake == ShakeKind::Gentle {
                gentle_seen = true;
                break;
            }
        }
        assert!(gentle_seen, "expected gentle shake detection");

        // Wait out cooldown.
        for _ in 0..45 {
            tracker.update(Vec2::new(200.0, 200.0), 0.03);
        }

        // Vigorous oscillation: >1200 px/s with >=5 reversals.
        let mut vigorous_seen = false;
        let mut vx = 200.0;
        let cfg = MotionConfig {
            gentle_shake_reversals: 10, // isolate vigorous check
            ..Default::default()
        };
        tracker.set_config(cfg);
        for i in 0..12 {
            vx += if i % 2 == 0 { 45.0 } else { -45.0 };
            let step = tracker.update(Vec2::new(vx, 200.0), 0.025);
            if step.shake == ShakeKind::Vigorous {
                vigorous_seen = true;
                break;
            }
        }
        assert!(vigorous_seen, "expected vigorous shake detection");
    }

    #[test]
    fn handles_zero_dt_and_nan_inputs_safely() {
        let mut tracker = MotionTracker::new(MotionConfig::default(), Vec2::new(10.0, 20.0));
        let step0 = tracker.update(Vec2::new(f32::NAN, f32::INFINITY), 0.0);
        assert!(step0.pet_pos.is_finite());
        let step1 = tracker.update(Vec2::new(50.0, 50.0), f32::NAN);
        assert!(step1.pet_pos.is_finite());
    }
}
