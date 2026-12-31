use crate::i18n::{clip_label, direction_short_label, Lang};
use crate::theme::{layout, palette};
use crate::widgets::{
    icon_circle_button, paint_chevron_icon, paint_direction_arrow_icon, paint_play_pause_icon,
    pill_button, pointer_style_picker, segmented_control, studio_slider,
};
use egui::{
    Color32, ColorImage, Pos2, Rect, Sense, Shape, TextureHandle, TextureOptions, Ui,
    Vec2 as EguiVec2,
};
use petxcursor_core::clips::{eval_clip_for_rig_shape, ClipId};
use petxcursor_core::config::{AppConfig, OcclusionFadeStyle, OcclusionMode, PointerStyle};
use petxcursor_core::controller::{CatController, OcclusionInput, PawSide, COS_ELEV, SIN_ELEV};
use petxcursor_core::cursor_morph::{CursorKind, CursorMorph};
use petxcursor_core::pointer_physics::{PointerPhysics, PointerPhysicsSnapshot};
use petxcursor_core::pose::{wrap_angle_f64, CatPose};
use petxcursor_core::state_machine::{OverlayEffect, PetAction};
use petxcursor_core::{Direction8, Vec2};
use petxcursor_pack::LoadedPetPack;
use petxcursor_render::{
    Compositor, PetOpacityParams, PositionedEffect, ProceduralCoat, ProceduralRenderRequest,
    ProceduralStyle, RenderRequest, SpotlightFade,
};
use std::f32::consts::FRAC_PI_4;
use std::f64::consts::{PI, TAU};
use std::time::Instant;

/// All 16 procedural clips exposed as clean studio action pills.
pub const STUDIO_CLIPS: [ClipId; 16] = ClipId::ALL;

