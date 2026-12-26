use petcursor_core::config::AppConfig;
use petcursor_core::motion::{MotionConfig, MotionStep, MotionTracker};
use petcursor_core::state_machine::{
    OverlayEffect, PetAction, PetStateMachine, StateMachineConfig, StateOutput,
};
use petcursor_core::{InputSnapshot, Vec2};
use petcursor_pack::{builtin_pack, load_with_fallback, LoadedPetPack, PackCache, PackError};
use petcursor_platform::{PlatformError, PlatformOverlay, ScreenInfo};
use petcursor_render::{Compositor, PositionedEffect, RenderRequest, MAX_LOGICAL_CANVAS_SIZE};
use std::path::{Path, PathBuf};

/// Result of a single companion-mode simulation tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompanionTickOutcome {
    /// Recommended delay until the next tick (e.g. 16 ms active, 50 ms idle, 100 ms paused).
    pub next_interval_ms: u32,
    /// Whether a new frame was rendered and presented to the OS overlay surface.
    pub presented: bool,
    /// Current semantic pet action.
    pub action: PetAction,
    /// Whether the engine is currently in low-power resting mode.
    pub is_low_power: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PresentedFrameKey {
    pack_id: String,
    action: PetAction,
    frame_index: usize,
    flip_x: bool,
    origin_x: i32,
    origin_y: i32,
    logical_size: (u32, u32),
    dpi_bits: u32,
    effect_signature: u64,
}

/// Platform-agnostic companion-mode engine combining core physics, behavioral state machine,
/// single-pack atlas cache, tight local overlay bounding box, and zero-redraw idle culling.
pub struct CompanionEngine {
    config: AppConfig,
    pack_cache: PackCache,
    motion: MotionTracker,
    state_machine: PetStateMachine,
    compositor: Compositor,
    paused: bool,
    last_presented: Option<PresentedFrameKey>,
    frames_presented: u64,
    frames_skipped: u64,
}

