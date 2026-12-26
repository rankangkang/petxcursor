use crate::i18n::{action_label, direction_short_label, Lang};
use egui::{
    Color32, ColorImage, CornerRadius, Rect, Sense, Stroke, TextureHandle, TextureOptions,
    Vec2 as EguiVec2,
};
use petcursor_core::clips::{eval_clip, ClipId};
use petcursor_core::config::{AppConfig, CursorMode};
use petcursor_core::cursor_morph::{CursorKind, CursorMorph};
use petcursor_core::state_machine::{OverlayEffect, PetAction};
use petcursor_core::{Direction8, Vec2};
use petcursor_pack::LoadedPetPack;
use petcursor_render::{
    Compositor, CursorDrawParams, PositionedEffect, ProceduralCoat, ProceduralRenderRequest,
    RenderRequest,
};
use std::time::Instant;

/// The 10 primary interactive actions showcased in the live preview panel.
pub const PREVIEW_ACTIONS: [PetAction; 10] = [
    PetAction::Idle,
    PetAction::Walk,
    PetAction::Run,
    PetAction::Sit,
    PetAction::Stretch,
    PetAction::Sleep,
    PetAction::PawLeft,
    PetAction::PawRight,
    PetAction::Purr,
    PetAction::Fall,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageBackdrop {
    Checker,
    Light,
    Dark,
}

/// Interactive real-time pet preview widget backed by the exact same `petcursor-render` CPU compositor.
pub struct PetPreviewState {
    pub action: PetAction,
    pub direction: Direction8,
    pub playing: bool,
    pub speed: f32,
    pub elapsed: f32,
    pub manual_frame: Option<usize>,
    pub backdrop: StageBackdrop,
    pub cursor_kind: CursorKind,
    sim_cursor_local: Vec2,
    one_shot_until: Option<f32>,
    last_frame_time: Instant,
    compositor: Compositor,
    cursor_morph: CursorMorph,
    texture: Option<TextureHandle>,
}

impl Default for PetPreviewState {
    fn default() -> Self {
        Self::new()
    }
}

impl PetPreviewState {
    pub fn new() -> Self {
        Self {
            action: PetAction::Idle,
            direction: Direction8::East,
            playing: true,
            speed: 1.0,
            elapsed: 0.0,
            manual_frame: None,
            backdrop: StageBackdrop::Checker,
            cursor_kind: CursorKind::Arrow,
            sim_cursor_local: Vec2::new(225.0, 128.0),
            one_shot_until: None,
            last_frame_time: Instant::now(),
            compositor: Compositor::new(),
            cursor_morph: CursorMorph::new(5.0),
            texture: None,
        }
    }

    pub fn select_action(&mut self, action: PetAction) {
        self.action = action;
        self.elapsed = 0.0;
        self.manual_frame = None;
        self.one_shot_until = None;
        self.playing = true;
    }

    pub fn trigger_simulated(&mut self, action: PetAction, duration_secs: f32) {
        self.action = action;
        self.elapsed = 0.0;
        self.manual_frame = None;
        self.playing = true;
        self.one_shot_until = Some(duration_secs.max(0.25));
    }

    /// Steps backward or forward by `delta` frames and pauses playback on that exact frame.
    pub fn step_frame(&mut self, pack: &LoadedPetPack, delta: isize) {
        let (clip, _) = pack.resolve_clip(self.action);
        let count = clip.frame_count().max(1);
        let current = self.current_frame_index(pack);
        let next = ((current as isize) + delta).rem_euclid(count as isize) as usize;
        self.playing = false;
        self.one_shot_until = None;
        self.manual_frame = Some(next);
        let effective_fps = clip.fps.max(0.1);
        self.elapsed = (next as f32 + 0.01) / effective_fps;
    }

    pub fn current_frame_index(&self, pack: &LoadedPetPack) -> usize {
        let (clip, speed_mult) = pack.resolve_clip(self.action);
        let count = clip.frame_count().max(1);
        if let Some(idx) = self.manual_frame {
            return idx % count;
        }
        let fps = (clip.fps * speed_mult).max(0.1);
        let raw = (self.elapsed.max(0.0) * fps).floor() as usize;
        if clip.looping {
            raw % count
        } else {
            raw.min(count - 1)
        }
    }

    /// Advances playback timers and renders the live preview canvas + interactive controls.
    /// Returns `Some(action)` when the user triggers a simulated interaction to mirror on desktop.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        pack: &LoadedPetPack,
        config: &AppConfig,
        lang: Lang,
    ) -> Option<PetAction> {
        let mut emitted_action = None;

        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_frame_time)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        self.last_frame_time = now;

        if self.playing {
            self.elapsed += dt * self.speed.clamp(0.1, 4.0);
            if let Some(limit) = self.one_shot_until {
                if self.elapsed >= limit {
                    self.one_shot_until = None;
                    self.action = PetAction::Idle;
                    self.elapsed = 0.0;
                }
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }

        // Keep cursor morph live when previewing Replace mode.
        self.cursor_morph
            .set_dot_radius(pack.manifest.cursor.dot_radius);
        self.cursor_morph.set_target(self.cursor_kind, None);
        self.cursor_morph.update(
            matches!(self.action, PetAction::PawLeft | PetAction::PawRight),
            dt,
        );

        // Header row: title + backdrop pills.
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(lang.t("实时交互预览", "Live Interactive Preview"))
                    .strong()
                    .size(15.0),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (mode, label) in [
                    (StageBackdrop::Dark, lang.t("深色", "Dark")),
                    (StageBackdrop::Light, lang.t("浅色", "Light")),
                    (StageBackdrop::Checker, lang.t("网格", "Grid")),
                ] {
                    if ui.selectable_label(self.backdrop == mode, label).clicked() {
                        self.backdrop = mode;
                    }
                }
            });
        });
        ui.add_space(6.0);

        // Stage canvas rendered by `petcursor_render::Compositor` at crisp 2× HiDPI.
        let stage_logical = (300u32, 210u32);
        let stage_dpi = 2.0f32;
        let frame_idx = self.current_frame_index(pack);
        let (clip, _) = pack.resolve_clip(self.action);
        let frame_count = clip.frame_count().max(1);
        let facing_left = self.direction.is_left().unwrap_or(false);
        let (row_idx, flip_x) = clip.dir_row_and_flip(self.direction, facing_left);
        let sprite_frame = &clip.rows[row_idx][frame_idx];

        let preview_scale = (pack.manifest.display.scale * config.scale).clamp(0.4, 2.2);
        let pet_anchor = Vec2::new(
            (stage_logical.0 as f32) * 0.48 + (config.offset[0] * 0.15).clamp(-38.0, 38.0),
            (stage_logical.1 as f32) * 0.72 + (config.offset[1] * 0.15).clamp(-32.0, 32.0),
        );

        let mut shadow = pack.manifest.display.shadow;
        if !config.shadow_enabled {
            shadow.enabled = false;
        }

        let effects = if config.effects_enabled {
            preview_effects_for(
                self.action,
                self.elapsed,
                pet_anchor,
                self.sim_cursor_local,
                preview_scale,
            )
        } else {
            Vec::new()
        };

        let cursor_overlay =
            (config.cursor_mode == CursorMode::Replace).then(|| CursorDrawParams {
                hotspot_pos: self.sim_cursor_local,
                dot_radius: pack.manifest.cursor.dot_radius,
                dot_rim: pack.manifest.cursor.dot_rim,
                morph_t: self.cursor_morph.progress(),
                shape_rows: self.cursor_morph.sample_rows(),
            });

        let rendered = if let Some(coat) = ProceduralCoat::from_pack_id(pack.id()) {
            let clip_id = ClipId::from_pet_action(self.action);
            let dur = clip_id.spec().duration.max(0.2);
            let phase = (self.elapsed as f64 % dur) / dur;
            let yaw = match self.direction {
                Direction8::East => 0.0,
                Direction8::SouthEast => std::f64::consts::FRAC_PI_4,
                Direction8::South => std::f64::consts::FRAC_PI_2,
                Direction8::SouthWest => 3.0 * std::f64::consts::FRAC_PI_4,
                Direction8::West => std::f64::consts::PI,
                Direction8::NorthWest => -3.0 * std::f64::consts::FRAC_PI_4,
                Direction8::North => -std::f64::consts::FRAC_PI_2,
                Direction8::NorthEast => -std::f64::consts::FRAC_PI_4,
            };
            let pose = eval_clip(clip_id, phase, yaw);
            let proc_req = ProceduralRenderRequest {
                logical_size: stage_logical,
                dpi_scale: stage_dpi,
                pet_pos: pet_anchor,
                pet_scale: preview_scale,
                coat,
                outline: true,
                rim: true,
                shadow: config.shadow_enabled,
                fx: config.effects_enabled,
                debug_bones: false,
                cursor_overlay,
                distant_hotspot: None,
                click_ripples: Vec::new(),
            };
            self.compositor.render_procedural(&pose, &proc_req)
        } else {
            let req = RenderRequest {
                logical_size: stage_logical,
                dpi_scale: stage_dpi,
                pet_pos: pet_anchor,
                pet_scale: preview_scale,
                flip_x,
                filter: pack.manifest.display.filter,
                anchor: pack.manifest.display.anchor,
                shadow,
                cursor_overlay,
                effects,
            };
            self.compositor.render(sprite_frame, &req)
        };

        if let Ok(pixmap) = rendered {
            let color_image = ColorImage::from_rgba_premultiplied(
                [pixmap.width() as usize, pixmap.height() as usize],
                pixmap.data(),
            );
            match &mut self.texture {
                Some(handle) => handle.set(color_image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ui.ctx().load_texture(
                        "petcursor_live_preview",
                        color_image,
                        TextureOptions::LINEAR,
                    ));
                }
            }
        }

        let avail_w = ui.available_width().max(240.0);
        let stage_h =
            (avail_w * (stage_logical.1 as f32 / stage_logical.0 as f32)).clamp(155.0, 195.0);
        let (rect, response) =
            ui.allocate_exact_size(EguiVec2::new(avail_w, stage_h), Sense::click_and_drag());

        draw_stage_backdrop(ui.painter(), rect, self.backdrop);

        if let Some(tex) = &self.texture {
            ui.painter().image(
                tex.id(),
                rect,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        // Interactive click & pointer direction inside stage.
        if let Some(pos) = response.interact_pointer_pos() {
            let nx = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
            let ny = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
            self.sim_cursor_local =
                Vec2::new(nx * stage_logical.0 as f32, ny * stage_logical.1 as f32);
            let delta = self.sim_cursor_local - pet_anchor;
            if delta.length() > 14.0 {
                self.direction = Direction8::from_angle(delta.y.atan2(delta.x));
            }
        }
        if response.clicked_by(egui::PointerButton::Primary) {
            self.trigger_simulated(PetAction::PawLeft, 0.45);
            emitted_action = Some(PetAction::PawLeft);
        } else if response.clicked_by(egui::PointerButton::Secondary) {
            self.trigger_simulated(PetAction::PawRight, 0.45);
            emitted_action = Some(PetAction::PawRight);
        }

        // Subtle interactive hint overlay in bottom-left of stage.
        let hint_color = match self.backdrop {
            StageBackdrop::Dark => Color32::from_rgba_unmultiplied(230, 236, 248, 170),
            _ => Color32::from_rgba_unmultiplied(45, 55, 72, 170),
        };
        ui.painter().text(
            rect.left_bottom() + EguiVec2::new(8.0, -6.0),
            egui::Align2::LEFT_BOTTOM,
            lang.t("点击画布拍爪 · 拖动调朝向", "Click to paw · Drag to aim"),
            egui::FontId::proportional(11.0),
            hint_color,
        );

        ui.add_space(5.0);

        // Playback controls: Play/Pause, Step Prev/Next, Frame Counter, Speed pills.
        egui::Frame::group(ui.style())
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let play_label = if self.playing {
                        lang.t("暂停", "Pause")
                    } else {
                        lang.t("播放", "Play")
                    };
                    if ui.button(play_label).clicked() {
                        self.playing = !self.playing;
                        if self.playing {
                            self.manual_frame = None;
                        }
                    }
                    if ui
                        .button("|<")
                        .on_hover_text(lang.t("上一帧", "Previous frame"))
                        .clicked()
                    {
                        self.step_frame(pack, -1);
                    }
                    if ui
                        .button(">|")
                        .on_hover_text(lang.t("下一帧", "Next frame"))
                        .clicked()
                    {
                        self.step_frame(pack, 1);
                    }

                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!(
                            "{} {}/{} · {:.0} fps",
                            lang.t("帧", "F"),
                            frame_idx + 1,
                            frame_count,
                            clip.fps
                        ))
                        .monospace()
                        .size(12.0),
                    );
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(lang.t("倍速", "Speed")).size(12.0));
                    for preset in [0.25f32, 0.5, 1.0, 1.5, 2.0] {
                        let selected = (self.speed - preset).abs() < 0.05;
                        if ui
                            .selectable_label(selected, format!("{preset}x"))
                            .clicked()
                        {
                            self.speed = preset;
                        }
                    }
                });
            });

        ui.add_space(5.0);

        // 10 Action Switcher Pills.
        ui.label(
            egui::RichText::new(
                lang.t("动作预览（10 种核心动作）", "Actions (10 Core Animations)"),
            )
            .strong()
            .size(12.5),
        );
        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            for action in PREVIEW_ACTIONS {
                let selected = self.action == action;
                let has_native = pack.has_action(action);
                let mut text = egui::RichText::new(action_label(action, lang)).size(12.0);
                if !has_native {
                    text = text.italics();
                }
                let btn = ui.selectable_label(selected, text);
                if btn.clicked() {
                    self.select_action(action);
                }
                if !has_native {
                    btn.on_hover_text(lang.t(
                        "当前宠物包未单独绘制此动作，自动回退播放",
                        "Not natively authored in this pack; uses fallback chain",
                    ));
                }
            }
        });

        ui.add_space(5.0);

        // Bottom split: 8-Direction Compass Pad + Quick Simulation Triggers.
        ui.columns(2, |cols| {
            cols[0].label(
                egui::RichText::new(lang.t("8 方向朝向", "8-Way Facing"))
                    .strong()
                    .size(12.5),
            );
            cols[0].add_space(4.0);
            let grid_dirs: [[Option<Direction8>; 3]; 3] = [
                [
                    Some(Direction8::NorthWest),
                    Some(Direction8::North),
                    Some(Direction8::NorthEast),
                ],
                [Some(Direction8::West), None, Some(Direction8::East)],
                [
                    Some(Direction8::SouthWest),
                    Some(Direction8::South),
                    Some(Direction8::SouthEast),
                ],
            ];
            egui::Grid::new("preview_compass_grid")
                .spacing([3.0, 3.0])
                .min_col_width(44.0)
                .show(&mut cols[0], |ui| {
                    for row in grid_dirs {
                        for cell in row {
                            if let Some(dir) = cell {
                                let selected = self.direction == dir;
                                if ui
                                    .add_sized(
                                        [46.0, 24.0],
                                        egui::Button::selectable(
                                            selected,
                                            egui::RichText::new(direction_short_label(dir, lang))
                                                .size(11.0),
                                        ),
                                    )
                                    .clicked()
                                {
                                    self.direction = dir;
                                }
                            } else {
                                ui.centered_and_justified(|ui| {
                                    ui.label(egui::RichText::new("•").weak());
                                });
                            }
                        }
                        ui.end_row();
                    }
                });

            cols[1].label(
                egui::RichText::new(lang.t("模拟交互", "Simulate Input"))
                    .strong()
                    .size(12.5),
            );
            cols[1].add_space(4.0);
            if cols[1]
                .add_sized(
                    [cols[1].available_width(), 24.0],
                    egui::Button::new(lang.t("左键拍爪", "Left Click Paw")),
                )
                .clicked()
            {
                self.trigger_simulated(PetAction::PawLeft, 0.45);
                emitted_action = Some(PetAction::PawLeft);
            }
            if cols[1]
                .add_sized(
                    [cols[1].available_width(), 24.0],
                    egui::Button::new(lang.t("轻晃呼噜 (爱心)", "Gentle Shake (Purr)")),
                )
                .clicked()
            {
                self.trigger_simulated(PetAction::Purr, 1.3);
                emitted_action = Some(PetAction::Purr);
            }
            if cols[1]
                .add_sized(
                    [cols[1].available_width(), 24.0],
                    egui::Button::new(lang.t("剧烈摇晃 (晕星)", "Vigorous Shake (Fall)")),
                )
                .clicked()
            {
                self.trigger_simulated(PetAction::Fall, 1.2);
                emitted_action = Some(PetAction::Fall);
            }

            if config.cursor_mode == CursorMode::Replace {
                cols[1].add_space(4.0);
                cols[1].horizontal(|ui| {
                    for (kind, name) in [
                        (CursorKind::Arrow, lang.t("圆点", "Dot")),
                        (CursorKind::IBeam, "I-Beam"),
                        (CursorKind::PointingHand, lang.t("手形", "Hand")),
                    ] {
                        if ui
                            .selectable_label(self.cursor_kind == kind, name)
                            .clicked()
                        {
                            self.cursor_kind = kind;
                        }
                    }
                });
            }
        });

        emitted_action
    }
}