/// Hero stage interaction mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageMode {
    /// Turntable frame-by-frame & loop inspector with 8-direction orbit and bone overlay.
    Inspect,
    /// Real-time 60 FPS `CatController` interactive playground inside the stage.
    Live,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StageEvents {
    pub action: Option<PetAction>,
    pub config_changed: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct StageRenderKey {
    mode: StageMode,
    pack_hash: u64,
    style_hash: u64,
    clip: ClipId,
    direction: Direction8,
    manual_frame: Option<usize>,
    phase_bucket: u32,
    elapsed_bucket: u32,
    display_yaw_milli: i32,
    show_bones: bool,
    config_scale_bits: u32,
    shadow_enabled: bool,
    effects_enabled: bool,
    pointer_style: PointerStyle,
    pointer_scale_bits: u32,
    occlusion_mode: OcclusionMode,
    occlusion_opacity_bits: u32,
    occlusion_fade_style: OcclusionFadeStyle,
    occlusion_on_hover: bool,
    occlusion_on_interactive_cursor: bool,
    occlusion_on_rest: bool,
    logical_size: (u32, u32),
    dpi_bits: u32,
    live_pose_hash: u64,
    request_hash: u64,
}

/// Interactive real-time studio stage backed directly by `petxcursor-render::Compositor`
/// and `petxcursor-core::CatController`.
pub struct PetPreviewState {
    pub mode: StageMode,
    pub clip: ClipId,
    pub direction: Direction8,
    pub playing: bool,
    pub speed: f32,
    pub elapsed: f32,
    pub manual_frame: Option<usize>,
    pub show_bones: bool,

    display_yaw: f64,
    target_yaw: f64,
    sim_cursor_local: Vec2,
    sim_left_until_ms: Option<f64>,
    one_shot_until: Option<f32>,
    combo_count: u8,
    last_click_at: Option<Instant>,
    live_hold_active: bool,
    sim_left_down_prev: bool,
    sim_left_press_ms: Option<f64>,
    sim_left_press_pos: Vec2,
    live_last_grip_weight: f32,
    live_last_stalk_weight: f32,
    live_body_center_local: Option<Vec2>,
    live_body_radius: f32,
    live_petting_or_spinning: bool,
    current_opacity: f32,
    current_shrink_mult: f32,
    sim_time_ms: f64,
    last_frame_time: Instant,

    controller: CatController,
    compositor: Compositor,
    cursor_morph: CursorMorph,
    pointer_physics: PointerPhysics,
    pointer_snapshot: PointerPhysicsSnapshot,
    texture: Option<TextureHandle>,
    last_render_key: Option<StageRenderKey>,
}

impl Default for PetPreviewState {
    fn default() -> Self {
        Self::new()
    }
}

impl PetPreviewState {
    pub fn new() -> Self {
        let initial_dir = Direction8::SouthWest;
        let initial_yaw = direction_to_yaw(initial_dir);
        let initial_cursor = Vec2::new(255.0, 210.0);
        let mut controller = CatController::new(Vec2::new(220.0, 225.0), 1.45);
        controller.set_bounds(440.0, 340.0);
        let mut pointer_physics = PointerPhysics::new();
        pointer_physics.reset(initial_cursor);

        Self {
            mode: StageMode::Inspect,
            clip: ClipId::Walk,
            direction: initial_dir,
            playing: true,
            speed: 1.0,
            elapsed: 0.0,
            manual_frame: None,
            show_bones: false,

            display_yaw: initial_yaw,
            target_yaw: initial_yaw,
            sim_cursor_local: initial_cursor,
            sim_left_until_ms: None,
            one_shot_until: None,
            combo_count: 0,
            last_click_at: None,
            live_hold_active: false,
            sim_left_down_prev: false,
            sim_left_press_ms: None,
            sim_left_press_pos: Vec2::ZERO,
            live_last_grip_weight: 0.0,
            live_last_stalk_weight: 0.0,
            live_body_center_local: None,
            live_body_radius: 0.0,
            live_petting_or_spinning: false,
            current_opacity: 1.0,
            current_shrink_mult: 1.0,
            sim_time_ms: 0.0,
            last_frame_time: Instant::now(),

            controller,
            compositor: Compositor::new(),
            cursor_morph: CursorMorph::new(5.0),
            pointer_physics,
            pointer_snapshot: PointerPhysicsSnapshot::default(),
            texture: None,
            last_render_key: None,
        }
    }

    pub(crate) fn invalidate_render_cache(&mut self) {
        self.last_render_key = None;
    }

    fn sync_procedural_archetype(&mut self, style: &ProceduralStyle) {
        self.controller.set_rig_shape(
            style.profile.archetype,
            style.profile.walk_stance,
            style.profile.torso_shape,
        );
    }

    fn reset_live_hold(&mut self) {
        self.live_hold_active = false;
        self.sim_left_down_prev = false;
        self.sim_left_press_ms = None;
        self.sim_left_press_pos = Vec2::ZERO;
        self.live_last_grip_weight = 0.0;
        self.live_last_stalk_weight = 0.0;
        self.controller.drop_grab();
        self.controller.set_laser_stalk(false);
        self.pointer_physics.set_cat_pressing(false);
    }

    fn reset_occlusion_feedback(&mut self) {
        self.reset_live_hold();
        self.live_body_center_local = None;
        self.live_body_radius = 0.0;
        self.live_petting_or_spinning = false;
        self.current_opacity = 1.0;
        self.current_shrink_mult = 1.0;
        self.controller
            .set_occlusion_input(OcclusionInput::default());
    }

    fn update_live_hold_interaction(&mut self, config: &AppConfig) {
        if self.live_hold_active {
            let stage_scale =
                (1.35 * config.scale.clamp(0.6, 1.5) * self.current_shrink_mult) as f64;
            match config.pointer_style {
                PointerStyle::YarnBall => {
                    let r = 8.8 * config.pointer_scale as f64;
                    let height = (r * 1.45 / stage_scale).clamp(4.0, 34.0);
                    let dy = r * COS_ELEV;
                    let standoff = (r * 0.55 / stage_scale).clamp(1.0, 14.0);
                    self.controller
                        .grab_with_standoff(height, dy, standoff, None);
                    self.controller.set_laser_stalk(false);
                }
                PointerStyle::Bone => {
                    let s = config.pointer_scale as f64;
                    let height = (4.2 * s / stage_scale).clamp(1.5, 16.0);
                    let dy = 2.0 * s * COS_ELEV;
                    let standoff = (3.5 * s / stage_scale).clamp(0.5, 10.0);
                    self.controller
                        .grab_with_standoff(height, dy, standoff, None);
                    self.controller.set_laser_stalk(false);
                }
                PointerStyle::LaserDot => {
                    self.controller.drop_grab();
                    self.controller.set_laser_stalk(true);
                }
                PointerStyle::SoftDot => {
                    self.controller.grab_with_standoff(2.0, 0.0, 0.0, None);
                    self.controller.set_laser_stalk(false);
                }
                PointerStyle::System => {
                    self.controller.drop_grab();
                    self.controller.set_laser_stalk(false);
                }
            }
        } else {
            self.controller.drop_grab();
            self.controller.set_laser_stalk(false);
        }
    }

    fn update_stage_pointer_physics(
        &mut self,
        config: &AppConfig,
        left_down: bool,
        dt: f32,
    ) -> bool {
        if config.pointer_style.is_custom() {
            self.pointer_snapshot = self.pointer_physics.update(
                config.pointer_style,
                self.sim_cursor_local,
                left_down,
                config.pointer_scale,
                dt,
            );
            self.pointer_physics.is_active()
        } else {
            self.pointer_physics.reset(self.sim_cursor_local);
            self.pointer_snapshot = PointerPhysicsSnapshot::default();
            false
        }
    }

    pub fn select_clip(&mut self, clip: ClipId) {
        self.clip = clip;
        self.elapsed = 0.0;
        self.manual_frame = None;
        self.one_shot_until = None;
        self.playing = true;
        if self.mode == StageMode::Live {
            self.trigger_live_clip(clip);
        }
    }

    pub fn select_action(&mut self, action: PetAction) {
        self.select_clip(ClipId::from_pet_action(action));
    }

    pub fn set_direction(&mut self, dir: Direction8) {
        self.direction = dir;
        self.target_yaw = direction_to_yaw(dir);
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_render_key(
        &self,
        pack: &LoadedPetPack,
        config: &AppConfig,
        logical_size: (u32, u32),
        dpi_scale: f32,
        phase_bucket: u32,
        elapsed_bucket: u32,
        live_pose_hash: u64,
        request_hash: u64,
    ) -> StageRenderKey {
        StageRenderKey {
            mode: self.mode,
            pack_hash: hash_stage_bytes(pack.id().as_bytes()),
            style_hash: ProceduralStyle::from_pack(pack).map_or(0, |style| style.cache_hash()),
            clip: self.clip,
            direction: self.direction,
            manual_frame: self.manual_frame,
            phase_bucket,
            elapsed_bucket,
            display_yaw_milli: (wrap_angle_f64(self.display_yaw) * 1000.0).round() as i32,
            show_bones: self.show_bones,
            config_scale_bits: config.scale.to_bits(),
            shadow_enabled: config.shadow_enabled,
            effects_enabled: config.effects_enabled,
            pointer_style: config.pointer_style,
            pointer_scale_bits: config.pointer_scale.to_bits(),
            occlusion_mode: config.occlusion_mode,
            occlusion_opacity_bits: config.occlusion_opacity.to_bits(),
            occlusion_fade_style: config.occlusion_fade_style,
            occlusion_on_hover: config.occlusion_on_hover,
            occlusion_on_interactive_cursor: config.occlusion_on_interactive_cursor,
            occlusion_on_rest: config.occlusion_on_rest,
            logical_size,
            dpi_bits: dpi_scale.to_bits(),
            live_pose_hash,
            request_hash,
        }
    }

    pub fn trigger_simulated(&mut self, action: PetAction, duration_secs: f32) {
        let clip = ClipId::from_pet_action(action);
        self.clip = clip;
        self.elapsed = 0.0;
        self.manual_frame = None;
        self.playing = true;
        self.one_shot_until = Some(duration_secs.max(0.25));
        if self.mode == StageMode::Live {
            self.trigger_live_clip(clip);
        }
    }

    fn trigger_live_clip(&mut self, clip: ClipId) {
        match clip {
            ClipId::Meow => self.controller.meow(1.0),
            ClipId::Loading => self.controller.set_loading(true),
            ClipId::PawLeft => {
                self.controller.set_loading(false);
                self.controller
                    .press(PawSide::Left, None, Some(self.sim_time_ms));
            }
            ClipId::PawRight => {
                self.controller.set_loading(false);
                self.controller
                    .press(PawSide::Right, None, Some(self.sim_time_ms));
            }
            ClipId::PawBoth => {
                self.controller.set_loading(false);
                self.controller
                    .press(PawSide::Both, None, Some(self.sim_time_ms));
            }
            other => {
                self.controller.set_loading(false);
                self.controller.trigger(other.to_pet_action());
            }
        }
    }

    /// Number of discrete scrubber frames for the active clip (procedural or custom pack).
    pub fn frame_count(&self, pack: &LoadedPetPack) -> usize {
        if ProceduralStyle::from_pack(pack).is_some() {
            procedural_frame_count(self.clip)
        } else {
            let (clip, _) = pack.resolve_clip(self.clip.to_pet_action());
            clip.frame_count().max(1)
        }
    }

    /// Steps backward or forward by `delta` frames and pauses playback on that exact frame.
    pub fn step_frame(&mut self, pack: &LoadedPetPack, delta: isize) {
        let count = self.frame_count(pack).max(1);
        let current = self.current_frame_index(pack);
        let next = ((current as isize) + delta).rem_euclid(count as isize) as usize;
        self.set_manual_frame(pack, next);
    }

    pub fn set_manual_frame(&mut self, pack: &LoadedPetPack, frame_idx: usize) {
        let count = self.frame_count(pack).max(1);
        let clamped = frame_idx % count;
        self.playing = false;
        self.one_shot_until = None;
        self.manual_frame = Some(clamped);
        let dur = self.clip_duration_secs(pack);
        self.elapsed = ((clamped as f32) + 0.01) / (count as f32) * dur;
    }

    pub fn current_frame_index(&self, pack: &LoadedPetPack) -> usize {
        let count = self.frame_count(pack).max(1);
        if let Some(idx) = self.manual_frame {
            return idx % count;
        }
        let dur = self.clip_duration_secs(pack).max(0.05);
        let phase = (self.elapsed.max(0.0) / dur).fract();
        ((phase * (count as f32)).floor() as usize).min(count - 1)
    }

    fn clip_duration_secs(&self, pack: &LoadedPetPack) -> f32 {
        if ProceduralStyle::from_pack(pack).is_some() {
            self.clip.spec().duration as f32
        } else {
            let (clip, speed_mult) = pack.resolve_clip(self.clip.to_pet_action());
            let fps = (clip.fps * speed_mult).max(0.1);
            (clip.frame_count().max(1) as f32) / fps
        }
    }

    /// Renders the full 2-column Hero Studio Stage (left: 22° turntable stage;
    /// right: 16 action pills, transport scrubber, 8-direction vector compass, speed & `Show bones`).
    /// Returns emitted actions and whether the shared pointer-style picker changed config.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        pack: &LoadedPetPack,
        config: &mut AppConfig,
        lang: Lang,
    ) -> StageEvents {
        let mut events = StageEvents::default();

        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_time)
            .as_secs_f32()
            .clamp(0.0, 0.05);
        self.last_frame_time = now;
        self.sim_time_ms += (dt as f64) * 1000.0;

        // Smoothly orbit turntable yaw toward target compass angle.
        let yaw_diff = wrap_angle_f64(self.target_yaw - self.display_yaw);
        let yaw_alpha = 1.0 - (-(dt as f64) * 14.0).exp();
        if yaw_diff.abs() < 0.002 {
            self.display_yaw = self.target_yaw;
        } else {
            self.display_yaw = wrap_angle_f64(self.display_yaw + yaw_diff * yaw_alpha);
        }

        if self.playing && self.mode == StageMode::Inspect {
            self.elapsed += dt * self.speed.clamp(0.1, 4.0);
            if let Some(limit) = self.one_shot_until {
                if self.elapsed >= limit {
                    self.one_shot_until = None;
                    self.clip = ClipId::Idle;
                    self.elapsed = 0.0;
                }
            }
        }

        // Inspect mode only needs a continuous repaint while animating or orbiting.
        if self.mode == StageMode::Inspect && (self.playing || yaw_diff.abs() >= 0.002) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }

        // Keep Replace-mode cursor morph alive inside the stage.
        self.cursor_morph
            .set_dot_radius(pack.manifest.cursor.dot_radius);
        self.cursor_morph.set_target(CursorKind::Arrow, None);
        self.cursor_morph.update(dt);

        let avail = ui.available_size();
        let right_w = 408.0_f32.min((avail.x * 0.44).max(340.0));
        let col_gap = 32.0_f32;
        let left_w = (avail.x - right_w - col_gap).max(340.0);
        let stage_col_h = avail.y.max(440.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;

            // LEFT COLUMN: Hero 22° Turntable Stage
            ui.allocate_ui_with_layout(
                EguiVec2::new(left_w, stage_col_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    let stage_events =
                        self.render_hero_stage(ui, pack, config, lang, dt, left_w, stage_col_h);
                    events.action = stage_events.action;
                    events.config_changed = stage_events.config_changed;
                },
            );

            ui.add_space(col_gap);

            // RIGHT COLUMN: 16 Action Pills, Transport, Scrubber, 8-Dir Compass, Speed & Show Bones
            ui.allocate_ui_with_layout(
                EguiVec2::new(right_w, stage_col_h),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    // Optically center the inspector controls beside the turntable stage.
                    let est_inspector_h = 398.0_f32;
                    let top_pad = ((stage_col_h - est_inspector_h) * 0.42).max(0.0);
                    if top_pad > 0.0 {
                        ui.add_space(top_pad);
                    }
                    if let Some(act) = self.render_inspector_panel(ui, pack, lang, right_w) {
                        events.action = Some(act);
                    }
                },
            );
        });

        if self.pointer_physics.is_active() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }

        events
    }

    #[allow(clippy::too_many_arguments)]
    fn render_hero_stage(
        &mut self,
        ui: &mut Ui,
        pack: &LoadedPetPack,
        config: &mut AppConfig,
        lang: Lang,
        dt: f32,
        col_w: f32,
        col_h: f32,
    ) -> StageEvents {
        let mut events = StageEvents::default();
        let procedural_style = ProceduralStyle::from_pack(pack);
        let is_procedural = procedural_style.is_some();
        if let Some(style) = procedural_style.as_ref() {
            self.sync_procedural_archetype(style);
        }
        if self.mode != StageMode::Live || !is_procedural {
            self.reset_occlusion_feedback();
        }

        let top_start_y = ui.cursor().min.y;

        // Top control header: left-aligned `Inspect | Live` & pointer picker, right-aligned pet name.
        ui.vertical(|ui| {
            ui.set_width(col_w);
            ui.spacing_mut().item_spacing = EguiVec2::new(8.0, 6.0);

            ui.horizontal(|ui| {
                ui.set_min_height(layout::CONTROL_H);
                if is_procedural {
                    let mut mode = self.mode;
                    if segmented_control(
                        ui,
                        &mut mode,
                        &[
                            (StageMode::Inspect, lang.t("检视", "Inspect")),
                            (StageMode::Live, lang.t("互动舞台", "Live stage")),
                        ],
                        layout::CONTROL_H,
                    ) {
                        self.mode = mode;
                        if mode == StageMode::Live {
                            self.controller = CatController::new(Vec2::new(220.0, 225.0), 1.45);
                            self.controller.set_bounds(440.0, 340.0);
                            if let Some(style) = procedural_style.as_ref() {
                                self.sync_procedural_archetype(style);
                            }
                        }
                        self.reset_occlusion_feedback();
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let coat_name = if lang.is_zh() {
                        pack.manifest
                            .meta
                            .name_zh
                            .as_deref()
                            .unwrap_or(&pack.manifest.meta.name)
                    } else {
                        &pack.manifest.meta.name
                    };
                    ui.label(
                        egui::RichText::new(coat_name)
                            .size(13.0)
                            .color(palette::INK_MUTED),
                    );
                });
            });

            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(lang.t("指针样式", "Pointer style"))
                    .size(12.0)
                    .color(palette::INK_MUTED),
            );
            if pointer_style_picker(ui, &mut config.pointer_style, lang, true) {
                events.config_changed = true;
                self.reset_live_hold();
                self.pointer_physics.reset(self.sim_cursor_local);
                self.pointer_snapshot = PointerPhysicsSnapshot::default();
                self.cursor_morph.set_progress(0.0);
            }
        });
        let live_active = self.mode == StageMode::Live && is_procedural;

        let chrome_used_h = (ui.cursor().min.y - top_start_y).max(0.0);
        let hint_reserve_h = 28.0_f32;
        let stage_logical = (440u32, 340u32);
        let stage_dpi = 2.0f32;
        let aspect = stage_logical.1 as f32 / stage_logical.0 as f32;
        let max_stage_h = (col_h - chrome_used_h - hint_reserve_h).max(220.0);
        let stage_w = (max_stage_h / aspect).min(col_w).clamp(280.0, 560.0);
        let stage_h = stage_w * aspect;
        let stage_gap_top = ((max_stage_h - stage_h) * 0.42).max(4.0);
        ui.add_space(stage_gap_top);

        let stage_pad_x = ((col_w - stage_w) * 0.5).max(0.0);
        let (rect, response) = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if stage_pad_x > 0.0 {
                    ui.add_space(stage_pad_x);
                }
                ui.allocate_exact_size(EguiVec2::new(stage_w, stage_h), Sense::click_and_drag())
            })
            .inner;

        // Map screen pointer to logical stage coordinates.
        let to_logical = |pos: Pos2| -> Vec2 {
            let nx = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
            let ny = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
            Vec2::new(nx * stage_logical.0 as f32, ny * stage_logical.1 as f32)
        };

        if let Some(hover_pos) = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
        {
            self.sim_cursor_local = to_logical(hover_pos);
        }

        // Handle live pointer interactions inside the stage.
        let mut live_pointer_hovered = false;
        if live_active {
            if let Some(hover_pos) = response
                .hover_pos()
                .or_else(|| response.interact_pointer_pos())
            {
                let local = to_logical(hover_pos);
                self.sim_cursor_local = local;
                self.controller.pointer_move(
                    local.x as f64,
                    local.y as f64,
                    Some(self.sim_time_ms),
                );
            }

            let global_primary_down = ui.input(|i| i.pointer.primary_down());
            let primary_down = response.is_pointer_button_down_on()
                || (self.sim_left_down_prev && global_primary_down);
            let hold_was_active = self.live_hold_active;
            if config.pointer_style.is_custom() && primary_down {
                if !self.sim_left_down_prev || self.sim_left_press_ms.is_none() {
                    self.sim_left_press_ms = Some(self.sim_time_ms);
                    self.sim_left_press_pos = self.sim_cursor_local;
                }
                if let Some(press_ms) = self.sim_left_press_ms {
                    if self.sim_time_ms - press_ms >= 160.0
                        || self.sim_cursor_local.distance(self.sim_left_press_pos) >= 4.0
                    {
                        self.live_hold_active = true;
                    }
                }
            } else {
                self.sim_left_press_ms = None;
                self.live_hold_active = false;
            }
            self.sim_left_down_prev = primary_down;
            self.update_live_hold_interaction(config);

            if !hold_was_active && response.clicked_by(egui::PointerButton::Primary) {
                let p = response.interact_pointer_pos().map(to_logical);
                self.controller
                    .press(PawSide::Left, p, Some(self.sim_time_ms));
                self.sim_left_until_ms = Some(self.sim_time_ms + 90.0);
                events.action = Some(PetAction::PawLeft);
            } else if response.clicked_by(egui::PointerButton::Secondary) {
                let p = response.interact_pointer_pos().map(to_logical);
                self.controller
                    .press(PawSide::Right, p, Some(self.sim_time_ms));
                events.action = Some(PetAction::PawRight);
            } else if response.clicked_by(egui::PointerButton::Middle) {
                let p = response.interact_pointer_pos().map(to_logical);
                self.controller
                    .press(PawSide::Both, p, Some(self.sim_time_ms));
                events.action = Some(PetAction::PawBoth);
            }

            if response.hovered() {
                let scroll = ui.input(|i| i.smooth_scroll_delta);
                if scroll.x.abs() > 0.5 || scroll.y.abs() > 0.5 {
                    self.controller.scroll(
                        scroll.x as f64,
                        scroll.y as f64,
                        Some(self.sim_time_ms),
                    );
                }
            }
            live_pointer_hovered = response.hovered()
                || response.is_pointer_button_down_on()
                || self.live_hold_active
                || self.sim_left_down_prev;
        } else {
            // Inspect mode: horizontal drag orbits the 360° turntable; click triggers 3-click paw combo!
            if response.dragged_by(egui::PointerButton::Primary) {
                let dx = response.drag_delta().x;
                if dx.abs() > 0.1 {
                    self.target_yaw = wrap_angle_f64(self.target_yaw + (dx as f64) * 0.015);
                    self.display_yaw = self.target_yaw;
                    self.direction = yaw_to_direction(self.target_yaw);
                }
            } else if response.clicked_by(egui::PointerButton::Primary) {
                let now_click = Instant::now();
                let rapid = self
                    .last_click_at
                    .is_some_and(|t| now_click.duration_since(t).as_secs_f32() < 0.55);
                self.combo_count = if rapid { (self.combo_count + 1) % 3 } else { 0 };
                self.last_click_at = Some(now_click);
                let action = match self.combo_count {
                    0 => PetAction::PawLeft,
                    1 => PetAction::PawRight,
                    _ => PetAction::PawBoth,
                };
                self.trigger_simulated(action, 0.55);
                self.sim_left_until_ms = Some(self.sim_time_ms + 90.0);
                events.action = Some(action);
            } else if response.clicked_by(egui::PointerButton::Secondary) {
                self.trigger_simulated(PetAction::PawRight, 0.50);
                events.action = Some(PetAction::PawRight);
            } else if response.clicked_by(egui::PointerButton::Middle) {
                self.trigger_simulated(PetAction::PawBoth, 0.58);
                events.action = Some(PetAction::PawBoth);
            }
        }

        // Paint the iconic 22° tilted circular studio turntable disc directly on `#EAEAEA` ground.
        let disc_center = Pos2::new(rect.center().x, rect.min.y + rect.height() * 0.725);
        let disc_rx = rect.width() * 0.345;
        let disc_ry = disc_rx * (SIN_ELEV as f32);
        draw_studio_turntable(
            ui.painter(),
            disc_center,
            disc_rx,
            disc_ry,
            self.direction,
            self.mode == StageMode::Inspect,
        );

        // Allow clicking directly on any of the 8 perimeter dots on the turntable rim.
        if self.mode == StageMode::Inspect && response.clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                for dir in ALL_DIRECTIONS {
                    let dot_pos = turntable_dot_pos(disc_center, disc_rx, disc_ry, dir);
                    if pos.distance(dot_pos) < 18.0 {
                        self.set_direction(dir);
                        events.action = None;
                        break;
                    }
                }
            }
        }

        let pointer_left_down = response.is_pointer_button_down_on()
            || self.live_hold_active
            || self.sim_left_down_prev
            || self
                .sim_left_until_ms
                .is_some_and(|until| self.sim_time_ms < until);
        let physics_active = self.update_stage_pointer_physics(config, pointer_left_down, dt);
        if physics_active {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }

        // Render the 3D procedural cat (or custom sprite-sheet pack) into our reusable HiDPI Pixmap.
        let mut next_render_key: Option<StageRenderKey> = None;
        let rendered = if let Some(style) = procedural_style.as_ref() {
            let fallback_coat =
                ProceduralCoat::from_pack_id(pack.id()).unwrap_or(ProceduralCoat::Black);
            if live_active {
                let primary_down = pointer_left_down;
                let interactive_kind = is_interactive_cursor(CursorKind::Arrow);
                let target_shrink = 1.0;
                self.current_shrink_mult = damp(self.current_shrink_mult, target_shrink, dt, 0.10);
                let stage_scale =
                    (1.35 * config.scale.clamp(0.6, 1.5) * self.current_shrink_mult) as f64;
                self.controller.set_scale(stage_scale);

                let allow_toy_hold = config.pointer_style.is_custom();
                let toy_interacting_pre = self.live_hold_active
                    || (allow_toy_hold && primary_down)
                    || self.live_last_grip_weight > 0.05
                    || self.live_last_stalk_weight > 0.05;
                let suppress = self.live_petting_or_spinning || toy_interacting_pre;
                let cursor_in_body = live_pointer_hovered
                    && !suppress
                    && config.occlusion_on_hover
                    && self.live_body_center_local.is_some_and(|center| {
                        self.sim_cursor_local.distance(center) < self.live_body_radius
                    });
                let interactive_hit = live_pointer_hovered
                    && !suppress
                    && config.occlusion_on_interactive_cursor
                    && (interactive_kind || (!allow_toy_hold && primary_down));
                self.controller.set_occlusion_input(OcclusionInput {
                    dodge_enabled: matches!(
                        config.occlusion_mode,
                        OcclusionMode::Dodge | OcclusionMode::DodgeAndFade
                    ),
                    interactive_cursor: interactive_hit,
                    cursor_in_body,
                });

                let out = self.controller.update(dt as f64, Some(self.sim_time_ms));
                self.clip = out.clip;
                self.live_body_center_local = Some(out.body_center_screen);
                self.live_body_radius = out.body_radius_px;
                self.live_petting_or_spinning = out.petting_or_spinning;
                self.live_last_grip_weight = out.grip_weight;
                self.live_last_stalk_weight = out.stalk_weight;
                let cat_pressing = matches!(
                    config.pointer_style,
                    PointerStyle::YarnBall | PointerStyle::Bone
                ) && out.grip_weight > 0.15;
                self.pointer_physics.set_cat_pressing(cat_pressing);
                if out.paw_hit.is_some() {
                    let mut swat_dir =
                        (self.sim_cursor_local - out.root_screen_pos).normalized_or_zero();
                    if swat_dir.length_sq() <= f32::EPSILON {
                        swat_dir = Vec2::new(1.0, 0.0);
                    }
                    self.pointer_physics
                        .on_paw_hit(config.pointer_style, swat_dir);
                    self.pointer_snapshot = self.pointer_physics.snapshot();
                }

                let toy_swatting = allow_toy_hold
                    && matches!(
                        out.state,
                        PetAction::PawLeft | PetAction::PawRight | PetAction::PawBoth
                    );
                let toy_interacting_now = self.live_hold_active
                    || (allow_toy_hold && primary_down)
                    || toy_swatting
                    || out.grip_weight > 0.05
                    || out.stalk_weight > 0.05;
                let suppress_now = out.petting_or_spinning || toy_interacting_now;
                let cursor_distance = self.sim_cursor_local.distance(out.body_center_screen);
                let hover_strength =
                    if live_pointer_hovered && !suppress_now && config.occlusion_on_hover {
                        smoothstep_range(
                            out.body_radius_px * 1.45,
                            out.body_radius_px * 0.85,
                            cursor_distance,
                        )
                    } else {
                        0.0
                    };
                let hover_now = hover_strength > 0.01;
                let interactive_hit_now = live_pointer_hovered
                    && !suppress_now
                    && config.occlusion_on_interactive_cursor
                    && (interactive_kind || (!allow_toy_hold && primary_down));
                let interactive_near_strength = if interactive_hit_now {
                    smoothstep_range(
                        out.body_radius_px * 2.55,
                        out.body_radius_px * 1.65,
                        cursor_distance,
                    )
                } else {
                    0.0
                };
                let rest_hit = config.occlusion_on_rest
                    && matches!(out.state, PetAction::Sit | PetAction::Sleep);
                let target_opacity = occlusion_target_opacity_smooth(
                    config,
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
                self.current_opacity = damp(self.current_opacity, target_opacity, dt, opacity_tau);
                let pet_opacity = pet_opacity_params(
                    config,
                    self.current_opacity,
                    out.scale as f32,
                    self.sim_cursor_local,
                    rest_hit,
                    hover_now,
                    interactive_hit_now,
                );

                // Do not draw a duplicate cursor inside the stage canvas: the live resident
                // cursor overlay already renders the active pointer directly at the real cursor.
                let proc_req = ProceduralRenderRequest {
                    logical_size: stage_logical,
                    dpi_scale: stage_dpi,
                    pet_pos: out.root_screen_pos,
                    pet_scale: out.scale as f32,
                    coat: fallback_coat,
                    outline: true,
                    rim: true,
                    shadow: config.shadow_enabled,
                    fx: config.effects_enabled,
                    debug_bones: self.show_bones,
                    pet_opacity,
                    under_pet_cursor: None,
                    cursor_overlay: None,
                    distant_hotspot: None,
                    click_ripples: out.click_ripples,
                    anim_phase: out.anim_phase,
                    speed_norm: out.speed_norm,
                };
                let key = self.stage_render_key(
                    pack,
                    config,
                    stage_logical,
                    stage_dpi,
                    0,
                    0,
                    hash_stage_pose(&out.pose),
                    hash_procedural_render_request(&proc_req, style),
                );
                let settling_done = (target_opacity - self.current_opacity).abs() <= 0.005
                    && (1.0 - self.current_shrink_mult).abs() <= 0.005;
                let cadence_ms = if out.is_low_power && !physics_active && settling_done {
                    33
                } else {
                    16
                };
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(cadence_ms));
                if self.texture.is_some() && self.last_render_key.as_ref() == Some(&key) {
                    None
                } else {
                    next_render_key = Some(key);
                    Some(self.compositor.render_procedural_with_style(
                        &out.pose,
                        &proc_req,
                        Some(style.clone()),
                    ))
                }
            } else {
                let dur = self.clip.spec().duration.max(0.2);
                let phase = if let Some(idx) = self.manual_frame {
                    let count = procedural_frame_count(self.clip).max(1);
                    (idx as f64) / (count as f64)
                } else {
                    ((self.elapsed as f64) % dur) / dur
                };
                let mut pose = eval_clip_for_rig_shape(
                    style.profile.archetype,
                    style.profile.walk_stance,
                    style.profile.torso_shape,
                    self.clip,
                    phase,
                    self.display_yaw,
                );
                // Add the turntable heading yaw on top of any clip-internal yaw (e.g. purr360 / spinFall).
                pose.root.yaw = wrap_angle_f64(pose.root.yaw + self.display_yaw);
                let anim_phase = phase * TAU;
                let speed_norm = match self.clip {
                    ClipId::Walk => 0.45,
                    ClipId::Run => 0.90,
                    _ => 0.0,
                };

                let stage_scale = (2.15 * config.scale.clamp(0.65, 1.25)).clamp(1.35, 2.55);
                let pet_anchor = Vec2::new(
                    stage_logical.0 as f32 * 0.50,
                    stage_logical.1 as f32 * 0.725,
                );
                let proc_req = ProceduralRenderRequest {
                    logical_size: stage_logical,
                    dpi_scale: stage_dpi,
                    pet_pos: pet_anchor,
                    pet_scale: stage_scale,
                    coat: fallback_coat,
                    outline: true,
                    rim: true,
                    shadow: config.shadow_enabled,
                    fx: config.effects_enabled,
                    debug_bones: self.show_bones,
                    pet_opacity: PetOpacityParams::default(),
                    under_pet_cursor: None,
                    cursor_overlay: None,
                    distant_hotspot: None,
                    click_ripples: Vec::new(),
                    anim_phase,
                    speed_norm,
                };
                let key = self.stage_render_key(
                    pack,
                    config,
                    stage_logical,
                    stage_dpi,
                    (phase.clamp(0.0, 1.0) * 4096.0).round() as u32,
                    0,
                    hash_stage_pose(&pose),
                    hash_procedural_render_request(&proc_req, style),
                );
                if self.texture.is_some() && self.last_render_key.as_ref() == Some(&key) {
                    None
                } else {
                    next_render_key = Some(key);
                    Some(self.compositor.render_procedural_with_style(
                        &pose,
                        &proc_req,
                        Some(style.clone()),
                    ))
                }
            }
        } else {
            // Custom user-imported PetPack v1 sprite-sheet fallback.
            let action = self.clip.to_pet_action();
            let frame_idx = self.current_frame_index(pack);
            let (clip, _) = pack.resolve_clip(action);
            let facing_left = self.direction.is_left().unwrap_or(false);
            let (row_idx, flip_x) = clip.dir_row_and_flip(self.direction, facing_left);
            let sprite_frame = &clip.rows[row_idx][frame_idx % clip.frame_count().max(1)];
            let preview_scale = (pack.manifest.display.scale * config.scale * 1.65).clamp(0.7, 2.8);
            let pet_anchor = Vec2::new(
                stage_logical.0 as f32 * 0.50,
                stage_logical.1 as f32 * 0.725,
            );
            let mut shadow = pack.manifest.display.shadow;
            if !config.shadow_enabled {
                shadow.enabled = false;
            }
            let effects = if config.effects_enabled {
                preview_effects_for(
                    action,
                    self.elapsed,
                    pet_anchor,
                    self.sim_cursor_local,
                    preview_scale,
                )
            } else {
                Vec::new()
            };
            let req = RenderRequest {
                logical_size: stage_logical,
                dpi_scale: stage_dpi,
                pet_pos: pet_anchor,
                pet_scale: preview_scale,
                flip_x,
                filter: pack.manifest.display.filter,
                anchor: pack.manifest.display.anchor,
                shadow,
                pet_opacity: PetOpacityParams::default(),
                cursor_overlay: None,
                effects,
            };
            let elapsed_bucket = if config.effects_enabled {
                (self.elapsed.max(0.0) * 1000.0).round() as u32
            } else {
                0
            };
            let key = self.stage_render_key(
                pack,
                config,
                stage_logical,
                stage_dpi,
                frame_idx as u32,
                elapsed_bucket,
                0,
                hash_render_request(&req),
            );
            if self.texture.is_some() && self.last_render_key.as_ref() == Some(&key) {
                None
            } else {
                next_render_key = Some(key);
                Some(self.compositor.render(sprite_frame, &req))
            }
        };

        if let Some(Ok(pixmap)) = rendered {
            let color_image = ColorImage::from_rgba_premultiplied(
                [pixmap.width() as usize, pixmap.height() as usize],
                pixmap.data(),
            );
            match &mut self.texture {
                Some(handle) => handle.set(color_image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ui.ctx().load_texture(
                        "petxcursor_studio_stage",
                        color_image,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            if let Some(key) = next_render_key {
                self.last_render_key = Some(key);
            }
        }

        if let Some(tex) = &self.texture {
            ui.painter().image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        ui.add_space(4.0);
        let hint = if self.mode == StageMode::Live {
            lang.t(
                "移动跟随 · 点击三连拍爪 · 拖拽伸懒腰 · 摇晃呼噜/摔倒 · 滚轮翻滚",
                "Move to chase · Click combo · Drag to stretch · Shake for purr/fall · Scroll to roll",
            )
        } else {
            lang.t(
                "拖动舞台旋转 360° · 点击拍爪 · 切换右侧 16 种动作与骨骼",
                "Drag to orbit 360° · Click to paw · Explore all 16 actions & bones",
            )
        };
        ui.allocate_ui_with_layout(
            EguiVec2::new(col_w, 20.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(hint)
                        .size(12.0)
                        .color(palette::INK_MUTED),
                );
            },
        );

        events
    }

    fn render_inspector_panel(
        &mut self,
        ui: &mut Ui,
        pack: &LoadedPetPack,
        lang: Lang,
        panel_w: f32,
    ) -> Option<PetAction> {
        let mut emitted = None;
        let is_procedural = ProceduralStyle::from_pack(pack).is_some();

        // Keep explicit vertical gaps predictable by zeroing outer item_spacing.y.
        ui.spacing_mut().item_spacing = EguiVec2::new(6.0, 0.0);

        // 1. All 16 Action Pills in a clean wrapping cloud (matching `06-spritesheet-player.png`).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = EguiVec2::new(6.0, 6.0);
            for clip in STUDIO_CLIPS {
                let selected = self.clip == clip;
                let label = clip_label(clip, lang);
                if pill_button(ui, label, selected).clicked() {
                    self.select_clip(clip);
                    emitted = Some(clip.to_pet_action());
                }
            }
        });

        ui.add_space(20.0);

        // 2. Transport row: Circular `<`, `Play/Pause`, `>` left + flush-right tabular Frame X of N.
        let count = self.frame_count(pack).max(1);
        let current_idx = self.current_frame_index(pack);

        ui.horizontal(|ui| {
            ui.set_width(panel_w);
            ui.set_min_height(38.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            if icon_circle_button(ui, 38.0, false, |p, c, r, col| {
                paint_chevron_icon(p, c, r, col, false);
            })
            .on_hover_text(lang.t("上一帧", "Previous frame"))
            .clicked()
            {
                self.mode = StageMode::Inspect;
                self.step_frame(pack, -1);
            }

            if icon_circle_button(ui, 38.0, false, |p, c, r, col| {
                paint_play_pause_icon(p, c, r, col, self.playing);
            })
            .on_hover_text(if self.playing {
                lang.t("暂停", "Pause")
            } else {
                lang.t("播放", "Play")
            })
            .clicked()
            {
                self.mode = StageMode::Inspect;
                self.playing = !self.playing;
                if self.playing {
                    self.manual_frame = None;
                }
            }

            if icon_circle_button(ui, 38.0, false, |p, c, r, col| {
                paint_chevron_icon(p, c, r, col, true);
            })
            .on_hover_text(lang.t("下一帧", "Next frame"))
            .clicked()
            {
                self.mode = StageMode::Inspect;
                self.step_frame(pack, 1);
            }

            let counter = if lang.is_zh() {
                format!("第 {} / {} 帧", current_idx + 1, count)
            } else {
                format!("Frame {} of {}", current_idx + 1, count)
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(counter)
                        .size(13.0)
                        .color(palette::INK_MUTED),
                );
            });
        });

        ui.add_space(10.0);

        // 3. Slim studio frame scrubber spanning the exact inspector width.
        let mut frame_f = current_idx as f32;
        let max_f = (count.saturating_sub(1)).max(1) as f32;
        if studio_slider(ui, &mut frame_f, 0.0..=max_f, 1.0, panel_w, false).changed() {
            self.mode = StageMode::Inspect;
            self.set_manual_frame(pack, frame_f.round() as usize);
        }

        ui.add_space(22.0);

        // 4. Bottom control cluster: 3×3 Circular 8-Direction Vector Compass + vertically centered Speed & Show Bones.
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;

            // Left: 3×3 Circular Vector Arrow Compass (`#dirs`)
            let cell = 38.0_f32;
            let gap = 6.0_f32;
            let compass_h = cell * 3.0 + gap * 2.0;
            let grid_dirs: [[Option<(Direction8, f32)>; 3]; 3] = [
                [
                    Some((Direction8::NorthWest, -3.0 * FRAC_PI_4)),
                    Some((Direction8::North, -2.0 * FRAC_PI_4)),
                    Some((Direction8::NorthEast, -FRAC_PI_4)),
                ],
                [
                    Some((Direction8::West, std::f32::consts::PI)),
                    None,
                    Some((Direction8::East, 0.0)),
                ],
                [
                    Some((Direction8::SouthWest, 3.0 * FRAC_PI_4)),
                    Some((Direction8::South, 2.0 * FRAC_PI_4)),
                    Some((Direction8::SouthEast, FRAC_PI_4)),
                ],
            ];

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = EguiVec2::new(gap, gap);
                for row in grid_dirs {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = EguiVec2::new(gap, gap);
                        for cell_opt in row {
                            if let Some((dir, arrow_ang)) = cell_opt {
                                let selected = self.direction == dir;
                                if icon_circle_button(ui, cell, selected, |p, c, r, col| {
                                    paint_direction_arrow_icon(p, c, r, col, arrow_ang);
                                })
                                .on_hover_text(direction_short_label(dir, lang))
                                .clicked()
                                {
                                    self.mode = StageMode::Inspect;
                                    self.set_direction(dir);
                                }
                            } else {
                                // Subtle center anchor dot matching `#dirs p:after`.
                                let (r, _) =
                                    ui.allocate_exact_size(EguiVec2::splat(cell), Sense::hover());
                                ui.painter()
                                    .circle_filled(r.center(), 3.8, palette::DOT_INACTIVE);
                            }
                        }
                    });
                }
            });

            ui.add_space(24.0);

            // Right: Speed pills (`0.25x`, `0.5x`, `1x`) + `Show bones` amber toggle pill,
            // optically centered against the 126px-tall 3×3 compass.
            let right_stack_h = if is_procedural {
                layout::CONTROL_H * 2.0 + 10.0
            } else {
                layout::CONTROL_H
            };
            let right_top_pad = ((compass_h - right_stack_h) * 0.5).max(0.0);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = EguiVec2::new(6.0, 0.0);
                ui.add_space(right_top_pad);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (preset, label) in [(0.25_f32, "0.25x"), (0.5, "0.5x"), (1.0, "1x")] {
                        let selected = (self.speed - preset).abs() < 0.05;
                        if pill_button(ui, label, selected).clicked() {
                            self.speed = preset;
                        }
                    }
                });

                if is_procedural {
                    ui.add_space(10.0);
                    let bones_label = lang.t("显示骨骼", "Show bones");
                    if pill_button(ui, bones_label, self.show_bones).clicked() {
                        self.show_bones = !self.show_bones;
                    }
                }
            });
        });

        emitted
    }
}

