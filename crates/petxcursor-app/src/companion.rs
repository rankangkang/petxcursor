#![cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]

use petxcursor_core::blacklist::{evaluate_auto_pause, AutoPauseReason, ForegroundApp};
use petxcursor_core::config::{
    AppConfig, CursorMode, OcclusionFadeStyle, OcclusionMode, PointerStyle,
};
use petxcursor_core::controller::{
    ArchetypeMetrics, CatController, ClickRipple, ControllerTiming, OcclusionInput, PawSide,
    COS_ELEV,
};
use petxcursor_core::cursor_morph::{CursorKind, CursorMorph};
use petxcursor_core::motion::{MotionConfig, MotionStep, MotionTracker};
use petxcursor_core::pointer_physics::{PointerPhysics, PointerPhysicsSnapshot};
use petxcursor_core::pose::CatPose;
use petxcursor_core::recovery::CursorRecoveryGuard;
use petxcursor_core::state_machine::{
    OneShotOverride, OverlayEffect, PetAction, PetStateMachine, StateMachineConfig, StateOutput,
};
use petxcursor_core::{InputSnapshot, Vec2, VolumeEvent};
use petxcursor_pack::{
    builtin_pack_light, load_with_fallback, LoadedPetPack, PackCache, PackError,
};
use petxcursor_platform::{
    CursorController, PlatformError, PlatformLifecycleEvents, PlatformOverlay, ScreenInfo,
};
use petxcursor_render::{
    Compositor, CursorDrawParams, PetOpacityParams, PositionedEffect, ProceduralCoat,
    ProceduralRenderRequest, ProceduralStyle, RenderRequest, SpotlightFade,
    MAX_LOGICAL_CANVAS_SIZE,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const CURSOR_KIND_RELEASE_MS: f64 = 180.0;
const SEMANTIC_YIELD_RELEASE_MS: f64 = 110.0;
const SEMANTIC_YIELD_FAST_EXIT_PX: f32 = 36.0;
const TOY_PRESENCE_VISIBLE_EPS: f32 = 0.015;

/// Result of a single simulation tick across Companion and Replace modes.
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
    /// `true` when Replace mode failed/was unsupported on this tick and gracefully degraded to Companion.
    pub mode_degraded: bool,
    /// Newly triggered interaction action eligible for on-demand sound playback.
    pub triggered_sound_action: Option<PetAction>,
    /// Newly triggered meow loudness (`0.0..=1.0`) when the procedural cat meows.
    pub meow_loud: Option<f32>,
    /// Newly started drag-grab stretch gesture.
    pub grab_started: bool,
    /// Newly released drag-grab stretch gesture.
    pub grab_dropped: bool,
    /// Whether the continuous purring audio loop should be active.
    pub purr_loop: bool,
    /// Whether the continuous rolling audio loop should be active.
    pub roll_loop: bool,
    /// Whether the continuous sleepy breathing loop should be active.
    pub sleep_loop: bool,
}

