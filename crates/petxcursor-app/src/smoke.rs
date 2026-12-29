use crate::companion::CompanionEngine;
use petxcursor_core::config::{AppConfig, PointerStyle};
use petxcursor_core::controller::CatController;
use petxcursor_core::cursor_morph::{CursorKind, CursorMorph};
use petxcursor_core::motion::{MotionConfig, MotionTracker};
use petxcursor_core::pointer_physics::PointerPhysicsSnapshot;
use petxcursor_core::pose::wrap_angle_f64;
use petxcursor_core::state_machine::{
    OverlayEffect, PetAction, PetStateMachine, StateMachineConfig,
};
use petxcursor_core::{Direction8, InputSnapshot, MouseButtons, Vec2};
use petxcursor_pack::{
    builtin_pack, validate_manifest, LoadedPetPack, BUILTIN_BLACK_CAT_ID, BUILTIN_CALICO_CAT_ID,
    BUILTIN_ORANGE_CAT_ID, BUILTIN_SHIBA_BLACK_ID, BUILTIN_SHIBA_YELLOW_ID, BUILTIN_TUXEDO_CAT_ID,
};
use petxcursor_platform::{
    CursorController, InputSampler, PlatformOverlay, ScreenInfo, StubCursorController,
    StubInputSampler, StubOverlay,
};
use petxcursor_render::{
    Compositor, CursorDrawParams, PetOpacityParams, PositionedEffect, RenderRequest,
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
