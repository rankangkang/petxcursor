use crate::motion::{MotionStep, ShakeKind, SpeedClass};
use crate::InputSnapshot;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

/// Full behavioral vocabulary for petxcursor (all 16 procedural clips + drag alias).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PetAction {
    #[default]
    Idle,
    Walk,
    Run,
    Sit,
    Loading,
    Stretch,
    LieDown,
    Sleep,
    Wake,
    PawLeft,
    PawRight,
    PawBoth,
    Drag,
    Roll,
    Purr,
    Fall,
    Meow,
}

impl PetAction {
    pub const ALL: [Self; 17] = [
        Self::Idle,
        Self::Walk,
        Self::Run,
        Self::Sit,
        Self::Loading,
        Self::Stretch,
        Self::LieDown,
        Self::Sleep,
        Self::Wake,
        Self::PawLeft,
        Self::PawRight,
        Self::PawBoth,
        Self::Drag,
        Self::Roll,
        Self::Purr,
        Self::Fall,
        Self::Meow,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Walk => "walk",
            Self::Run => "run",
            Self::Sit => "sit",
            Self::Loading => "loading",
            Self::Stretch => "stretch",
            Self::LieDown => "lie_down",
            Self::Sleep => "sleep",
            Self::Wake => "wake",
            Self::PawLeft => "paw_left",
            Self::PawRight => "paw_right",
            Self::PawBoth => "paw_both",
            Self::Drag => "drag",
            Self::Roll => "roll",
            Self::Purr => "purr",
            Self::Fall => "fall",
            Self::Meow => "meow",
        }
    }

    /// Automatic degradation chain when a custom pet pack omits optional animations.
    /// Every chain ends in `Idle` or `Walk`, which are the only two mandatory animations.
    pub const fn fallback_chain(self) -> &'static [Self] {
        match self {
            Self::Idle => &[Self::Idle],
            Self::Walk => &[Self::Walk],
            Self::Run => &[Self::Run, Self::Walk],
            Self::Sit => &[Self::Sit, Self::Idle],
            Self::Loading => &[Self::Loading, Self::Sit, Self::Idle],
            Self::Stretch => &[Self::Stretch, Self::Sit, Self::Idle],
            Self::LieDown => &[Self::LieDown, Self::Sit, Self::Idle],
            Self::Sleep => &[Self::Sleep, Self::Sit, Self::Idle],
            Self::Wake => &[Self::Wake, Self::Idle],
            Self::PawLeft => &[Self::PawLeft, Self::Idle],
            Self::PawRight => &[Self::PawRight, Self::PawLeft, Self::Idle],
            Self::PawBoth => &[Self::PawBoth, Self::PawLeft, Self::Idle],
            Self::Drag => &[Self::Drag, Self::Walk],
            Self::Roll => &[Self::Roll, Self::Walk],
            Self::Purr => &[Self::Purr, Self::Idle],
            Self::Fall => &[Self::Fall, Self::Idle],
            Self::Meow => &[Self::Meow, Self::Idle],
        }
    }

    /// Returns whether this state represents a calm/stationary posture eligible for low-FPS power saving.
    pub const fn is_resting(self) -> bool {
        matches!(self, Self::Idle | Self::Sit | Self::Sleep)
    }
}

impl fmt::Display for PetAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PetAction {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "idle" => Ok(Self::Idle),
            "walk" => Ok(Self::Walk),
            "run" => Ok(Self::Run),
            "sit" => Ok(Self::Sit),
            "loading" => Ok(Self::Loading),
            "stretch" => Ok(Self::Stretch),
            "lie_down" => Ok(Self::LieDown),
            "sleep" => Ok(Self::Sleep),
            "wake" => Ok(Self::Wake),
            "paw_left" => Ok(Self::PawLeft),
            "paw_right" => Ok(Self::PawRight),
            "paw_both" => Ok(Self::PawBoth),
            "drag" => Ok(Self::Drag),
            "roll" => Ok(Self::Roll),
            "purr" => Ok(Self::Purr),
            "fall" => Ok(Self::Fall),
            "meow" => Ok(Self::Meow),
            other => Err(format!("unknown pet action: {other}")),
        }
    }
}