/// Renders a crisp 3D procedural portrait `ColorImage` masked into a clean circle
/// for circular coat avatar buttons and pack tiles.
pub fn render_style_avatar_image(style: ProceduralStyle, size_px: u32) -> Option<ColorImage> {
    let mut comp = Compositor::new();
    let mut pose = eval_clip_for_rig_shape(
        style.profile.archetype,
        style.profile.walk_stance,
        style.profile.torso_shape,
        ClipId::Sit,
        0.0,
        -0.35,
    );
    pose.root.yaw = -0.30;
    pose.head.yaw = 0.24;
    pose.head.roll = 0.05;

    let logical = (size_px / 2).clamp(40, 128);
    let scale = (logical as f32) / 68.0;
    let req = ProceduralRenderRequest {
        logical_size: (logical, logical),
        dpi_scale: 2.0,
        pet_pos: Vec2::new((logical as f32) * 0.50, (logical as f32) * 1.07),
        pet_scale: scale,
        coat: ProceduralCoat::Black,
        outline: false,
        rim: true,
        shadow: false,
        fx: false,
        debug_bones: false,
        pet_opacity: PetOpacityParams::default(),
        under_pet_cursor: None,
        cursor_overlay: None,
        distant_hotspot: None,
        click_ripples: Vec::new(),
        anim_phase: 0.0,
        speed_norm: 0.0,
    };

    let pixmap = comp
        .render_procedural_with_style(&pose, &req, Some(style))
        .ok()?;
    let w = pixmap.width() as usize;
    let h = pixmap.height() as usize;
    let src = pixmap.data();
    let mut out = vec![0u8; w * h * 4];

    let cx = (w as f32) * 0.5;
    let cy = (h as f32) * 0.5;
    let radius = (w.min(h) as f32) * 0.485;
    // Soft warm studio disc backing inside the circular portrait (`#E3E3DE`).
    let bg_r = 227.0f32;
    let bg_g = 227.0f32;
    let bg_b = 222.0f32;

    for y in 0..h {
        for x in 0..w {
            let dx = (x as f32 + 0.5) - cx;
            let dy = (y as f32 + 0.5) - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let mask = (radius + 0.75 - dist).clamp(0.0, 1.5) / 1.5;
            if mask <= 0.0 {
                continue;
            }
            let idx = (y * w + x) * 4;
            // Source pixmap is premultiplied RGBA; composite over opaque warm backing.
            let sr = src[idx] as f32;
            let sg = src[idx + 1] as f32;
            let sb = src[idx + 2] as f32;
            let sa = (src[idx + 3] as f32) / 255.0;
            let inv_a = 1.0 - sa;
            let cr = (sr + bg_r * inv_a).clamp(0.0, 255.0);
            let cg = (sg + bg_g * inv_a).clamp(0.0, 255.0);
            let cb = (sb + bg_b * inv_a).clamp(0.0, 255.0);

            out[idx] = (cr * mask).round() as u8;
            out[idx + 1] = (cg * mask).round() as u8;
            out[idx + 2] = (cb * mask).round() as u8;
            out[idx + 3] = (255.0 * mask).round() as u8;
        }
    }

    Some(ColorImage::from_rgba_premultiplied([w, h], &out))
}