impl CompanionEngine {
    pub fn new(mut config: AppConfig, packs_dir: Option<&Path>, initial_cursor: Vec2) -> Self {
        config.sanitize();
        let (pack, fallback_err) = load_pack_by_id(&config.active_pack_id, packs_dir);
        if let Some(err) = fallback_err {
            tracing::warn!(
                requested_pack = %config.active_pack_id,
                fallback_pack = %pack.id(),
                error = %err,
                "failed to load configured pet pack, fell back to built-in pack"
            );
        }
        config.active_pack_id = pack.id().to_string();

        let motion_cfg = motion_config_from(&pack, &config);
        let sm_cfg = state_machine_config_from(&pack, &config);

        let mut pack_cache = PackCache::new();
        pack_cache.set_active(pack);

        let target_initial = apply_offset(initial_cursor, config.offset);
        let motion = MotionTracker::new(motion_cfg, target_initial);
        let state_machine = PetStateMachine::new(sm_cfg);

        Self {
            config,
            pack_cache,
            motion,
            state_machine,
            compositor: Compositor::new(),
            paused: false,
            last_presented: None,
            frames_presented: 0,
            frames_skipped: 0,
        }
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn active_pack_id(&self) -> &str {
        self.pack_cache
            .active_id()
            .unwrap_or(&self.config.active_pack_id)
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn frames_presented(&self) -> u64 {
        self.frames_presented
    }

    pub fn frames_skipped(&self) -> u64 {
        self.frames_skipped
    }

    pub fn compositor_reallocations(&self) -> usize {
        self.compositor.reallocations()
    }

    /// Toggles paused state, immediately hiding or showing the overlay surface.
    pub fn set_paused<O: PlatformOverlay>(
        &mut self,
        paused: bool,
        overlay: &mut O,
    ) -> Result<(), PlatformError> {
        self.paused = paused;
        self.last_presented = None;
        if paused {
            overlay.hide()?;
        } else {
            overlay.show()?;
        }
        Ok(())
    }

    /// Switches the active pet pack immediately, dropping the previous decoded atlas from RAM.
    pub fn select_pack(&mut self, pack_id: &str, packs_dir: Option<&Path>) -> String {
        let (pack, fallback_err) = load_pack_by_id(pack_id, packs_dir);
        if let Some(err) = fallback_err {
            tracing::warn!(
                requested_pack = %pack_id,
                fallback_pack = %pack.id(),
                error = %err,
                "failed to switch to requested pet pack, fell back to built-in pack"
            );
        }
        let actual_id = pack.id().to_string();
        self.config.active_pack_id = actual_id.clone();

        let motion_cfg = motion_config_from(&pack, &self.config);
        let sm_cfg = state_machine_config_from(&pack, &self.config);
        self.motion.set_config(motion_cfg);
        self.state_machine.set_config(sm_cfg);

        self.pack_cache.set_active(pack);
        self.last_presented = None;
        actual_id
    }

    /// Advances simulation by `dt` seconds and updates the native overlay only when pixels or position changed.
    pub fn tick<O: PlatformOverlay>(
        &mut self,
        input: InputSnapshot,
        screen: ScreenInfo,
        dt: f32,
        overlay: &mut O,
    ) -> Result<CompanionTickOutcome, PlatformError> {
        if self.paused {
            if overlay.is_visible() {
                overlay.hide()?;
            }
            return Ok(CompanionTickOutcome {
                next_interval_ms: 100,
                presented: false,
                action: self.state_machine.current_action(),
                is_low_power: true,
            });
        }

        let target_cursor = apply_offset(input.cursor_pos, self.config.offset);
        let motion_step: MotionStep = self.motion.update(target_cursor, dt);
        let state_out: StateOutput = self.state_machine.update(&input, &motion_step, dt);

        let next_interval_ms = (1000.0 / state_out.target_fps.max(1.0)).round() as u32;

        let Some(pack) = self.pack_cache.active() else {
            return Ok(CompanionTickOutcome {
                next_interval_ms,
                presented: false,
                action: state_out.action,
                is_low_power: state_out.is_low_power,
            });
        };

        let sampled = pack.sample_frame(
            state_out.action,
            motion_step.facing_dir,
            motion_step.facing_left,
            state_out.state_elapsed,
        );

        let pet_scale = (pack.manifest.display.scale * self.config.scale).clamp(0.3, 4.0);
        let logical_size = compute_tight_canvas_size(
            sampled.frame.width,
            sampled.frame.height,
            pet_scale,
        );
        let pet_center_local = Vec2::new(
            (logical_size.0 as f32) * 0.5,
            (logical_size.1 as f32) * 0.72,
        );
        let screen_origin = Vec2::new(
            (motion_step.pet_pos.x - pet_center_local.x).floor(),
            (motion_step.pet_pos.y - pet_center_local.y).floor(),
        );

        let dpi_scale = if screen.dpi_scale.is_finite() && screen.dpi_scale > 0.25 {
            screen.dpi_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };

        let key = PresentedFrameKey {
            pack_id: pack.id().to_string(),
            action: sampled.resolved_action,
            frame_index: sampled.frame_index,
            flip_x: sampled.flip_x,
            origin_x: screen_origin.x as i32,
            origin_y: screen_origin.y as i32,
            logical_size,
            dpi_bits: dpi_scale.to_bits(),
            effect_signature: effect_signature(&state_out.effects),
        };

        if self.last_presented.as_ref() == Some(&key) && overlay.is_visible() {
            self.frames_skipped += 1;
            return Ok(CompanionTickOutcome {
                next_interval_ms,
                presented: false,
                action: state_out.action,
                is_low_power: state_out.is_low_power,
            });
        }

        let pet_local = motion_step.pet_pos - screen_origin;
        let cursor_local = input.cursor_pos - screen_origin;
        let effects: Vec<PositionedEffect> = state_out
            .effects
            .iter()
            .map(|&effect| PositionedEffect {
                origin: effect_origin(effect, pet_local, cursor_local, pet_scale),
                effect,
            })
            .collect();

        let mut shadow = pack.manifest.display.shadow;
        if !self.config.shadow_enabled {
            shadow.enabled = false;
        }

        let req = RenderRequest {
            logical_size,
            dpi_scale,
            pet_pos: pet_local,
            pet_scale,
            flip_x: sampled.flip_x,
            filter: pack.manifest.display.filter,
            anchor: pack.manifest.display.anchor,
            shadow,
            // M1 default companion mode keeps the native OS cursor intact.
            cursor_overlay: None,
            effects,
        };

        let pixmap = self
            .compositor
            .render(sampled.frame, &req)
            .map_err(|e| PlatformError::OsFailure(format!("compositor render failed: {e}")))?;

        if !overlay.is_visible() {
            overlay.show()?;
        }
        overlay.present(screen_origin, logical_size, dpi_scale, pixmap.data())?;

        self.last_presented = Some(key);
        self.frames_presented += 1;

        Ok(CompanionTickOutcome {
            next_interval_ms,
            presented: true,
            action: state_out.action,
            is_low_power: state_out.is_low_power,
        })
    }
}

/// Computes a compact local logical bounding box around the pet sprite, rounded to 16 px
/// increments so the backing `Pixmap` / `DIBSection` stays fixed-size with zero reallocations.
pub fn compute_tight_canvas_size(frame_w: u32, frame_h: u32, pet_scale: f32) -> (u32, u32) {
    let scaled_w = ((frame_w as f32) * pet_scale).ceil() as u32;
    let scaled_h = ((frame_h as f32) * pet_scale).ceil() as u32;
    // Margin accommodates ground shadow, floating Zzz/heart/star particles, and nearby paw impact.
    let pad = (64.0 * pet_scale.clamp(0.75, 2.0)).ceil() as u32;
    let w = round_up_16(scaled_w.saturating_add(pad)).clamp(160, MAX_LOGICAL_CANVAS_SIZE);
    let h = round_up_16(scaled_h.saturating_add(pad)).clamp(160, MAX_LOGICAL_CANVAS_SIZE);
    (w, h)
}

#[inline]
fn round_up_16(v: u32) -> u32 {
    (v.saturating_add(15)) & !15
}

#[inline]
fn apply_offset(pos: Vec2, offset: [f32; 2]) -> Vec2 {
    Vec2::new(pos.x + offset[0], pos.y + offset[1])
}

fn motion_config_from(pack: &LoadedPetPack, cfg: &AppConfig) -> MotionConfig {
    let speed = cfg.follow_speed.clamp(0.25, 3.0);
    MotionConfig {
        paw_reach: pack.manifest.follow.paw_reach * cfg.scale.clamp(0.5, 2.5),
        walk_speed_threshold: pack.manifest.follow.walk_speed_threshold,
        run_speed_threshold: pack.manifest.follow.run_speed_threshold,
        follow_stiffness: 11.0 * speed,
        turn_stiffness: 14.0 * speed.sqrt(),
        ..MotionConfig::default()
    }
}

fn state_machine_config_from(pack: &LoadedPetPack, cfg: &AppConfig) -> StateMachineConfig {
    StateMachineConfig {
        sit_after_secs: pack.manifest.follow.sit_after_secs,
        sleep_after_secs: pack.manifest.follow.sleep_after_secs,
        low_power_idle: cfg.low_power_idle,
        ..StateMachineConfig::default()
    }
}

fn effect_origin(
    effect: OverlayEffect,
    pet_pos: Vec2,
    cursor_local: Vec2,
    pet_scale: f32,
) -> Vec2 {
    match effect {
        OverlayEffect::SleepZzz { .. } => {
            Vec2::new(pet_pos.x + 26.0 * pet_scale, pet_pos.y - 44.0 * pet_scale)
        }
        OverlayEffect::PurrHearts { .. } => {
            Vec2::new(pet_pos.x + 14.0 * pet_scale, pet_pos.y - 72.0 * pet_scale)
        }
        OverlayEffect::DizzyStars { .. } => {
            Vec2::new(pet_pos.x + 16.0 * pet_scale, pet_pos.y - 68.0 * pet_scale)
        }
        OverlayEffect::PawImpact { .. } => {
            // Keep paw impact near the cursor while clamping within the tight local canvas.
            let delta = cursor_local - pet_pos;
            let max_reach = 56.0 * pet_scale;
            let dist = delta.length();
            if dist > max_reach && dist > 1e-3 {
                pet_pos + delta * (max_reach / dist)
            } else {
                cursor_local
            }
        }
        OverlayEffect::MeowBubble { .. } => {
            Vec2::new(pet_pos.x + 28.0 * pet_scale, pet_pos.y - 70.0 * pet_scale)
        }
    }
}

fn load_pack_by_id(pack_id: &str, packs_dir: Option<&Path>) -> (LoadedPetPack, Option<PackError>) {
    if let Some(pack) = builtin_pack(pack_id) {
        return (pack, None);
    }

    let preferred: Option<PathBuf> = packs_dir.map(|dir| {
        let dir_candidate = dir.join(pack_id);
        if dir_candidate.is_dir() {
            return dir_candidate;
        }
        let petpack_candidate = dir.join(format!("{pack_id}.petpack"));
        if petpack_candidate.is_file() {
            return petpack_candidate;
        }
        let zip_candidate = dir.join(format!("{pack_id}.zip"));
        if zip_candidate.is_file() {
            return zip_candidate;
        }
        dir_candidate
    });

    load_with_fallback(preferred.as_deref(), pack_id)
}

fn effect_signature(effects: &[OverlayEffect]) -> u64 {
    let mut sig = effects.len() as u64;
    for e in effects {
        let (tag, phase) = match *e {
            OverlayEffect::SleepZzz { phase } => (1u64, phase),
            OverlayEffect::PurrHearts { phase } => (2u64, phase),
            OverlayEffect::DizzyStars { phase } => (3u64, phase),
            OverlayEffect::PawImpact { phase } => (4u64, phase),
            OverlayEffect::MeowBubble { phase } => (5u64, phase),
        };
        // Quantize effect phase to 20 Hz steps to avoid unnecessary redraws when idle.
        let bucket = (phase.max(0.0) * 20.0).floor() as u64;
        sig = sig.wrapping_mul(31).wrapping_add((tag << 32) ^ bucket);
    }
    sig
}

#[cfg(test)]
mod tests {
    use super::*;
    use petcursor_pack::{BUILTIN_BLACK_CAT_ID, BUILTIN_ORANGE_CAT_ID};
    use petcursor_platform::StubOverlay;

    #[test]
    fn tight_canvas_is_compact_and_not_fullscreen() {
        let size = compute_tight_canvas_size(128, 128, 1.0);
        assert_eq!(size, (192, 192));
        assert!(size.0 <= 256 && size.1 <= 256);

        let scaled = compute_tight_canvas_size(128, 128, 2.0);
        assert!(scaled.0 <= MAX_LOGICAL_CANVAS_SIZE && scaled.1 <= MAX_LOGICAL_CANVAS_SIZE);
    }

    #[test]
    fn companion_engine_follows_skips_redundant_idle_frames_and_switches_packs() {
        let mut overlay = StubOverlay::new();
        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1440.0, 900.0),
            dpi_scale: 2.0,
            is_primary: true,
        };
        let mut engine =
            CompanionEngine::new(AppConfig::default(), None, Vec2::new(400.0, 400.0));
        assert_eq!(engine.active_pack_id(), BUILTIN_BLACK_CAT_ID);

        // Move cursor smoothly to the right: pet follows and presents tightly boxed frames.
        for i in 1..=25 {
            let input = InputSnapshot {
                cursor_pos: Vec2::new(400.0 + i as f32 * 8.0, 400.0),
                ..Default::default()
            };
            let out = engine
                .tick(input, screen, 1.0 / 60.0, &mut overlay)
                .expect("tick");
            assert!(out.presented);
            assert!(overlay.is_visible());
            assert_eq!(overlay.last_logical_size(), (192, 192));
            assert_eq!(overlay.last_dpi_scale(), 2.0);
        }
        // Pixmap must only be allocated once despite 25 frames!
        assert_eq!(engine.compositor_reallocations(), 1);

        // Hold cursor still: after settling, repeated ticks at same sprite frame are skipped.
        let rest_input = InputSnapshot {
            cursor_pos: Vec2::new(600.0, 400.0),
            ..Default::default()
        };
        for _ in 0..80 {
            let _ = engine
                .tick(rest_input, screen, 1.0 / 60.0, &mut overlay)
                .expect("settle tick");
        }
        assert!(
            engine.frames_skipped() > 10,
            "expected stationary idle frames to be culled, skipped={}",
            engine.frames_skipped()
        );

        // Switch pack to orange cat -> immediately forces a fresh render.
        let before_present = engine.frames_presented();
        let selected = engine.select_pack(BUILTIN_ORANGE_CAT_ID, None);
        assert_eq!(selected, BUILTIN_ORANGE_CAT_ID);
        let out = engine
            .tick(rest_input, screen, 1.0 / 60.0, &mut overlay)
            .expect("orange cat tick");
        assert!(out.presented);
        assert_eq!(engine.frames_presented(), before_present + 1);

        // Pause hides overlay and drops tick frequency.
        engine.set_paused(true, &mut overlay).expect("pause");
        assert!(!overlay.is_visible());
        let paused_out = engine
            .tick(rest_input, screen, 0.1, &mut overlay)
            .expect("paused tick");
        assert!(!paused_out.presented);
        assert_eq!(paused_out.next_interval_ms, 100);
    }
}