/// Resolution result mapping a semantic action to an available clip in a pet pack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedAction {
    pub requested: PetAction,
    pub resolved: PetAction,
    /// Playback speed multiplier (e.g. `1.4` when `Run` degrades to `Walk`).
    pub speed_multiplier: f32,
}

/// Resolves `requested` against a pack's available actions using the canonical fallback chain.
pub fn resolve_action<F>(requested: PetAction, mut has_action: F) -> ResolvedAction
where
    F: FnMut(PetAction) -> bool,
{
    for &candidate in requested.fallback_chain() {
        if has_action(candidate) {
            let speed_multiplier = if requested == PetAction::Run && candidate == PetAction::Walk {
                1.4
            } else {
                1.0
            };
            return ResolvedAction {
                requested,
                resolved: candidate,
                speed_multiplier,
            };
        }
    }
    ResolvedAction {
        requested,
        resolved: PetAction::Idle,
        speed_multiplier: 1.0,
    }
}

/// Procedural overlay effect emitted by the state machine regardless of pack fallback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OverlayEffect {
    SleepZzz { phase: f32 },
    PurrHearts { phase: f32 },
    DizzyStars { phase: f32 },
    PawImpact { phase: f32 },
    MeowBubble { phase: f32 },
}

/// Timing and power-saving configuration for the behavioral state machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateMachineConfig {
    pub sit_after_secs: f32,
    pub sleep_after_secs: f32,
    pub stretch_interval_secs: f32,
    pub low_power_idle: bool,
    pub active_fps: f32,
    pub low_power_fps: f32,
    pub low_power_delay_secs: f32,
}

impl Default for StateMachineConfig {
    fn default() -> Self {
        Self {
            sit_after_secs: 6.0,
            sleep_after_secs: 40.0,
            stretch_interval_secs: 18.0,
            low_power_idle: true,
            active_fps: 60.0,
            low_power_fps: 20.0,
            low_power_delay_secs: 1.0,
        }
    }
}

/// Output of a state machine update tick.
#[derive(Debug, Clone, PartialEq)]
pub struct StateOutput {
    pub action: PetAction,
    pub state_elapsed: f32,
    pub idle_secs: f32,
    pub target_fps: f32,
    pub is_low_power: bool,
    pub effects: Vec<OverlayEffect>,
}

/// Optional per-pack override for a one-shot animation's playback duration and next state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OneShotOverride {
    pub duration_secs: Option<f32>,
    pub next: Option<PetAction>,
}

/// Stateful behavioral engine governing the 16 pet actions, one-shot transitions, and idle energy saving.
#[derive(Debug, Clone)]
pub struct PetStateMachine {
    config: StateMachineConfig,
    action: PetAction,
    state_elapsed: f32,
    idle_secs: f32,
    since_stretch_secs: f32,
    one_shot_remaining: Option<f32>,
    next_after_one_shot: PetAction,
    one_shot_overrides: BTreeMap<PetAction, OneShotOverride>,
}

impl PetStateMachine {
    pub fn new(config: StateMachineConfig) -> Self {
        Self {
            config,
            action: PetAction::Idle,
            state_elapsed: 0.0,
            idle_secs: 0.0,
            since_stretch_secs: 0.0,
            one_shot_remaining: None,
            next_after_one_shot: PetAction::Idle,
            one_shot_overrides: BTreeMap::new(),
        }
    }