impl CompanionTickOutcome {
    fn idle_hidden(action: PetAction, mode_degraded: bool) -> Self {
        Self {
            next_interval_ms: 100,
            presented: false,
            action,
            is_low_power: true,
            mode_degraded,
            triggered_sound_action: None,
            meow_loud: None,
            grab_started: false,
            grab_dropped: false,
            purr_loop: false,
            roll_loop: false,
            sleep_loop: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PresentedFrameKey {
    pack_id: String,
    action: PetAction,
    frame_index: usize,
    flip_x: bool,
    origin_x: i32,
    origin_y: i32,
    pet_local_x2: i32,
    pet_local_y2: i32,
    logical_size: (u32, u32),
    dpi_bits: u32,
    pet_scale_bits: u32,
    shadow_enabled: bool,
    effect_signature: u64,
    draw_self_cursor: bool,
    cursor_local_x2: i32,
    cursor_local_y2: i32,
    morph_bucket: u16,
    cursor_shape_hash: u64,
    opacity_bucket: u8,
    spotlight_enabled: bool,
    spotlight_center_x: i32,
    spotlight_center_y: i32,
    pointer: PointerDrawKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProceduralFrameKey {
    style_hash: u64,
    pose_hash: u64,
    anim_phase_millirad: i64,
    speed_norm_bucket: u16,
    origin_x: i32,
    origin_y: i32,
    pet_local_x2: i32,
    pet_local_y2: i32,
    logical_size: (u32, u32),
    dpi_bits: u32,
    pet_scale_bits: u32,
    shadow_enabled: bool,
    effects_enabled: bool,
    ripple_hash: u64,
    distant_alpha_bucket: u8,
    draw_self_cursor: bool,
    cursor_under_pet: bool,
    cursor_local_x2: i32,
    cursor_local_y2: i32,
    morph_bucket: u16,
    cursor_shape_hash: u64,
    opacity_bucket: u8,
    spotlight_enabled: bool,
    spotlight_center_x: i32,
    spotlight_center_y: i32,
    pointer: PointerDrawKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CursorOverlayFrameKey {
    origin_x: i32,
    origin_y: i32,
    logical_size: (u32, u32),
    dpi_bits: u32,
    cursor_local_x2: i32,
    cursor_local_y2: i32,
    morph_bucket: u16,
    cursor_shape_hash: u64,
    distant_alpha_bucket: u8,
    pointer: PointerDrawKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PointerDrawKey {
    style: PointerStyle,
    scale_1e3: u16,
    velocity_x_bucket: i16,
    velocity_y_bucket: i16,
    press_scale_1e3: i16,
    squish_x_1e3: i16,
    squish_y_1e3: i16,
    release_pulse_1e3: u16,
    click_energy_1e3: u16,
    yarn_matrix_1e3: [i16; 9],
    tail_x_1e2: i16,
    tail_y_1e2: i16,
    bone_tilt_1e3: i16,
    presence_1e3: u16,
    presence_scale_1e3: i16,
    hover_emphasis_1e3: u16,
}

impl PointerDrawKey {
    fn new(
        included: bool,
        style: PointerStyle,
        pointer_scale: f32,
        physics: &PointerPhysicsSnapshot,
    ) -> Self {
        if !included {
            return Self {
                style: PointerStyle::System,
                scale_1e3: 1000,
                velocity_x_bucket: 0,
                velocity_y_bucket: 0,
                press_scale_1e3: 1000,
                squish_x_1e3: 1000,
                squish_y_1e3: 1000,
                release_pulse_1e3: 0,
                click_energy_1e3: 0,
                yarn_matrix_1e3: [0; 9],
                tail_x_1e2: 650,
                tail_y_1e2: 450,
                bone_tilt_1e3: 0,
                presence_1e3: 1000,
                presence_scale_1e3: 1000,
                hover_emphasis_1e3: 0,
            };
        }
        Self {
            style,
            scale_1e3: (finite_or(pointer_scale, 1.0).clamp(0.70, 1.60) * 1000.0).round() as u16,
            velocity_x_bucket: ((physics.velocity.x / 32.0).round() as i32)
                .clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            velocity_y_bucket: ((physics.velocity.y / 32.0).round() as i32)
                .clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            press_scale_1e3: quantize_i16(physics.press_scale * 1000.0),
            squish_x_1e3: quantize_i16(physics.squish.x * 1000.0),
            squish_y_1e3: quantize_i16(physics.squish.y * 1000.0),
            release_pulse_1e3: (physics.release_pulse.clamp(0.0, 1.0) * 1000.0).round() as u16,
            click_energy_1e3: (physics.click_energy.clamp(0.0, 1.0) * 1000.0).round() as u16,
            yarn_matrix_1e3: physics.yarn_matrix.map(|v| quantize_i16(v * 1000.0)),
            tail_x_1e2: quantize_i16(physics.tail_offset.x * 100.0),
            tail_y_1e2: quantize_i16(physics.tail_offset.y * 100.0),
            bone_tilt_1e3: quantize_i16(physics.bone_tilt * 1000.0),
            presence_1e3: (physics.presence.clamp(0.0, 1.0) * 1000.0).round() as u16,
            presence_scale_1e3: quantize_i16(physics.presence_scale * 1000.0),
            hover_emphasis_1e3: (physics.hover_emphasis.clamp(0.0, 1.0) * 1000.0).round() as u16,
        }
    }
}

/// Platform-agnostic pet engine combining the real-time 60 FPS procedural 3D engine
/// (for built-in coats and custom `[rig]` packs) and legacy `PetPack v1` sprite-pack
/// compatibility, tight local overlay bounding boxes, optional cursor replacement with
/// hotspot morphing & safety recovery, and zero-redraw idle culling.
pub struct CompanionEngine {
    config: AppConfig,
    pack_cache: PackCache,
    // Real-time 3D procedural engine (used for built-in coats and custom `[rig]` packs)
    cat_controller: CatController,
    procedural_style: Option<ProceduralStyle>,
    elapsed_ms: f64,
    desktop_bounds: Option<(Vec2, Vec2)>,
    last_root_screen_pos: Vec2,
    last_procedural_key: Option<ProceduralFrameKey>,
    last_procedural_origin: Option<(Vec2, (u32, u32))>,
    last_text_cursor_ms: Option<f64>,
    last_interactive_cursor_ms: Option<f64>,
    last_semantic_yield_ms: Option<f64>,
    last_semantic_yield_pos: Vec2,
    // Legacy sprite-pack simulation (used for custom user-imported PetPack v1 packs)
    motion: MotionTracker,
    state_machine: PetStateMachine,
    last_presented: Option<PresentedFrameKey>,
    // Shared cursor morph, safety guard, compositor & counters
    cursor_morph: CursorMorph,
    pointer_physics: PointerPhysics,
    pointer_snapshot: PointerPhysicsSnapshot,
    last_pointer_pos: Vec2,
    recovery: CursorRecoveryGuard,
    compositor: Compositor,
    auto_paused_reason: Option<AutoPauseReason>,
    last_action: PetAction,
    last_state_elapsed: f32,
    current_opacity: f32,
    current_shrink_mult: f32,
    last_body_center: Vec2,
    last_body_radius: f32,
    last_petting_or_spinning: bool,
    last_cursor_key: Option<CursorOverlayFrameKey>,
    left_down_prev: bool,
    left_press_ms: Option<f64>,
    left_press_pos: Vec2,
    pointer_hold_active: bool,
    last_grip_weight: f32,
    last_stalk_weight: f32,
    last_cursor_under_pet: bool,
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

        let procedural_style = ProceduralStyle::from_pack(&pack);
        let motion_cfg = motion_config_from(&pack, &config);
        let sm_cfg = state_machine_config_from(&pack, &config);
        let dot_radius = pack.manifest.cursor.dot_radius;
        let initial_mode = config.cursor_mode();
        let pet_scale = (pack.manifest.display.scale * config.scale).clamp(0.3, 4.0) as f64;
        let ctrl_timing = controller_timing_from(&pack);

        let mut pack_cache = PackCache::new();
        pack_cache.set_active(pack);

        let target_initial = apply_offset(initial_cursor, config.offset);
        let mut cat_controller = CatController::new(target_initial, pet_scale);
        let metrics = procedural_style.as_ref().map_or_else(
            || ArchetypeMetrics::for_archetype(Default::default(), Default::default()),
            |style| {
                cat_controller.set_rig_shape(
                    style.profile.archetype,
                    style.profile.walk_stance,
                    style.profile.torso_shape,
                );
                ArchetypeMetrics::for_archetype(style.profile.archetype, style.profile.walk_stance)
            },
        );
        cat_controller.set_timing(ctrl_timing);
        cat_controller.set_follow_tuning(config.follow_distance as f64, config.follow_speed as f64);
        cat_controller.set_follow_responsiveness(config.follow_responsiveness as f64);

        let motion = MotionTracker::new(motion_cfg, target_initial);
        let mut state_machine = PetStateMachine::new(sm_cfg);
        if let Some(active) = pack_cache.active() {
            state_machine.set_one_shot_overrides(one_shot_overrides_from(active));
        }
        let initial_body_center = Vec2::new(
            target_initial.x,
            target_initial.y - metrics.body_y_offset as f32 * pet_scale as f32,
        );
        let mut pointer_physics = PointerPhysics::new();
        pointer_physics.reset(initial_cursor);

        Self {
            config,
            pack_cache,
            cat_controller,
            procedural_style,
            elapsed_ms: 0.0,
            desktop_bounds: None,
            last_root_screen_pos: target_initial,
            last_procedural_key: None,
            last_procedural_origin: None,
            last_text_cursor_ms: None,
            last_interactive_cursor_ms: None,
            last_semantic_yield_ms: None,
            last_semantic_yield_pos: initial_cursor,
            motion,
            state_machine,
            last_presented: None,
            cursor_morph: CursorMorph::new(dot_radius),
            pointer_physics,
            pointer_snapshot: PointerPhysicsSnapshot::default(),
            last_pointer_pos: initial_cursor,
            recovery: CursorRecoveryGuard::new(initial_mode),
            compositor: Compositor::new(),
            auto_paused_reason: None,
            last_action: PetAction::Idle,
            last_state_elapsed: 0.0,
            current_opacity: 1.0,
            current_shrink_mult: 1.0,
            last_body_center: initial_body_center,
            last_body_radius: metrics.body_radius as f32 * pet_scale as f32,
            last_petting_or_spinning: false,
            last_cursor_key: None,
            left_down_prev: false,
            left_press_ms: None,
            left_press_pos: Vec2::ZERO,
            pointer_hold_active: false,
            last_grip_weight: 0.0,
            last_stalk_weight: 0.0,
            last_cursor_under_pet: false,
            frames_presented: 0,
            frames_skipped: 0,
        }
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn active_pack(&self) -> Option<&LoadedPetPack> {
        self.pack_cache.active()
    }

    pub fn active_pack_id(&self) -> &str {
        self.pack_cache
            .active_id()
            .unwrap_or(&self.config.active_pack_id)
    }

    #[cfg(test)]
    pub fn is_procedural(&self) -> bool {
        self.procedural_style.is_some()
    }

    pub fn is_paused(&self) -> bool {
        self.recovery.is_paused()
    }

    #[cfg(test)]
    pub fn is_auto_paused(&self) -> bool {
        self.recovery.is_auto_paused()
    }

    pub fn auto_paused_reason(&self) -> Option<&AutoPauseReason> {
        self.auto_paused_reason.as_ref()
    }

    /// Updates `sound_enabled` in config (e.g. toggled from tray menu).
    pub fn set_sound_enabled(&mut self, enabled: bool) {
        self.config.sound_enabled = enabled;
    }

    pub fn cursor_mode(&self) -> CursorMode {
        self.recovery.effective_mode()
    }

    pub fn degraded_reason(&self) -> Option<&str> {
        self.recovery.degraded_reason()
    }

    #[cfg(test)]
    pub fn is_system_cursor_hidden(&self) -> bool {
        self.recovery.is_system_cursor_hidden()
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

    fn invalidate_frame_cache(&mut self) {
        self.last_presented = None;
        self.last_procedural_key = None;
        self.last_procedural_origin = None;
        self.last_cursor_key = None;
    }

    fn reset_pointer_physics(&mut self) {
        self.pointer_physics.reset(self.last_pointer_pos);
        self.pointer_snapshot = PointerPhysicsSnapshot::default();
    }

    fn reset_pointer_interaction(&mut self) {
        self.left_down_prev = false;
        self.left_press_ms = None;
        self.left_press_pos = Vec2::ZERO;
        self.pointer_hold_active = false;
        self.last_grip_weight = 0.0;
        self.last_stalk_weight = 0.0;
        self.last_cursor_under_pet = false;
        self.last_text_cursor_ms = None;
        self.last_interactive_cursor_ms = None;
        self.last_semantic_yield_ms = None;
        self.last_procedural_origin = None;
        self.cat_controller.drop_grab();
        self.cat_controller.set_laser_stalk(false);
        self.pointer_physics.set_cat_pressing(false);
    }

    fn update_pointer_hold_interaction(&mut self, pet_scale: f32) {
        if self.pointer_hold_active {
            match self.config.pointer_style {
                PointerStyle::YarnBall => {
                    let r = 8.8 * self.config.pointer_scale as f64;
                    let height = (r * 1.45 / pet_scale as f64).clamp(4.0, 34.0);
                    let dy = r * COS_ELEV;
                    let standoff = (r * 0.55 / pet_scale as f64).clamp(1.0, 14.0);
                    self.cat_controller
                        .grab_with_standoff(height, dy, standoff, None);
                    self.cat_controller.set_laser_stalk(false);
                }
                PointerStyle::Bone => {
                    let s = self.config.pointer_scale as f64;
                    let height = (4.2 * s / pet_scale as f64).clamp(1.5, 16.0);
                    let dy = 2.0 * s * COS_ELEV;
                    let standoff = (3.5 * s / pet_scale as f64).clamp(0.5, 10.0);
                    self.cat_controller
                        .grab_with_standoff(height, dy, standoff, None);
                    self.cat_controller.set_laser_stalk(false);
                }
                PointerStyle::LaserDot => {
                    self.cat_controller.drop_pointer_grab();
                    self.cat_controller.set_laser_stalk(true);
                }
                PointerStyle::SoftDot => {
                    self.cat_controller.grab_with_standoff(2.0, 0.0, 0.0, None);
                    self.cat_controller.set_laser_stalk(false);
                }
                PointerStyle::System => {
                    self.cat_controller.drop_pointer_grab();
                    self.cat_controller.set_laser_stalk(false);
                }
            }
        } else {
            self.cat_controller.drop_pointer_grab();
            self.cat_controller.set_laser_stalk(false);
        }
    }

    fn update_cursor_morph<C: CursorController>(
        &mut self,
        _os_kind: CursorKind,
        _cursor_ctrl: &C,
        dt: f32,
    ) {
        // Semantic cursors (I-Beam / Resize / Crosshair) yield directly to the crisp native OS
        // cursor via `CursorRecoveryGuard::set_semantic_cursor_yield`; never self-draw pixelated
        // scanline cursors over custom pointer styles.
        self.cursor_morph.set_target(CursorKind::Arrow, None);
        self.cursor_morph.update(dt);
    }

    fn effective_cursor_flags(&mut self, os_kind: CursorKind, now_ms: f64) -> (bool, bool) {
        let raw_text_cursor = matches!(os_kind, CursorKind::IBeam | CursorKind::Crosshair);
        if raw_text_cursor {
            self.last_text_cursor_ms = Some(now_ms);
        }
        let effective_text_cursor = raw_text_cursor
            || self
                .last_text_cursor_ms
                .is_some_and(|t| now_ms - t < CURSOR_KIND_RELEASE_MS);

        let raw_interactive = is_interactive_cursor(os_kind);
        if raw_interactive {
            self.last_interactive_cursor_ms = Some(now_ms);
        }
        let effective_interactive = raw_interactive
            || self
                .last_interactive_cursor_ms
                .is_some_and(|t| now_ms - t < CURSOR_KIND_RELEASE_MS);
        (effective_text_cursor, effective_interactive)
    }

    fn effective_semantic_yield(
        &mut self,
        os_kind: CursorKind,
        cursor_pos: Vec2,
        now_ms: f64,
    ) -> bool {
        if !self.config.pointer_semantic_morph {
            self.last_semantic_yield_ms = None;
            return false;
        }
        if should_yield_to_native_semantic_cursor(os_kind) {
            self.last_semantic_yield_ms = Some(now_ms);
            self.last_semantic_yield_pos = cursor_pos;
            return true;
        }
        // Moving onto a clickable target (PointingHand) exits text yield immediately so the
        // toy cursor perks up right away without feeling sluggish.
        if os_kind == CursorKind::PointingHand {
            self.last_semantic_yield_ms = None;
            return false;
        }
        if let Some(last_ms) = self.last_semantic_yield_ms {
            let within_grace = now_ms - last_ms < SEMANTIC_YIELD_RELEASE_MS;
            let near_last =
                cursor_pos.distance(self.last_semantic_yield_pos) < SEMANTIC_YIELD_FAST_EXIT_PX;
            if within_grace && near_last {
                return true;
            }
        }
        self.last_semantic_yield_ms = None;
        false
    }

    fn cursor_draw_params(
        &self,
        hotspot_pos: Vec2,
        dot_radius: f32,
        dot_rim: f32,
        morph_progress: f32,
    ) -> CursorDrawParams {
        CursorDrawParams {
            hotspot_pos,
            style: self.config.pointer_style,
            pointer_scale: self.config.pointer_scale,
            dot_radius,
            dot_rim,
            morph_t: morph_progress,
            shape_rows: self.cursor_morph.sample_rows(),
            physics: self.pointer_snapshot,
        }
    }

    fn hide_cursor_overlay_if_visible<O2: PlatformOverlay>(
        &mut self,
        cursor_overlay: Option<&mut O2>,
    ) -> Result<(), PlatformError> {
        self.last_cursor_key = None;
        if let Some(cursor_overlay) = cursor_overlay {
            if cursor_overlay.is_visible() {
                cursor_overlay.hide()?;
            }
        }
        Ok(())
    }

    /// Selects a pointer style and immediately reconciles native cursor hiding. Custom styles use
    /// Replace mode; if hiding is unavailable, the style reverts to `System`.
    pub fn set_pointer_style<C: CursorController>(
        &mut self,
        style: PointerStyle,
        cursor_ctrl: &mut C,
    ) -> CursorMode {
        let requested_mode = style.cursor_mode();
        self.recovery.set_desired_mode(requested_mode);
        self.config.pointer_style = style;
        self.reset_pointer_interaction();
        self.reset_pointer_physics();
        self.invalidate_frame_cache();
        let _ = self.reconcile_cursor_visibility(cursor_ctrl);
        let actual_mode = self.recovery.effective_mode();
        if requested_mode == CursorMode::Replace && actual_mode != CursorMode::Replace {
            self.config.pointer_style = PointerStyle::System;
            self.reset_pointer_physics();
        }
        actual_mode
    }

    /// Toggles paused state, immediately hiding/showing the overlay and restoring the system cursor when paused.
    #[allow(dead_code)]
    pub fn set_paused<O: PlatformOverlay, C: CursorController>(
        &mut self,
        paused: bool,
        overlay: &mut O,
        cursor_ctrl: &mut C,
    ) -> Result<(), PlatformError> {
        self.set_paused_with_cursor_overlay(
            paused,
            overlay,
            None::<&mut petxcursor_platform::StubOverlay>,
            cursor_ctrl,
        )
    }

    pub fn set_paused_with_cursor_overlay<
        O: PlatformOverlay,
        O2: PlatformOverlay,
        C: CursorController,
    >(
        &mut self,
        paused: bool,
        overlay: &mut O,
        cursor_overlay: Option<&mut O2>,
        cursor_ctrl: &mut C,
    ) -> Result<(), PlatformError> {
        self.recovery.set_paused(paused);
        self.invalidate_frame_cache();
        let _ = self.reconcile_cursor_visibility(cursor_ctrl);
        if paused {
            self.reset_pointer_interaction();
            overlay.hide()?;
            self.hide_cursor_overlay_if_visible(cursor_overlay)?;
        } else {
            overlay.show()?;
        }
        Ok(())
    }

    /// Applies OS sleep/wake, session switch, Space change, and termination lifecycle events.
    #[allow(dead_code)]
    pub fn apply_lifecycle_events<O: PlatformOverlay, C: CursorController>(
        &mut self,
        events: &PlatformLifecycleEvents,
        overlay: &mut O,
        cursor_ctrl: &mut C,
    ) {
        self.apply_lifecycle_events_with_cursor_overlay(
            events,
            overlay,
            None::<&mut petxcursor_platform::StubOverlay>,
            cursor_ctrl,
        );
    }

    pub fn apply_lifecycle_events_with_cursor_overlay<
        O: PlatformOverlay,
        O2: PlatformOverlay,
        C: CursorController,
    >(
        &mut self,
        events: &PlatformLifecycleEvents,
        overlay: &mut O,
        cursor_overlay: Option<&mut O2>,
        cursor_ctrl: &mut C,
    ) {
        if events.will_sleep {
            self.recovery.set_system_sleeping(true);
        }
        if events.did_wake {
            self.recovery.set_system_sleeping(false);
        }
        if events.session_resigned {
            self.recovery.set_session_inactive(true);
        }
        if events.session_became_active {
            self.recovery.set_session_inactive(false);
        }
        if events.active_space_changed {
            self.recovery
                .set_on_active_space(overlay.is_on_active_space());
        }
        if events.terminating {
            self.recovery.mark_terminating();
        }
        if events.any() {
            self.invalidate_frame_cache();
            let _ = self.reconcile_cursor_visibility(cursor_ctrl);
            if !self.recovery.evaluate().should_show_overlay {
                self.reset_pointer_interaction();
                if overlay.is_visible() {
                    let _ = overlay.hide();
                }
                let _ = self.hide_cursor_overlay_if_visible(cursor_overlay);
            }
        }
    }

    /// Evaluates the current foreground application against `blacklist_apps` and `pause_on_fullscreen`.
    /// Immediately hides the overlay and restores the native OS cursor when entering an auto-paused app,
    /// and smoothly resumes when focus leaves. Returns `true` if the auto-pause status changed.
    #[allow(dead_code)]
    pub fn update_foreground_app<O: PlatformOverlay, C: CursorController>(
        &mut self,
        app: &ForegroundApp,
        overlay: &mut O,
        cursor_ctrl: &mut C,
    ) -> bool {
        self.update_foreground_app_with_cursor_overlay(
            app,
            overlay,
            None::<&mut petxcursor_platform::StubOverlay>,
            cursor_ctrl,
        )
    }

    pub fn update_foreground_app_with_cursor_overlay<
        O: PlatformOverlay,
        O2: PlatformOverlay,
        C: CursorController,
    >(
        &mut self,
        app: &ForegroundApp,
        overlay: &mut O,
        cursor_overlay: Option<&mut O2>,
        cursor_ctrl: &mut C,
    ) -> bool {
        let next_reason = evaluate_auto_pause(
            app,
            &self.config.blacklist_apps,
            self.config.pause_on_fullscreen,
        );
        if next_reason == self.auto_paused_reason {
            return false;
        }

        let now_auto_paused = next_reason.is_some();
        self.auto_paused_reason = next_reason;
        self.recovery.set_auto_paused(now_auto_paused);
        self.invalidate_frame_cache();

        let _ = self.reconcile_cursor_visibility(cursor_ctrl);
        let directive = self.recovery.evaluate();
        if !directive.should_show_overlay {
            self.reset_pointer_interaction();
            if overlay.is_visible() {
                let _ = overlay.hide();
            }
            let _ = self.hide_cursor_overlay_if_visible(cursor_overlay);
        } else if !overlay.is_visible() {
            let _ = overlay.show();
        }
        true
    }

    /// Cleanly tears down the runtime, restoring the OS cursor and hiding the overlay surface.
    #[allow(dead_code)]
    pub fn shutdown<O: PlatformOverlay, C: CursorController>(
        &mut self,
        overlay: &mut O,
        cursor_ctrl: &mut C,
    ) {
        self.shutdown_with_cursor_overlay(
            overlay,
            None::<&mut petxcursor_platform::StubOverlay>,
            cursor_ctrl,
        );
    }

    pub fn shutdown_with_cursor_overlay<
        O: PlatformOverlay,
        O2: PlatformOverlay,
        C: CursorController,
    >(
        &mut self,
        overlay: &mut O,
        cursor_overlay: Option<&mut O2>,
        cursor_ctrl: &mut C,
    ) {
        self.recovery.mark_terminating();
        let _ = cursor_ctrl.restore_system_cursor();
        self.recovery.on_restored();
        self.reset_pointer_interaction();
        let _ = overlay.hide();
        let _ = self.hide_cursor_overlay_if_visible(cursor_overlay);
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

        self.procedural_style = ProceduralStyle::from_pack(&pack);
        if let Some(style) = self.procedural_style.as_ref() {
            self.cat_controller.set_rig_shape(
                style.profile.archetype,
                style.profile.walk_stance,
                style.profile.torso_shape,
            );
        }
        let pet_scale = (pack.manifest.display.scale * self.config.scale).clamp(0.3, 4.0) as f64;
        self.cat_controller.set_scale(pet_scale);
        self.cat_controller
            .set_timing(controller_timing_from(&pack));
        self.cat_controller.set_follow_tuning(
            self.config.follow_distance as f64,
            self.config.follow_speed as f64,
        );
        self.cat_controller
            .set_follow_responsiveness(self.config.follow_responsiveness as f64);

        let motion_cfg = motion_config_from(&pack, &self.config);
        let sm_cfg = state_machine_config_from(&pack, &self.config);
        self.cursor_morph
            .set_dot_radius(pack.manifest.cursor.dot_radius);
        self.motion.set_config(motion_cfg);
        self.state_machine.set_config(sm_cfg);
        self.state_machine
            .set_one_shot_overrides(one_shot_overrides_from(&pack));

        self.pack_cache.set_active(pack);
        self.invalidate_frame_cache();
        actual_id
    }

    /// Hot-applies an updated `AppConfig` (e.g. received live from `--settings` IPC).
    /// Returns `true` if `CursorMode::Replace` degraded back to `Companion` on this host.
    pub fn apply_config<C: CursorController>(
        &mut self,
        mut new_config: AppConfig,
        packs_dir: Option<&Path>,
        cursor_ctrl: &mut C,
    ) -> bool {
        new_config.sanitize();

        let pack_changed = new_config.active_pack_id != self.active_pack_id();
        let requested_style = new_config.pointer_style;
        let requested_mode = requested_style.cursor_mode();
        let style_changed = requested_style != self.config.pointer_style;
        let mode_changed = requested_mode != self.cursor_mode();
        let reset_cursor_hysteresis = new_config.text_auto_shrink != self.config.text_auto_shrink
            || new_config.occlusion_on_interactive_cursor
                != self.config.occlusion_on_interactive_cursor
            || new_config.occlusion_mode != self.config.occlusion_mode
            || new_config.pointer_semantic_morph != self.config.pointer_semantic_morph;

        let requested_pack = new_config.active_pack_id.clone();
        self.config = new_config;
        if reset_cursor_hysteresis {
            self.last_text_cursor_ms = None;
            self.last_interactive_cursor_ms = None;
            self.last_semantic_yield_ms = None;
        }

        if pack_changed {
            let _ = self.select_pack(&requested_pack, packs_dir);
        } else if let Some(pack) = self.pack_cache.active() {
            let pet_scale =
                (pack.manifest.display.scale * self.config.scale).clamp(0.3, 4.0) as f64;
            self.cat_controller.set_scale(pet_scale);
            self.cat_controller.set_timing(controller_timing_from(pack));
            self.cat_controller.set_follow_tuning(
                self.config.follow_distance as f64,
                self.config.follow_speed as f64,
            );
            self.cat_controller
                .set_follow_responsiveness(self.config.follow_responsiveness as f64);
            let motion_cfg = motion_config_from(pack, &self.config);
            let sm_cfg = state_machine_config_from(pack, &self.config);
            self.motion.set_config(motion_cfg);
            self.state_machine.set_config(sm_cfg);
        }

        let mut degraded = false;
        if style_changed || mode_changed {
            let actual = self.set_pointer_style(requested_style, cursor_ctrl);
            degraded = requested_mode == CursorMode::Replace && actual != CursorMode::Replace;
        }

        self.invalidate_frame_cache();
        degraded
    }

    /// Sets the logical virtual-desktop bounding rectangle `(min, max)` enclosing all displays.
    pub fn set_desktop_bounds(&mut self, min: Vec2, max: Vec2) {
        if min.x.is_finite()
            && min.y.is_finite()
            && max.x.is_finite()
            && max.y.is_finite()
            && max.x > min.x
            && max.y > min.y
        {
            self.desktop_bounds = Some((min, max));
        }
    }

    /// Returns the last simulated logical screen position of the pet root.
    pub fn last_root_screen_pos(&self) -> Vec2 {
        self.last_root_screen_pos
    }

    /// Triggers an immediate semantic pet action on the live overlay (e.g. from settings preview).
    pub fn trigger_preview_action(&mut self, action: PetAction) {
        if self.procedural_style.is_some() {
            self.cat_controller.trigger(action);
        } else {
            self.state_machine.trigger_action(action);
        }
        self.invalidate_frame_cache();
    }

    fn reconcile_cursor_visibility<C: CursorController>(&mut self, cursor_ctrl: &mut C) -> bool {
        let directive = self.recovery.evaluate();
        if directive.needs_restore_call {
            if let Err(err) = cursor_ctrl.restore_system_cursor() {
                tracing::warn!(error = %err, "failed to restore native system cursor");
            }
            self.recovery.on_restored();
            return false;
        }

        if directive.needs_hide_call {
            if !cursor_ctrl.supports_hide() {
                let reason = "system cursor hiding is unsupported on this host".to_string();
                tracing::warn!("{reason}; degrading to Companion mode");
                self.recovery.on_hide_failed(reason);
                self.config.pointer_style = PointerStyle::System;
                self.reset_pointer_interaction();
                self.reset_pointer_physics();
                return true;
            }
            match cursor_ctrl.hide_system_cursor() {
                Ok(()) => {
                    self.recovery.on_hide_succeeded();
                }
                Err(err) => {
                    let reason = err.to_string();
                    tracing::warn!(error = %reason, "cursor hiding failed; degrading to Companion mode");
                    let _ = cursor_ctrl.restore_system_cursor();
                    self.recovery.on_hide_failed(reason);
                    self.config.pointer_style = PointerStyle::System;
                    self.reset_pointer_interaction();
                    self.reset_pointer_physics();
                    return true;
                }
            }
        } else if directive.should_hide_system_cursor {
            if let Err(err) = cursor_ctrl.ensure_hidden_state() {
                let reason = err.to_string();
                tracing::warn!(error = %reason, "cursor hiding lost/refused; degrading to Companion mode");
                let _ = cursor_ctrl.restore_system_cursor();
                self.recovery.on_hide_failed(reason);
                self.config.pointer_style = PointerStyle::System;
                self.reset_pointer_interaction();
                self.reset_pointer_physics();
                return true;
            }
        }
        false
    }

    /// Advances simulation by `dt` seconds and updates the native overlay only when pixels or position changed.
    pub fn tick<O: PlatformOverlay, C: CursorController>(
        &mut self,
        input: InputSnapshot,
        screen: ScreenInfo,
        cursor_in_bounds: bool,
        dt: f32,
        overlay: &mut O,
        cursor_ctrl: &mut C,
    ) -> Result<CompanionTickOutcome, PlatformError> {
        self.tick_with_cursor_overlay(
            input,
            screen,
            cursor_in_bounds,
            dt,
            overlay,
            None::<&mut petxcursor_platform::StubOverlay>,
            cursor_ctrl,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn tick_with_cursor_overlay<
        O: PlatformOverlay,
        O2: PlatformOverlay,
        C: CursorController,
    >(
        &mut self,
        input: InputSnapshot,
        screen: ScreenInfo,
        cursor_in_bounds: bool,
        dt: f32,
        overlay: &mut O,
        mut cursor_overlay: Option<&mut O2>,
        cursor_ctrl: &mut C,
    ) -> Result<CompanionTickOutcome, PlatformError> {
        let dt_clamped = dt.clamp(1.0 / 240.0, 0.1);
        let now_ms = self.elapsed_ms + (dt_clamped as f64) * 1000.0;

        self.recovery
            .set_on_active_space(overlay.is_on_active_space());
        self.recovery.set_cursor_in_bounds(cursor_in_bounds);

        if !self.recovery.is_paused()
            && !self.recovery.is_auto_paused()
            && self.recovery.evaluate().should_show_overlay
        {
            cursor_ctrl.poll_cursor_state();
        }
        let os_kind = cursor_ctrl.current_cursor_kind();
        if self.recovery.effective_mode() == CursorMode::Replace {
            self.recovery
                .set_native_cursor_showing(cursor_ctrl.is_native_cursor_showing());
            let yield_to_native = self.effective_semantic_yield(os_kind, input.cursor_pos, now_ms);
            self.recovery.set_semantic_cursor_yield(yield_to_native);
        } else {
            self.recovery.set_native_cursor_showing(true);
            self.recovery.set_semantic_cursor_yield(false);
            self.last_semantic_yield_ms = None;
        }

        let mode_degraded = self.reconcile_cursor_visibility(cursor_ctrl);
        let directive = self.recovery.evaluate();
        self.last_pointer_pos = input.cursor_pos;

        if !directive.should_show_overlay {
            self.reset_pointer_interaction();
            self.reset_pointer_physics();
            if overlay.is_visible() {
                overlay.hide()?;
            }
            self.hide_cursor_overlay_if_visible(cursor_overlay.as_deref_mut())?;
            return Ok(CompanionTickOutcome::idle_hidden(
                self.last_action,
                mode_degraded,
            ));
        }

        let semantic_yielding_toy = self.recovery.effective_mode() == CursorMode::Replace
            && self.recovery.is_semantic_cursor_yield()
            && self.config.pointer_style.is_custom()
            && cursor_ctrl.is_native_cursor_showing();

        if directive.should_draw_self_cursor {
            self.pointer_physics.set_visible_target(true);
            self.pointer_physics
                .set_hover_emphasis(os_kind == CursorKind::PointingHand);
            self.pointer_snapshot = self.pointer_physics.update(
                self.config.pointer_style,
                input.cursor_pos,
                input.buttons.left,
                self.config.pointer_scale,
                dt,
            );
        } else if semantic_yielding_toy {
            // Smoothly retract/dissolve the toy pointer around the revealed native semantic
            // cursor while preserving 3D yarn orientation and cursor tracking continuity.
            self.pointer_snapshot = self.pointer_physics.update_yielding(
                self.config.pointer_style,
                input.cursor_pos,
                dt,
            );
        } else {
            self.reset_pointer_physics();
        }

        let should_render_cursor_layer = directive.should_draw_self_cursor
            || (semantic_yielding_toy && self.pointer_snapshot.presence > TOY_PRESENCE_VISIBLE_EPS);

        if !should_render_cursor_layer {
            self.hide_cursor_overlay_if_visible(cursor_overlay.as_deref_mut())?;
        }

        let separate_cursor_overlay = cursor_overlay.is_some();
        if !separate_cursor_overlay {
            self.last_cursor_key = None;
        }

        if let Some(style) = self.procedural_style.clone() {
            return self.tick_procedural(
                style,
                input,
                screen,
                dt,
                directive.should_draw_self_cursor,
                should_render_cursor_layer,
                separate_cursor_overlay,
                mode_degraded,
                overlay,
                cursor_overlay,
                cursor_ctrl,
            );
        }

        self.tick_sprite_pack(
            input,
            screen,
            dt,
            directive.should_draw_self_cursor,
            should_render_cursor_layer,
            separate_cursor_overlay,
            mode_degraded,
            overlay,
            cursor_overlay,
            cursor_ctrl,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_procedural<O: PlatformOverlay, O2: PlatformOverlay, C: CursorController>(
        &mut self,
        style: ProceduralStyle,
        input: InputSnapshot,
        screen: ScreenInfo,
        dt: f32,
        should_draw_self_cursor: bool,
        should_render_cursor_layer: bool,
        separate_cursor_overlay: bool,
        mode_degraded: bool,
        overlay: &mut O,
        mut cursor_overlay: Option<&mut O2>,
        cursor_ctrl: &mut C,
    ) -> Result<CompanionTickOutcome, PlatformError> {
        let dt_clamped = dt.clamp(1.0 / 240.0, 0.1);
        self.elapsed_ms += (dt_clamped as f64) * 1000.0;
        let now_ms = self.elapsed_ms;

        // Keep OS cursor wait mapped to procedural `loading` spinner.
        let os_kind = cursor_ctrl.current_cursor_kind();
        self.cat_controller
            .set_loading(matches!(os_kind, CursorKind::Wait));
        let (effective_text_cursor, interactive_kind) =
            self.effective_cursor_flags(os_kind, now_ms);
        let allow_toy_hold = should_draw_self_cursor
            && !matches!(os_kind, CursorKind::Wait)
            && self.config.pointer_style.is_custom();
        if allow_toy_hold && input.buttons.left {
            if !self.left_down_prev || self.left_press_ms.is_none() {
                self.left_press_ms = Some(now_ms);
                self.left_press_pos = input.cursor_pos;
            }
            if let Some(press_ms) = self.left_press_ms {
                if now_ms - press_ms >= 160.0
                    || input.cursor_pos.distance(self.left_press_pos) >= 4.0
                {
                    self.pointer_hold_active = true;
                }
            }
        } else {
            self.left_press_ms = None;
            self.pointer_hold_active = false;
        }
        self.left_down_prev = input.buttons.left;

        let toy_interacting_pre = self.pointer_hold_active
            || (allow_toy_hold && input.buttons.left)
            || self.last_grip_weight > 0.05
            || self.last_stalk_weight > 0.05;
        let suppress = self.last_petting_or_spinning || toy_interacting_pre;
        let hover_hit = self.config.occlusion_on_hover
            && !suppress
            && input.cursor_pos.distance(self.last_body_center) < self.last_body_radius;
        let interactive_hit = self.config.occlusion_on_interactive_cursor
            && !suppress
            && (interactive_kind || (!allow_toy_hold && input.buttons.left));
        let target_shrink = if self.config.text_auto_shrink && effective_text_cursor {
            self.config.text_shrink_scale
        } else {
            1.0
        };
        let shrink_tau = if target_shrink < self.current_shrink_mult {
            0.10
        } else {
            0.16
        };
        self.current_shrink_mult = damp(
            self.current_shrink_mult,
            target_shrink,
            dt_clamped,
            shrink_tau,
        );
        let (pack_scale, dot_radius, dot_rim) = self
            .pack_cache
            .active()
            .map(|p| {
                (
                    p.manifest.display.scale,
                    p.manifest.cursor.dot_radius,
                    p.manifest.cursor.dot_rim,
                )
            })
            .unwrap_or((1.0, 5.0, 1.5));
        let pet_scale = (pack_scale * self.config.scale * self.current_shrink_mult).clamp(0.3, 4.0);

        let (bounds_min, bounds_max) = self
            .desktop_bounds
            .unwrap_or_else(|| (screen.origin, screen.origin + screen.size));
        if bounds_max.x - bounds_min.x > 64.0 && bounds_max.y - bounds_min.y > 64.0 {
            self.cat_controller.set_bounds_rect(
                bounds_min.x as f64,
                bounds_min.y as f64,
                bounds_max.x as f64,
                bounds_max.y as f64,
            );
        }

        let target_cursor = if toy_interacting_pre && self.config.pointer_style.is_custom() {
            input.cursor_pos
        } else {
            apply_offset(input.cursor_pos, self.config.offset)
        };
        self.update_pointer_hold_interaction(pet_scale);
        // Feed pointer, clicks, scroll, and volume-key meow events.
        self.cat_controller.pointer_move(
            target_cursor.x as f64,
            target_cursor.y as f64,
            Some(now_ms),
        );

        if input.just_pressed.left && input.just_pressed.right {
            self.cat_controller
                .press(PawSide::Both, Some(target_cursor), Some(now_ms));
        } else {
            if input.just_pressed.left {
                self.cat_controller
                    .press(PawSide::Left, Some(target_cursor), Some(now_ms));
            }
            if input.just_pressed.right {
                self.cat_controller
                    .press(PawSide::Right, Some(target_cursor), Some(now_ms));
            }
            if input.just_pressed.middle {
                self.cat_controller
                    .press(PawSide::Both, Some(target_cursor), Some(now_ms));
            }
        }

        if input.scroll_delta.abs() > 1e-3 || input.scroll_delta_x.abs() > 1e-3 {
            self.cat_controller.scroll(
                input.scroll_delta_x as f64,
                input.scroll_delta as f64,
                Some(now_ms),
            );
        }

        if let Some(vol) = input.volume_event {
            let loud = match vol {
                VolumeEvent::Up => 1.0,
                VolumeEvent::Down => 0.55,
                VolumeEvent::Mute => 0.35,
            };
            self.cat_controller.meow(loud);
        }

        if should_draw_self_cursor {
            self.update_cursor_morph(os_kind, cursor_ctrl, dt_clamped);
        }

        self.cat_controller.set_scale(pet_scale as f64);
        let dodge_enabled = matches!(
            self.config.occlusion_mode,
            OcclusionMode::Dodge | OcclusionMode::DodgeAndFade
        );
        self.cat_controller.set_occlusion_input(OcclusionInput {
            dodge_enabled,
            interactive_cursor: interactive_hit,
            cursor_in_body: hover_hit,
        });

        let tick_out = self.cat_controller.update(dt_clamped as f64, Some(now_ms));
        self.last_action = tick_out.state;
        self.last_root_screen_pos = tick_out.root_screen_pos;
        self.last_body_center = tick_out.body_center_screen;
        self.last_body_radius = tick_out.body_radius_px;
        self.last_petting_or_spinning = tick_out.petting_or_spinning;
        self.last_grip_weight = tick_out.grip_weight;
        self.last_stalk_weight = tick_out.stalk_weight;
        let toy_swatting = allow_toy_hold
            && matches!(
                tick_out.state,
                PetAction::PawLeft | PetAction::PawRight | PetAction::PawBoth
            );
        let toy_interacting_now = self.pointer_hold_active
            || (allow_toy_hold && input.buttons.left)
            || toy_swatting
            || tick_out.grip_weight > 0.05
            || tick_out.stalk_weight > 0.05;
        let suppress_now = tick_out.petting_or_spinning || toy_interacting_now;
        let cat_pressing = matches!(
            self.config.pointer_style,
            PointerStyle::YarnBall | PointerStyle::Bone
        ) && tick_out.grip_weight > 0.15;
        self.pointer_physics.set_cat_pressing(cat_pressing);
        if tick_out.paw_hit.is_some()
            && should_draw_self_cursor
            && self.config.pointer_style.is_custom()
        {
            let mut swat_dir = (input.cursor_pos - tick_out.root_screen_pos).normalized_or_zero();
            if swat_dir.length_sq() <= f32::EPSILON {
                swat_dir = Vec2::new(1.0, 0.0);
            }
            self.pointer_physics
                .on_paw_hit(self.config.pointer_style, swat_dir);
            self.pointer_snapshot = self.pointer_physics.snapshot();
        }

        let body_center = tick_out.body_center_screen;
        let body_radius = tick_out.body_radius_px;
        let cursor_distance = input.cursor_pos.distance(body_center);
        let hover_strength = if self.config.occlusion_on_hover && !suppress_now {
            smoothstep_range(body_radius * 1.45, body_radius * 0.85, cursor_distance)
        } else {
            0.0
        };
        let hover_now = hover_strength > 0.01;
        let interactive_hit_now = self.config.occlusion_on_interactive_cursor
            && !suppress_now
            && (interactive_kind || (!allow_toy_hold && input.buttons.left));
        let interactive_near_strength = if interactive_hit_now {
            smoothstep_range(body_radius * 2.55, body_radius * 1.65, cursor_distance)
        } else {
            0.0
        };
        let rest_hit = self.config.occlusion_on_rest
            && matches!(self.last_action, PetAction::Sit | PetAction::Sleep);
        let target_opacity = occlusion_target_opacity_smooth(
            &self.config,
            hover_strength,
            interactive_hit_now,
            interactive_near_strength,
            rest_hit,
        );
        let opacity_tau = if toy_interacting_now {
            0.06
        } else if target_opacity < self.current_opacity {
            0.085
        } else {
            0.18
        };
        self.current_opacity = damp(
            self.current_opacity,
            target_opacity,
            dt_clamped,
            opacity_tau,
        );

        let triggered_sound_action = if let Some((_, next)) = tick_out.state_changed {
            if crate::audio::SoundCue::from_action(next).is_some() {
                Some(next)
            } else {
                None
            }
        } else if tick_out.paw_hit.is_some() {
            Some(PetAction::PawLeft)
        } else {
            None
        };

        let is_low_power = tick_out.is_low_power && self.config.low_power_idle;
        let morph_animating = should_render_cursor_layer && self.cursor_morph.is_animating();
        let physics_animating =
            self.cursor_mode() == CursorMode::Replace && self.pointer_physics.is_active();
        let settling = (target_opacity - self.current_opacity).abs() > 0.005
            || (target_shrink - self.current_shrink_mult).abs() > 0.005;
        let next_interval_ms =
            if is_low_power && !morph_animating && !physics_animating && !settling {
                low_power_interval_ms(tick_out.state)
            } else {
                16
            };

        let distant_alpha = if should_draw_self_cursor
            && !self.config.pointer_style.is_custom()
            && tick_out.away_px > 24.0
        {
            ((tick_out.away_px - 24.0) / 38.0).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let include_cursor_in_cat = should_render_cursor_layer && !separate_cursor_overlay;
        let is_physical_toy = matches!(
            self.config.pointer_style,
            PointerStyle::YarnBall | PointerStyle::Bone
        );
        let dx_to_cat = (input.cursor_pos.x - tick_out.root_screen_pos.x).abs();
        let dy_to_cat = (input.cursor_pos.y - tick_out.root_screen_pos.y).abs();
        let near_for_depth = dx_to_cat < 88.0 * pet_scale && dy_to_cat < 110.0 * pet_scale;
        let depth_hyst = 5.0 * pet_scale.clamp(0.7, 1.5);
        let behind_cat_y = if self.last_cursor_under_pet {
            input.cursor_pos.y < tick_out.root_screen_pos.y + depth_hyst
        } else {
            input.cursor_pos.y < tick_out.root_screen_pos.y - depth_hyst
        };
        let cursor_under_pet = should_render_cursor_layer
            && is_physical_toy
            && (tick_out.grip_weight > 0.05 || (near_for_depth && behind_cat_y));
        let include_cursor_bounds = include_cursor_in_cat || cursor_under_pet;
        let (ideal_origin, logical_size) = compute_procedural_canvas_rect(
            tick_out.root_screen_pos,
            input.cursor_pos,
            pet_scale,
            include_cursor_bounds,
            &tick_out.click_ripples,
        );
        let screen_origin = if let Some((prev_origin, prev_size)) = self.last_procedural_origin {
            if prev_size == logical_size
                && procedural_content_fits_origin(
                    prev_origin,
                    prev_size,
                    tick_out.root_screen_pos,
                    input.cursor_pos,
                    pet_scale,
                    include_cursor_bounds,
                    &tick_out.click_ripples,
                )
            {
                prev_origin
            } else {
                ideal_origin
            }
        } else {
            ideal_origin
        };
        self.last_procedural_origin = Some((screen_origin, logical_size));

        let dpi_scale = if screen.dpi_scale.is_finite() && screen.dpi_scale > 0.25 {
            screen.dpi_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };

        let pet_local = tick_out.root_screen_pos - screen_origin;
        let cursor_local = input.cursor_pos - screen_origin;
        let morph_progress = self.cursor_morph.progress();
        let morph_bucket = if include_cursor_bounds {
            (morph_progress * 1000.0).round() as u16
        } else {
            0
        };
        let pet_opacity = pet_opacity_params(
            &self.config,
            self.current_opacity,
            pet_scale,
            cursor_local,
            rest_hit,
            hover_now,
            interactive_hit_now,
        );
        let (opacity_bucket, spotlight_enabled, spotlight_center_x, spotlight_center_y) =
            pet_opacity_key(&pet_opacity, self.current_opacity);

        let local_ripples: Vec<ClickRipple> = tick_out
            .click_ripples
            .iter()
            .map(|r| ClickRipple {
                screen_pos: r.screen_pos - screen_origin,
                progress: r.progress,
            })
            .collect();

        let animated_parts = style.has_part_motion();
        let key = ProceduralFrameKey {
            style_hash: style.cache_hash(),
            pose_hash: hash_procedural_pose(&tick_out.pose),
            anim_phase_millirad: if animated_parts {
                (tick_out.anim_phase * 1000.0).round() as i64
            } else {
                0
            },
            speed_norm_bucket: if animated_parts {
                (tick_out.speed_norm * 10_000.0).round() as u16
            } else {
                0
            },
            origin_x: screen_origin.x as i32,
            origin_y: screen_origin.y as i32,
            pet_local_x2: (pet_local.x * 2.0).round() as i32,
            pet_local_y2: (pet_local.y * 2.0).round() as i32,
            logical_size,
            dpi_bits: dpi_scale.to_bits(),
            pet_scale_bits: pet_scale.to_bits(),
            shadow_enabled: self.config.shadow_enabled,
            effects_enabled: self.config.effects_enabled,
            ripple_hash: hash_ripples(&local_ripples),
            distant_alpha_bucket: if include_cursor_in_cat {
                (distant_alpha * 50.0).round() as u8
            } else {
                0
            },
            draw_self_cursor: include_cursor_bounds,
            cursor_under_pet,
            cursor_local_x2: if include_cursor_bounds {
                (cursor_local.x * 2.0).round() as i32
            } else {
                0
            },
            cursor_local_y2: if include_cursor_bounds {
                (cursor_local.y * 2.0).round() as i32
            } else {
                0
            },
            morph_bucket,
            cursor_shape_hash: if include_cursor_bounds {
                self.cursor_morph.target_shape_hash()
            } else {
                0
            },
            opacity_bucket,
            spotlight_enabled,
            spotlight_center_x,
            spotlight_center_y,
            pointer: PointerDrawKey::new(
                include_cursor_bounds,
                self.config.pointer_style,
                self.config.pointer_scale,
                &self.pointer_snapshot,
            ),
        };

        let cursor_presented_before_cat =
            if separate_cursor_overlay && should_render_cursor_layer && !cursor_under_pet {
                if let Some(cursor_overlay) = cursor_overlay.as_deref_mut() {
                    self.present_cursor_overlay(
                        cursor_overlay,
                        input.cursor_pos,
                        dpi_scale,
                        dot_radius,
                        dot_rim,
                        morph_progress,
                        distant_alpha,
                    )?
                } else {
                    false
                }
            } else {
                false
            };

        let mut cat_presented = false;
        if self.last_procedural_key.as_ref() != Some(&key) || !overlay.is_visible() {
            let fallback_coat = ProceduralCoat::from_pack_id(self.active_pack_id())
                .unwrap_or(ProceduralCoat::Black);
            let req = ProceduralRenderRequest {
                logical_size,
                dpi_scale,
                pet_pos: pet_local,
                pet_scale,
                coat: fallback_coat,
                outline: true,
                rim: true,
                shadow: self.config.shadow_enabled,
                fx: self.config.effects_enabled,
                debug_bones: false,
                pet_opacity,
                under_pet_cursor: cursor_under_pet.then(|| {
                    self.cursor_draw_params(cursor_local, dot_radius, dot_rim, morph_progress)
                }),
                cursor_overlay: (include_cursor_in_cat && !cursor_under_pet).then(|| {
                    self.cursor_draw_params(cursor_local, dot_radius, dot_rim, morph_progress)
                }),
                distant_hotspot: (include_cursor_in_cat
                    && !cursor_under_pet
                    && distant_alpha > 0.02)
                    .then_some((cursor_local, distant_alpha)),
                click_ripples: local_ripples,
                anim_phase: tick_out.anim_phase,
                speed_norm: tick_out.speed_norm,
            };

            let pixmap = self
                .compositor
                .render_procedural_with_style(&tick_out.pose, &req, Some(style))
                .map_err(|e| PlatformError::OsFailure(format!("procedural render failed: {e}")))?;

            if !overlay.is_visible() {
                overlay.show()?;
            }
            overlay.present(screen_origin, logical_size, dpi_scale, pixmap.data())?;
            self.last_procedural_key = Some(key);
            cat_presented = true;
        }

        let cursor_presented_after_cat = if cursor_under_pet {
            self.hide_cursor_overlay_if_visible(cursor_overlay)?;
            false
        } else {
            false
        };
        self.last_cursor_under_pet = cursor_under_pet;
        let cursor_presented = cursor_presented_before_cat || cursor_presented_after_cat;

        let presented = cat_presented || cursor_presented;
        if presented {
            self.frames_presented += 1;
        } else {
            self.frames_skipped += 1;
        }

        Ok(CompanionTickOutcome {
            next_interval_ms,
            presented,
            action: tick_out.state,
            is_low_power,
            mode_degraded,
            triggered_sound_action,
            meow_loud: tick_out.meow_loud,
            grab_started: tick_out.grab_started,
            grab_dropped: tick_out.grab_dropped,
            purr_loop: tick_out.purr_active,
            roll_loop: tick_out.roll_active,
            sleep_loop: tick_out.sleep_active,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_sprite_pack<O: PlatformOverlay, O2: PlatformOverlay, C: CursorController>(
        &mut self,
        input: InputSnapshot,
        screen: ScreenInfo,
        dt: f32,
        should_draw_self_cursor: bool,
        should_render_cursor_layer: bool,
        separate_cursor_overlay: bool,
        mode_degraded: bool,
        overlay: &mut O,
        mut cursor_overlay: Option<&mut O2>,
        cursor_ctrl: &mut C,
    ) -> Result<CompanionTickOutcome, PlatformError> {
        let dt_clamped = dt.clamp(1.0 / 240.0, 0.1);
        self.elapsed_ms += (dt_clamped as f64) * 1000.0;
        let now_ms = self.elapsed_ms;
        let target_cursor = apply_offset(input.cursor_pos, self.config.offset);
        let motion_step: MotionStep = self.motion.update(target_cursor, dt);
        let state_out: StateOutput = self.state_machine.update(&input, &motion_step, dt);

        let triggered_sound_action = {
            let entered_new = state_out.action != self.last_action
                || state_out.state_elapsed + 1e-4 < self.last_state_elapsed;
            self.last_action = state_out.action;
            self.last_state_elapsed = state_out.state_elapsed;
            if entered_new && crate::audio::SoundCue::from_action(state_out.action).is_some() {
                Some(state_out.action)
            } else {
                None
            }
        };

        let os_kind = cursor_ctrl.current_cursor_kind();
        let (effective_text_cursor, interactive_kind) =
            self.effective_cursor_flags(os_kind, now_ms);
        if should_draw_self_cursor {
            self.update_cursor_morph(os_kind, cursor_ctrl, dt);
        }

        let target_shrink = if self.config.text_auto_shrink && effective_text_cursor {
            self.config.text_shrink_scale
        } else {
            1.0
        };
        let shrink_tau = if target_shrink < self.current_shrink_mult {
            0.10
        } else {
            0.16
        };
        self.current_shrink_mult = damp(
            self.current_shrink_mult,
            target_shrink,
            dt_clamped,
            shrink_tau,
        );

        let morph_animating = should_render_cursor_layer && self.cursor_morph.is_animating();
        let physics_animating =
            self.cursor_mode() == CursorMode::Replace && self.pointer_physics.is_active();

        let Some((display_scale, dot_radius, dot_rim)) = self.pack_cache.active().map(|pack| {
            (
                pack.manifest.display.scale,
                pack.manifest.cursor.dot_radius,
                pack.manifest.cursor.dot_rim,
            )
        }) else {
            let _ = self.hide_cursor_overlay_if_visible(cursor_overlay.as_deref_mut());
            return Ok(CompanionTickOutcome {
                next_interval_ms: (1000.0 / state_out.target_fps.max(1.0)).round() as u32,
                presented: false,
                action: state_out.action,
                is_low_power: state_out.is_low_power,
                mode_degraded,
                triggered_sound_action,
                meow_loud: None,
                grab_started: false,
                grab_dropped: false,
                purr_loop: false,
                roll_loop: false,
                sleep_loop: false,
            });
        };

        let pet_scale =
            (display_scale * self.config.scale * self.current_shrink_mult).clamp(0.3, 4.0);
        let body_center = motion_step.pet_pos - Vec2::new(0.0, 24.0 * pet_scale);
        let body_radius = 32.0 * pet_scale;
        self.last_body_center = body_center;
        self.last_body_radius = body_radius;
        self.last_petting_or_spinning = false;

        let cursor_distance = input.cursor_pos.distance(body_center);
        let hover_strength = if self.config.occlusion_on_hover {
            smoothstep_range(body_radius * 1.45, body_radius * 0.85, cursor_distance)
        } else {
            0.0
        };
        let hover_now = hover_strength > 0.01;
        let interactive_hit = self.config.occlusion_on_interactive_cursor
            && (interactive_kind || (!should_draw_self_cursor && input.buttons.left));
        let interactive_near_strength = if interactive_hit {
            smoothstep_range(body_radius * 2.55, body_radius * 1.65, cursor_distance)
        } else {
            0.0
        };
        let rest_hit = self.config.occlusion_on_rest
            && matches!(self.last_action, PetAction::Sit | PetAction::Sleep);
        let target_opacity = occlusion_target_opacity_smooth(
            &self.config,
            hover_strength,
            interactive_hit,
            interactive_near_strength,
            rest_hit,
        );
        let opacity_tau = if target_opacity < self.current_opacity {
            0.08
        } else {
            0.18
        };
        self.current_opacity = damp(
            self.current_opacity,
            target_opacity,
            dt_clamped,
            opacity_tau,
        );

        let settling = (target_opacity - self.current_opacity).abs() > 0.005
            || (target_shrink - self.current_shrink_mult).abs() > 0.005;
        let mut next_interval_ms = (1000.0 / state_out.target_fps.max(1.0)).round() as u32;
        if settling {
            next_interval_ms = 16;
        } else if morph_animating || physics_animating {
            next_interval_ms = next_interval_ms.min(16);
        }

        let dpi_scale = if screen.dpi_scale.is_finite() && screen.dpi_scale > 0.25 {
            screen.dpi_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        let morph_progress = self.cursor_morph.progress();
        let distant_alpha = if separate_cursor_overlay
            && should_draw_self_cursor
            && !self.config.pointer_style.is_custom()
            && motion_step.distance_to_cursor > 24.0
        {
            ((motion_step.distance_to_cursor - 24.0) / 38.0).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let cursor_presented_before_cat = if separate_cursor_overlay && should_render_cursor_layer {
            if let Some(cursor_overlay) = cursor_overlay {
                self.present_cursor_overlay(
                    cursor_overlay,
                    input.cursor_pos,
                    dpi_scale,
                    dot_radius,
                    dot_rim,
                    morph_progress,
                    distant_alpha,
                )?
            } else {
                false
            }
        } else {
            false
        };

        let pack = self
            .pack_cache
            .active()
            .expect("active pack checked before cursor presentation");
        let sampled = pack.sample_frame(
            state_out.action,
            motion_step.facing_dir,
            motion_step.facing_left,
            state_out.state_elapsed,
        );
        let pack_id = pack.id().to_string();
        let filter = pack.manifest.display.filter;
        let anchor = pack.manifest.display.anchor;
        let mut shadow = pack.manifest.display.shadow;
        if !self.config.shadow_enabled {
            shadow.enabled = false;
        }

        let include_cursor_in_cat = should_render_cursor_layer && !separate_cursor_overlay;
        let (screen_origin, logical_size) = if include_cursor_in_cat {
            compute_replace_canvas_rect(
                motion_step.pet_pos,
                input.cursor_pos,
                sampled.frame.width,
                sampled.frame.height,
                pet_scale,
            )
        } else {
            let size =
                compute_tight_canvas_size(sampled.frame.width, sampled.frame.height, pet_scale);
            let pet_center_local = Vec2::new((size.0 as f32) * 0.5, (size.1 as f32) * 0.72);
            let origin = Vec2::new(
                (motion_step.pet_pos.x - pet_center_local.x).floor(),
                (motion_step.pet_pos.y - pet_center_local.y).floor(),
            );
            (origin, size)
        };

        let pet_local = motion_step.pet_pos - screen_origin;
        let cursor_local = input.cursor_pos - screen_origin;
        let morph_bucket = if include_cursor_in_cat {
            (morph_progress * 1000.0).round() as u16
        } else {
            0
        };
        let pet_opacity = pet_opacity_params(
            &self.config,
            self.current_opacity,
            pet_scale,
            cursor_local,
            rest_hit,
            hover_now,
            interactive_hit,
        );
        let (opacity_bucket, spotlight_enabled, spotlight_center_x, spotlight_center_y) =
            pet_opacity_key(&pet_opacity, self.current_opacity);

        let active_effects = if self.config.effects_enabled {
            state_out.effects.as_slice()
        } else {
            &[]
        };

        let key = PresentedFrameKey {
            pack_id,
            action: sampled.resolved_action,
            frame_index: sampled.frame_index,
            flip_x: sampled.flip_x,
            origin_x: screen_origin.x as i32,
            origin_y: screen_origin.y as i32,
            pet_local_x2: (pet_local.x * 2.0).round() as i32,
            pet_local_y2: (pet_local.y * 2.0).round() as i32,
            logical_size,
            dpi_bits: dpi_scale.to_bits(),
            pet_scale_bits: pet_scale.to_bits(),
            shadow_enabled: self.config.shadow_enabled,
            effect_signature: effect_signature(active_effects),
            draw_self_cursor: include_cursor_in_cat,
            cursor_local_x2: if include_cursor_in_cat {
                (cursor_local.x * 2.0).round() as i32
            } else {
                0
            },
            cursor_local_y2: if include_cursor_in_cat {
                (cursor_local.y * 2.0).round() as i32
            } else {
                0
            },
            morph_bucket,
            cursor_shape_hash: if include_cursor_in_cat {
                self.cursor_morph.target_shape_hash()
            } else {
                0
            },
            opacity_bucket,
            spotlight_enabled,
            spotlight_center_x,
            spotlight_center_y,
            pointer: PointerDrawKey::new(
                include_cursor_in_cat,
                self.config.pointer_style,
                self.config.pointer_scale,
                &self.pointer_snapshot,
            ),
        };

        let mut cat_presented = false;
        if self.last_presented.as_ref() != Some(&key) || !overlay.is_visible() {
            let effects: Vec<PositionedEffect> = active_effects
                .iter()
                .map(|&effect| PositionedEffect {
                    origin: effect_origin(effect, pet_local, cursor_local, pet_scale),
                    effect,
                })
                .collect();

            let cursor_draw = include_cursor_in_cat.then(|| {
                self.cursor_draw_params(cursor_local, dot_radius, dot_rim, morph_progress)
            });

            let req = RenderRequest {
                logical_size,
                dpi_scale,
                pet_pos: pet_local,
                pet_scale,
                flip_x: sampled.flip_x,
                filter,
                anchor,
                shadow,
                pet_opacity,
                cursor_overlay: cursor_draw,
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
            cat_presented = true;
        }

        let cursor_presented = cursor_presented_before_cat;

        let presented = cat_presented || cursor_presented;
        if presented {
            self.frames_presented += 1;
        } else {
            self.frames_skipped += 1;
        }

        Ok(CompanionTickOutcome {
            next_interval_ms,
            presented,
            action: state_out.action,
            is_low_power: state_out.is_low_power,
            mode_degraded,
            triggered_sound_action,
            meow_loud: None,
            grab_started: false,
            grab_dropped: false,
            purr_loop: false,
            roll_loop: false,
            sleep_loop: false,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn present_cursor_overlay<O2: PlatformOverlay>(
        &mut self,
        cursor_overlay: &mut O2,
        cursor_pos: Vec2,
        dpi_scale: f32,
        dot_radius: f32,
        dot_rim: f32,
        morph_progress: f32,
        distant_alpha: f32,
    ) -> Result<bool, PlatformError> {
        const CURSOR_CANVAS_SIZE: (u32, u32) = (96, 96);
        let origin = Vec2::new((cursor_pos.x - 48.0).floor(), (cursor_pos.y - 48.0).floor());
        let cursor_local = cursor_pos - origin;
        let key = CursorOverlayFrameKey {
            origin_x: origin.x as i32,
            origin_y: origin.y as i32,
            logical_size: CURSOR_CANVAS_SIZE,
            dpi_bits: dpi_scale.to_bits(),
            cursor_local_x2: (cursor_local.x * 2.0).round() as i32,
            cursor_local_y2: (cursor_local.y * 2.0).round() as i32,
            morph_bucket: (morph_progress * 1000.0).round() as u16,
            cursor_shape_hash: self.cursor_morph.target_shape_hash(),
            distant_alpha_bucket: (distant_alpha * 50.0).round() as u8,
            pointer: PointerDrawKey::new(
                true,
                self.config.pointer_style,
                self.config.pointer_scale,
                &self.pointer_snapshot,
            ),
        };
        if self.last_cursor_key.as_ref() == Some(&key) && cursor_overlay.is_visible() {
            return Ok(false);
        }

        let params = self.cursor_draw_params(cursor_local, dot_radius, dot_rim, morph_progress);
        let pixmap = self
            .compositor
            .render_cursor_only(
                CURSOR_CANVAS_SIZE,
                dpi_scale,
                &params,
                (distant_alpha > 0.02).then_some((cursor_local, distant_alpha)),
            )
            .map_err(|e| PlatformError::OsFailure(format!("cursor render failed: {e}")))?;

        if !cursor_overlay.is_visible() {
            cursor_overlay.show()?;
        }
        cursor_overlay.present(origin, CURSOR_CANVAS_SIZE, dpi_scale, pixmap.data())?;
        self.last_cursor_key = Some(key);
        Ok(true)
    }
}

fn is_interactive_cursor(kind: CursorKind) -> bool {
    matches!(
        kind,
        CursorKind::PointingHand
            | CursorKind::IBeam
            | CursorKind::Crosshair
            | CursorKind::ResizeNS
            | CursorKind::ResizeEW
            | CursorKind::ResizeNWSE
            | CursorKind::ResizeNESW
    )
}

fn should_yield_to_native_semantic_cursor(kind: CursorKind) -> bool {
    matches!(
        kind,
        CursorKind::IBeam
            | CursorKind::Crosshair
            | CursorKind::ResizeNS
            | CursorKind::ResizeEW
            | CursorKind::ResizeNWSE
            | CursorKind::ResizeNESW
            | CursorKind::NotAllowed
    )
}

#[inline]
fn smoothstep_range(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn damp(current: f32, target: f32, dt: f32, tau: f32) -> f32 {
    if !current.is_finite() {
        return target;
    }
    current + (target - current) * (1.0 - (-dt / tau).exp())
}

fn low_power_interval_ms(action: PetAction) -> u32 {
    match action {
        PetAction::Sit => 33,
        PetAction::Sleep => 50,
        _ => 16,
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

fn quantize_i16(value: f32) -> i16 {
    if value.is_finite() {
        value.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
    } else {
        0
    }
}

fn occlusion_target_opacity_smooth(
    config: &AppConfig,
    hover_strength: f32,
    interactive_hit: bool,
    interactive_near_strength: f32,
    rest_hit: bool,
) -> f32 {
    let target = config.occlusion_opacity;
    let rest_target = if rest_hit { target.max(0.45) } else { 1.0 };
    match config.occlusion_mode {
        OcclusionMode::Off | OcclusionMode::Dodge => 1.0,
        OcclusionMode::Fade => {
            let strength =
                hover_strength
                    .clamp(0.0, 1.0)
                    .max(if interactive_hit { 1.0 } else { 0.0 });
            let active_target = 1.0 + (target - 1.0) * strength;
            active_target.min(rest_target)
        }
        OcclusionMode::DodgeAndFade => {
            let strength = hover_strength.clamp(0.0, 1.0).max(if interactive_hit {
                interactive_near_strength.clamp(0.0, 1.0)
            } else {
                0.0
            });
            let active_target = 1.0 + (target - 1.0) * strength;
            active_target.min(rest_target)
        }
    }
}

fn pet_opacity_params(
    config: &AppConfig,
    current_opacity: f32,
    pet_scale: f32,
    cursor_local: Vec2,
    rest_hit: bool,
    hover_now: bool,
    interactive_hit: bool,
) -> PetOpacityParams {
    if config.occlusion_fade_style == OcclusionFadeStyle::Spotlight {
        if current_opacity < 0.995 {
            PetOpacityParams {
                opacity: if rest_hit && !hover_now && !interactive_hit {
                    current_opacity
                } else {
                    1.0
                },
                spotlight: Some(SpotlightFade {
                    center_local: cursor_local,
                    inner_radius: (28.0 * pet_scale).max(16.0),
                    outer_radius: (86.0 * pet_scale).max(48.0),
                    min_opacity: current_opacity,
                }),
            }
        } else {
            PetOpacityParams::default()
        }
    } else {
        PetOpacityParams {
            opacity: current_opacity,
            spotlight: None,
        }
    }
}

fn pet_opacity_key(params: &PetOpacityParams, current_opacity: f32) -> (u8, bool, i32, i32) {
    let opacity_bucket = (current_opacity * 100.0).round() as u8;
    match params.spotlight {
        Some(spotlight) => (
            opacity_bucket,
            true,
            spotlight.center_local.x.round() as i32,
            spotlight.center_local.y.round() as i32,
        ),
        None => (opacity_bucket, false, 0, 0),
    }
}

/// Computes a tight local logical bounding box for the real-time 3D procedural cat,
/// accommodating orbiting stars, hearts, `"MEOW!"` speech clouds, click ripples, and
/// optional Replace-mode cursor hotspot.
pub fn compute_procedural_canvas_rect(
    root_pos: Vec2,
    cursor_pos: Vec2,
    pet_scale: f32,
    include_cursor: bool,
    ripples: &[ClickRipple],
) -> (Vec2, (u32, u32)) {
    let s = pet_scale.clamp(0.3, 4.0);
    let half_w = 110.0 * s;
    let top_h = 138.0 * s;
    let bot_h = 62.0 * s;

    let mut min_x = root_pos.x - half_w;
    let mut max_x = root_pos.x + half_w;
    let mut min_y = root_pos.y - top_h;
    let mut max_y = root_pos.y + bot_h;

    for r in ripples {
        min_x = min_x.min(r.screen_pos.x - 24.0);
        max_x = max_x.max(r.screen_pos.x + 24.0);
        min_y = min_y.min(r.screen_pos.y - 24.0);
        max_y = max_y.max(r.screen_pos.y + 24.0);
    }

    const CURSOR_MARGIN: f32 = 40.0;
    if include_cursor {
        min_x = min_x.min(cursor_pos.x - CURSOR_MARGIN);
        max_x = max_x.max(cursor_pos.x + CURSOR_MARGIN);
        min_y = min_y.min(cursor_pos.y - CURSOR_MARGIN);
        max_y = max_y.max(cursor_pos.y + CURSOR_MARGIN);
    }

    let base_w = round_up_64((half_w * 2.0).ceil() as u32).clamp(256, MAX_LOGICAL_CANVAS_SIZE);
    let base_h = round_up_64((top_h + bot_h).ceil() as u32).clamp(256, MAX_LOGICAL_CANVAS_SIZE);
    let needed_w = (max_x - min_x).ceil() as u32;
    let needed_h = (max_y - min_y).ceil() as u32;
    let w = round_up_64(needed_w).clamp(base_w, MAX_LOGICAL_CANVAS_SIZE);
    let h = round_up_64(needed_h).clamp(base_h, MAX_LOGICAL_CANVAS_SIZE);

    let mut origin_x = ((min_x + max_x) * 0.5 - (w as f32) * 0.5).floor();
    let mut origin_y = ((min_y + max_y) * 0.5 - (h as f32) * 0.5).floor();

    if include_cursor {
        let max_origin_x = (cursor_pos.x - CURSOR_MARGIN).floor();
        let min_origin_x = (cursor_pos.x + CURSOR_MARGIN - w as f32).ceil();
        origin_x = origin_x.clamp(min_origin_x, max_origin_x);

        let max_origin_y = (cursor_pos.y - CURSOR_MARGIN).floor();
        let min_origin_y = (cursor_pos.y + CURSOR_MARGIN - h as f32).ceil();
        origin_y = origin_y.clamp(min_origin_y, max_origin_y);
    }

    (Vec2::new(origin_x, origin_y), (w, h))
}

fn procedural_content_fits_origin(
    origin: Vec2,
    size: (u32, u32),
    root_pos: Vec2,
    cursor_pos: Vec2,
    pet_scale: f32,
    include_cursor: bool,
    ripples: &[ClickRipple],
) -> bool {
    let s = pet_scale.clamp(0.3, 4.0);
    let half_w = 110.0 * s;
    let mut min_x = root_pos.x - half_w;
    let mut max_x = root_pos.x + half_w;
    let mut min_y = root_pos.y - 138.0 * s;
    let mut max_y = root_pos.y + 62.0 * s;

    for r in ripples {
        min_x = min_x.min(r.screen_pos.x - 24.0);
        max_x = max_x.max(r.screen_pos.x + 24.0);
        min_y = min_y.min(r.screen_pos.y - 24.0);
        max_y = max_y.max(r.screen_pos.y + 24.0);
    }
    if include_cursor {
        min_x = min_x.min(cursor_pos.x - 40.0);
        max_x = max_x.max(cursor_pos.x + 40.0);
        min_y = min_y.min(cursor_pos.y - 40.0);
        max_y = max_y.max(cursor_pos.y + 40.0);
    }

    min_x >= origin.x + 2.0
        && max_x <= origin.x + size.0 as f32 - 2.0
        && min_y >= origin.y + 2.0
        && max_y <= origin.y + size.1 as f32 - 2.0
}

fn hash_procedural_pose(pose: &CatPose) -> u64 {
    let mut h = 14_695_981_039_346_656_037u64;
    for v in pose.to_array() {
        let q = (v * 40.0).round() as i64 as u64;
        h ^= q;
        h = h.wrapping_mul(1_099_511_628_211);
    }
    h
}

fn hash_ripples(ripples: &[ClickRipple]) -> u64 {
    let mut h = ripples.len() as u64;
    for r in ripples {
        h = h
            .wrapping_mul(31)
            .wrapping_add((r.screen_pos.x.round() as i32 as u64) << 16)
            .wrapping_add((r.screen_pos.y.round() as i32 as u64) << 8)
            .wrapping_add((r.progress * 60.0).round() as u64);
    }
    h
}

/// Computes a compact local logical bounding box around the pet sprite, rounded to 16 px
/// increments so the backing `Pixmap` / `DIBSection` stays fixed-size with zero reallocations.
pub fn compute_tight_canvas_size(frame_w: u32, frame_h: u32, pet_scale: f32) -> (u32, u32) {
    let scaled_w = ((frame_w as f32) * pet_scale).ceil() as u32;
    let scaled_h = ((frame_h as f32) * pet_scale).ceil() as u32;
    let pad = (64.0 * pet_scale.clamp(0.75, 2.0)).ceil() as u32;
    let w = round_up_16(scaled_w.saturating_add(pad)).clamp(160, MAX_LOGICAL_CANVAS_SIZE);
    let h = round_up_16(scaled_h.saturating_add(pad)).clamp(160, MAX_LOGICAL_CANVAS_SIZE);
    (w, h)
}

/// Computes the local overlay origin and quantized size in Replace mode covering the union of
/// the pet bounding box and the hotspot cursor silhouette (capped at `MAX_LOGICAL_CANVAS_SIZE`,
/// always prioritizing keeping the cursor hotspot strictly inside the canvas with full margin).
pub fn compute_replace_canvas_rect(
    pet_pos: Vec2,
    cursor_pos: Vec2,
    frame_w: u32,
    frame_h: u32,
    pet_scale: f32,
) -> (Vec2, (u32, u32)) {
    let (pet_w, pet_h) = compute_tight_canvas_size(frame_w, frame_h, pet_scale);
    let pet_min_x = pet_pos.x - (pet_w as f32) * 0.5;
    let pet_max_x = pet_pos.x + (pet_w as f32) * 0.5;
    let pet_min_y = pet_pos.y - (pet_h as f32) * 0.72;
    let pet_max_y = pet_pos.y + (pet_h as f32) * 0.28;

    const CURSOR_MARGIN: f32 = 40.0;
    let cur_min_x = cursor_pos.x - CURSOR_MARGIN;
    let cur_max_x = cursor_pos.x + CURSOR_MARGIN;
    let cur_min_y = cursor_pos.y - CURSOR_MARGIN;
    let cur_max_y = cursor_pos.y + CURSOR_MARGIN;

    let min_x = pet_min_x.min(cur_min_x);
    let max_x = pet_max_x.max(cur_max_x);
    let min_y = pet_min_y.min(cur_min_y);
    let max_y = pet_max_y.max(cur_max_y);

    let needed_w = (max_x - min_x).ceil().max(pet_w as f32) as u32;
    let needed_h = (max_y - min_y).ceil().max(pet_h as f32) as u32;
    let w = round_up_64(needed_w).clamp(pet_w.max(256), MAX_LOGICAL_CANVAS_SIZE);
    let h = round_up_64(needed_h).clamp(pet_h.max(256), MAX_LOGICAL_CANVAS_SIZE);

    let mut origin_x = ((min_x + max_x) * 0.5 - (w as f32) * 0.5).floor();
    let mut origin_y = ((min_y + max_y) * 0.5 - (h as f32) * 0.5).floor();

    let max_origin_x = (cursor_pos.x - CURSOR_MARGIN).floor();
    let min_origin_x = (cursor_pos.x + CURSOR_MARGIN - w as f32).ceil();
    origin_x = origin_x.clamp(min_origin_x, max_origin_x);

    let max_origin_y = (cursor_pos.y - CURSOR_MARGIN).floor();
    let min_origin_y = (cursor_pos.y + CURSOR_MARGIN - h as f32).ceil();
    origin_y = origin_y.clamp(min_origin_y, max_origin_y);

    (Vec2::new(origin_x, origin_y), (w, h))
}

#[inline]
fn round_up_16(v: u32) -> u32 {
    (v.saturating_add(15)) & !15
}

#[inline]
fn round_up_64(v: u32) -> u32 {
    (v.saturating_add(63)) & !63
}

#[inline]
fn apply_offset(pos: Vec2, offset: [f32; 2]) -> Vec2 {
    Vec2::new(pos.x + offset[0], pos.y + offset[1])
}

fn motion_config_from(pack: &LoadedPetPack, cfg: &AppConfig) -> MotionConfig {
    let speed = cfg.follow_speed.clamp(0.25, 3.0);
    let dist_mult = cfg.follow_distance.clamp(0.3, 3.0);
    let responsiveness = cfg.follow_responsiveness.clamp(0.0, 1.0);
    let stiffness_scale = 0.45 + (1.45 - 0.45) * responsiveness;
    let max_speed_scale = 0.65 + (1.8 - 0.65) * responsiveness;
    MotionConfig {
        paw_reach: pack.manifest.follow.paw_reach * cfg.scale.clamp(0.5, 2.5) * dist_mult,
        walk_speed_threshold: pack.manifest.follow.walk_speed_threshold,
        run_speed_threshold: pack.manifest.follow.run_speed_threshold,
        follow_stiffness: 11.0 * speed * stiffness_scale,
        turn_stiffness: 14.0 * speed.sqrt(),
        max_speed: MotionConfig::default().max_speed * max_speed_scale,
        ..MotionConfig::default()
    }
}

fn controller_timing_from(pack: &LoadedPetPack) -> ControllerTiming {
    let sit = (pack.manifest.follow.sit_after_secs as f64).clamp(1.0, 120.0);
    let sleep = (pack.manifest.follow.sleep_after_secs as f64).max(sit + 1.0);
    ControllerTiming {
        sit_after_sec: sit,
        sleep_after_sec: sleep,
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

fn one_shot_overrides_from(pack: &LoadedPetPack) -> BTreeMap<PetAction, OneShotOverride> {
    if pack.is_procedural() {
        return BTreeMap::new();
    }
    let mut overrides = BTreeMap::new();
    for (&action, clip) in &pack.clips {
        let duration_secs = if !clip.looping {
            let count = clip.frame_count().max(1) as f32;
            Some((count / clip.fps.max(0.1)).clamp(0.05, 30.0))
        } else {
            None
        };
        if duration_secs.is_some() || clip.next.is_some() {
            overrides.insert(
                action,
                OneShotOverride {
                    duration_secs,
                    next: clip.next,
                },
            );
        }
    }
    overrides
}

fn effect_origin(effect: OverlayEffect, pet_pos: Vec2, cursor_local: Vec2, pet_scale: f32) -> Vec2 {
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
    if let Some(pack) = builtin_pack_light(pack_id) {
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
        let bucket = (phase.max(0.0) * 20.0).floor() as u64;
        sig = sig.wrapping_mul(31).wrapping_add((tag << 32) ^ bucket);
    }
    sig
}

#[cfg(test)]
mod tests {
    use super::*;
    use petxcursor_core::cursor_morph::CursorKind;
    use petxcursor_pack::{
        export_pack_template, RigPreset, BUILTIN_BLACK_CAT_ID, BUILTIN_CALICO_CAT_ID,
        BUILTIN_ORANGE_CAT_ID, BUILTIN_SHIBA_BLACK_ID, BUILTIN_SHIBA_YELLOW_ID,
        BUILTIN_TUXEDO_CAT_ID,
    };
    use petxcursor_platform::{CursorController, StubCursorController, StubOverlay};

    fn max_pixel_alpha(bytes: &[u8]) -> u8 {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| px[3])
            .max()
            .unwrap_or(0)
    }

    fn pixels_above_alpha(bytes: &[u8], threshold: u8) -> usize {
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > threshold)
            .count()
    }

    #[test]
    fn custom_motion_config_scales_stiffness_and_speed_with_responsiveness() {
        let (pack, fallback_err) = load_pack_by_id(BUILTIN_BLACK_CAT_ID, None);
        assert!(fallback_err.is_none());
        let low = motion_config_from(
            &pack,
            &AppConfig {
                follow_responsiveness: 0.0,
                ..Default::default()
            },
        );
        let high = motion_config_from(
            &pack,
            &AppConfig {
                follow_responsiveness: 1.0,
                ..Default::default()
            },
        );
        assert!(high.follow_stiffness > low.follow_stiffness * 3.0);
        assert!(high.max_speed > low.max_speed * 2.5);
    }

    #[test]
    fn tight_canvas_is_compact_and_not_fullscreen() {
        let size = compute_tight_canvas_size(128, 128, 1.0);
        assert_eq!(size, (192, 192));
        assert!(size.0 <= 256 && size.1 <= 256);

        let scaled = compute_tight_canvas_size(128, 128, 2.0);
        assert!(scaled.0 <= MAX_LOGICAL_CANVAS_SIZE && scaled.1 <= MAX_LOGICAL_CANVAS_SIZE);

        let (_, proc_size) = compute_procedural_canvas_rect(
            Vec2::new(400.0, 400.0),
            Vec2::new(420.0, 400.0),
            1.0,
            false,
            &[],
        );
        assert_eq!(proc_size, (256, 256));
    }

    #[test]
    fn replace_canvas_always_contains_cursor_hotspot_with_margin() {
        let pet = Vec2::new(100.0, 200.0);
        let cursor = Vec2::new(900.0, 200.0); // huge sudden jump across screen
        let (origin, (w, h)) = compute_replace_canvas_rect(pet, cursor, 128, 128, 1.0);
        assert!(w <= MAX_LOGICAL_CANVAS_SIZE && h <= MAX_LOGICAL_CANVAS_SIZE);
        assert!(cursor.x - origin.x >= 39.0);
        assert!((origin.x + w as f32) - cursor.x >= 39.0);
        assert!(cursor.y - origin.y >= 39.0);
        assert!((origin.y + h as f32) - cursor.y >= 39.0);
    }

    #[test]
    fn procedural_companion_engine_follows_switches_coats_and_triggers_interactions() {
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1440.0, 900.0),
            dpi_scale: 2.0,
            is_primary: true,
        };
        let mut engine = CompanionEngine::new(AppConfig::default(), None, Vec2::new(400.0, 400.0));
        assert_eq!(engine.active_pack_id(), BUILTIN_BLACK_CAT_ID);
        assert!(engine.is_procedural());
        assert_eq!(engine.cursor_mode(), CursorMode::Companion);

        for i in 1..=25 {
            let input = InputSnapshot {
                cursor_pos: Vec2::new(400.0 + i as f32 * 8.0, 400.0),
                ..Default::default()
            };
            let out = engine
                .tick(
                    input,
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("tick");
            assert!(out.presented);
            assert!(overlay.is_visible());
            assert_eq!(overlay.last_logical_size(), (256, 256));
            assert_eq!(overlay.last_dpi_scale(), 2.0);
            assert!(!cursor_ctrl.is_system_cursor_hidden());
        }
        assert_eq!(engine.compositor_reallocations(), 1);

        // Volume key triggers overlay meow + audio signal.
        let meow_out = engine
            .tick(
                InputSnapshot {
                    cursor_pos: Vec2::new(600.0, 400.0),
                    volume_event: Some(VolumeEvent::Up),
                    ..Default::default()
                },
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("meow tick");
        assert!(meow_out.presented);
        assert!(meow_out.meow_loud.is_some_and(|l| l >= 0.9));

        // Switch across all built-in procedural coats cleanly.
        for coat_id in [
            BUILTIN_ORANGE_CAT_ID,
            BUILTIN_TUXEDO_CAT_ID,
            BUILTIN_CALICO_CAT_ID,
            BUILTIN_SHIBA_YELLOW_ID,
            BUILTIN_SHIBA_BLACK_ID,
        ] {
            let before_present = engine.frames_presented();
            let selected = engine.select_pack(coat_id, None);
            assert_eq!(selected, coat_id);
            assert!(engine.is_procedural());
            let out = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: Vec2::new(600.0, 400.0),
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("coat switch tick");
            assert!(out.presented);
            assert_eq!(engine.frames_presented(), before_present + 1);
        }

        engine
            .set_paused(true, &mut overlay, &mut cursor_ctrl)
            .expect("pause");
        assert!(!overlay.is_visible());
        let paused_out = engine
            .tick(
                InputSnapshot {
                    cursor_pos: Vec2::new(600.0, 400.0),
                    ..Default::default()
                },
                screen,
                true,
                0.1,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("paused tick");
        assert!(!paused_out.presented);
        assert_eq!(paused_out.next_interval_ms, 100);
    }

    #[test]
    fn custom_petpack_v1_uses_sprite_pipeline_and_culls_stationary_idle_frames() {
        let tmp = std::env::temp_dir().join(format!(
            "petxcursor-custom-sprite-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let custom_dir = tmp.join("my-custom-cat");
        let exported =
            export_pack_template(BUILTIN_BLACK_CAT_ID, &custom_dir).expect("export template");
        // Rename pack id in manifest so it is treated as a custom user PetPack v1.
        let toml_text = std::fs::read_to_string(&exported.manifest_path)
            .expect("read manifest")
            .replace(BUILTIN_BLACK_CAT_ID, "my-custom-cat");
        std::fs::write(&exported.manifest_path, toml_text).expect("rewrite manifest");

        let cfg = AppConfig {
            active_pack_id: "my-custom-cat".to_string(),
            ..Default::default()
        };
        let mut engine = CompanionEngine::new(cfg, Some(&tmp), Vec2::new(400.0, 400.0));
        assert_eq!(engine.active_pack_id(), "my-custom-cat");
        assert!(
            !engine.is_procedural(),
            "custom user PetPack v1 must preserve sprite rendering pipeline"
        );

        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo::default();
        let rest_input = InputSnapshot {
            cursor_pos: Vec2::new(400.0, 400.0),
            ..Default::default()
        };
        for _ in 0..80 {
            let _ = engine
                .tick(
                    rest_input,
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("sprite tick");
        }
        assert!(
            engine.frames_skipped() > 10,
            "expected stationary sprite idle frames to be culled, skipped={}",
            engine.frames_skipped()
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn write_rig_only_test_pack(root: &Path, id: &str, fur: &str) {
        std::fs::create_dir_all(root).expect("mkdir rig pack");
        std::fs::write(
            root.join("pack.toml"),
            format!(
                r#"schema_version = 1

[meta]
id = "{id}"
name = "Custom Hamster"

[rig]
preset = "hamster"
fur = "{fur}"
voice = "squeak"
"#
            ),
        )
        .expect("write rig pack manifest");
    }

    #[test]
    fn companion_engine_syncs_v2_archetype_on_load_and_pack_switch() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let packs_dir = tmp.path();
        let critter_dir = packs_dir.join("custom-v2-critter");
        std::fs::create_dir_all(&critter_dir).expect("mkdir critter pack");
        std::fs::write(
            critter_dir.join("pack.toml"),
            r#"schema_version = 2

[meta]
id = "custom-v2-critter"
name = "Custom Critter"

[rig]
preset = "hamster"
archetype = "critter"
walk_stance = "biped"
cheek_puff = 0.8
torso_pear = 0.5
leg_scale = 0.8
"#,
        )
        .expect("write v2 critter manifest");

        let cfg = AppConfig {
            active_pack_id: "custom-v2-critter".to_string(),
            ..Default::default()
        };
        let mut engine = CompanionEngine::new(cfg, Some(packs_dir), Vec2::new(400.0, 400.0));
        assert_eq!(
            engine.cat_controller.archetype(),
            petxcursor_core::RigArchetype::Critter
        );
        assert_eq!(
            engine.cat_controller.walk_stance(),
            petxcursor_core::WalkStance::Biped
        );

        assert_eq!(
            engine.select_pack(BUILTIN_BLACK_CAT_ID, Some(packs_dir)),
            BUILTIN_BLACK_CAT_ID
        );
        assert_eq!(
            engine.cat_controller.archetype(),
            petxcursor_core::RigArchetype::Quadruped
        );
        assert_eq!(
            engine.cat_controller.walk_stance(),
            petxcursor_core::WalkStance::Scurry
        );

        assert_eq!(
            engine.select_pack("custom-v2-critter", Some(packs_dir)),
            "custom-v2-critter"
        );
        assert_eq!(
            engine.cat_controller.archetype(),
            petxcursor_core::RigArchetype::Critter
        );
        assert_eq!(
            engine.cat_controller.walk_stance(),
            petxcursor_core::WalkStance::Biped
        );
    }

    #[test]
    fn companion_engine_switches_between_builtin_custom_rig_and_sprite_packs() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let packs_dir = tmp.path();
        write_rig_only_test_pack(
            &packs_dir.join("custom-rig-hamster-a"),
            "custom-rig-hamster-a",
            "#E5A44D",
        );
        write_rig_only_test_pack(
            &packs_dir.join("custom-rig-hamster-b"),
            "custom-rig-hamster-b",
            "#7E9CD6",
        );

        let sprite_dir = packs_dir.join("custom-sprite-cat");
        let exported =
            export_pack_template(BUILTIN_BLACK_CAT_ID, &sprite_dir).expect("export template");
        let manifest = std::fs::read_to_string(&exported.manifest_path)
            .expect("read manifest")
            .replace(BUILTIN_BLACK_CAT_ID, "custom-sprite-cat");
        std::fs::write(&exported.manifest_path, manifest).expect("rewrite manifest");

        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1440.0, 900.0),
            dpi_scale: 1.0,
            is_primary: true,
        };
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let cfg = AppConfig {
            active_pack_id: "custom-rig-hamster-a".to_string(),
            ..Default::default()
        };
        let mut engine = CompanionEngine::new(cfg, Some(packs_dir), Vec2::new(400.0, 400.0));
        assert_eq!(engine.active_pack_id(), "custom-rig-hamster-a");
        assert!(engine.is_procedural());
        let pack_a = engine.active_pack().expect("active rig pack a");
        assert!(pack_a.clips.is_empty());
        assert_eq!(
            pack_a.manifest.rig.as_ref().map(|rig| rig.preset),
            Some(RigPreset::Hamster)
        );
        let style_hash_a = ProceduralStyle::from_pack(pack_a)
            .expect("rig style a")
            .cache_hash();

        let assert_valid_frame = |overlay: &StubOverlay| {
            let bytes = overlay.last_frame_bytes();
            assert!(pixels_above_alpha(bytes, 32) > 0);
            for px in bytes.as_chunks::<4>().0 {
                assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
            }
        };

        for i in 1..=6 {
            let out = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: Vec2::new(400.0 + i as f32 * 8.0, 400.0),
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("rig-only hamster tick");
            assert!(out.presented);
            assert_valid_frame(&overlay);
        }
        assert_eq!(
            engine
                .last_procedural_key
                .as_ref()
                .expect("rig a frame key")
                .style_hash,
            style_hash_a
        );

        let rest_input = InputSnapshot {
            cursor_pos: Vec2::new(456.0, 400.0),
            ..Default::default()
        };

        assert_eq!(
            engine.select_pack(BUILTIN_BLACK_CAT_ID, Some(packs_dir)),
            BUILTIN_BLACK_CAT_ID
        );
        assert!(engine.is_procedural());
        let out = engine
            .tick(
                rest_input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("builtin cat tick");
        assert!(out.presented);
        assert_valid_frame(&overlay);

        assert_eq!(
            engine.select_pack("custom-rig-hamster-b", Some(packs_dir)),
            "custom-rig-hamster-b"
        );
        assert!(engine.is_procedural());
        let pack_b = engine.active_pack().expect("active rig pack b");
        assert!(pack_b.clips.is_empty());
        let style_hash_b = ProceduralStyle::from_pack(pack_b)
            .expect("rig style b")
            .cache_hash();
        assert_ne!(style_hash_a, style_hash_b);
        let out = engine
            .tick(
                rest_input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("rig b switch tick");
        assert!(out.presented);
        assert_valid_frame(&overlay);
        assert_eq!(
            engine
                .last_procedural_key
                .as_ref()
                .expect("rig b frame key")
                .style_hash,
            style_hash_b
        );

        assert_eq!(
            engine.select_pack("custom-sprite-cat", Some(packs_dir)),
            "custom-sprite-cat"
        );
        assert!(!engine.is_procedural());
        let out = engine
            .tick(
                rest_input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("custom sprite tick");
        assert!(out.presented);
        assert_valid_frame(&overlay);

        assert_eq!(
            engine.select_pack(BUILTIN_ORANGE_CAT_ID, Some(packs_dir)),
            BUILTIN_ORANGE_CAT_ID
        );
        assert!(engine.is_procedural());
        let out = engine
            .tick(
                rest_input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("builtin return tick");
        assert!(out.presented);
        assert_valid_frame(&overlay);
    }

    #[test]
    fn replace_mode_toggles_morphs_ibeam_degrades_on_failure_and_restores_on_sleep_or_shutdown() {
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1440.0, 900.0),
            dpi_scale: 1.0,
            is_primary: true,
        };
        let pos = Vec2::new(500.0, 400.0);
        let input = InputSnapshot {
            cursor_pos: pos,
            ..Default::default()
        };

        let mut engine = CompanionEngine::new(AppConfig::default(), None, pos);
        assert_eq!(
            engine.set_pointer_style(PointerStyle::SoftDot, &mut cursor_ctrl),
            CursorMode::Replace
        );
        assert!(cursor_ctrl.is_system_cursor_hidden());
        assert!(engine.is_system_cursor_hidden());

        // Hover over text -> IBeam yields directly to the crisp native OS cursor while keeping Replace mode.
        cursor_ctrl.set_cursor_kind(CursorKind::IBeam);
        let _ = engine
            .tick(
                input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("replace ibeam tick");
        assert!(!cursor_ctrl.is_system_cursor_hidden());
        assert!(!engine.is_system_cursor_hidden());
        assert_eq!(engine.cursor_mode(), CursorMode::Replace);

        // Hovering a link (PointingHand) keeps the custom pointer without showing a pixelated hand.
        cursor_ctrl.set_cursor_kind(CursorKind::PointingHand);
        let _ = engine
            .tick(
                input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("replace pointing hand tick");
        assert!(cursor_ctrl.is_system_cursor_hidden());
        assert!(engine.is_system_cursor_hidden());

        // Returning to Arrow keeps the system cursor hidden and drives heartbeats cleanly.
        cursor_ctrl.set_cursor_kind(CursorKind::Arrow);
        for _ in 0..12 {
            let _ = engine
                .tick(
                    input,
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("replace arrow tick");
        }
        assert!(cursor_ctrl.is_system_cursor_hidden());
        assert!(cursor_ctrl.heartbeat_calls() >= 12);

        // Sleep immediately restores native cursor and hides overlay.
        engine.apply_lifecycle_events(
            &PlatformLifecycleEvents {
                will_sleep: true,
                ..Default::default()
            },
            &mut overlay,
            &mut cursor_ctrl,
        );
        assert!(!cursor_ctrl.is_system_cursor_hidden());
        assert!(!overlay.is_visible());

        // Wake resumes replace mode and re-hides cursor.
        engine.apply_lifecycle_events(
            &PlatformLifecycleEvents {
                did_wake: true,
                ..Default::default()
            },
            &mut overlay,
            &mut cursor_ctrl,
        );
        assert!(cursor_ctrl.is_system_cursor_hidden());

        // Shutdown restores cursor cleanly.
        engine.shutdown(&mut overlay, &mut cursor_ctrl);
        assert!(!cursor_ctrl.is_system_cursor_hidden());
        assert!(!overlay.is_visible());

        // Unsupported platform degrades gracefully to Companion without crashing.
        let mut unsupported = StubCursorController::new(false);
        let mut engine2 = CompanionEngine::new(AppConfig::default(), None, pos);
        assert_eq!(
            engine2.set_pointer_style(PointerStyle::SoftDot, &mut unsupported),
            CursorMode::Companion
        );
        assert_eq!(engine2.config().pointer_style, PointerStyle::System);
        assert_eq!(engine2.config().cursor_mode(), CursorMode::Companion);
        assert!(engine2.degraded_reason().is_some());
    }

    #[test]
    fn apply_config_hot_reloads_pack_scale_mode_and_effects_immediately() {
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo::default();
        let pos = Vec2::new(320.0, 240.0);
        let input = InputSnapshot {
            cursor_pos: pos,
            ..Default::default()
        };

        let mut engine = CompanionEngine::new(AppConfig::default(), None, pos);
        let _ = engine
            .tick(
                InputSnapshot {
                    cursor_pos: pos,
                    buttons: petxcursor_core::MouseButtons {
                        left: true,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("initial tick");
        let before_count = engine.frames_presented();

        let next_cfg = AppConfig {
            active_pack_id: BUILTIN_ORANGE_CAT_ID.to_string(),
            pointer_style: PointerStyle::SoftDot,
            scale: 1.75,
            offset: [18.0, -12.0],
            follow_distance: 1.5,
            follow_speed: 2.0,
            shadow_enabled: false,
            effects_enabled: false,
            ..Default::default()
        };
        let degraded = engine.apply_config(next_cfg, None, &mut cursor_ctrl);
        assert!(!degraded);
        assert_eq!(engine.active_pack_id(), BUILTIN_ORANGE_CAT_ID);
        assert_eq!(engine.cursor_mode(), CursorMode::Replace);
        assert!(cursor_ctrl.is_system_cursor_hidden());

        engine.trigger_preview_action(PetAction::Purr);
        let out = engine
            .tick(
                input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("post-apply tick");
        assert!(out.presented);
        assert_eq!(out.action, PetAction::Purr);
        assert_eq!(out.triggered_sound_action, Some(PetAction::Purr));
        assert!(out.purr_loop);
        assert_eq!(engine.frames_presented(), before_count + 1);
    }

    #[test]
    fn pointer_style_switch_resets_physics_and_semantic_morph_can_be_disabled() {
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo::default();
        let pos = Vec2::new(320.0, 240.0);
        let input = InputSnapshot {
            cursor_pos: pos,
            ..Default::default()
        };

        let mut engine = CompanionEngine::new(AppConfig::default(), None, pos);
        assert_eq!(
            engine.set_pointer_style(PointerStyle::SoftDot, &mut cursor_ctrl),
            CursorMode::Replace
        );
        cursor_ctrl.set_cursor_kind(CursorKind::IBeam);

        let mut no_morph = engine.config().clone();
        no_morph.pointer_semantic_morph = false;
        assert!(!engine.apply_config(no_morph, None, &mut cursor_ctrl));
        for _ in 0..6 {
            let _ = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: pos,
                        buttons: petxcursor_core::MouseButtons {
                            left: true,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("held pointer tick");
        }
        assert!(engine.pointer_physics.is_active());
        assert_eq!(engine.cursor_morph.target_kind(), CursorKind::Arrow);
        assert!(engine.cursor_morph.progress() < 0.01);

        let mut laser = engine.config().clone();
        laser.pointer_style = PointerStyle::LaserDot;
        laser.pointer_scale = 1.35;
        assert!(!engine.apply_config(laser, None, &mut cursor_ctrl));
        assert_eq!(engine.config().pointer_style, PointerStyle::LaserDot);
        assert_eq!(engine.config().pointer_scale, 1.35);
        assert!(!engine.pointer_physics.is_active());

        let _ = engine
            .tick(
                input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("post-style-switch tick");
        assert_eq!(engine.cursor_morph.target_kind(), CursorKind::Arrow);
        assert_eq!(engine.cursor_morph.progress(), 0.0);
    }

    #[test]
    fn blacklist_and_fullscreen_auto_pause_hide_overlay_restore_cursor_and_resume() {
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo::default();
        let pos = Vec2::new(400.0, 300.0);
        let input = InputSnapshot {
            cursor_pos: pos,
            ..Default::default()
        };

        let cfg = AppConfig {
            pointer_style: PointerStyle::SoftDot,
            blacklist_apps: vec!["TextEdit".to_string()],
            pause_on_fullscreen: true,
            ..Default::default()
        };
        let mut engine = CompanionEngine::new(cfg, None, pos);
        assert_eq!(
            engine.set_pointer_style(PointerStyle::SoftDot, &mut cursor_ctrl),
            CursorMode::Replace
        );
        let _ = engine
            .tick(
                input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("initial active tick");
        assert!(overlay.is_visible());
        assert!(cursor_ctrl.is_system_cursor_hidden());

        let textedit = ForegroundApp {
            bundle_id: Some("com.apple.TextEdit".to_string()),
            app_name: Some("TextEdit".to_string()),
            executable_name: Some("TextEdit".to_string()),
            is_fullscreen: false,
            pid: Some(500),
        };
        assert!(engine.update_foreground_app(&textedit, &mut overlay, &mut cursor_ctrl));
        assert!(engine.is_auto_paused());
        assert!(!engine.is_paused());
        assert!(!overlay.is_visible());
        assert!(!cursor_ctrl.is_system_cursor_hidden());

        let finder = ForegroundApp {
            bundle_id: Some("com.apple.finder".to_string()),
            app_name: Some("Finder".to_string()),
            executable_name: Some("Finder".to_string()),
            is_fullscreen: false,
            pid: Some(501),
        };
        assert!(engine.update_foreground_app(&finder, &mut overlay, &mut cursor_ctrl));
        assert!(!engine.is_auto_paused());
        assert!(overlay.is_visible());
        assert!(cursor_ctrl.is_system_cursor_hidden());

        let game = ForegroundApp {
            bundle_id: None,
            app_name: Some("Hades".to_string()),
            executable_name: Some("Hades.exe".to_string()),
            is_fullscreen: true,
            pid: Some(502),
        };
        assert!(engine.update_foreground_app(&game, &mut overlay, &mut cursor_ctrl));
        assert!(engine.is_auto_paused());
        assert!(!overlay.is_visible());
        assert!(!cursor_ctrl.is_system_cursor_hidden());
    }

    #[test]
    fn left_click_drag_selection_tracks_cursor_tightly_without_grab_divergence() {
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo::default();
        let start = Vec2::new(500.0, 200.0);
        let mut engine = CompanionEngine::new(AppConfig::default(), None, start);

        // Press left button and drag 400px downward (typical text/file drag selection).
        let mut max_y_err = 0.0_f32;
        for step in 0..=40 {
            let cy = 200.0 + (step as f32) * 10.0;
            let cursor = Vec2::new(500.0, cy);
            let out = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: cursor,
                        buttons: petxcursor_core::MouseButtons {
                            left: true,
                            ..Default::default()
                        },
                        just_pressed: petxcursor_core::MouseButtons {
                            left: step == 0,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("drag tick");
            assert!(
                !out.grab_started,
                "global desktop drag must not trigger grab"
            );
            assert_ne!(out.action, PetAction::Stretch);
            let pet_y = engine.last_root_screen_pos().y;
            max_y_err = max_y_err.max((pet_y - cy).abs());
        }

        // Before Fix 2, `delta.y` (+400px) pushed the cat ~400px below the cursor!
        assert!(
            max_y_err < 60.0,
            "cat diverged from cursor during 400px vertical left-drag selection: max_y_err={max_y_err:.1}px"
        );
    }

    #[test]
    fn negative_origin_secondary_screen_tracks_smoothly_in_companion_engine() {
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let left_upper = ScreenInfo {
            origin: Vec2::new(-1920.0, -1080.0),
            size: Vec2::new(1920.0, 1080.0),
            dpi_scale: 2.0,
            is_primary: false,
        };
        let mut engine = CompanionEngine::new(AppConfig::default(), None, Vec2::new(200.0, 200.0));
        engine.set_desktop_bounds(Vec2::new(-1920.0, -1080.0), Vec2::new(1920.0, 1080.0));

        for i in 1..=90 {
            let frac = i as f32 / 90.0;
            let cursor = Vec2::new(
                200.0 + (-640.0 - 200.0) * frac,
                200.0 + (-300.0 - 200.0) * frac,
            );
            let _ = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: cursor,
                        ..Default::default()
                    },
                    left_upper,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("negative screen tick");
        }
        let center = overlay.last_origin()
            + Vec2::new(
                overlay.last_logical_size().0 as f32 * 0.5,
                overlay.last_logical_size().1 as f32 * 0.5,
            );
        assert!(
            (center.x - (-640.0)).abs() < 80.0 && (center.y - (-300.0)).abs() < 80.0,
            "overlay failed to follow into negative multi-monitor coords: center={center:?}"
        );
    }

    #[test]
    fn desktop_idle_timings_and_follow_config_apply_to_procedural_cats() {
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo::default();
        let pos = Vec2::new(500.0, 400.0);

        let mut engine = CompanionEngine::new(AppConfig::default(), None, pos);
        // After 2.5s stationary (150 ticks @ 60Hz), desktop manifest timing (6.0s sit) must keep Idle.
        let mut last_action = PetAction::Idle;
        for _ in 0..150 {
            let out = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: pos,
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("idle tick");
            last_action = out.action;
        }
        assert_eq!(
            last_action,
            PetAction::Idle,
            "desktop timing (6s sit) should not prematurely sit/sleep at 2.5s"
        );

        // Apply non-zero offset & tighter follow_distance/speed and verify overlay moves accordingly.
        let shifted_cfg = AppConfig {
            offset: [120.0, -80.0],
            follow_distance: 0.4,
            follow_speed: 2.0,
            ..Default::default()
        };
        let _ = engine.apply_config(shifted_cfg, None, &mut cursor_ctrl);
        for _ in 0..60 {
            let _ = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: pos,
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("offset tick");
        }
        let center = overlay.last_origin()
            + Vec2::new(
                overlay.last_logical_size().0 as f32 * 0.5,
                overlay.last_logical_size().1 as f32 * 0.5,
            );
        assert!(
            center.x > pos.x + 60.0 && center.y < pos.y - 30.0,
            "config.offset did not move procedural cat: pos={pos:?}, center={center:?}"
        );
    }

    #[test]
    fn dual_overlay_replace_mode_keeps_cat_centered_when_cursor_is_far_and_hides_both() {
        let mut cat_overlay = StubOverlay::new();
        let mut cursor_overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1920.0, 1080.0),
            dpi_scale: 1.0,
            is_primary: true,
        };
        let start = Vec2::new(300.0, 300.0);
        let cfg = AppConfig {
            pointer_style: PointerStyle::LaserDot,
            occlusion_mode: OcclusionMode::Off,
            ..Default::default()
        };
        let mut engine = CompanionEngine::new(cfg, None, start);
        assert_eq!(
            engine.set_pointer_style(PointerStyle::LaserDot, &mut cursor_ctrl),
            CursorMode::Replace
        );

        let initial = engine
            .tick_with_cursor_overlay(
                InputSnapshot {
                    cursor_pos: start,
                    ..Default::default()
                },
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("initial dual-overlay tick");
        assert!(initial.presented);
        assert!(cat_overlay.is_visible());
        assert!(cursor_overlay.is_visible());
        assert_eq!(cursor_overlay.last_logical_size(), (96, 96));

        let far_cursor = Vec2::new(1500.0, 300.0);
        let far = engine
            .tick_with_cursor_overlay(
                InputSnapshot {
                    cursor_pos: far_cursor,
                    ..Default::default()
                },
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("far-cursor dual-overlay tick");
        assert!(far.presented);

        let cat_origin = cat_overlay.last_origin();
        let cat_size = cat_overlay.last_logical_size();
        let root_local = engine.last_root_screen_pos() - cat_origin;
        assert_eq!(cat_size, (256, 256));
        assert!(
            (root_local.x - 128.0).abs() < 1.5 && (root_local.y - 166.0).abs() < 1.5,
            "cat overlay shifted toward distant cursor: root_local={root_local:?}, origin={cat_origin:?}"
        );
        assert!(
            cat_origin.x + cat_size.0 as f32 <= far_cursor.x - 48.0,
            "cat overlay still includes the distant cursor"
        );

        assert_eq!(cursor_overlay.last_logical_size(), (96, 96));
        let expected_cursor_origin =
            Vec2::new((far_cursor.x - 48.0).floor(), (far_cursor.y - 48.0).floor());
        assert_eq!(cursor_overlay.last_origin(), expected_cursor_origin);
        assert!(max_pixel_alpha(cursor_overlay.last_frame_bytes()) > 240);
        assert!((cursor_overlay.last_origin() + Vec2::new(48.0, 48.0)).distance(far_cursor) < 1.5);

        engine
            .set_paused_with_cursor_overlay(
                true,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("pause dual overlays");
        assert!(!cat_overlay.is_visible());
        assert!(!cursor_overlay.is_visible());

        engine
            .set_paused_with_cursor_overlay(
                false,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("resume dual overlays");
        let resumed = engine
            .tick_with_cursor_overlay(
                InputSnapshot {
                    cursor_pos: far_cursor,
                    ..Default::default()
                },
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("resumed dual-overlay tick");
        assert!(resumed.presented);
        assert!(cat_overlay.is_visible());
        assert!(cursor_overlay.is_visible());

        engine.apply_lifecycle_events_with_cursor_overlay(
            &PlatformLifecycleEvents {
                will_sleep: true,
                ..Default::default()
            },
            &mut cat_overlay,
            Some(&mut cursor_overlay),
            &mut cursor_ctrl,
        );
        assert!(!cat_overlay.is_visible());
        assert!(!cursor_overlay.is_visible());
        assert!(!cursor_ctrl.is_system_cursor_hidden());

        engine.shutdown_with_cursor_overlay(
            &mut cat_overlay,
            Some(&mut cursor_overlay),
            &mut cursor_ctrl,
        );
        assert!(!cat_overlay.is_visible());
        assert!(!cursor_overlay.is_visible());
    }

    #[test]
    fn occlusion_fade_is_smooth_keeps_cursor_opaque_and_ibeam_shrinks_cat() {
        let mut cat_overlay = StubOverlay::new();
        let mut cursor_overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1920.0, 1080.0),
            dpi_scale: 1.0,
            is_primary: true,
        };
        let pos = Vec2::new(500.0, 400.0);
        let cfg = AppConfig {
            pointer_style: PointerStyle::LaserDot,
            occlusion_mode: OcclusionMode::Off,
            occlusion_opacity: 0.30,
            occlusion_fade_style: OcclusionFadeStyle::Whole,
            occlusion_on_hover: true,
            occlusion_on_interactive_cursor: true,
            occlusion_on_rest: false,
            text_auto_shrink: true,
            text_shrink_scale: 0.62,
            ..Default::default()
        };
        let mut engine = CompanionEngine::new(cfg, None, pos);
        assert_eq!(
            engine.set_pointer_style(PointerStyle::LaserDot, &mut cursor_ctrl),
            CursorMode::Replace
        );
        let input = InputSnapshot {
            cursor_pos: pos,
            ..Default::default()
        };
        let baseline = engine
            .tick_with_cursor_overlay(
                input,
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("baseline dual-overlay tick");
        assert!(baseline.presented);
        assert!(max_pixel_alpha(cat_overlay.last_frame_bytes()) > 240);
        let baseline_pixels = pixels_above_alpha(cat_overlay.last_frame_bytes(), 100);

        cursor_ctrl.set_cursor_kind(CursorKind::IBeam);
        let shrinking = engine
            .tick_with_cursor_overlay(
                input,
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("first shrink tick");
        assert_eq!(shrinking.next_interval_ms, 16);
        assert!(
            engine.current_shrink_mult < 0.99 && engine.current_shrink_mult > 0.62,
            "auto-shrink should damp rather than snap: {}",
            engine.current_shrink_mult
        );
        // Entering I-Beam smoothly begins retracting the custom pointer instead of hard-cutting it.
        assert!(
            cursor_overlay.is_visible(),
            "custom pointer should animate its retract over the first I-Beam frame"
        );
        assert!(
            engine.pointer_snapshot.presence > 0.1 && engine.pointer_snapshot.presence < 0.95,
            "pointer presence should ease down on I-Beam entry: {}",
            engine.pointer_snapshot.presence
        );

        for _ in 0..10 {
            let _ = engine
                .tick_with_cursor_overlay(
                    input,
                    screen,
                    true,
                    0.05,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("sustained shrink tick");
        }
        assert!(engine.current_shrink_mult < 0.64 && engine.current_shrink_mult >= 0.62);
        let shrunk_pixels = pixels_above_alpha(cat_overlay.last_frame_bytes(), 100);
        assert!(
            shrunk_pixels * 100 < baseline_pixels * 70,
            "IBeam shrink should reduce rendered cat footprint: baseline={baseline_pixels}, shrunk={shrunk_pixels}"
        );
        assert!(
            !cursor_overlay.is_visible() && engine.pointer_snapshot.presence == 0.0,
            "custom pointer should hide cleanly once retract finishes"
        );

        cursor_ctrl.set_cursor_kind(CursorKind::Arrow);
        for _ in 0..3 {
            let _ = engine
                .tick_with_cursor_overlay(
                    input,
                    screen,
                    true,
                    0.05,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("shrink hysteresis tick");
        }
        assert!(
            engine.current_shrink_mult < 0.64,
            "IBeam shrink should hold briefly over line gaps: {}",
            engine.current_shrink_mult
        );
        for _ in 0..20 {
            let _ = engine
                .tick_with_cursor_overlay(
                    input,
                    screen,
                    true,
                    0.05,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("shrink recovery tick");
        }
        assert!(engine.current_shrink_mult > 0.99);
        assert!(
            cursor_overlay.is_visible() && max_pixel_alpha(cursor_overlay.last_frame_bytes()) > 240,
            "custom pointer should bloom back to full opacity after leaving I-Beam"
        );

        let body_center = engine.last_body_center;
        let hover_input = InputSnapshot {
            cursor_pos: body_center,
            ..Default::default()
        };
        let mut fade_cfg = engine.config().clone();
        fade_cfg.occlusion_mode = OcclusionMode::Fade;
        fade_cfg.occlusion_opacity = 0.30;
        fade_cfg.occlusion_fade_style = OcclusionFadeStyle::Whole;
        fade_cfg.text_auto_shrink = false;
        // Keep the controller's follow target unchanged while placing the visible cursor on the body.
        fade_cfg.offset = [pos.x - body_center.x, pos.y - body_center.y];
        assert!(!engine.apply_config(fade_cfg, None, &mut cursor_ctrl));
        let full_alpha = max_pixel_alpha(cat_overlay.last_frame_bytes());
        assert!(full_alpha > 240);

        let first_fade = engine
            .tick_with_cursor_overlay(
                hover_input,
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("first fade tick");
        assert_eq!(first_fade.next_interval_ms, 16);
        let first_fade_alpha = max_pixel_alpha(cat_overlay.last_frame_bytes());
        assert!(
            first_fade_alpha < full_alpha && first_fade_alpha > 180,
            "fade should be gradual: full={full_alpha}, first={first_fade_alpha}"
        );
        assert!(max_pixel_alpha(cursor_overlay.last_frame_bytes()) > 240);

        let second_fade = engine
            .tick_with_cursor_overlay(
                hover_input,
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("second fade tick");
        assert!(second_fade.next_interval_ms == 16);
        assert!(max_pixel_alpha(cat_overlay.last_frame_bytes()) < first_fade_alpha);

        for _ in 0..12 {
            let _ = engine
                .tick_with_cursor_overlay(
                    hover_input,
                    screen,
                    true,
                    0.05,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("settled fade tick");
        }
        assert!((0.28..=0.33).contains(&engine.current_opacity));
        let settled_fade_alpha = max_pixel_alpha(cat_overlay.last_frame_bytes());
        assert!(
            (65..=95).contains(&settled_fade_alpha),
            "whole-cat fade should approach 30% alpha, got {settled_fade_alpha}"
        );
        assert!(
            max_pixel_alpha(cursor_overlay.last_frame_bytes()) > 240,
            "Replace cursor overlay must stay fully opaque while the cat fades"
        );
    }

    #[test]
    fn spotlight_fade_is_radial_around_cursor_and_keeps_cursor_opaque() {
        let mut cat_overlay = StubOverlay::new();
        let mut cursor_overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1920.0, 1080.0),
            dpi_scale: 1.0,
            is_primary: true,
        };
        let pet_scale = 0.6;
        let pos = Vec2::new(500.0, 400.0);
        let cfg = AppConfig {
            pointer_style: PointerStyle::LaserDot,
            scale: pet_scale,
            offset: [0.0, 24.0 * pet_scale],
            occlusion_mode: OcclusionMode::Off,
            occlusion_opacity: 0.30,
            occlusion_fade_style: OcclusionFadeStyle::Spotlight,
            occlusion_on_hover: true,
            occlusion_on_interactive_cursor: true,
            occlusion_on_rest: false,
            text_auto_shrink: false,
            ..Default::default()
        };
        let mut engine = CompanionEngine::new(cfg, None, pos);
        assert_eq!(
            engine.set_pointer_style(PointerStyle::LaserDot, &mut cursor_ctrl),
            CursorMode::Replace
        );
        let input = InputSnapshot {
            cursor_pos: pos,
            ..Default::default()
        };
        for _ in 0..20 {
            let _ = engine
                .tick_with_cursor_overlay(
                    input,
                    screen,
                    true,
                    0.05,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("spotlight baseline tick");
        }
        let target_screen = apply_offset(pos, engine.config().offset);
        let body_center = engine.last_body_center;
        let cursor_input = InputSnapshot {
            cursor_pos: body_center,
            ..Default::default()
        };
        let width = cat_overlay.last_logical_size().0 as usize;
        let cursor_local = body_center - cat_overlay.last_origin();
        let inner_radius = (28.0 * pet_scale).max(16.0);

        let mut fade_cfg = engine.config().clone();
        fade_cfg.occlusion_mode = OcclusionMode::Fade;
        fade_cfg.offset = [
            target_screen.x - body_center.x,
            target_screen.y - body_center.y,
        ];
        assert!(!engine.apply_config(fade_cfg, None, &mut cursor_ctrl));
        for _ in 0..15 {
            let _ = engine
                .tick_with_cursor_overlay(
                    cursor_input,
                    screen,
                    true,
                    0.05,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("spotlight fade tick");
        }
        assert!(cursor_input.cursor_pos.distance(engine.last_body_center) < 2.0);
        assert!((0.28..=0.33).contains(&engine.current_opacity));
        let key = engine
            .last_procedural_key
            .as_ref()
            .expect("procedural key after spotlight tick");
        assert!(key.spotlight_enabled);
        assert_eq!(key.spotlight_center_x, cursor_local.x.round() as i32);
        assert_eq!(key.spotlight_center_y, cursor_local.y.round() as i32);

        let faded = cat_overlay.last_frame_bytes();
        let mut near_max = 0u8;
        let mut far_max = 0u8;
        for (index, px) in faded.as_chunks::<4>().0.iter().enumerate() {
            assert!(px[0] <= px[3]);
            assert!(px[1] <= px[3]);
            assert!(px[2] <= px[3]);
            let x = ((index % width) as f32 + 0.5) - cursor_local.x;
            let y = ((index / width) as f32 + 0.5) - cursor_local.y;
            let dist = x.hypot(y);
            if dist <= inner_radius {
                near_max = near_max.max(px[3]);
            }
            if dist > inner_radius * 2.0 {
                far_max = far_max.max(px[3]);
            }
        }

        assert!(
            (20..=90).contains(&near_max),
            "pixels near cursor should fade to about 30% alpha, got {near_max}"
        );
        assert!(
            far_max > near_max.saturating_add(30),
            "spotlight should restore cat opacity away from cursor: near_max={near_max}, far_max={far_max}"
        );
        assert!(
            max_pixel_alpha(cursor_overlay.last_frame_bytes()) > 240,
            "Replace cursor overlay must stay opaque in spotlight mode"
        );
    }

    #[test]
    fn yarn_ball_hold_grabs_under_pet_and_handoffs_cursor_overlay_on_release() {
        let mut cat_overlay = StubOverlay::new();
        let mut cursor_overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1920.0, 1080.0),
            dpi_scale: 1.0,
            is_primary: true,
        };
        let pos = Vec2::new(500.0, 400.0);
        let cfg = AppConfig {
            pointer_style: PointerStyle::YarnBall,
            occlusion_mode: OcclusionMode::DodgeAndFade,
            occlusion_opacity: 0.30,
            occlusion_on_hover: true,
            occlusion_on_interactive_cursor: true,
            ..Default::default()
        };
        let mut engine = CompanionEngine::new(cfg, None, pos);
        assert_eq!(
            engine.set_pointer_style(PointerStyle::YarnBall, &mut cursor_ctrl),
            CursorMode::Replace
        );

        for _ in 0..20 {
            let _ = engine
                .tick_with_cursor_overlay(
                    InputSnapshot {
                        cursor_pos: pos,
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("baseline yarn tick");
        }
        assert!(cat_overlay.is_visible());
        assert!(cursor_overlay.is_visible());

        engine.current_opacity = 0.30;
        let mut saw_grab_started = false;
        let mut saw_under_pet = false;
        for i in 0..60 {
            let out = engine
                .tick_with_cursor_overlay(
                    InputSnapshot {
                        cursor_pos: pos,
                        buttons: petxcursor_core::MouseButtons {
                            left: true,
                            ..Default::default()
                        },
                        just_pressed: petxcursor_core::MouseButtons {
                            left: i == 0,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("held yarn tick");
            saw_grab_started |= out.grab_started;
            saw_under_pet |= engine
                .last_procedural_key
                .as_ref()
                .is_some_and(|key| key.cursor_under_pet);
        }

        assert!(saw_grab_started);
        assert!(engine.cat_controller.is_grabbing());
        assert!(engine.last_grip_weight > 0.5);
        assert!(saw_under_pet);
        assert!(
            engine.current_opacity > 0.98,
            "toy contact must suppress occlusion fade, opacity={}",
            engine.current_opacity
        );
        let held_key = engine
            .last_procedural_key
            .as_ref()
            .expect("held yarn frame key");
        assert!(held_key.cursor_under_pet);
        assert!(held_key.opacity_bucket >= 99);
        assert!(!cursor_overlay.is_visible());
        assert!(
            engine.pointer_snapshot.squish.x > 1.035 && engine.pointer_snapshot.squish.y < 0.955,
            "cat press should deepen yarn squish subtly: {:?}",
            engine.pointer_snapshot.squish
        );

        let mut restored = false;
        for _ in 0..90 {
            let _ = engine
                .tick_with_cursor_overlay(
                    InputSnapshot {
                        cursor_pos: pos,
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("released yarn tick");
            if !engine.last_cursor_under_pet {
                assert!(
                    cursor_overlay.is_visible(),
                    "cursor overlay must be presented before leaving under-pet mode"
                );
                restored = true;
                break;
            }
        }
        assert!(
            restored,
            "yarn grab should fade back to a top cursor overlay"
        );
        assert!(!engine.cat_controller.is_grabbing());
        assert!(engine.last_grip_weight <= 0.05);
        assert!(cursor_overlay.is_visible());
        assert!(
            max_pixel_alpha(cursor_overlay.last_frame_bytes()) > 240,
            "restored cursor overlay should be crisp and opaque"
        );
        assert!(
            !engine
                .last_procedural_key
                .as_ref()
                .expect("restored frame key")
                .cursor_under_pet
        );
    }

    #[test]
    fn laser_dot_hold_stalks_above_cat_and_pounces_on_release() {
        let mut cat_overlay = StubOverlay::new();
        let mut cursor_overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1920.0, 1080.0),
            dpi_scale: 1.0,
            is_primary: true,
        };
        let pos = Vec2::new(500.0, 400.0);
        let cfg = AppConfig {
            pointer_style: PointerStyle::LaserDot,
            occlusion_mode: OcclusionMode::Off,
            ..Default::default()
        };
        let mut engine = CompanionEngine::new(cfg, None, pos);
        assert_eq!(
            engine.set_pointer_style(PointerStyle::LaserDot, &mut cursor_ctrl),
            CursorMode::Replace
        );
        let _ = engine
            .tick_with_cursor_overlay(
                InputSnapshot {
                    cursor_pos: pos,
                    ..Default::default()
                },
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("baseline laser tick");
        assert!(cursor_overlay.is_visible());

        let mut stalked = false;
        for i in 0..20 {
            let _ = engine
                .tick_with_cursor_overlay(
                    InputSnapshot {
                        cursor_pos: pos,
                        buttons: petxcursor_core::MouseButtons {
                            left: true,
                            ..Default::default()
                        },
                        just_pressed: petxcursor_core::MouseButtons {
                            left: i == 0,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("held laser tick");
            assert!(cursor_overlay.is_visible());
            assert!(!engine.last_cursor_under_pet);
            if engine.last_stalk_weight > 0.35 {
                stalked = true;
                break;
            }
        }
        assert!(stalked, "held LaserDot should enter a hunter crouch");
        assert!(engine.cat_controller.is_laser_stalking());
        assert!(engine.last_stalk_weight > 0.35);
        assert!(
            !engine
                .last_procedural_key
                .as_ref()
                .expect("stalk frame key")
                .cursor_under_pet
        );
        assert!(cursor_overlay.is_visible());

        let released = engine
            .tick_with_cursor_overlay(
                InputSnapshot {
                    cursor_pos: pos,
                    ..Default::default()
                },
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("laser release tick");
        assert_eq!(released.action, PetAction::PawBoth);
        assert!(!engine.cat_controller.is_laser_stalking());
        assert!(!engine.last_cursor_under_pet);
        assert!(cursor_overlay.is_visible());
    }

    #[test]
    fn semantic_ibeam_hold_never_triggers_toy_grab_or_laser_stalk() {
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1440.0, 900.0),
            dpi_scale: 1.0,
            is_primary: true,
        };
        let start = Vec2::new(500.0, 400.0);

        for style in [PointerStyle::YarnBall, PointerStyle::LaserDot] {
            let mut cat_overlay = StubOverlay::new();
            let mut cursor_overlay = StubOverlay::new();
            let cfg = AppConfig {
                pointer_style: style,
                ..Default::default()
            };
            let mut engine = CompanionEngine::new(cfg, None, start);
            assert_eq!(
                engine.set_pointer_style(style, &mut cursor_ctrl),
                CursorMode::Replace
            );
            cursor_ctrl.set_cursor_kind(CursorKind::IBeam);

            for i in 0..30 {
                let cursor = Vec2::new(start.x + (i as f32) * 0.5, start.y);
                let _ = engine
                    .tick_with_cursor_overlay(
                        InputSnapshot {
                            cursor_pos: cursor,
                            buttons: petxcursor_core::MouseButtons {
                                left: true,
                                ..Default::default()
                            },
                            just_pressed: petxcursor_core::MouseButtons {
                                left: i == 0,
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        screen,
                        true,
                        1.0 / 60.0,
                        &mut cat_overlay,
                        Some(&mut cursor_overlay),
                        &mut cursor_ctrl,
                    )
                    .expect("semantic yield hold tick");
                assert!(!engine.pointer_hold_active);
                assert!(!engine.cat_controller.is_grabbing());
                assert!(!engine.cat_controller.is_laser_stalking());
                assert_eq!(engine.last_grip_weight, 0.0);
                assert_eq!(engine.last_stalk_weight, 0.0);
            }
            cursor_ctrl.set_cursor_kind(CursorKind::Arrow);
        }
    }

    #[test]
    fn low_power_cadence_keeps_sitting_smoother_than_sleep() {
        assert_eq!(low_power_interval_ms(PetAction::Sit), 33);
        assert_eq!(low_power_interval_ms(PetAction::Sleep), 50);
        assert_eq!(low_power_interval_ms(PetAction::Idle), 16);
    }

    #[test]
    fn paused_companion_ticks_skip_cursor_polling_until_resumed() {
        let mut engine = CompanionEngine::new(AppConfig::default(), None, Vec2::new(400.0, 400.0));
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo::default();
        let input = InputSnapshot {
            cursor_pos: Vec2::new(500.0, 400.0),
            ..Default::default()
        };

        engine
            .set_paused(true, &mut overlay, &mut cursor_ctrl)
            .expect("pause");
        cursor_ctrl.hide_system_cursor().expect("force stub hidden");
        let before = cursor_ctrl.heartbeat_calls();
        let _ = engine
            .tick(
                input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("paused tick");
        assert_eq!(cursor_ctrl.heartbeat_calls(), before);

        engine
            .set_paused(false, &mut overlay, &mut cursor_ctrl)
            .expect("resume");
        let _ = engine
            .tick(
                input,
                screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .expect("resumed tick");
        assert!(cursor_ctrl.heartbeat_calls() > before);
    }

    #[test]
    fn cursor_kind_release_hysteresis_lasts_180ms_and_config_change_resets_it() {
        let mut engine = CompanionEngine::new(AppConfig::default(), None, Vec2::new(400.0, 400.0));
        assert_eq!(
            engine.effective_cursor_flags(CursorKind::IBeam, 1_000.0),
            (true, true)
        );
        assert_eq!(
            engine.effective_cursor_flags(CursorKind::Arrow, 1_179.0),
            (true, true)
        );
        assert_eq!(
            engine.effective_cursor_flags(CursorKind::Arrow, 1_180.0),
            (false, false)
        );

        let _ = engine.effective_cursor_flags(CursorKind::IBeam, 2_000.0);
        let mut cursor_ctrl = StubCursorController::new(false);
        let mut cfg = engine.config().clone();
        cfg.text_auto_shrink = !cfg.text_auto_shrink;
        let _ = engine.apply_config(cfg, None, &mut cursor_ctrl);
        assert!(engine.last_text_cursor_ms.is_none());
        assert!(engine.last_interactive_cursor_ms.is_none());

        let _ = engine.effective_cursor_flags(CursorKind::IBeam, 3_000.0);
        engine.reset_pointer_interaction();
        assert!(engine.last_text_cursor_ms.is_none());
        assert!(engine.last_interactive_cursor_ms.is_none());
    }

    #[test]
    fn sticky_procedural_origin_requires_content_to_fit_inside_inset() {
        let root = Vec2::new(500.0, 400.0);
        let cursor = Vec2::new(900.0, 500.0);
        let (origin, size) = compute_procedural_canvas_rect(root, cursor, 1.0, false, &[]);

        assert_eq!(size, (256, 256));
        assert!(procedural_content_fits_origin(
            origin,
            size,
            root + Vec2::new(10.0, 10.0),
            cursor,
            1.0,
            false,
            &[],
        ));
        assert!(!procedural_content_fits_origin(
            origin,
            size,
            root + Vec2::new(40.0, 0.0),
            cursor,
            1.0,
            false,
            &[],
        ));
    }

    #[test]
    fn yarn_semantic_yield_hysteresis_smooth_retract_preserves_roll_and_avoids_prehold_flinch() {
        let mut cat_overlay = StubOverlay::new();
        let mut cursor_overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let screen = ScreenInfo {
            origin: Vec2::ZERO,
            size: Vec2::new(1920.0, 1080.0),
            dpi_scale: 1.0,
            is_primary: true,
        };
        let mut pos = Vec2::new(500.0, 400.0);
        let cfg = AppConfig {
            pointer_style: PointerStyle::YarnBall,
            occlusion_mode: OcclusionMode::DodgeAndFade,
            occlusion_opacity: 0.30,
            occlusion_on_hover: true,
            occlusion_on_interactive_cursor: true,
            ..Default::default()
        };
        let mut engine = CompanionEngine::new(cfg, None, pos);
        assert_eq!(
            engine.set_pointer_style(PointerStyle::YarnBall, &mut cursor_ctrl),
            CursorMode::Replace
        );

        // Roll the yarn ball away from rest orientation.
        for _ in 0..12 {
            pos = pos + Vec2::new(5.0, 2.0);
            let _ = engine
                .tick_with_cursor_overlay(
                    InputSnapshot {
                        cursor_pos: pos,
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("roll tick");
        }

        // Pressing left mouse button on the yarn ball must NOT make the cat flinch/fade during
        // the first 160ms before hold-grab engages.
        let opacity_before_press = engine.current_opacity;
        for i in 0..8 {
            let _ = engine
                .tick_with_cursor_overlay(
                    InputSnapshot {
                        cursor_pos: pos,
                        buttons: petxcursor_core::MouseButtons {
                            left: true,
                            ..Default::default()
                        },
                        just_pressed: petxcursor_core::MouseButtons {
                            left: i == 0,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("pre-hold press tick");
        }
        assert!(
            engine.current_opacity >= opacity_before_press - 0.02,
            "pressing toy should not make cat flinch-fade before hold starts: before={opacity_before_press}, now={}",
            engine.current_opacity
        );

        // Enter text (IBeam): native cursor restores immediately while yarn smoothly retracts.
        let matrix_before_ibeam = engine.pointer_snapshot.yarn_matrix;
        assert_ne!(
            matrix_before_ibeam,
            petxcursor_core::pointer_physics::YARN_REST_MATRIX
        );
        cursor_ctrl.set_cursor_kind(CursorKind::IBeam);
        let _ = engine
            .tick_with_cursor_overlay(
                InputSnapshot {
                    cursor_pos: pos,
                    ..Default::default()
                },
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("ibeam enter tick");
        assert!(!cursor_ctrl.is_system_cursor_hidden());
        assert!(cursor_overlay.is_visible());
        assert!(engine.pointer_snapshot.presence < 0.9 && engine.pointer_snapshot.presence > 0.1);

        for _ in 0..16 {
            let _ = engine
                .tick_with_cursor_overlay(
                    InputSnapshot {
                        cursor_pos: pos,
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("ibeam settle tick");
        }
        assert!(!cursor_overlay.is_visible());
        assert_eq!(engine.pointer_snapshot.presence, 0.0);
        assert_eq!(
            engine.pointer_snapshot.yarn_matrix, matrix_before_ibeam,
            "3D yarn orientation must be preserved across semantic cursor yield"
        );

        // Brief 1-frame Arrow flicker (text line gap) must NOT flicker the yarn ball back!
        cursor_ctrl.set_cursor_kind(CursorKind::Arrow);
        let _ = engine
            .tick_with_cursor_overlay(
                InputSnapshot {
                    cursor_pos: pos + Vec2::new(2.0, 2.0),
                    ..Default::default()
                },
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("line gap flicker tick");
        assert!(
            !cursor_ctrl.is_system_cursor_hidden() && !cursor_overlay.is_visible(),
            "tiny text line gap should hold semantic yield without flickering"
        );

        // Decisively moving away (>36px) exits hysteresis immediately and blooms yarn back in
        // with its 3D roll orientation preserved!
        let away = pos + Vec2::new(60.0, 0.0);
        let _ = engine
            .tick_with_cursor_overlay(
                InputSnapshot {
                    cursor_pos: away,
                    ..Default::default()
                },
                screen,
                true,
                1.0 / 60.0,
                &mut cat_overlay,
                Some(&mut cursor_overlay),
                &mut cursor_ctrl,
            )
            .expect("fast exit tick");
        assert!(cursor_ctrl.is_system_cursor_hidden());
        assert!(cursor_overlay.is_visible());
        assert!(engine.pointer_snapshot.presence > 0.0 && engine.pointer_snapshot.presence < 1.0);
        assert_ne!(
            engine.pointer_snapshot.yarn_matrix,
            petxcursor_core::pointer_physics::YARN_REST_MATRIX
        );

        // Hovering a link (PointingHand) activates smooth hover_emphasis.
        cursor_ctrl.set_cursor_kind(CursorKind::PointingHand);
        for _ in 0..16 {
            let _ = engine
                .tick_with_cursor_overlay(
                    InputSnapshot {
                        cursor_pos: away,
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut cat_overlay,
                    Some(&mut cursor_overlay),
                    &mut cursor_ctrl,
                )
                .expect("pointing hand tick");
        }
        assert!(
            engine.pointer_snapshot.hover_emphasis > 0.9,
            "PointingHand should smoothly emphasize the custom pointer: {}",
            engine.pointer_snapshot.hover_emphasis
        );
    }

    #[test]
    fn trigger_preview_stretch_sit_and_sleep_survive_idle_ticks_without_pointer_hold() {
        let cfg = AppConfig {
            active_pack_id: BUILTIN_BLACK_CAT_ID.to_string(),
            ..Default::default()
        };
        let screen = ScreenInfo::default();
        let mut overlay = StubOverlay::new();
        let mut cursor_ctrl = StubCursorController::new(true);
        let mut engine = CompanionEngine::new(cfg, None, Vec2::new(500.0, 400.0));

        // Move briefly to skew yaw, then trigger Stretch without holding any toy pointer.
        for step in 1..=12 {
            let _ = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: Vec2::new(500.0 - step as f32 * 8.0, 400.0),
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("move tick");
        }
        let rest_pos = Vec2::new(404.0, 400.0);

        engine.trigger_preview_action(PetAction::Stretch);
        let mut saw_stretch = false;
        for _ in 0..20 {
            let out = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: rest_pos,
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("stretch tick");
            if out.action == PetAction::Stretch {
                saw_stretch = true;
                break;
            }
        }
        assert!(
            saw_stretch,
            "trigger_preview_action(Stretch) must not be cancelled on the next tick"
        );

        engine.trigger_preview_action(PetAction::Sit);
        let mut saw_sit = false;
        for _ in 0..90 {
            let out = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: rest_pos,
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("sit tick");
            if out.action == PetAction::Sit {
                saw_sit = true;
                break;
            }
        }
        assert!(saw_sit, "trigger_preview_action(Sit) must reach Sit");

        engine.trigger_preview_action(PetAction::Sleep);
        let mut saw_sleep = false;
        for _ in 0..90 {
            let out = engine
                .tick(
                    InputSnapshot {
                        cursor_pos: rest_pos,
                        ..Default::default()
                    },
                    screen,
                    true,
                    1.0 / 60.0,
                    &mut overlay,
                    &mut cursor_ctrl,
                )
                .expect("sleep tick");
            if out.action == PetAction::Sleep {
                saw_sleep = true;
                break;
            }
        }
        assert!(saw_sleep, "trigger_preview_action(Sleep) must reach Sleep");
    }
}