pub fn render_coat_avatar_image(coat: ProceduralCoat, size_px: u32) -> Option<ColorImage> {
    render_style_avatar_image(ProceduralStyle::from_coat(coat), size_px)
}

const STAGE_HASH_SEED: u64 = 0xcbf2_9ce4_8422_2325;

#[inline]
fn hash_stage_bytes(bytes: &[u8]) -> u64 {
    bytes.iter().fold(STAGE_HASH_SEED, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[inline]
fn hash_stage_u64(mut hash: u64, value: u64) -> u64 {
    hash ^= value;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

#[inline]
fn hash_stage_bool(hash: u64, value: bool) -> u64 {
    hash_stage_u64(hash, u64::from(value))
}

#[inline]
fn hash_stage_f32(hash: u64, value: f32) -> u64 {
    hash_stage_u64(hash, u64::from(value.to_bits()))
}

#[inline]
fn hash_stage_f64(hash: u64, value: f64) -> u64 {
    hash_stage_u64(hash, value.to_bits())
}

fn hash_stage_pose(pose: &CatPose) -> u64 {
    pose.to_array()
        .into_iter()
        .fold(STAGE_HASH_SEED, hash_stage_f64)
}

fn hash_pet_opacity(mut hash: u64, opacity: &PetOpacityParams) -> u64 {
    hash = hash_stage_f32(hash, opacity.opacity);
    if let Some(spotlight) = &opacity.spotlight {
        hash = hash_stage_u64(hash, 1);
        hash = hash_stage_f32(hash, spotlight.center_local.x);
        hash = hash_stage_f32(hash, spotlight.center_local.y);
        hash = hash_stage_f32(hash, spotlight.inner_radius);
        hash = hash_stage_f32(hash, spotlight.outer_radius);
        hash_stage_f32(hash, spotlight.min_opacity)
    } else {
        hash_stage_u64(hash, 0)
    }
}

fn hash_procedural_render_request(req: &ProceduralRenderRequest, style: &ProceduralStyle) -> u64 {
    let mut hash = STAGE_HASH_SEED;
    hash = hash_stage_u64(hash, u64::from(req.logical_size.0));
    hash = hash_stage_u64(hash, u64::from(req.logical_size.1));
    hash = hash_stage_f32(hash, req.dpi_scale);
    hash = hash_stage_f32(hash, req.pet_pos.x);
    hash = hash_stage_f32(hash, req.pet_pos.y);
    hash = hash_stage_f32(hash, req.pet_scale);
    if style.has_part_motion() {
        hash = hash_stage_f64(hash, req.anim_phase);
        hash = hash_stage_f64(hash, req.speed_norm);
    }
    hash = hash_stage_u64(hash, req.coat as u64);
    hash = hash_stage_u64(hash, style.cache_hash());
    hash = hash_stage_bool(hash, req.outline);
    hash = hash_stage_bool(hash, req.rim);
    hash = hash_stage_bool(hash, req.shadow);
    hash = hash_stage_bool(hash, req.fx);
    hash = hash_stage_bool(hash, req.debug_bones);
    hash = hash_pet_opacity(hash, &req.pet_opacity);
    hash = hash_stage_bool(hash, req.under_pet_cursor.is_some());
    hash = hash_stage_bool(hash, req.cursor_overlay.is_some());
    if let Some((pos, alpha)) = req.distant_hotspot {
        hash = hash_stage_u64(hash, 1);
        hash = hash_stage_f32(hash, pos.x);
        hash = hash_stage_f32(hash, pos.y);
        hash = hash_stage_f32(hash, alpha);
    } else {
        hash = hash_stage_u64(hash, 0);
    }
    hash = hash_stage_u64(hash, req.click_ripples.len() as u64);
    for ripple in &req.click_ripples {
        hash = hash_stage_f32(hash, ripple.screen_pos.x);
        hash = hash_stage_f32(hash, ripple.screen_pos.y);
        hash = hash_stage_f32(hash, ripple.progress);
    }
    hash
}

fn hash_render_request(req: &RenderRequest) -> u64 {
    let mut hash = STAGE_HASH_SEED;
    hash = hash_stage_u64(hash, u64::from(req.logical_size.0));
    hash = hash_stage_u64(hash, u64::from(req.logical_size.1));
    hash = hash_stage_f32(hash, req.dpi_scale);
    hash = hash_stage_f32(hash, req.pet_pos.x);
    hash = hash_stage_f32(hash, req.pet_pos.y);
    hash = hash_stage_f32(hash, req.pet_scale);
    hash = hash_stage_bool(hash, req.flip_x);
    hash = hash_stage_bool(
        hash,
        matches!(req.filter, petxcursor_pack::FilterMode::Nearest),
    );
    hash = hash_stage_f32(hash, req.anchor[0]);
    hash = hash_stage_f32(hash, req.anchor[1]);
    hash = hash_stage_bool(hash, req.shadow.enabled);
    hash = hash_stage_f32(hash, req.shadow.radius_x);
    hash = hash_stage_f32(hash, req.shadow.radius_y);
    hash = hash_stage_f32(hash, req.shadow.offset_y);
    hash = hash_stage_f32(hash, req.shadow.alpha);
    hash = hash_pet_opacity(hash, &req.pet_opacity);
    hash = hash_stage_bool(hash, req.cursor_overlay.is_some());
    hash = hash_stage_u64(hash, req.effects.len() as u64);
    for item in &req.effects {
        hash = hash_stage_f32(hash, item.origin.x);
        hash = hash_stage_f32(hash, item.origin.y);
        let (tag, phase) = match item.effect {
            OverlayEffect::SleepZzz { phase } => (1, phase),
            OverlayEffect::PurrHearts { phase } => (2, phase),
            OverlayEffect::DizzyStars { phase } => (3, phase),
            OverlayEffect::PawImpact { phase } => (4, phase),
            OverlayEffect::MeowBubble { phase } => (5, phase),
        };
        hash = hash_stage_u64(hash, tag);
        hash = hash_stage_f32(hash, phase);
    }
    hash
}

const ALL_DIRECTIONS: [Direction8; 8] = [
    Direction8::North,
    Direction8::NorthEast,
    Direction8::East,
    Direction8::SouthEast,
    Direction8::South,
    Direction8::SouthWest,
    Direction8::West,
    Direction8::NorthWest,
];

/// Converts compass `Direction8` into the 3D rig `yaw` radian heading (`0` = South toward camera,
/// `+PI/2` = East right, `-PI/2` = West left, `PI` = North away from camera).
pub fn direction_to_yaw(dir: Direction8) -> f64 {
    match dir {
        Direction8::South => 0.0,
        Direction8::SouthEast => PI * 0.25,
        Direction8::East => PI * 0.5,
        Direction8::NorthEast => PI * 0.75,
        Direction8::North => PI,
        Direction8::NorthWest => -PI * 0.75,
        Direction8::West => -PI * 0.5,
        Direction8::SouthWest => -PI * 0.25,
    }
}

/// Maps a continuous rig `yaw` back to the nearest `Direction8`.
pub fn yaw_to_direction(yaw: f64) -> Direction8 {
    let w = wrap_angle_f64(yaw);
    let sector = ((w / (PI * 0.25)).round() as i32).rem_euclid(8);
    match sector {
        0 => Direction8::South,
        1 => Direction8::SouthEast,
        2 => Direction8::East,
        3 => Direction8::NorthEast,
        4 => Direction8::North,
        5 => Direction8::NorthWest,
        6 => Direction8::West,
        _ => Direction8::SouthWest,
    }
}

/// Discrete scrubber frame counts for all 16 procedural clips (matching the studio cadence).
pub const fn procedural_frame_count(clip: ClipId) -> usize {
    match clip {
        ClipId::Idle | ClipId::Sit => 32,
        ClipId::Walk | ClipId::Loading | ClipId::Stretch | ClipId::Sleep => 16,
        ClipId::Run | ClipId::Roll => 12,
        ClipId::LieDown | ClipId::Wake | ClipId::Purr360 => 20,
        ClipId::SpinFall => 24,
        ClipId::PawLeft | ClipId::PawRight | ClipId::PawBoth | ClipId::Meow => 12,
    }
}

fn turntable_dot_pos(center: Pos2, rx: f32, ry: f32, dir: Direction8) -> Pos2 {
    let yaw = direction_to_yaw(dir) as f32;
    let ring = 0.87;
    Pos2::new(
        center.x + rx * ring * yaw.sin(),
        center.y + ry * ring * yaw.cos(),
    )
}

fn draw_studio_turntable(
    painter: &egui::Painter,
    center: Pos2,
    rx: f32,
    ry: f32,
    active_dir: Direction8,
    show_active_dot: bool,
) {
    // 22° tilted floor disc (`#E0E0DD`).
    let mut disc_pts = Vec::with_capacity(64);
    for i in 0..64 {
        let a = (i as f32 / 64.0) * std::f32::consts::TAU;
        disc_pts.push(Pos2::new(center.x + rx * a.cos(), center.y + ry * a.sin()));
    }
    painter.add(Shape::convex_polygon(
        disc_pts,
        palette::STAGE_DISC,
        egui::Stroke::NONE,
    ));

    // 8 tilted perimeter compass markers (active marker becomes warm amber oval `#E9B53A`).
    for dir in ALL_DIRECTIONS {
        let pos = turntable_dot_pos(center, rx, ry, dir);
        let is_active = show_active_dot && dir == active_dir;
        let dot_rx = if is_active { 6.2 } else { 2.6 };
        let dot_ry = dot_rx * (SIN_ELEV as f32 * 1.15);
        let col = if is_active {
            palette::AMBER
        } else {
            palette::DOT_INACTIVE
        };
        let mut pts = Vec::with_capacity(20);
        for i in 0..20 {
            let a = (i as f32 / 20.0) * std::f32::consts::TAU;
            pts.push(Pos2::new(
                pos.x + dot_rx * a.cos(),
                pos.y + dot_ry * a.sin(),
            ));
        }
        painter.add(Shape::convex_polygon(pts, col, egui::Stroke::NONE));
    }
}

fn preview_effects_for(
    action: PetAction,
    elapsed: f32,
    pet_pos: Vec2,
    cursor_local: Vec2,
    pet_scale: f32,
) -> Vec<PositionedEffect> {
    let mut out = Vec::new();
    match action {
        PetAction::Sleep => out.push(PositionedEffect {
            origin: Vec2::new(pet_pos.x + 26.0 * pet_scale, pet_pos.y - 44.0 * pet_scale),
            effect: OverlayEffect::SleepZzz { phase: elapsed },
        }),
        PetAction::Purr => out.push(PositionedEffect {
            origin: Vec2::new(pet_pos.x + 14.0 * pet_scale, pet_pos.y - 72.0 * pet_scale),
            effect: OverlayEffect::PurrHearts { phase: elapsed },
        }),
        PetAction::Fall => out.push(PositionedEffect {
            origin: Vec2::new(pet_pos.x + 16.0 * pet_scale, pet_pos.y - 68.0 * pet_scale),
            effect: OverlayEffect::DizzyStars { phase: elapsed },
        }),
        PetAction::PawLeft | PetAction::PawRight | PetAction::PawBoth => {
            let phase = (elapsed / 0.35).fract();
            let delta = cursor_local - pet_pos;
            let max_reach = 56.0 * pet_scale;
            let dist = delta.length();
            let origin = if dist > max_reach && dist > 1e-3 {
                pet_pos + delta * (max_reach / dist)
            } else {
                cursor_local
            };
            out.push(PositionedEffect {
                origin,
                effect: OverlayEffect::PawImpact { phase },
            });
        }
        PetAction::Meow => out.push(PositionedEffect {
            origin: Vec2::new(pet_pos.x + 28.0 * pet_scale, pet_pos.y - 70.0 * pet_scale),
            effect: OverlayEffect::MeowBubble { phase: elapsed },
        }),
        _ => {}
    }
    out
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

fn damp(current: f32, target: f32, dt: f32, tau: f32) -> f32 {
    if !current.is_finite() {
        return target;
    }
    current + (target - current) * (1.0 - (-dt / tau).exp())
}

#[inline]
fn smoothstep_range(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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

#[cfg(test)]
fn occlusion_target_opacity(
    config: &AppConfig,
    hover_now: bool,
    interactive_hit: bool,
    interactive_near: bool,
    rest_hit: bool,
) -> f32 {
    occlusion_target_opacity_smooth(
        config,
        if hover_now { 1.0 } else { 0.0 },
        interactive_hit,
        if interactive_near { 1.0 } else { 0.0 },
        rest_hit,
    )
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

#[cfg(test)]
mod tests {
    use super::*;
    use petxcursor_core::config::PointerStyle;
    use petxcursor_core::{RigArchetype, WalkStance};
    use petxcursor_pack::{
        builtin_pack, builtin_pack_light, RigPreset, RigSpec, RigVoice, BUILTIN_BLACK_CAT_ID,
        PACK_SCHEMA_VERSION_V2,
    };

    #[test]
    fn studio_stage_supports_all_16_clips_compass_and_frame_stepping() {
        assert_eq!(STUDIO_CLIPS.len(), 16);
        let pack = builtin_pack(BUILTIN_BLACK_CAT_ID).expect("black cat");
        let mut state = PetPreviewState::new();
        assert_eq!(state.clip, ClipId::Walk);
        assert!(state.playing);

        state.step_frame(&pack, 1);
        assert!(!state.playing);
        assert_eq!(state.current_frame_index(&pack), 1);

        state.step_frame(&pack, -2);
        assert_eq!(
            state.current_frame_index(&pack),
            procedural_frame_count(ClipId::Walk) - 1
        );

        for dir in ALL_DIRECTIONS {
            assert_eq!(yaw_to_direction(direction_to_yaw(dir)), dir);
        }

        state.show_bones = true;
        assert!(state.show_bones);

        let avatar = render_coat_avatar_image(ProceduralCoat::Orange, 96);
        assert!(avatar.is_some());
    }

    #[test]
    fn preview_syncs_controller_to_v2_procedural_archetype() {
        let mut pack = builtin_pack_light(BUILTIN_BLACK_CAT_ID).expect("light black cat");
        pack.manifest.schema_version = PACK_SCHEMA_VERSION_V2;
        pack.manifest.rig = Some(RigSpec {
            preset: RigPreset::Hamster,
            archetype: Some(RigArchetype::Critter),
            walk_stance: Some(WalkStance::Biped),
            ..RigSpec::default()
        });
        let style = ProceduralStyle::from_pack(&pack).expect("procedural style");
        let mut state = PetPreviewState::new();
        state.sync_procedural_archetype(&style);
        assert_eq!(state.controller.archetype(), RigArchetype::Critter);
        assert_eq!(state.controller.walk_stance(), WalkStance::Biped);
    }

    #[test]
    fn style_avatar_renders_custom_hamster_with_valid_nonempty_pixels() {
        let style = ProceduralStyle::from_rig_spec(&RigSpec {
            preset: RigPreset::Hamster,
            voice: Some(RigVoice::Squeak),
            fur: Some("#E8AE56".to_string()),
            cheek_blush: Some("#F2A6A0".to_string()),
            ..RigSpec::default()
        });
        let avatar = render_style_avatar_image(style, 128).expect("custom hamster avatar");
        assert_eq!(avatar.resolution(), [128, 128]);
        let visible = avatar.pixels().iter().filter(|p| p.a() > 32).count();
        assert!(
            visible > 1000,
            "expected non-empty hamster avatar pixels, visible={visible}"
        );
        for px in avatar.pixels() {
            assert!(px.r() <= px.a() && px.g() <= px.a() && px.b() <= px.a());
        }
    }

    #[test]
    fn live_occlusion_feedback_matches_modes_spotlight_and_damping() {
        let mut config = AppConfig {
            occlusion_mode: OcclusionMode::Fade,
            occlusion_opacity: 0.30,
            occlusion_fade_style: OcclusionFadeStyle::Whole,
            ..Default::default()
        };
        assert!((occlusion_target_opacity(&config, true, false, false, false) - 0.30).abs() < 1e-6);
        assert!((occlusion_target_opacity(&config, false, true, false, false) - 0.30).abs() < 1e-6);
        assert!((occlusion_target_opacity(&config, false, false, false, true) - 0.45).abs() < 1e-6);

        config.occlusion_mode = OcclusionMode::DodgeAndFade;
        assert!((occlusion_target_opacity(&config, false, true, false, false) - 1.0).abs() < 1e-6);
        assert!((occlusion_target_opacity(&config, false, true, true, false) - 0.30).abs() < 1e-6);

        config.occlusion_mode = OcclusionMode::Dodge;
        assert!((occlusion_target_opacity(&config, true, true, true, true) - 1.0).abs() < 1e-6);

        config.occlusion_fade_style = OcclusionFadeStyle::Spotlight;
        let cursor = Vec2::new(10.0, 20.0);
        let spotlight = pet_opacity_params(&config, 0.30, 1.5, cursor, false, true, false);
        assert!((spotlight.opacity - 1.0).abs() < 1e-6);
        let spot = spotlight.spotlight.expect("spotlight fade parameters");
        assert!((spot.center_local.x - cursor.x).abs() < 1e-6);
        assert!((spot.center_local.y - cursor.y).abs() < 1e-6);
        assert!((spot.inner_radius - 42.0).abs() < 1e-4);
        assert!((spot.outer_radius - 129.0).abs() < 1e-4);
        assert!((spot.min_opacity - 0.30).abs() < 1e-6);

        let resting = pet_opacity_params(&config, 0.45, 1.5, cursor, true, false, false);
        assert!((resting.opacity - 0.45).abs() < 1e-6);

        let mut state = PetPreviewState::new();
        state.current_opacity = 0.30;
        state.current_shrink_mult = 0.62;
        state.live_petting_or_spinning = true;
        state.reset_occlusion_feedback();
        assert!((state.current_opacity - 1.0).abs() < 1e-6);
        assert!((state.current_shrink_mult - 1.0).abs() < 1e-6);
        assert!(!state.live_petting_or_spinning);
        assert!(state.live_body_center_local.is_none());

        let first_shrink = damp(1.0, 0.62, 1.0 / 60.0, 0.10);
        let second_shrink = damp(first_shrink, 0.62, 1.0 / 60.0, 0.10);
        assert!(first_shrink < 1.0 && first_shrink > 0.62);
        assert!(second_shrink < first_shrink && second_shrink > 0.62);
        assert!(is_interactive_cursor(CursorKind::IBeam));
        assert!(is_interactive_cursor(CursorKind::PointingHand));
        assert!(!is_interactive_cursor(CursorKind::Arrow));
    }

    #[test]
    fn stage_pointer_physics_tracks_motion_press_release_and_idles_for_system_style() {
        let mut state = PetPreviewState::new();
        let mut config = AppConfig {
            pointer_style: PointerStyle::SoftDot,
            pointer_scale: 1.25,
            ..Default::default()
        };
        state.sim_cursor_local = Vec2::new(100.0, 100.0);
        state.pointer_physics.reset(state.sim_cursor_local);

        for step in 1..=5 {
            state.sim_cursor_local = Vec2::new(100.0 + step as f32 * 10.0, 100.0);
            assert!(state.update_stage_pointer_physics(&config, true, 1.0 / 60.0));
        }
        assert!(state.pointer_snapshot.velocity.x > 0.0);
        assert!(state.pointer_snapshot.press_scale < 1.0);

        state.update_stage_pointer_physics(&config, false, 1.0 / 60.0);
        assert!(state.pointer_snapshot.release_pulse > 0.9);
        for _ in 0..16 {
            state.update_stage_pointer_physics(&config, false, 1.0 / 60.0);
        }
        assert!(!state.pointer_physics.is_active());

        config.pointer_style = PointerStyle::System;
        assert!(!state.update_stage_pointer_physics(&config, true, 1.0 / 60.0));
        assert!(!state.pointer_physics.is_active());
        assert_eq!(state.pointer_snapshot, PointerPhysicsSnapshot::default());
    }

    #[test]
    fn live_hold_dispatches_yarn_grab_and_laser_pounce() {
        let cursor = Vec2::new(220.0, 225.0);
        let mut t = 0.0;

        let mut yarn = PetPreviewState::new();
        yarn.controller.set_bounds(440.0, 340.0);
        yarn.sim_cursor_local = cursor;
        yarn.controller
            .pointer_move(cursor.x as f64, cursor.y as f64, Some(t));
        let _ = yarn.controller.update(0.016, Some(t));
        let yarn_cfg = AppConfig {
            pointer_style: PointerStyle::YarnBall,
            ..Default::default()
        };
        yarn.live_hold_active = true;
        yarn.update_live_hold_interaction(&yarn_cfg);
        assert!(yarn.controller.is_grabbing());
        let mut yarn_grip = 0.0;
        for _ in 0..12 {
            t += 16.0;
            yarn.controller
                .pointer_move(cursor.x as f64, cursor.y as f64, Some(t));
            yarn_grip = yarn.controller.update(0.016, Some(t)).grip_weight;
        }
        assert!(yarn_grip > 0.5);

        let mut laser = PetPreviewState::new();
        laser.controller.set_bounds(440.0, 340.0);
        laser.sim_cursor_local = cursor;
        laser
            .controller
            .pointer_move(cursor.x as f64, cursor.y as f64, Some(t));
        let _ = laser.controller.update(0.016, Some(t));
        let laser_cfg = AppConfig {
            pointer_style: PointerStyle::LaserDot,
            ..Default::default()
        };
        laser.live_hold_active = true;
        laser.update_live_hold_interaction(&laser_cfg);
        assert!(laser.controller.is_laser_stalking());
        let mut stalk = 0.0;
        for _ in 0..12 {
            t += 16.0;
            laser
                .controller
                .pointer_move(cursor.x as f64, cursor.y as f64, Some(t));
            stalk = laser.controller.update(0.016, Some(t)).stalk_weight;
        }
        assert!(stalk > 0.35);
        laser.live_hold_active = false;
        laser.update_live_hold_interaction(&laser_cfg);
        t += 16.0;
        let pounced = laser.controller.update(0.016, Some(t));
        assert_eq!(pounced.state, PetAction::PawBoth);

        let mut system = PetPreviewState::new();
        system.controller.set_bounds(440.0, 340.0);
        system.sim_cursor_local = cursor;
        system.live_hold_active = true;
        system.update_live_hold_interaction(&AppConfig::default());
        assert!(!system.controller.is_grabbing());
        assert!(!system.controller.is_laser_stalking());
    }

    #[test]
    fn stage_render_key_tracks_pose_phase_and_visual_config() {
        let pack = builtin_pack_light(BUILTIN_BLACK_CAT_ID).expect("light black cat");
        let config = AppConfig::default();
        let state = PetPreviewState::new();
        let base = state.stage_render_key(&pack, &config, (440, 340), 2.0, 120, 0, 7, 11);
        let same = state.stage_render_key(&pack, &config, (440, 340), 2.0, 120, 0, 7, 11);
        assert_eq!(base, same);

        let phase_changed = state.stage_render_key(&pack, &config, (440, 340), 2.0, 121, 0, 7, 11);
        assert_ne!(base, phase_changed);

        let pose_changed = state.stage_render_key(&pack, &config, (440, 340), 2.0, 120, 0, 8, 11);
        assert_ne!(base, pose_changed);

        let mut scaled = config.clone();
        scaled.scale = 1.5;
        let scale_changed = state.stage_render_key(&pack, &scaled, (440, 340), 2.0, 120, 0, 7, 11);
        assert_ne!(base, scale_changed);

        let mut rig_a = builtin_pack_light(BUILTIN_BLACK_CAT_ID).expect("light black cat");
        rig_a.manifest.meta.id = "custom-rig-hamster".to_string();
        rig_a.manifest.rig = Some(RigSpec {
            preset: RigPreset::Hamster,
            fur: Some("#D99242".to_string()),
            ..RigSpec::default()
        });
        rig_a.manifest.sheets.clear();
        rig_a.manifest.animations.clear();
        rig_a.clips.clear();
        rig_a.icon = None;
        let mut rig_b = rig_a.clone();
        rig_b.manifest.rig.as_mut().expect("rig").fur = Some("#3B6FB6".to_string());
        let key_a = state.stage_render_key(&rig_a, &config, (440, 340), 2.0, 120, 0, 7, 11);
        let key_b = state.stage_render_key(&rig_b, &config, (440, 340), 2.0, 120, 0, 7, 11);
        assert_eq!(key_a.pack_hash, key_b.pack_hash);
        assert_ne!(key_a.style_hash, key_b.style_hash);
        assert_ne!(key_a, key_b);

        let mut rig_v2 = rig_a.clone();
        rig_v2.manifest.schema_version = PACK_SCHEMA_VERSION_V2;
        let spec = rig_v2.manifest.rig.as_mut().expect("rig");
        spec.archetype = Some(RigArchetype::Critter);
        spec.walk_stance = Some(WalkStance::Biped);
        spec.cheek_puff = Some(1.0);
        spec.torso_pear = Some(0.5);
        spec.leg_scale = Some(0.8);
        let key_v2 = state.stage_render_key(&rig_v2, &config, (440, 340), 2.0, 120, 0, 7, 11);
        assert_ne!(key_a.style_hash, key_v2.style_hash);

        let mut rig_v2_changed = rig_v2.clone();
        rig_v2_changed
            .manifest
            .rig
            .as_mut()
            .expect("rig")
            .cheek_puff = Some(1.25);
        let key_v2_changed =
            state.stage_render_key(&rig_v2_changed, &config, (440, 340), 2.0, 120, 0, 7, 11);
        assert_eq!(key_v2.pack_hash, key_v2_changed.pack_hash);
        assert_ne!(key_v2.style_hash, key_v2_changed.style_hash);
        assert_ne!(key_v2, key_v2_changed);
    }
}