    pub fn config(&self) -> &StateMachineConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: StateMachineConfig) {
        self.config = config;
    }

    /// Replaces per-action one-shot duration / `next` overrides (e.g. from a custom `PetPack v1`).
    pub fn set_one_shot_overrides(&mut self, overrides: BTreeMap<PetAction, OneShotOverride>) {
        self.one_shot_overrides = overrides;
    }

    pub fn current_action(&self) -> PetAction {
        self.action
    }

    pub fn idle_secs(&self) -> f32 {
        self.idle_secs
    }

    /// Manually triggers a semantic action (useful for previews, smoke checks, or meow triggers).
    pub fn trigger_action(&mut self, action: PetAction) {
        let duration = Self::default_one_shot_duration(action);
        self.transition(action, duration, PetAction::Idle);
    }

    /// Advances the behavioral state machine given the latest input snapshot and motion step.
    pub fn update(
        &mut self,
        input: &InputSnapshot,
        motion: &MotionStep,
        raw_dt: f32,
    ) -> StateOutput {
        let dt = if raw_dt.is_finite() && raw_dt > 0.0 {
            raw_dt.min(0.25)
        } else {
            0.0
        };

        self.state_elapsed += dt;

        let has_interaction = motion.cursor_moved
            || input.buttons.any()
            || input.just_pressed.any()
            || input.scroll_delta.abs() > 1e-3
            || motion.shake != ShakeKind::None;

        if has_interaction {
            self.idle_secs = 0.0;
            self.since_stretch_secs = 0.0;
        } else {
            self.idle_secs += dt;
            self.since_stretch_secs += dt;
        }

        // Priority 1: Shake gestures (fall / purr).
        match motion.shake {
            ShakeKind::Vigorous => {
                self.transition(PetAction::Fall, Some(1.1), PetAction::Idle);
            }
            ShakeKind::Gentle => {
                self.transition(PetAction::Purr, Some(1.2), PetAction::Idle);
            }
            ShakeKind::None => {
                // Priority 2: Wake from sleep upon any user interaction.
                if self.action == PetAction::Sleep && has_interaction {
                    self.transition(PetAction::Wake, Some(0.45), PetAction::Idle);
                } else if input.just_pressed.middle
                    || (input.just_pressed.left && input.just_pressed.right)
                {
                    self.transition(PetAction::PawBoth, Some(0.35), PetAction::Idle);
                } else if input.just_pressed.left {
                    self.transition(PetAction::PawLeft, Some(0.30), PetAction::Idle);
                } else if input.just_pressed.right {
                    self.transition(PetAction::PawRight, Some(0.30), PetAction::Idle);
                } else if input.scroll_delta.abs() > 1e-3 {
                    self.transition(PetAction::Roll, Some(0.45), PetAction::Idle);
                } else {
                    self.advance_ongoing(input, motion, dt);
                }
            }
        }

        let is_low_power = self.config.low_power_idle
            && self.action.is_resting()
            && !has_interaction
            && self.state_elapsed >= self.config.low_power_delay_secs;

        let target_fps = if is_low_power {
            self.config.low_power_fps.max(1.0)
        } else {
            self.config.active_fps.max(1.0)
        };

        StateOutput {
            action: self.action,
            state_elapsed: self.state_elapsed,
            idle_secs: self.idle_secs,
            target_fps,
            is_low_power,
            effects: self.active_effects(),
        }
    }

    fn advance_ongoing(&mut self, input: &InputSnapshot, motion: &MotionStep, dt: f32) {
        if let Some(remaining) = self.one_shot_remaining.as_mut() {
            *remaining -= dt;
            if *remaining > 0.0 {
                return;
            }
            let prev = self.action;
            let next = self.next_after_one_shot;
            self.one_shot_remaining = None;
            let has_explicit_next = self
                .one_shot_overrides
                .get(&prev)
                .and_then(|o| o.next)
                .is_some();
            if next != prev {
                if has_explicit_next && next != PetAction::Idle {
                    if let Some(next_dur) = Self::default_one_shot_duration(next) {
                        self.transition(next, Some(next_dur), PetAction::Idle);
                        return;
                    }
                    let sit_t = self.config.sit_after_secs.max(0.5);
                    let sleep_t = self.config.sleep_after_secs.max(sit_t + 1.0);
                    match next {
                        PetAction::Sit => self.idle_secs = self.idle_secs.max(sit_t),
                        PetAction::Sleep => self.idle_secs = self.idle_secs.max(sleep_t),
                        _ => {}
                    }
                    self.action = next;
                    self.state_elapsed = 0.0;
                    return;
                }
                self.action = next;
                self.state_elapsed = 0.0;
            }
        }

        // Active locomotion / dragging.
        if input.buttons.left && motion.speed_class != SpeedClass::Still {
            self.set_looping(PetAction::Drag);
            return;
        }

        match motion.speed_class {
            SpeedClass::Run => {
                self.set_looping(PetAction::Run);
                return;
            }
            SpeedClass::Walk => {
                self.set_looping(PetAction::Walk);
                return;
            }
            SpeedClass::Still => {}
        }

        // Stationary idle progression: Idle -> Sit -> Stretch -> LieDown -> Sleep.
        let sit_t = self.config.sit_after_secs.max(0.5);
        let sleep_t = self.config.sleep_after_secs.max(sit_t + 1.0);

        if self.idle_secs >= sleep_t {
            if self.action != PetAction::Sleep && self.action != PetAction::LieDown {
                self.transition(PetAction::LieDown, Some(0.55), PetAction::Sleep);
            } else if self.action != PetAction::Sleep {
                self.set_looping(PetAction::Sleep);
            }
        } else if self.idle_secs >= sit_t {
            if self.action == PetAction::Sit
                && self.config.stretch_interval_secs > 0.0
                && self.since_stretch_secs >= self.config.stretch_interval_secs
            {
                self.since_stretch_secs = 0.0;
                self.transition(PetAction::Stretch, Some(1.0), PetAction::Sit);
            } else if self.action != PetAction::Sit {
                self.set_looping(PetAction::Sit);
            }
        } else {
            self.set_looping(PetAction::Idle);
        }
    }

    fn transition(&mut self, action: PetAction, duration: Option<f32>, next: PetAction) {
        let ov = self.one_shot_overrides.get(&action).copied();
        let resolved_duration = ov
            .and_then(|o| o.duration_secs)
            .filter(|d| d.is_finite() && *d > 0.0)
            .map(|d| d.clamp(0.05, 30.0))
            .or(duration);
        let resolved_next = ov.and_then(|o| o.next).unwrap_or(next);
        self.action = action;
        self.state_elapsed = 0.0;
        self.one_shot_remaining = resolved_duration;
        self.next_after_one_shot = resolved_next;
    }

    fn set_looping(&mut self, action: PetAction) {
        if self.action != action {
            self.action = action;
            self.state_elapsed = 0.0;
        }
        self.one_shot_remaining = None;
    }

    fn default_one_shot_duration(action: PetAction) -> Option<f32> {
        match action {
            PetAction::PawLeft | PetAction::PawRight => Some(0.30),
            PetAction::PawBoth => Some(0.35),
            PetAction::Wake => Some(0.45),
            PetAction::LieDown => Some(0.55),
            PetAction::Roll => Some(0.45),
            PetAction::Stretch => Some(1.0),
            PetAction::Purr => Some(1.2),
            PetAction::Fall => Some(1.1),
            PetAction::Meow => Some(0.9),
            _ => None,
        }
    }

    fn active_effects(&self) -> Vec<OverlayEffect> {
        let mut effects = Vec::new();
        match self.action {
            PetAction::Sleep => {
                effects.push(OverlayEffect::SleepZzz {
                    phase: self.state_elapsed,
                });
            }
            PetAction::Purr => {
                effects.push(OverlayEffect::PurrHearts {
                    phase: self.state_elapsed,
                });
            }
            PetAction::Fall => {
                effects.push(OverlayEffect::DizzyStars {
                    phase: self.state_elapsed,
                });
            }
            PetAction::PawLeft | PetAction::PawRight | PetAction::PawBoth => {
                let p = (self.state_elapsed / 0.30).clamp(0.0, 1.0);
                effects.push(OverlayEffect::PawImpact { phase: p });
            }
            PetAction::Meow => {
                effects.push(OverlayEffect::MeowBubble {
                    phase: self.state_elapsed,
                });
            }
            _ => {}
        }
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Direction8, MouseButtons, Vec2};

    fn still_motion() -> MotionStep {
        MotionStep {
            pet_pos: Vec2::ZERO,
            pet_vel: Vec2::ZERO,
            cursor_pos: Vec2::new(24.0, 0.0),
            cursor_vel: Vec2::ZERO,
            facing_angle: 0.0,
            facing_dir: Direction8::East,
            facing_left: false,
            speed_class: SpeedClass::Still,
            shake: ShakeKind::None,
            cursor_moved: false,
            distance_to_cursor: 24.0,
        }
    }

    #[test]
    fn fallback_chain_covers_all_16_actions_and_boosts_run_to_walk() {
        assert_eq!(PetAction::ALL.len(), 17);
        for action in PetAction::ALL {
            let parsed: PetAction = action.as_str().parse().expect("round-trip parse");
            assert_eq!(parsed, action);

            // Minimal pack with only idle and walk.
            let res = resolve_action(action, |a| matches!(a, PetAction::Idle | PetAction::Walk));
            assert!(matches!(res.resolved, PetAction::Idle | PetAction::Walk));
            if action == PetAction::Run {
                assert_eq!(res.resolved, PetAction::Walk);
                assert!((res.speed_multiplier - 1.4).abs() < 1e-6);
            } else {
                assert!((res.speed_multiplier - 1.0).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn idle_progression_sit_stretch_sleep_wake_and_low_power() {
        let cfg = StateMachineConfig {
            sit_after_secs: 2.0,
            sleep_after_secs: 10.0,
            stretch_interval_secs: 5.0,
            low_power_idle: true,
            active_fps: 60.0,
            low_power_fps: 20.0,
            low_power_delay_secs: 1.0,
        };
        let mut sm = PetStateMachine::new(cfg);
        let input = InputSnapshot::default();
        let motion = still_motion();

        // Advance 1.2s -> still Idle, enters low power.
        let mut out = sm.update(&input, &motion, 0.2);
        for _ in 0..5 {
            out = sm.update(&input, &motion, 0.2);
        }
        assert_eq!(out.action, PetAction::Idle);
        assert!(out.is_low_power);
        assert_eq!(out.target_fps, 20.0);

        // Advance past sit_after_secs (2.0s) -> Sit.
        for _ in 0..6 {
            out = sm.update(&input, &motion, 0.2);
        }
        assert_eq!(out.action, PetAction::Sit);

        // Advance past stretch_interval_secs (5.0s) -> Stretch.
        let mut saw_stretch = false;
        for _ in 0..20 {
            out = sm.update(&input, &motion, 0.2);
            if out.action == PetAction::Stretch {
                saw_stretch = true;
            }
        }
        assert!(saw_stretch, "expected Stretch during idle Sit");

        // Advance past sleep_after_secs (10.0s) -> LieDown -> Sleep + Zzz effect.
        let mut saw_lie_down = false;
        for _ in 0..40 {
            out = sm.update(&input, &motion, 0.2);
            if out.action == PetAction::LieDown {
                saw_lie_down = true;
            }
        }
        assert!(saw_lie_down, "expected LieDown transition before Sleep");
        assert_eq!(out.action, PetAction::Sleep);
        assert!(out.is_low_power);
        assert!(out
            .effects
            .iter()
            .any(|e| matches!(e, OverlayEffect::SleepZzz { .. })));

        // Move cursor -> Wake -> Idle.
        let mut moved = still_motion();
        moved.cursor_moved = true;
        let wake_out = sm.update(&input, &moved, 0.016);
        assert_eq!(wake_out.action, PetAction::Wake);
        assert!(!wake_out.is_low_power);
        assert_eq!(wake_out.target_fps, 60.0);
    }

    #[test]
    fn clicks_scroll_drag_and_shakes_trigger_expected_actions() {
        let mut sm = PetStateMachine::new(StateMachineConfig::default());
        let motion = still_motion();

        let left_click = InputSnapshot {
            just_pressed: MouseButtons {
                left: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let out = sm.update(&left_click, &motion, 0.016);
        assert_eq!(out.action, PetAction::PawLeft);
        assert!(out
            .effects
            .iter()
            .any(|e| matches!(e, OverlayEffect::PawImpact { .. })));

        let scroll = InputSnapshot {
            scroll_delta: 3.0,
            ..Default::default()
        };
        let out = sm.update(&scroll, &motion, 0.016);
        assert_eq!(out.action, PetAction::Roll);

        let mut gentle = still_motion();
        gentle.shake = ShakeKind::Gentle;
        let out = sm.update(&InputSnapshot::default(), &gentle, 0.016);
        assert_eq!(out.action, PetAction::Purr);
        assert!(out
            .effects
            .iter()
            .any(|e| matches!(e, OverlayEffect::PurrHearts { .. })));

        let mut vigorous = still_motion();
        vigorous.shake = ShakeKind::Vigorous;
        let out = sm.update(&InputSnapshot::default(), &vigorous, 0.016);
        assert_eq!(out.action, PetAction::Fall);
        assert!(out
            .effects
            .iter()
            .any(|e| matches!(e, OverlayEffect::DizzyStars { .. })));

        // Middle click -> PawBoth.
        let mid_click = InputSnapshot {
            just_pressed: MouseButtons {
                middle: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let out = sm.update(&mid_click, &motion, 0.016);
        assert_eq!(out.action, PetAction::PawBoth);

        // Let one-shot expire, then drag while holding left button and moving -> Drag.
        let mut drag_motion = still_motion();
        drag_motion.speed_class = SpeedClass::Walk;
        drag_motion.cursor_moved = true;
        let drag_input = InputSnapshot {
            buttons: MouseButtons {
                left: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let _ = sm.update(&drag_input, &drag_motion, 0.25);
        let out = sm.update(&drag_input, &drag_motion, 0.25);
        assert_eq!(out.action, PetAction::Drag);

        // Manual Meow trigger emits MeowBubble effect.
        sm.trigger_action(PetAction::Meow);
        let out = sm.update(&InputSnapshot::default(), &still_motion(), 0.016);
        assert_eq!(out.action, PetAction::Meow);
        assert!(out
            .effects
            .iter()
            .any(|e| matches!(e, OverlayEffect::MeowBubble { .. })));
    }

    #[test]
    fn one_shot_overrides_honor_pack_next_and_duration() {
        let mut sm = PetStateMachine::new(StateMachineConfig::default());
        let mut overrides = BTreeMap::new();
        overrides.insert(
            PetAction::PawLeft,
            OneShotOverride {
                duration_secs: Some(0.15),
                next: Some(PetAction::Sit),
            },
        );
        sm.set_one_shot_overrides(overrides);

        let left_click = InputSnapshot {
            just_pressed: MouseButtons {
                left: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let out = sm.update(&left_click, &still_motion(), 0.016);
        assert_eq!(out.action, PetAction::PawLeft);

        let out = sm.update(&InputSnapshot::default(), &still_motion(), 0.20);
        assert_eq!(out.action, PetAction::Sit);
    }

    #[test]
    fn direction8_maps_all_compass_angles_accurately() {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        assert_eq!(Direction8::from_angle(FRAC_PI_2), Direction8::South);
        assert_eq!(Direction8::from_angle(FRAC_PI_4), Direction8::SouthEast);
        assert_eq!(Direction8::from_angle(0.0), Direction8::East);
        assert_eq!(Direction8::from_angle(-FRAC_PI_4), Direction8::NorthEast);
        assert_eq!(Direction8::from_angle(-FRAC_PI_2), Direction8::North);
        assert_eq!(
            Direction8::from_angle(-3.0 * FRAC_PI_4),
            Direction8::NorthWest
        );
        assert_eq!(Direction8::from_angle(PI), Direction8::West);
        assert_eq!(
            Direction8::from_angle(3.0 * FRAC_PI_4),
            Direction8::SouthWest
        );
    }
}