fn draw_stage_backdrop(painter: &egui::Painter, rect: Rect, backdrop: StageBackdrop) {
    let radius = CornerRadius::same(10);
    match backdrop {
        StageBackdrop::Light => {
            painter.rect_filled(rect, radius, Color32::from_rgb(245, 247, 250));
        }
        StageBackdrop::Dark => {
            painter.rect_filled(rect, radius, Color32::from_rgb(26, 30, 38));
        }
        StageBackdrop::Checker => {
            painter.rect_filled(rect, radius, Color32::from_rgb(236, 240, 246));
            let cell = 14.0;
            let cols = (rect.width() / cell).ceil() as i32;
            let rows = (rect.height() / cell).ceil() as i32;
            let alt = Color32::from_rgb(224, 230, 238);
            let clipped = painter.with_clip_rect(rect);
            for r in 0..rows {
                for c in 0..cols {
                    if (r + c) % 2 == 1 {
                        let min =
                            egui::pos2(rect.min.x + c as f32 * cell, rect.min.y + r as f32 * cell);
                        let tile = Rect::from_min_size(min, EguiVec2::splat(cell));
                        clipped.rect_filled(tile, CornerRadius::ZERO, alt);
                    }
                }
            }
        }
    }
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, Color32::from_rgb(203, 213, 225)),
        egui::StrokeKind::Inside,
    );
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

#[cfg(test)]
mod tests {
    use super::*;
    use petcursor_pack::{builtin_pack, BUILTIN_BLACK_CAT_ID};

    #[test]
    fn preview_supports_10_actions_and_frame_stepping() {
        assert_eq!(PREVIEW_ACTIONS.len(), 10);
        let pack = builtin_pack(BUILTIN_BLACK_CAT_ID).expect("black cat");
        let mut state = PetPreviewState::new();
        assert_eq!(state.action, PetAction::Idle);
        assert!(state.playing);

        state.step_frame(&pack, 1);
        assert!(!state.playing);
        assert_eq!(state.current_frame_index(&pack), 1);

        state.step_frame(&pack, -2);
        let (clip, _) = pack.resolve_clip(PetAction::Idle);
        assert_eq!(state.current_frame_index(&pack), clip.frame_count() - 1);

        state.trigger_simulated(PetAction::Purr, 1.0);
        assert_eq!(state.action, PetAction::Purr);
        assert!(state.playing);
    }
}
