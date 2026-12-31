use crate::companion::CompanionEngine;
use petxcursor_core::clips::{eval_clip_for_rig_shape, ClipId, PAW_HIT_PHASE};
use petxcursor_core::config::{AppConfig, PointerStyle};
use petxcursor_core::controller::CatController;
use petxcursor_core::cursor_morph::{CursorKind, CursorMorph};
use petxcursor_core::motion::{MotionConfig, MotionTracker};
use petxcursor_core::pointer_physics::PointerPhysicsSnapshot;
use petxcursor_core::pose::{wrap_angle_f64, CatPose};
use petxcursor_core::state_machine::{
    OverlayEffect, PetAction, PetStateMachine, StateMachineConfig,
};
use petxcursor_core::{Direction8, InputSnapshot, MouseButtons, RigArchetype, Vec2, WalkStance};
use petxcursor_pack::{
    builtin_pack, format_pack_error, load_pack, load_pack_from_dir, validate_manifest, EarShape,
    LoadedPetPack, NoseStyle, TailShape, BUILTIN_BLACK_CAT_ID, BUILTIN_CALICO_CAT_ID,
    BUILTIN_ORANGE_CAT_ID, BUILTIN_SHIBA_BLACK_ID, BUILTIN_SHIBA_YELLOW_ID, BUILTIN_TUXEDO_CAT_ID,
};
use petxcursor_platform::{
    CursorController, InputSampler, PlatformOverlay, ScreenInfo, StubCursorController,
    StubInputSampler, StubOverlay,
};
use petxcursor_render::{
    estimate_rig_budget, project_22, solve_skeleton_for_profile, validate_rig_budget, CompiledRig,
    Compositor, CursorDrawParams, PetOpacityParams, PositionedEffect, ProceduralCoat,
    ProceduralStyle, RenderRequest, Rig3dOptions, Rig3dRenderer, RigBudget, Vec3,
};
use std::fs;
use std::path::{Path, PathBuf};
use tiny_skia::{
    Color, FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform,
};

/// Measured invariants from the procedural 3D `CompanionEngine` + `CatController` pass.
#[derive(Debug, Clone)]
pub struct ProceduralSmokeMetrics {
    pub gait_switches: usize,
    pub max_yaw_step_rad: f64,
    pub min_abs_yaw_rad: f64,
    pub drag_400px_max_y_err_px: f32,
    pub neg_monitor_target: Vec2,
    pub neg_monitor_overlay_center: Vec2,
}

/// Summary produced by `--smoke-check`.
#[derive(Debug, Clone)]
pub struct SmokeReport {
    pub packs_loaded: Vec<String>,
    pub simulation_steps: usize,
    pub overlay_frames_presented: usize,
    pub states_observed: Vec<PetAction>,
    pub compositor_reallocations: usize,
    pub procedural_ux: ProceduralSmokeMetrics,
    pub showcase_png: PathBuf,
    pub black_cat_strip_png: PathBuf,
    pub orange_cat_strip_png: PathBuf,
    pub morph_strip_png: PathBuf,
}

const SHOWCASE_ACTIONS: [(PetAction, f32, Option<OverlayEffect>); 9] = [
    (PetAction::Idle, 0.1, None),
    (PetAction::Walk, 0.22, None),
    (PetAction::Run, 0.18, None),
    (PetAction::Sit, 0.15, None),
    (PetAction::Stretch, 0.32, None),
    (
        PetAction::Sleep,
        0.35,
        Some(OverlayEffect::SleepZzz { phase: 0.35 }),
    ),
    (
        PetAction::PawLeft,
        0.12,
        Some(OverlayEffect::PawImpact { phase: 0.25 }),
    ),
    (
        PetAction::Purr,
        0.30,
        Some(OverlayEffect::PurrHearts { phase: 0.45 }),
    ),
    (
        PetAction::Fall,
        0.25,
        Some(OverlayEffect::DizzyStars { phase: 0.30 }),
    ),
];

/// Runs end-to-end M0 offline verification: loads both built-in cats, drives the state machine,
/// motion tracker, cursor morph, and CPU compositor, asserts pixel/alpha invariants, and writes showcase PNGs.
pub fn run_smoke_check(output_dir: &Path) -> Result<SmokeReport, String> {
    fs::create_dir_all(output_dir).map_err(|e| {
        format!(
            "failed to create output directory {}: {e}",
            output_dir.display()
        )
    })?;

    let black_cat = builtin_pack(BUILTIN_BLACK_CAT_ID)
        .ok_or_else(|| "missing built-in black cat pack".to_string())?;
    let orange_cat = builtin_pack(BUILTIN_ORANGE_CAT_ID)
        .ok_or_else(|| "missing built-in orange cat pack".to_string())?;
    let tuxedo_cat = builtin_pack(BUILTIN_TUXEDO_CAT_ID)
        .ok_or_else(|| "missing built-in tuxedo cat pack".to_string())?;
    let calico_cat = builtin_pack(BUILTIN_CALICO_CAT_ID)
        .ok_or_else(|| "missing built-in calico cat pack".to_string())?;
    let shiba_yellow = builtin_pack(BUILTIN_SHIBA_YELLOW_ID)
        .ok_or_else(|| "missing built-in yellow shiba pack".to_string())?;
    let shiba_black = builtin_pack(BUILTIN_SHIBA_BLACK_ID)
        .ok_or_else(|| "missing built-in black mameshiba pack".to_string())?;

    let all_cats = [
        &black_cat,
        &orange_cat,
        &tuxedo_cat,
        &calico_cat,
        &shiba_yellow,
        &shiba_black,
    ];
    for pack in all_cats {
        let issues = validate_manifest(&pack.manifest);
        if !issues.is_empty() {
            return Err(format!(
                "built-in pack '{}' failed validation: {:?}",
                pack.id(),
                issues
            ));
        }
    }

    // 1. Run deterministic headless simulation through platform stubs + core + render.
    let (simulation_steps, overlay_frames_presented, states_observed, compositor_reallocations) =
        run_simulation_verification(&black_cat)?;

    // 1b. Run procedural 3D engine UX verification (yaw continuity, 400px left-drag, negative bounds).
    let procedural_ux = run_procedural_ux_verification()?;

    // 2. Render transparent-background composite strips for both primary default cats.
    let black_cat_strip_png = output_dir.join("black-cat-frames.png");
    let orange_cat_strip_png = output_dir.join("orange-cat-frames.png");
    render_transparent_strip(&black_cat, &black_cat_strip_png)?;
    render_transparent_strip(&orange_cat, &orange_cat_strip_png)?;

    // 3. Render cursor Morph progression strip.
    let morph_strip_png = output_dir.join("cursor-morph-strip.png");
    render_cursor_morph_strip(&morph_strip_png)?;

    // 4. Render unified showcase contact sheet displaying all built-in cats across 9 poses + cursor morph.
    let showcase_png = output_dir.join("cat-sprites-showcase.png");
    render_showcase_sheet(&all_cats, &showcase_png)?;

    let packs_loaded = all_cats
        .iter()
        .map(|pack| {
            format!(
                "{} ({} / {}, {} clips, {} px)",
                pack.id(),
                pack.manifest.meta.name,
                pack.manifest.meta.name_zh.as_deref().unwrap_or(""),
                pack.clips.len(),
                pack.total_pixels
            )
        })
        .collect();

    Ok(SmokeReport {
        packs_loaded,
        simulation_steps,
        overlay_frames_presented,
        states_observed,
        compositor_reallocations,
        procedural_ux,
        showcase_png,
        black_cat_strip_png,
        orange_cat_strip_png,
        morph_strip_png,
    })
}

fn run_procedural_ux_verification() -> Result<ProceduralSmokeMetrics, String> {
    // (a) Eastward (yaw != 0) gait transitions: Idle -> Walk -> Run -> Walk -> Idle.
    let mut ctrl = CatController::new(Vec2::new(400.0, 400.0), 1.0);
    let mut t = 0.0;
    let mut x = 400.0;
    let mut last_out = ctrl.update(0.016, Some(t));
    for _ in 0..30 {
        t += 16.0;
        x += 5.0;
        ctrl.pointer_move(x, 400.0, Some(t));
        last_out = ctrl.update(0.016, Some(t));
    }
    let mut prev_yaw = last_out.pose.root.yaw;
    let mut prev_state = last_out.state;
    let mut gait_switches = 0usize;
    let mut max_yaw_step_rad = 0.0_f64;
    let mut min_abs_yaw_rad = f64::INFINITY;
    for (frames, dx) in [(25, 0.0), (20, 3.0), (30, 11.0), (20, 3.0), (25, 0.0)] {
        for _ in 0..frames {
            t += 16.0;
            x += dx;
            ctrl.pointer_move(x, 400.0, Some(t));
            let out = ctrl.update(0.016, Some(t));
            let step = wrap_angle_f64(out.pose.root.yaw - prev_yaw).abs();
            max_yaw_step_rad = max_yaw_step_rad.max(step);
            min_abs_yaw_rad = min_abs_yaw_rad.min(out.pose.root.yaw.abs());
            if out.state != prev_state {
                gait_switches += 1;
                prev_state = out.state;
            }
            prev_yaw = out.pose.root.yaw;
        }
    }
    if max_yaw_step_rad >= 0.35 || min_abs_yaw_rad <= 0.8 {
        return Err(format!(
            "procedural yaw discontinuity detected: max_step={max_yaw_step_rad:.3} rad, min_abs_yaw={min_abs_yaw_rad:.3} rad"
        ));
    }

    // (b) 400px vertical left-button drag selection through full CompanionEngine.
    let mut overlay = StubOverlay::new();
    let mut cursor_ctrl = StubCursorController::new(true);
    let screen = ScreenInfo::default();
    let mut engine = CompanionEngine::new(AppConfig::default(), None, Vec2::new(500.0, 200.0));
    let mut drag_400px_max_y_err_px = 0.0_f32;
    for step in 0..=40 {
        let cy = 200.0 + (step as f32) * 10.0;
        let out = engine
            .tick(
                InputSnapshot {
                    cursor_pos: Vec2::new(500.0, cy),
                    buttons: MouseButtons {
                        left: true,
                        ..Default::default()
                    },
                    just_pressed: MouseButtons {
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
            .map_err(|e| e.to_string())?;
        if out.grab_started || out.action == PetAction::Stretch {
            return Err("global left-drag unexpectedly triggered grab/stretch".to_string());
        }
        let pet_y = engine.last_root_screen_pos().y;
        drag_400px_max_y_err_px = drag_400px_max_y_err_px.max((pet_y - cy).abs());
    }
    if drag_400px_max_y_err_px >= 60.0 {
        return Err(format!(
            "left-drag diverged from cursor: max_y_err={drag_400px_max_y_err_px:.1}px"
        ));
    }

    // (c) Multi-monitor tracking into negative coordinates (-640, -300).
    let neg_target = Vec2::new(-640.0, -300.0);
    let neg_screen = ScreenInfo {
        origin: Vec2::new(-1920.0, -1080.0),
        size: Vec2::new(1920.0, 1080.0),
        dpi_scale: 2.0,
        is_primary: false,
    };
    engine.set_desktop_bounds(Vec2::new(-1920.0, -1080.0), Vec2::new(1920.0, 1080.0));
    for i in 1..=90 {
        let frac = i as f32 / 90.0;
        let cur = Vec2::new(
            500.0 + (neg_target.x - 500.0) * frac,
            600.0 + (neg_target.y - 600.0) * frac,
        );
        let _ = engine
            .tick(
                InputSnapshot {
                    cursor_pos: cur,
                    ..Default::default()
                },
                neg_screen,
                true,
                1.0 / 60.0,
                &mut overlay,
                &mut cursor_ctrl,
            )
            .map_err(|e| e.to_string())?;
    }
    let neg_center = engine.last_root_screen_pos();
    // Perspective-aware upward clearance intentionally keeps the cat offset beside and below the cursor.
    if (neg_center.x - neg_target.x).abs() >= 90.0 || (neg_center.y - neg_target.y).abs() >= 90.0 {
        return Err(format!(
            "negative multi-monitor tracking failed: pet=({:.1}, {:.1}), target=({:.1}, {:.1})",
            neg_center.x, neg_center.y, neg_target.x, neg_target.y
        ));
    }

    Ok(ProceduralSmokeMetrics {
        gait_switches,
        max_yaw_step_rad,
        min_abs_yaw_rad,
        drag_400px_max_y_err_px,
        neg_monitor_target: neg_target,
        neg_monitor_overlay_center: neg_center,
    })
}

fn run_simulation_verification(
    pack: &LoadedPetPack,
) -> Result<(usize, usize, Vec<PetAction>, usize), String> {
    let mut overlay = StubOverlay::new();
    overlay.show().map_err(|e| e.to_string())?;
    let mut cursor_ctrl = StubCursorController::new(true);
    cursor_ctrl
        .hide_system_cursor()
        .map_err(|e| e.to_string())?;

    let mut sampler = StubInputSampler::new(ScreenInfo {
        origin: Vec2::ZERO,
        size: Vec2::new(1920.0, 1080.0),
        dpi_scale: 1.0,
        is_primary: true,
    });

    // Script a rich motion + interaction sequence.
    let mut cursor = Vec2::new(300.0, 300.0);
    // Walk right.
    for _ in 0..24 {
        cursor.x += 2.2;
        sampler.push(InputSnapshot {
            cursor_pos: cursor,
            ..Default::default()
        });
    }
    // Run right.
    for _ in 0..24 {
        cursor.x += 12.0;
        sampler.push(InputSnapshot {
            cursor_pos: cursor,
            ..Default::default()
        });
    }
    // Left click (paw_left).
    sampler.push(InputSnapshot {
        cursor_pos: cursor,
        buttons: MouseButtons {
            left: true,
            ..Default::default()
        },
        just_pressed: MouseButtons {
            left: true,
            ..Default::default()
        },
        ..Default::default()
    });
    // Settle into idle -> sit -> sleep.
    for _ in 0..60 {
        sampler.push(InputSnapshot {
            cursor_pos: cursor,
            ..Default::default()
        });
    }
    // Wake up with movement.
    cursor.x -= 20.0;
    sampler.push(InputSnapshot {
        cursor_pos: cursor,
        ..Default::default()
    });

    let mut motion = MotionTracker::new(
        MotionConfig {
            paw_reach: pack.manifest.follow.paw_reach,
            walk_speed_threshold: pack.manifest.follow.walk_speed_threshold,
            run_speed_threshold: pack.manifest.follow.run_speed_threshold,
            ..MotionConfig::default()
        },
        Vec2::new(300.0, 300.0),
    );
    let mut sm = PetStateMachine::new(StateMachineConfig {
        sit_after_secs: 0.4,
        sleep_after_secs: 1.2,
        stretch_interval_secs: 0.8,
        low_power_idle: true,
        active_fps: 60.0,
        low_power_fps: 20.0,
        low_power_delay_secs: 0.2,
    });
    let mut morph = CursorMorph::new(pack.manifest.cursor.dot_radius);
    let mut compositor = Compositor::new();
    let mut observed: Vec<PetAction> = Vec::new();
    let total_steps = 110usize;

    for step in 0..total_steps {
        let input = sampler.sample();
        let dt = if (50..108).contains(&step) {
            0.05
        } else {
            1.0 / 60.0
        };
        let m = motion.update(input.cursor_pos, dt);
        if !m.pet_pos.is_finite() || !m.pet_vel.is_finite() {
            return Err(format!("non-finite motion output at step {step}"));
        }

        let st = sm.update(&input, &m, dt);
        if !observed.contains(&st.action) {
            observed.push(st.action);
        }

        if step == 30 {
            cursor_ctrl.set_cursor_kind(CursorKind::IBeam);
        } else if step == 60 {
            cursor_ctrl.set_cursor_kind(CursorKind::Arrow);
        }
        morph.set_target(
            cursor_ctrl.current_cursor_kind(),
            cursor_ctrl.capture_current_cursor_shape(),
        );
        morph.update(dt);

        let sampled = pack.sample_frame(st.action, m.facing_dir, m.facing_left, st.state_elapsed);
        let canvas_size = (224u32, 192u32);
        let pet_local = Vec2::new(96.0, 144.0);
        let hotspot_local = Vec2::new(152.0, 112.0);
        let effects = st
            .effects
            .iter()
            .map(|&effect| PositionedEffect {
                origin: effect_origin(effect, pet_local, hotspot_local),
                effect,
            })
            .collect();

        let req = RenderRequest {
            logical_size: canvas_size,
            dpi_scale: 1.0,
            pet_pos: pet_local,
            pet_scale: pack.manifest.display.scale,
            flip_x: sampled.flip_x,
            filter: pack.manifest.display.filter,
            anchor: pack.manifest.display.anchor,
            shadow: pack.manifest.display.shadow,
            pet_opacity: PetOpacityParams::default(),
            cursor_overlay: Some(CursorDrawParams {
                hotspot_pos: hotspot_local,
                style: PointerStyle::System,
                pointer_scale: 1.0,
                dot_radius: pack.manifest.cursor.dot_radius,
                dot_rim: pack.manifest.cursor.dot_rim,
                morph_t: morph.progress(),
                shape_rows: morph.sample_rows(),
                physics: PointerPhysicsSnapshot::default(),
            }),
            effects,
        };

        let pm = compositor
            .render(sampled.frame, &req)
            .map_err(|e| format!("render failed at step {step}: {e}"))?;
        assert_premul_and_coverage(pm.data(), &format!("sim step {step}"))?;

        overlay
            .present(m.pet_pos, canvas_size, 1.0, pm.data())
            .map_err(|e| format!("overlay present failed at step {step}: {e}"))?;
    }

    cursor_ctrl
        .restore_system_cursor()
        .map_err(|e| e.to_string())?;
    if cursor_ctrl.is_system_cursor_hidden() {
        return Err("cursor controller failed to restore cursor".to_string());
    }
    if compositor.reallocations() != 1 {
        return Err(format!(
            "expected exactly 1 pixmap allocation, got {}",
            compositor.reallocations()
        ));
    }

    Ok((
        total_steps,
        overlay.frames_presented(),
        observed,
        compositor.reallocations(),
    ))
}

fn render_transparent_strip(pack: &LoadedPetPack, out_path: &Path) -> Result<(), String> {
    let cell_w = 160u32;
    let cell_h = 160u32;
    let cols = SHOWCASE_ACTIONS.len() as u32;
    let mut strip = Pixmap::new(cell_w * cols, cell_h)
        .ok_or_else(|| "failed to allocate transparent strip pixmap".to_string())?;

    let mut compositor = Compositor::new();
    for (idx, (action, elapsed, effect_opt)) in SHOWCASE_ACTIONS.iter().enumerate() {
        let sampled = pack.sample_frame(*action, Direction8::East, false, *elapsed);
        let pet_pos = Vec2::new(76.0, 126.0);
        let hotspot = Vec2::new(124.0, 114.0);
        let effects = effect_opt
            .map(|effect| {
                vec![PositionedEffect {
                    origin: effect_origin(effect, pet_pos, hotspot),
                    effect,
                }]
            })
            .unwrap_or_default();

        let req = RenderRequest {
            logical_size: (cell_w, cell_h),
            dpi_scale: 1.0,
            pet_pos,
            pet_scale: 1.0,
            flip_x: false,
            filter: pack.manifest.display.filter,
            anchor: pack.manifest.display.anchor,
            shadow: pack.manifest.display.shadow,
            pet_opacity: PetOpacityParams::default(),
            cursor_overlay: None,
            effects,
        };
        let rendered = compositor
            .render(sampled.frame, &req)
            .map_err(|e| format!("failed rendering {}: {e}", action.as_str()))?;
        assert_premul_and_coverage(rendered.data(), action.as_str())?;

        strip.draw_pixmap(
            (idx as i32) * (cell_w as i32),
            0,
            rendered,
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }

    strip
        .save_png(out_path)
        .map_err(|e| format!("failed saving {}: {e}", out_path.display()))
}

fn render_cursor_morph_strip(out_path: &Path) -> Result<(), String> {
    let stages: [(CursorKind, f32); 6] = [
        (CursorKind::Arrow, 0.0),
        (CursorKind::IBeam, 0.5),
        (CursorKind::IBeam, 1.0),
        (CursorKind::PointingHand, 1.0),
        (CursorKind::Crosshair, 1.0),
        (CursorKind::ResizeNS, 1.0),
    ];

    let cell = 84u32;
    let mut strip = Pixmap::new(cell * stages.len() as u32, cell)
        .ok_or_else(|| "failed to allocate morph strip pixmap".to_string())?;
    let mut morph = CursorMorph::new(5.0);

    for (idx, (kind, progress)) in stages.iter().enumerate() {
        let mut cell_pm = Pixmap::new(cell, cell).ok_or_else(|| "alloc cell".to_string())?;
        morph.set_target(*kind, None);
        morph.set_progress(*progress);
        let center_y = if *kind == CursorKind::PointingHand {
            28.0
        } else {
            42.0
        };
        let params = CursorDrawParams {
            hotspot_pos: Vec2::new(42.0, center_y),
            style: PointerStyle::System,
            pointer_scale: 1.0,
            dot_radius: 5.0,
            dot_rim: 2.5,
            morph_t: morph.progress(),
            shape_rows: morph.sample_rows(),
            physics: PointerPhysicsSnapshot::default(),
        };
        petxcursor_render::draw_cursor(&mut cell_pm, &params, 1.5);
        assert_premul_and_coverage(cell_pm.data(), &format!("morph stage {idx}"))?;
        strip.draw_pixmap(
            (idx as i32) * (cell as i32),
            0,
            cell_pm.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }

    strip
        .save_png(out_path)
        .map_err(|e| format!("failed saving {}: {e}", out_path.display()))
}

/// Renders a crisp visual showcase contact sheet featuring all built-in SDF cats across 9 animated poses
/// on alternating warm-cream / dark-slate desktop tiles so outlines, ground shadows, faces, and effects pop cleanly.
fn render_showcase_sheet(cats: &[&LoadedPetPack], out_path: &Path) -> Result<(), String> {
    let cols = SHOWCASE_ACTIONS.len() as u32;
    let rows = cats.len() as u32;
    let tile_w = 152u32;
    let tile_h = 166u32;
    let gap = 12u32;
    let pad = 24u32;

    let total_w = pad * 2 + cols * tile_w + (cols - 1) * gap;
    let total_h = pad * 2 + rows * tile_h + (rows - 1) * gap;
    let mut canvas = Pixmap::new(total_w, total_h)
        .ok_or_else(|| "failed to allocate showcase pixmap".to_string())?;

    // Clean warm charcoal studio backdrop.
    canvas.fill(Color::from_rgba8(24, 27, 36, 255));

    let mut compositor = Compositor::new();

    for (row_idx, pack) in cats.iter().enumerate() {
        for (col_idx, (action, elapsed, effect_opt)) in SHOWCASE_ACTIONS.iter().enumerate() {
            let tx = pad + (col_idx as u32) * (tile_w + gap);
            let ty = pad + (row_idx as u32) * (tile_h + gap);

            // Alternate warm studio cream tile vs dark desktop tile to prove outline legibility on both!
            let is_light_tile = (row_idx + col_idx) % 2 == 0;
            let tile_bg = if is_light_tile {
                Color::from_rgba8(246, 239, 228, 255)
            } else {
                Color::from_rgba8(42, 47, 62, 255)
            };
            let tile_border = if is_light_tile {
                Color::from_rgba8(224, 214, 198, 255)
            } else {
                Color::from_rgba8(68, 75, 96, 255)
            };

            draw_rounded_card(
                &mut canvas,
                tx as f32,
                ty as f32,
                tile_w as f32,
                tile_h as f32,
                14.0,
                tile_bg,
                tile_border,
            );

            let sampled = pack.sample_frame(*action, Direction8::East, false, *elapsed);
            let pet_pos = Vec2::new((tile_w as f32) * 0.48, (tile_h as f32) * 0.80);
            let hotspot = Vec2::new((tile_w as f32) * 0.80, (tile_h as f32) * 0.72);
            let effects = effect_opt
                .map(|effect| {
                    vec![PositionedEffect {
                        origin: effect_origin(effect, pet_pos, hotspot),
                        effect,
                    }]
                })
                .unwrap_or_default();

            // Show replace-mode hotspot dot on first two columns and morphed PointingHand on paw_left (col 6).
            let cursor_overlay = match col_idx {
                0 | 1 => Some(CursorDrawParams {
                    hotspot_pos: hotspot,
                    style: PointerStyle::System,
                    pointer_scale: 1.0,
                    dot_radius: pack.manifest.cursor.dot_radius,
                    dot_rim: pack.manifest.cursor.dot_rim,
                    morph_t: 0.0,
                    shape_rows: Vec::new(),
                    physics: PointerPhysicsSnapshot::default(),
                }),
                6 => {
                    let mut m = CursorMorph::new(pack.manifest.cursor.dot_radius);
                    m.set_target(CursorKind::PointingHand, None);
                    m.set_progress(1.0);
                    Some(CursorDrawParams {
                        hotspot_pos: hotspot,
                        style: PointerStyle::System,
                        pointer_scale: 1.0,
                        dot_radius: pack.manifest.cursor.dot_radius,
                        dot_rim: pack.manifest.cursor.dot_rim,
                        morph_t: 1.0,
                        shape_rows: m.sample_rows(),
                        physics: PointerPhysicsSnapshot::default(),
                    })
                }
                _ => None,
            };

            let req = RenderRequest {
                logical_size: (tile_w, tile_h),
                dpi_scale: 1.0,
                pet_pos,
                pet_scale: 1.0,
                flip_x: false,
                filter: pack.manifest.display.filter,
                anchor: pack.manifest.display.anchor,
                shadow: pack.manifest.display.shadow,
                pet_opacity: PetOpacityParams::default(),
                cursor_overlay,
                effects,
            };

            let rendered = compositor
                .render(sampled.frame, &req)
                .map_err(|e| format!("failed rendering showcase tile: {e}"))?;

            canvas.draw_pixmap(
                tx as i32,
                ty as i32,
                rendered,
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }

    canvas
        .save_png(out_path)
        .map_err(|e| format!("failed saving showcase PNG {}: {e}", out_path.display()))
}

fn effect_origin(effect: OverlayEffect, pet_pos: Vec2, hotspot: Vec2) -> Vec2 {
    match effect {
        OverlayEffect::SleepZzz { .. } => Vec2::new(pet_pos.x + 28.0, pet_pos.y - 52.0),
        OverlayEffect::PurrHearts { .. } => Vec2::new(pet_pos.x + 12.0, pet_pos.y - 90.0),
        OverlayEffect::DizzyStars { .. } => Vec2::new(pet_pos.x + 14.0, pet_pos.y - 84.0),
        OverlayEffect::PawImpact { .. } => hotspot,
        OverlayEffect::MeowBubble { .. } => Vec2::new(pet_pos.x + 30.0, pet_pos.y - 82.0),
    }
}

fn assert_premul_and_coverage(rgba: &[u8], label: &str) -> Result<(), String> {
    let mut visible_pixels = 0usize;
    for px in rgba.as_chunks::<4>().0 {
        if px[0] > px[3] || px[1] > px[3] || px[2] > px[3] {
            return Err(format!(
                "premultiplied alpha violation in {label}: rgba={px:?}"
            ));
        }
        if px[3] > 32 {
            visible_pixels += 1;
        }
    }
    if visible_pixels < 64 {
        return Err(format!(
            "rendered frame '{label}' has insufficient visible coverage ({visible_pixels} px)"
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_rounded_card(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    fill: Color,
    border: Color,
) {
    let Some(rect) = Rect::from_xywh(x, y, w, h) else {
        return;
    };
    let mut pb = PathBuilder::new();
    let x0 = rect.left();
    let y0 = rect.top();
    let x1 = rect.right();
    let y1 = rect.bottom();
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.quad_to(x1, y0, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.quad_to(x1, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.quad_to(x0, y1, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.quad_to(x0, y0, x0 + r, y0);
    pb.close();
    let Some(path) = pb.finish() else { return };

    let mut fill_paint = Paint::default();
    fill_paint.set_color(fill);
    fill_paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &fill_paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    let mut stroke_paint = Paint::default();
    stroke_paint.set_color(border);
    stroke_paint.anti_alias = true;
    let stroke = Stroke {
        width: 1.5,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &stroke_paint, &stroke, Transform::identity(), None);
}

// --- Offline multi-view & golden silhouette rig preview (`--preview-rig`) ---

const PREVIEW_STUDIO_BG: [u8; 4] = [0xF1, 0xF1, 0xED, 0xFF];
const PREVIEW_LIGHT_BG: [u8; 4] = [0xFA, 0xFA, 0xF7, 0xFF];
const PREVIEW_LIGHT_INK: [u8; 4] = [0x24, 0x25, 0x22, 0xFF];
const PREVIEW_MUTED_INK: [u8; 4] = [0x66, 0x67, 0x60, 0xFF];
const PREVIEW_LIGHT_BORDER: [u8; 4] = [0xE2, 0xE1, 0xDA, 0xFF];
const PREVIEW_LIGHT_FLOOR: [u8; 4] = [0xE9, 0xE8, 0xE2, 0xFF];
const PREVIEW_LIGHT_TILE: [u8; 4] = [0xF3, 0xEF, 0xE6, 0xFF];
const PREVIEW_LIGHT_TILE_BORDER: [u8; 4] = [0xDA, 0xD2, 0xC3, 0xFF];
const PREVIEW_LIGHT_TILE_FLOOR: [u8; 4] = [0xE5, 0xDE, 0xD0, 0xFF];
const PREVIEW_DARK_TILE: [u8; 4] = [0x28, 0x2E, 0x3B, 0xFF];
const PREVIEW_DARK_TILE_BORDER: [u8; 4] = [0x3E, 0x46, 0x58, 0xFF];
const PREVIEW_DARK_TILE_FLOOR: [u8; 4] = [0x33, 0x3A, 0x4B, 0xFF];
const PREVIEW_DARK_INK: [u8; 4] = [0xF4, 0xF2, 0xEC, 0xFF];
const PREVIEW_SILHOUETTE_BG: [u8; 4] = [0xF7, 0xF7, 0xF4, 0xFF];
const PREVIEW_SILHOUETTE_INK: [u8; 4] = [0x2B, 0x2C, 0x29, 0xFF];
const SILHOUETTE_FILL: [u8; 4] = [0x14, 0x14, 0x14, 0xFF];

#[derive(Debug, Clone)]
pub struct RigPreviewReport {
    pub pack_id: String,
    pub archetype: RigArchetype,
    pub walk_stance: WalkStance,
    pub budget: RigBudget,
    pub turntable_idle_png: PathBuf,
    pub turntable_walk_png: PathBuf,
    pub poses_sheet_png: PathBuf,
    pub silhouette_compare_png: PathBuf,
}

#[derive(Clone, Copy)]
struct PreviewCell {
    width: u32,
    height: u32,
    dpi: f32,
    floor_frac: f32,
}

#[derive(Clone, Copy)]
struct PreviewLook {
    outline: bool,
    rim: bool,
    shadow: bool,
    fx: bool,
}

impl PreviewLook {
    const FULL: Self = Self {
        outline: true,
        rim: true,
        shadow: true,
        fx: true,
    };
    const SILHOUETTE: Self = Self {
        outline: false,
        rim: false,
        shadow: false,
        fx: false,
    };
}

fn preview_views() -> [(&'static str, f64); 4] {
    [
        ("FRONT 0\u{00B0}", 0.0),
        ("3/4 -38\u{00B0}", -38.0_f64.to_radians()),
        ("SIDE -90\u{00B0}", -90.0_f64.to_radians()),
        ("BACK 180\u{00B0}", 180.0_f64.to_radians()),
    ]
}

fn archetype_name(archetype: RigArchetype) -> &'static str {
    match archetype {
        RigArchetype::Quadruped => "quadruped",
        RigArchetype::Critter => "critter",
        RigArchetype::Floater => "floater",
    }
}

fn stance_name(stance: WalkStance) -> &'static str {
    match stance {
        WalkStance::Scurry => "scurry",
        WalkStance::Biped => "biped",
        WalkStance::Float => "float",
        WalkStance::Bounce => "bounce",
    }
}

fn load_preview_pack(spec: &str) -> Result<LoadedPetPack, String> {
    if let Some(pack) = builtin_pack(spec) {
        return Ok(pack);
    }
    let path = Path::new(spec);
    if !path.exists() {
        return Err(format!("unknown built-in pack id or missing path '{spec}'"));
    }
    let loaded = if path.is_dir() {
        load_pack(path)
    } else if path.file_name().and_then(|name| name.to_str()) == Some("pack.toml") {
        let dir = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        load_pack_from_dir(dir)
    } else {
        load_pack(path)
    };
    loaded.map_err(|err| format_pack_error(&err, false).join("; "))
}

/// Renders the offline multi-view, pose-sheet and golden silhouette previews for a procedural pack.
pub fn run_rig_preview(pack_spec: &str, output_dir: &Path) -> Result<RigPreviewReport, String> {
    let pack = load_preview_pack(pack_spec)?;
    let style = ProceduralStyle::from_pack(&pack).ok_or_else(|| {
        format!(
            "pack '{}' has no procedural [rig] section (sprite-only packs cannot be rig-previewed)",
            pack.id()
        )
    })?;
    let budget = estimate_rig_budget(&style);
    validate_rig_budget(budget).map_err(|err| format!("rig budget error: {err}"))?;
    let compiled = CompiledRig::compile(style);
    fs::create_dir_all(output_dir).map_err(|err| {
        format!(
            "failed to create output directory {}: {err}",
            output_dir.display()
        )
    })?;

    let turntable_idle_png = output_dir.join("turntable-idle.png");
    let turntable_walk_png = output_dir.join("turntable-walk.png");
    let poses_sheet_png = output_dir.join("poses-sheet.png");
    let silhouette_compare_png = output_dir.join("silhouette-compare.png");

    render_rig_turntable(
        compiled.style.clone(),
        ClipId::Idle,
        0.0,
        &format!("TURNTABLE | IDLE | {}", pack.id().to_uppercase()),
        &turntable_idle_png,
    )?;
    render_rig_turntable(
        compiled.style.clone(),
        ClipId::Walk,
        0.25,
        &format!("TURNTABLE | WALK | {}", pack.id().to_uppercase()),
        &turntable_walk_png,
    )?;
    render_rig_poses_sheet(
        compiled.style.clone(),
        &pack.id().to_uppercase(),
        &poses_sheet_png,
    )?;
    render_rig_silhouette_compare(
        &pack.id().to_uppercase(),
        compiled.style.clone(),
        &silhouette_compare_png,
    )?;

    Ok(RigPreviewReport {
        pack_id: pack.id().to_string(),
        archetype: compiled.style.profile.archetype,
        walk_stance: compiled.style.profile.walk_stance,
        budget: compiled.budget,
        turntable_idle_png,
        turntable_walk_png,
        poses_sheet_png,
        silhouette_compare_png,
    })
}

fn preview_pose(style: &ProceduralStyle, clip: ClipId, phase: f64, view_yaw: f64) -> CatPose {
    let mut pose = eval_clip_for_rig_shape(
        style.profile.archetype,
        style.profile.walk_stance,
        style.profile.torso_shape,
        clip,
        phase,
        view_yaw,
    );
    pose.root.yaw = wrap_angle_f64(pose.root.yaw + view_yaw);
    pose
}

fn preview_motion(clip: ClipId, phase: f64) -> (f64, f64) {
    let (phase_offset, speed_norm) = match clip {
        ClipId::Idle => (0.85, 0.0),
        ClipId::Walk => (0.35, 0.45),
        ClipId::Run => (0.65, 0.90),
        ClipId::Sit | ClipId::Loading => (0.55, 0.0),
        _ => (0.45, 0.0),
    };
    (phase * std::f64::consts::TAU + phase_offset, speed_norm)
}

fn pose_projection_bounds(pose: &CatPose, style: &ProceduralStyle) -> (f64, f64, f64, f64) {
    let profile = style.profile;
    let skel = solve_skeleton_for_profile(pose, profile);
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut add = |point: Vec3, pad: f64| {
        let projected = project_22(point);
        min_x = min_x.min(projected.x - pad);
        max_x = max_x.max(projected.x + pad);
        min_y = min_y.min(projected.y - pad);
        max_y = max_y.max(projected.y + pad);
    };
    let chub = (profile.body_chub - 1.0).max(0.0);
    let pear = profile.torso_pear.max(0.0);
    let body_pad = (22.0 + 4.0 * chub + 3.0 * pear).min(32.0);
    add(skel.pelvis, body_pad);
    add(skel.spine, body_pad);
    add(skel.chest, body_pad * 0.86);
    add(skel.neck, 16.0);
    let head_pad =
        (profile.head_scale * profile.skull_radii[0].max(profile.skull_radii[2]) * 1.08).max(18.0);
    add(skel.head, head_pad);
    if profile.ear_shape != EarShape::None {
        add(skel.ear_l.base, 9.0);
        add(skel.ear_l.tip, 8.0);
        add(skel.ear_r.base, 9.0);
        add(skel.ear_r.tip, 8.0);
    }
    if profile.archetype != RigArchetype::Floater {
        for leg in &skel.legs {
            add(leg.knee, 8.0);
            add(leg.paw, 8.0);
            add(leg.foot, 8.0);
            add(leg.toe, 6.0);
        }
    }
    if profile.tail_shape != TailShape::None {
        for &point in &skel.tail {
            add(point, 7.0);
        }
    }
    if let Some(extras) = style.extras.as_deref() {
        for part in extras
            .fused_parts
            .iter()
            .chain(extras.solid_parts.iter().map(|solid| &solid.part))
        {
            let (origin, ax_x, ax_y, ax_z) = skel.bone_frame(part.bone);
            let axis_scale = ax_x.len().max(ax_y.len()).max(ax_z.len()).max(1.0);
            let max_radius = part.radii.iter().copied().fold(0.0_f64, f64::max).max(0.5);
            let motion_pad = part.motion.map_or(0.0, |motion| {
                let sway = motion
                    .sway
                    .into_iter()
                    .map(f64::abs)
                    .fold(0.0_f64, f64::max);
                let flap = motion
                    .flap
                    .into_iter()
                    .map(f64::abs)
                    .fold(0.0_f64, f64::max);
                4.0 * (sway + flap)
            });
            let pad = max_radius * axis_scale + 2.0 + motion_pad;
            let world = |local: [f64; 3]| {
                origin
                    .add_scaled(ax_x, local[0])
                    .add_scaled(ax_y, local[1])
                    .add_scaled(ax_z, local[2])
            };
            add(world(part.pos), pad);
            if let Some(end) = part.end {
                add(world(end), pad * part.end_scale.clamp(0.15, 2.0));
            }
        }
        if extras.face.nose_style == NoseStyle::Beak || extras.face.whiskers {
            add(skel.head, head_pad + 5.0);
        }
    }
    (min_x, max_x, min_y, max_y)
}

fn common_fit_scale(
    cell: PreviewCell,
    bounds: &[(f64, f64, f64, f64)],
    max_scale: f32,
    extra_top: f64,
) -> f32 {
    let width = f64::from(cell.width);
    let height = f64::from(cell.height);
    let floor_y = height * f64::from(cell.floor_frac);
    let margin_x = (width * 0.065).clamp(14.0, 30.0);
    let top_margin = 18.0_f64;
    let bottom_margin = 14.0_f64;
    let mut scale = f64::from(max_scale);
    for &(min_x, max_x, min_y, max_y) in bounds {
        let bound_w = (max_x - min_x).max(1.0);
        let bound_top = (-(min_y - extra_top)).max(1.0);
        let fit_w = (width - 2.0 * margin_x) / bound_w;
        let fit_top = (floor_y - top_margin) / bound_top;
        let fit_bottom = if max_y > 0.0 {
            (height - bottom_margin - floor_y) / max_y
        } else {
            f64::INFINITY
        };
        scale = scale.min(fit_w.min(fit_top).min(fit_bottom));
    }
    (scale as f32).max(0.5)
}

#[allow(clippy::too_many_arguments)]
fn render_preview_cell(
    renderer: &mut Rig3dRenderer,
    pose: &CatPose,
    style: &ProceduralStyle,
    cell: PreviewCell,
    scale: f32,
    bounds: (f64, f64, f64, f64),
    look: PreviewLook,
    motion: (f64, f64),
) -> Result<Pixmap, String> {
    let pw = (cell.width as f32 * cell.dpi).round().max(1.0) as u32;
    let ph = (cell.height as f32 * cell.dpi).round().max(1.0) as u32;
    let mut pixmap =
        Pixmap::new(pw, ph).ok_or_else(|| "failed to allocate preview cell pixmap".to_string())?;
    let center_x = ((bounds.0 + bounds.1) * 0.5) as f32;
    let floor_y = cell.height as f32 * cell.floor_frac;
    let opts = Rig3dOptions {
        x: cell.width as f32 * 0.5 - center_x * scale,
        y: floor_y,
        scale,
        dpi_scale: cell.dpi,
        coat: ProceduralCoat::Black,
        outline: look.outline,
        rim: look.rim,
        shadow: look.shadow,
        fx: look.fx,
        debug_bones: false,
        view_bounds: Some([0.0, 0.0, cell.width as f32, cell.height as f32]),
        anim_phase: motion.0,
        speed_norm: motion.1,
    };
    renderer.draw_with_style(&mut pixmap, pose, &opts, Some(style.clone()));
    Ok(pixmap)
}

fn canvas_size(logical_w: u32, logical_h: u32, dpi: f32) -> Result<(u32, u32), String> {
    let w = (logical_w as f32 * dpi).round().max(1.0) as u32;
    let h = (logical_h as f32 * dpi).round().max(1.0) as u32;
    Ok((w, h))
}

fn allocated_pixmap(w: u32, h: u32, label: &str) -> Result<Pixmap, String> {
    Pixmap::new(w, h).ok_or_else(|| format!("failed to allocate {label} pixmap ({w}x{h})"))
}

fn fill_canvas(pixmap: &mut Pixmap, color: [u8; 4]) {
    pixmap.fill(Color::from_rgba8(color[0], color[1], color[2], color[3]));
}

fn draw_floor_disc(pixmap: &mut Pixmap, cx: f32, cy: f32, rx: f32, ry: f32, color: [u8; 4]) {
    let Some(rect) = Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0) else {
        return;
    };
    let Some(path) = PathBuilder::from_oval(rect) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(color[0], color[1], color[2], color[3]));
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_card_px(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    fill: [u8; 4],
    border: [u8; 4],
) {
    draw_rounded_card(
        pixmap,
        x,
        y,
        w,
        h,
        radius,
        Color::from_rgba8(fill[0], fill[1], fill[2], fill[3]),
        Color::from_rgba8(border[0], border[1], border[2], border[3]),
    );
}

fn render_rig_turntable(
    style: ProceduralStyle,
    clip: ClipId,
    phase: f64,
    title: &str,
    out_path: &Path,
) -> Result<(), String> {
    let cell = PreviewCell {
        width: 380,
        height: 420,
        dpi: 2.0,
        floor_frac: 0.81,
    };
    let pad = 26u32;
    let gap = 16u32;
    let header_h = 50u32;
    let label_h = 34u32;
    let logical_w = pad * 2 + 4 * cell.width + 3 * gap;
    let logical_h = pad * 2 + header_h + cell.height + label_h;
    let (pw, ph) = canvas_size(logical_w, logical_h, cell.dpi)?;
    let mut canvas = allocated_pixmap(pw, ph, "turntable")?;
    fill_canvas(&mut canvas, PREVIEW_STUDIO_BG);

    draw_preview_text(
        &mut canvas,
        pad as i32 * 2,
        pad as i32 * 2,
        title,
        4,
        PREVIEW_LIGHT_INK,
    );
    let subtitle = format!(
        "PROCEDURAL 3D RIG | {} / {}",
        archetype_name(style.profile.archetype).to_uppercase(),
        stance_name(style.profile.walk_stance).to_uppercase()
    );
    draw_preview_text_right(
        &mut canvas,
        (logical_w - pad) as i32 * 2,
        pad as i32 * 2,
        &subtitle,
        2,
        PREVIEW_MUTED_INK,
    );

    let views = preview_views();
    let poses: Vec<CatPose> = views
        .iter()
        .map(|&(_, yaw)| preview_pose(&style, clip, phase, yaw))
        .collect();
    let bounds: Vec<_> = poses
        .iter()
        .map(|pose| pose_projection_bounds(pose, &style))
        .collect();
    let scale = common_fit_scale(cell, &bounds, 4.8, 0.0);
    let motion = preview_motion(clip, phase);
    let mut renderer = Rig3dRenderer::new();

    for (idx, &(label, _)) in views.iter().enumerate() {
        let tx = pad + idx as u32 * (cell.width + gap);
        let ty = pad + header_h;
        let cell_px_w = cell.width as f32 * cell.dpi;
        let cell_px_h = cell.height as f32 * cell.dpi;
        let tx_px = tx as f32 * cell.dpi;
        let ty_px = ty as f32 * cell.dpi;
        draw_card_px(
            &mut canvas,
            tx_px,
            ty_px,
            cell_px_w,
            cell_px_h,
            24.0,
            PREVIEW_LIGHT_BG,
            PREVIEW_LIGHT_BORDER,
        );
        let floor_px = ty_px + cell.floor_frac * cell_px_h;
        draw_floor_disc(
            &mut canvas,
            tx_px + cell_px_w * 0.5,
            floor_px,
            cell_px_w * 0.30,
            cell_px_h * 0.055,
            PREVIEW_LIGHT_FLOOR,
        );
        let rendered = render_preview_cell(
            &mut renderer,
            &poses[idx],
            &style,
            cell,
            scale,
            bounds[idx],
            PreviewLook::FULL,
            motion,
        )?;
        canvas.draw_pixmap(
            (tx_px as i32).max(0),
            (ty_px as i32).max(0),
            rendered.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        let label_x = ((tx as f32 + cell.width as f32 * 0.5) * cell.dpi) as i32;
        let label_y = ((ty + cell.height + 10) as f32 * cell.dpi) as i32;
        draw_preview_text_centered(&mut canvas, label_x, label_y, label, 3, PREVIEW_LIGHT_INK);
    }

    canvas
        .save_png(out_path)
        .map_err(|err| format!("failed saving {}: {err}", out_path.display()))
}

fn render_rig_poses_sheet(
    style: ProceduralStyle,
    pack_label: &str,
    out_path: &Path,
) -> Result<(), String> {
    let cell = PreviewCell {
        width: 320,
        height: 380,
        dpi: 2.0,
        floor_frac: 0.78,
    };
    let pad = 28u32;
    let gap = 16u32;
    let header_h = 54u32;
    let logical_w = pad * 2 + 3 * cell.width + 2 * gap;
    let logical_h = pad * 2 + header_h + 3 * cell.height + 2 * gap;
    let (pw, ph) = canvas_size(logical_w, logical_h, cell.dpi)?;
    let mut canvas = allocated_pixmap(pw, ph, "poses sheet")?;
    fill_canvas(&mut canvas, PREVIEW_STUDIO_BG);

    draw_preview_text(
        &mut canvas,
        pad as i32 * 2,
        pad as i32 * 2,
        &format!("POSES | {pack_label}"),
        4,
        PREVIEW_LIGHT_INK,
    );
    let subtitle = format!(
        "{} / {} | 9 REPRESENTATIVE CLIPS",
        archetype_name(style.profile.archetype).to_uppercase(),
        stance_name(style.profile.walk_stance).to_uppercase()
    );
    draw_preview_text_right(
        &mut canvas,
        (logical_w - pad) as i32 * 2,
        pad as i32 * 2,
        &subtitle,
        2,
        PREVIEW_MUTED_INK,
    );

    let poses_spec: [(ClipId, f64, f64, &str); 9] = [
        (ClipId::Idle, 0.15, -35.0, "IDLE"),
        (ClipId::Walk, 0.25, -60.0, "WALK"),
        (ClipId::Run, 0.20, -60.0, "RUN"),
        (ClipId::Sit, 0.25, -32.0, "SIT"),
        (ClipId::Stretch, 0.50, -32.0, "STRETCH"),
        (ClipId::Sleep, 0.25, -35.0, "SLEEP"),
        (ClipId::PawLeft, PAW_HIT_PHASE, -35.0, "PAW LEFT"),
        (ClipId::Purr360, 0.25, -35.0, "PURR"),
        (ClipId::SpinFall, 0.72, -30.0, "FALL"),
    ];
    let poses: Vec<CatPose> = poses_spec
        .iter()
        .map(|&(clip, phase, yaw_deg, _)| preview_pose(&style, clip, phase, yaw_deg.to_radians()))
        .collect();
    let bounds: Vec<_> = poses
        .iter()
        .map(|pose| pose_projection_bounds(pose, &style))
        .collect();
    let scale = common_fit_scale(cell, &bounds, 3.9, 9.0);
    let mut renderer = Rig3dRenderer::new();

    for (idx, pose) in poses.iter().enumerate() {
        let row = idx / 3;
        let col = idx % 3;
        let tx = pad + col as u32 * (cell.width + gap);
        let ty = pad + header_h + row as u32 * (cell.height + gap);
        let cell_px_w = cell.width as f32 * cell.dpi;
        let cell_px_h = cell.height as f32 * cell.dpi;
        let tx_px = tx as f32 * cell.dpi;
        let ty_px = ty as f32 * cell.dpi;
        let light_tile = (row + col) % 2 == 0;
        let (tile, border, tile_floor, label_ink) = if light_tile {
            (
                PREVIEW_LIGHT_TILE,
                PREVIEW_LIGHT_TILE_BORDER,
                PREVIEW_LIGHT_TILE_FLOOR,
                PREVIEW_LIGHT_INK,
            )
        } else {
            (
                PREVIEW_DARK_TILE,
                PREVIEW_DARK_TILE_BORDER,
                PREVIEW_DARK_TILE_FLOOR,
                PREVIEW_DARK_INK,
            )
        };
        draw_card_px(
            &mut canvas,
            tx_px,
            ty_px,
            cell_px_w,
            cell_px_h,
            24.0,
            tile,
            border,
        );
        let floor_px = ty_px + cell.floor_frac * cell_px_h;
        draw_floor_disc(
            &mut canvas,
            tx_px + cell_px_w * 0.5,
            floor_px,
            cell_px_w * 0.32,
            cell_px_h * 0.055,
            tile_floor,
        );
        let rendered = render_preview_cell(
            &mut renderer,
            pose,
            &style,
            cell,
            scale,
            bounds[idx],
            PreviewLook::FULL,
            preview_motion(poses_spec[idx].0, poses_spec[idx].1),
        )?;
        canvas.draw_pixmap(
            tx_px as i32,
            ty_px as i32,
            rendered.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        let label = poses_spec[idx].3;
        let label_x = ((tx as f32 + cell.width as f32 * 0.5) * cell.dpi) as i32;
        let label_y = ((ty + cell.height - 18) as f32 * cell.dpi) as i32;
        draw_preview_text_centered(&mut canvas, label_x, label_y, label, 3, label_ink);
    }

    canvas
        .save_png(out_path)
        .map_err(|err| format!("failed saving {}: {err}", out_path.display()))
}

fn convert_to_pure_silhouette(pixmap: &mut Pixmap) {
    let tint = u32::from(SILHOUETTE_FILL[0]);
    for px in pixmap.data_mut().as_chunks_mut::<4>().0 {
        let alpha = px[3];
        if alpha > 20 {
            let premul = ((tint * u32::from(alpha) + 127) / 255) as u8;
            px[0] = premul;
            px[1] = premul;
            px[2] = premul;
        } else {
            px.fill(0);
        }
    }
}

fn render_rig_silhouette_compare(
    pack_label: &str,
    target_style: ProceduralStyle,
    out_path: &Path,
) -> Result<(), String> {
    let black_cat = builtin_pack(BUILTIN_BLACK_CAT_ID)
        .and_then(|pack| ProceduralStyle::from_pack(&pack))
        .ok_or_else(|| "missing built-in black cat procedural style".to_string())?;
    let shiba_yellow = builtin_pack(BUILTIN_SHIBA_YELLOW_ID)
        .and_then(|pack| ProceduralStyle::from_pack(&pack))
        .ok_or_else(|| "missing built-in yellow shiba procedural style".to_string())?;

    let target_label = format!(
        "{pack_label} ({})",
        match target_style.profile.walk_stance {
            WalkStance::Scurry if target_style.profile.archetype == RigArchetype::Critter => {
                "CRITTER / SCURRY"
            }
            WalkStance::Biped if target_style.profile.archetype == RigArchetype::Critter => {
                "CRITTER / BIPED"
            }
            WalkStance::Float if target_style.profile.archetype == RigArchetype::Floater => {
                "FLOATER / FLOAT"
            }
            WalkStance::Bounce if target_style.profile.archetype == RigArchetype::Floater => {
                "FLOATER / BOUNCE"
            }
            _ => "QUADRUPED",
        }
    );
    let rows: [(String, ProceduralStyle); 3] = [
        (
            format!("{} (QUADRUPED)", BUILTIN_BLACK_CAT_ID.to_uppercase()),
            black_cat,
        ),
        (
            format!("{} (QUADRUPED)", BUILTIN_SHIBA_YELLOW_ID.to_uppercase()),
            shiba_yellow,
        ),
        (target_label, target_style),
    ];
    let cols: [(&str, ClipId, f64, f64); 4] = [
        ("IDLE (FRONT 0\u{00B0})", ClipId::Idle, 0.0, 0.0),
        (
            "IDLE (3/4 -38\u{00B0})",
            ClipId::Idle,
            0.0,
            -38.0_f64.to_radians(),
        ),
        (
            "IDLE (SIDE -90\u{00B0})",
            ClipId::Idle,
            0.0,
            -90.0_f64.to_radians(),
        ),
        (
            "WALK (SIDE -90\u{00B0})",
            ClipId::Walk,
            0.25,
            -90.0_f64.to_radians(),
        ),
    ];

    let cell = PreviewCell {
        width: 340,
        height: 330,
        dpi: 2.0,
        floor_frac: 0.82,
    };
    let pad = 26u32;
    let gap_x = 14u32;
    let gap_y = 14u32;
    let title_h = 52u32;
    let col_header_h = 40u32;
    let row_label_h = 32u32;
    let logical_w = pad * 2 + 4 * cell.width + 3 * gap_x;
    let logical_h = pad * 2 + title_h + col_header_h + 3 * (row_label_h + cell.height) + 2 * gap_y;
    let (pw, ph) = canvas_size(logical_w, logical_h, cell.dpi)?;
    let mut canvas = allocated_pixmap(pw, ph, "silhouette comparison")?;
    fill_canvas(&mut canvas, PREVIEW_SILHOUETTE_BG);

    draw_preview_text(
        &mut canvas,
        pad as i32 * 2,
        pad as i32 * 2,
        "GOLDEN SILHOUETTE TEST",
        4,
        PREVIEW_SILHOUETTE_INK,
    );
    draw_preview_text_right(
        &mut canvas,
        (logical_w - pad) as i32 * 2,
        pad as i32 * 2 + 6,
        "PURE #141414 SILHOUETTE | COLOR / MARKINGS / EYES / FX / OUTLINE / SHADOW OFF",
        2,
        PREVIEW_MUTED_INK,
    );

    let header_y = (pad + title_h) as f32 * cell.dpi;
    for (col_idx, &(label, _, _, _)) in cols.iter().enumerate() {
        let cx =
            (pad as f32 + col_idx as f32 * (cell.width + gap_x) as f32 + cell.width as f32 * 0.5)
                * cell.dpi;
        draw_preview_text_centered(
            &mut canvas,
            cx as i32,
            (header_y + 4.0) as i32,
            label,
            3,
            PREVIEW_SILHOUETTE_INK,
        );
    }

    let mut poses = Vec::with_capacity(12);
    let mut bounds = Vec::with_capacity(12);
    for (_, style) in &rows {
        for &(_, clip, phase, yaw) in &cols {
            let pose = preview_pose(style, clip, phase, yaw);
            bounds.push(pose_projection_bounds(&pose, style));
            poses.push(pose);
        }
    }
    let scale = common_fit_scale(cell, &bounds, 3.4, 0.0);
    let mut renderer = Rig3dRenderer::new();

    for (row_idx, (row_label, style)) in rows.iter().enumerate() {
        let row_y =
            pad + title_h + col_header_h + row_idx as u32 * (row_label_h + cell.height + gap_y);
        draw_preview_text(
            &mut canvas,
            pad as i32 * 2,
            row_y as i32 * 2,
            row_label,
            3,
            PREVIEW_SILHOUETTE_INK,
        );
        let cell_y = row_y + row_label_h;
        for (col_idx, _) in cols.iter().enumerate() {
            let cell_x = pad + col_idx as u32 * (cell.width + gap_x);
            let tx_px = cell_x as f32 * cell.dpi;
            let ty_px = cell_y as f32 * cell.dpi;
            let cell_px_w = cell.width as f32 * cell.dpi;
            let cell_px_h = cell.height as f32 * cell.dpi;
            draw_card_px(
                &mut canvas,
                tx_px,
                ty_px,
                cell_px_w,
                cell_px_h,
                20.0,
                PREVIEW_SILHOUETTE_BG,
                PREVIEW_LIGHT_BORDER,
            );
            let idx = row_idx * cols.len() + col_idx;
            let mut silhouette = render_preview_cell(
                &mut renderer,
                &poses[idx],
                style,
                cell,
                scale,
                bounds[idx],
                PreviewLook::SILHOUETTE,
                preview_motion(cols[col_idx].1, cols[col_idx].2),
            )?;
            convert_to_pure_silhouette(&mut silhouette);
            canvas.draw_pixmap(
                tx_px as i32,
                ty_px as i32,
                silhouette.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }

    canvas
        .save_png(out_path)
        .map_err(|err| format!("failed saving {}: {err}", out_path.display()))
}

fn fill_text_rect(pixmap: &mut Pixmap, x: i32, y: i32, width: i32, height: i32, color: [u8; 4]) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();
    for py in y..(y + height) {
        if py < 0 || py >= ph {
            continue;
        }
        for px in x..(x + width) {
            if px < 0 || px >= pw {
                continue;
            }
            let idx = ((py as usize) * (pw as usize) + px as usize) * 4;
            data[idx] = color[0];
            data[idx + 1] = color[1];
            data[idx + 2] = color[2];
            data[idx + 3] = color[3];
        }
    }
}

fn preview_glyph_bits(ch: char) -> u64 {
    match ch {
        'A' => 0x3a31fc631,
        'B' => 0x7a31f463e,
        'C' => 0x3e108420f,
        'D' => 0x7a318c63e,
        'E' => 0x7e10f421f,
        'F' => 0x7e10f4210,
        'G' => 0x3e10bc62f,
        'H' => 0x4631fc631,
        'I' => 0x7c842109f,
        'J' => 0x1c4210a4c,
        'K' => 0x4654c5251,
        'L' => 0x42108421f,
        'M' => 0x4775ac631,
        'N' => 0x47359c631,
        'O' => 0x3a318c62e,
        'P' => 0x7a31f4210,
        'Q' => 0x3a318d64d,
        'R' => 0x7a31f5251,
        'S' => 0x3e107043e,
        'T' => 0x7c8421084,
        'U' => 0x46318c62e,
        'V' => 0x46318c544,
        'W' => 0x4631ad6aa,
        'X' => 0x462a22a31,
        'Y' => 0x462a21084,
        'Z' => 0x7c222221f,
        '0' => 0x3a33ae62e,
        '1' => 0x11842108e,
        '2' => 0x3a211111f,
        '3' => 0x78217043e,
        '4' => 0x08ca97c42,
        '5' => 0x7e1e0862e,
        '6' => 0x1910f462e,
        '7' => 0x7c2222108,
        '8' => 0x3a317462e,
        '9' => 0x3a317844c,
        '-' => 0x0000f8000,
        '/' => 0x042222210,
        '(' => 0x088842082,
        ')' => 0x208210888,
        ':' => 0x008401080,
        '.' => 0x0000000c6,
        '|' => 0x108421084,
        '+' => 0x0084f9080,
        '\u{00B0}' => 0x325260000,
        _ => 0,
    }
}

fn preview_text_width(text: &str, scale: u32) -> u32 {
    let count = text.chars().count() as u32;
    if count == 0 {
        0
    } else {
        count * 6 * scale - scale
    }
}

fn draw_preview_text(pixmap: &mut Pixmap, x: i32, y: i32, text: &str, scale: u32, color: [u8; 4]) {
    let mut cursor_x = x;
    let pixel = scale as i32;
    for ch in text.chars() {
        if ch != ' ' {
            let bits = preview_glyph_bits(ch);
            for row in 0..7u32 {
                let row_bits = ((bits >> (5 * (6 - row))) & 0x1f) as u8;
                for col in 0..5u32 {
                    if row_bits & (0x10 >> col) != 0 {
                        fill_text_rect(
                            pixmap,
                            cursor_x + col as i32 * pixel,
                            y + row as i32 * pixel,
                            pixel,
                            pixel,
                            color,
                        );
                    }
                }
            }
        }
        cursor_x += 6 * pixel;
    }
}

fn draw_preview_text_centered(
    pixmap: &mut Pixmap,
    center_x: i32,
    y: i32,
    text: &str,
    scale: u32,
    color: [u8; 4],
) {
    let width = preview_text_width(text, scale) as i32;
    draw_preview_text(pixmap, center_x - width / 2, y, text, scale, color);
}

fn draw_preview_text_right(
    pixmap: &mut Pixmap,
    right_x: i32,
    y: i32,
    text: &str,
    scale: u32,
    color: [u8; 4],
) {
    let width = preview_text_width(text, scale) as i32;
    draw_preview_text(pixmap, right_x - width, y, text, scale, color);
}
