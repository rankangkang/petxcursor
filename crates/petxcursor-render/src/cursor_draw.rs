use petxcursor_core::config::PointerStyle;
use petxcursor_core::cursor_morph::ScanRow;
use petxcursor_core::pointer_physics::{PointerPhysicsSnapshot, YARN_REST_MATRIX};
use petxcursor_core::Vec2;
use std::sync::OnceLock;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap,
    Point, RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

const YARN_RADIUS: f32 = 8.8;
const YARN_TAIL_FALLBACK: Vec2 = Vec2::new(13.5, 5.5);
const BONE_REST_ANGLE: f32 = -0.384;
const PAPER: (u8, u8, u8) = (246, 246, 243);

/// Parameters controlling the selected pointer style and its render-ready physics state.
#[derive(Debug, Clone)]
pub struct CursorDrawParams {
    /// Hotspot position in logical canvas coordinates.
    pub hotspot_pos: Vec2,
    pub style: PointerStyle,
    pub pointer_scale: f32,
    pub dot_radius: f32,
    pub dot_rim: f32,
    /// `0.0` draws the selected pointer toy; `> 0.0` morphs toward semantic scanlines.
    pub morph_t: f32,
    pub shape_rows: Vec<ScanRow>,
    pub physics: PointerPhysicsSnapshot,
}

/// Renders the selected vector pointer and optional semantic cursor morph at `hotspot_pos`.
pub fn draw_cursor(pixmap: &mut Pixmap, params: &CursorDrawParams, dpi: f32) {
    if !dpi.is_finite() || dpi <= 0.0 {
        return;
    }
    let hx = params.hotspot_pos.x * dpi;
    let hy = params.hotspot_pos.y * dpi;
    if !hx.is_finite() || !hy.is_finite() {
        return;
    }
    let pointer_scale = finite_or(params.pointer_scale, 1.0).clamp(0.70, 1.60);
    let morph_t = finite_or(params.morph_t, 0.0).clamp(0.0, 1.0);
    let presence = finite_or(params.physics.presence, 1.0).clamp(0.0, 1.0);
    let presence_alpha = smoothstep(presence);
    let presence_scale = finite_or(params.physics.presence_scale, 1.0).clamp(0.35, 1.15);
    let has_shape = !params.shape_rows.is_empty();

    match params.style {
        PointerStyle::System => {
            if morph_t <= 0.02 || !has_shape {
                draw_system_dot(pixmap, hx, hy, params, dpi);
            } else {
                draw_semantic_scanlines(pixmap, hx, hy, params, dpi, 1.0);
            }
        }
        PointerStyle::SoftDot => {
            if morph_t <= 0.02 || !has_shape {
                if presence_alpha >= 0.01 {
                    draw_soft_dot(
                        pixmap,
                        hx,
                        hy,
                        dpi,
                        pointer_scale * presence_scale,
                        &params.physics,
                        presence_alpha,
                    );
                }
            } else {
                draw_semantic_scanlines(pixmap, hx, hy, params, dpi, 1.0);
            }
        }
        PointerStyle::LaserDot | PointerStyle::YarnBall | PointerStyle::Bone => {
            let morphing = morph_t > 0.02 && has_shape;
            if !morphing {
                if presence_alpha >= 0.01 {
                    draw_toy(pixmap, hx, hy, dpi, params, presence_alpha, presence_scale);
                }
                return;
            }

            let semantic_t = smoothstep(morph_t);
            let toy_alpha = (1.0 - semantic_t) * presence_alpha;
            let toy_scale = ((1.0 - 0.25 * morph_t) * presence_scale).clamp(0.35, 1.15);
            if toy_alpha >= 0.02 {
                draw_toy(pixmap, hx, hy, dpi, params, toy_alpha, toy_scale);
            }
            if semantic_t >= 0.02 {
                draw_semantic_scanlines(pixmap, hx, hy, params, dpi, semantic_t);
            }
        }
    }
}

fn draw_system_dot(pixmap: &mut Pixmap, hx: f32, hy: f32, params: &CursorDrawParams, dpi: f32) {
    let rim = params.dot_rim.clamp(0.5, 8.0) * dpi;
    let r = params.dot_radius.clamp(1.5, 24.0) * dpi;
    fill_circle(pixmap, hx, hy, r + rim, Color::WHITE);
    fill_circle(pixmap, hx, hy, r, Color::from_rgba8(18, 20, 26, 255));
}

fn draw_toy(
    pixmap: &mut Pixmap,
    hx: f32,
    hy: f32,
    dpi: f32,
    params: &CursorDrawParams,
    opacity: f32,
    morph_scale: f32,
) {
    let pointer_scale = finite_or(params.pointer_scale, 1.0).clamp(0.70, 1.60);
    match params.style {
        PointerStyle::LaserDot => draw_laser_dot(
            pixmap,
            hx,
            hy,
            dpi,
            pointer_scale * morph_scale,
            &params.physics,
            opacity,
        ),
        PointerStyle::YarnBall => draw_yarn_ball(
            pixmap,
            hx,
            hy,
            dpi,
            pointer_scale * morph_scale,
            &params.physics,
            opacity,
        ),
        PointerStyle::Bone => draw_bone(
            pixmap,
            hx,
            hy,
            dpi,
            pointer_scale * morph_scale,
            &params.physics,
            opacity,
        ),
        PointerStyle::System | PointerStyle::SoftDot => {}
    }
}

fn draw_soft_dot(
    pixmap: &mut Pixmap,
    hx: f32,
    hy: f32,
    dpi: f32,
    pointer_scale: f32,
    physics: &PointerPhysicsSnapshot,
    opacity: f32,
) {
    let press = finite_or(physics.press_scale, 1.0).clamp(0.5, 1.25);
    let hover = finite_or(physics.hover_emphasis, 0.0).clamp(0.0, 1.0);
    let scale = pointer_scale * press * (1.0 + 0.11 * hover) * dpi;
    let velocity = finite_vec(physics.velocity);
    let speed = velocity.length();
    let stretch = (speed / 1400.0).clamp(0.0, 0.16);
    let sx = 1.0 + stretch;
    let sy = 1.0 / (1.0 + stretch * 0.65);
    let angle = velocity.y.atan2(velocity.x);
    let (sin, cos) = angle.sin_cos();
    let xf = Transform::from_row(cos * sx, sin * sx, -sin * sy, cos * sy, hx, hy);

    // Single seamless radial-gradient soft dot (no stepped bullseye rings).
    // Neutral mid-graphite reads cleanly on both light pages and dark IDEs.
    let outer_r = 8.4 * scale;
    let stops = vec![
        GradientStop::new(0.0, rgba(108, 110, 114, 0.50 + 0.06 * hover, opacity)),
        GradientStop::new(0.52, rgba(108, 110, 114, 0.42 + 0.06 * hover, opacity)),
        GradientStop::new(0.76, rgba(108, 110, 114, 0.14 + 0.04 * hover, opacity)),
        GradientStop::new(1.0, rgba(108, 110, 114, 0.0, opacity)),
    ];
    if let (Some(path), Some(shader)) = (
        transformed_circle(outer_r, xf),
        RadialGradient::new(
            Point::zero(),
            Point::zero(),
            outer_r,
            stops,
            SpreadMode::Pad,
            xf,
        ),
    ) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    if hover > 0.01 {
        if let Some(path) = transformed_circle(outer_r * 0.84, xf) {
            stroke_path(
                pixmap,
                &path,
                rgba(130, 134, 140, 0.28 * hover, opacity),
                1.05 * dpi,
                false,
                Transform::identity(),
            );
        }
    }

    let pulse = finite_or(physics.release_pulse, 0.0).clamp(0.0, 1.0);
    if pulse > 0.01 {
        let radius = (5.4 + (1.0 - pulse) * 4.6) * scale;
        if let Some(path) = transformed_circle(radius, xf) {
            stroke_path(
                pixmap,
                &path,
                rgba(110, 112, 116, 0.20, pulse * opacity),
                1.0 * dpi,
                false,
                Transform::identity(),
            );
        }
    }
}

fn draw_laser_dot(
    pixmap: &mut Pixmap,
    hx: f32,
    hy: f32,
    dpi: f32,
    pointer_scale: f32,
    physics: &PointerPhysicsSnapshot,
    opacity: f32,
) {
    let press = finite_or(physics.press_scale, 1.0).clamp(0.5, 1.25);
    let presence = finite_or(physics.presence, 1.0).clamp(0.0, 1.0);
    let hover = finite_or(physics.hover_emphasis, 0.0).clamp(0.0, 1.0);
    let s = pointer_scale * press;
    let boost = finite_or(physics.click_energy, 0.0).clamp(0.0, 1.0);
    let velocity = finite_vec(physics.velocity);
    let speed = velocity.length();

    // Continuous optical motion-blur streak behind fast movement (no disconnected polka dots).
    let streak_opacity = opacity * presence.powf(1.5);
    if speed > 60.0 && streak_opacity >= 0.02 {
        let angle = velocity.y.atan2(velocity.x);
        let (sin, cos) = angle.sin_cos();
        let streak_len = (speed / 750.0).clamp(0.0, 1.0) * 16.0 * s * dpi;
        let rx = (4.5 * s * dpi + streak_len * 0.58).max(1.0);
        let ry = (3.6 * s * dpi).max(1.0);
        let cx = hx - cos * streak_len * 0.42;
        let cy = hy - sin * streak_len * 0.42;
        let streak_xf = Transform::from_row(cos * rx, sin * rx, -sin * ry, cos * ry, cx, cy);
        let streak_stops = vec![
            GradientStop::new(0.0, rgba(255, 52, 38, 0.44 + boost * 0.12, streak_opacity)),
            GradientStop::new(0.45, rgba(255, 22, 22, 0.16 + boost * 0.05, streak_opacity)),
            GradientStop::new(1.0, rgba(220, 0, 12, 0.0, streak_opacity)),
        ];
        if let (Some(path), Some(shader)) = (
            transformed_circle(1.0, streak_xf),
            RadialGradient::new(
                Point::zero(),
                Point::zero(),
                1.0,
                streak_stops,
                SpreadMode::Pad,
                streak_xf,
            ),
        ) {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // Realistic 650nm optical laser dot: smooth exponential bloom + blinding white-hot pinpoint core.
    let bloom_r = (13.5 + boost * 2.5 + hover * 1.6) * s * dpi;
    let bloom_stops = vec![
        GradientStop::new(0.0, rgba(255, 255, 255, 1.0, opacity)),
        GradientStop::new(
            0.09 + boost * 0.02 + hover * 0.015,
            rgba(255, 240, 234, 0.98, opacity),
        ),
        GradientStop::new(
            0.18 + boost * 0.02 + hover * 0.015,
            rgba(255, 58, 42, 0.94, opacity),
        ),
        GradientStop::new(
            0.34,
            rgba(255, 22, 22, 0.46 + boost * 0.10 + hover * 0.06, opacity),
        ),
        GradientStop::new(0.58, rgba(235, 8, 18, 0.15 + boost * 0.05, opacity)),
        GradientStop::new(0.82, rgba(215, 0, 12, 0.04, opacity)),
        GradientStop::new(1.0, rgba(200, 0, 10, 0.0, opacity)),
    ];
    let center = Point::from_xy(hx, hy);
    if let (Some(path), Some(shader)) = (
        PathBuilder::from_circle(hx, hy, bloom_r),
        RadialGradient::new(
            center,
            center,
            bloom_r,
            bloom_stops,
            SpreadMode::Pad,
            Transform::identity(),
        ),
    ) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    if hover > 0.01 {
        let ring_r = (6.8 + 0.6 * hover) * s * dpi;
        if let Some(ring_path) = PathBuilder::from_circle(hx, hy, ring_r) {
            stroke_path(
                pixmap,
                &ring_path,
                rgba(255, 88, 72, 0.28 * hover, opacity),
                0.95 * dpi,
                false,
                Transform::identity(),
            );
        }
    }
}

/// Precomputes 30 curved 3D yarn grooves distributed symmetrically across all 6 cube-sphere
/// patches so the ball rolls seamlessly in full 3D in every direction (up/down/left/right/diagonal).
fn yarn_sphere_strands() -> &'static [Vec<[f32; 3]>] {
    static STRANDS: OnceLock<Vec<Vec<[f32; 3]>>> = OnceLock::new();
    STRANDS.get_or_init(|| {
        let mut strands = Vec::with_capacity(30);
        for v in 0..3 {
            let i = (v + 1) % 3;
            let k = 3 - v - i;
            for sign in [1.0_f32, -1.0] {
                for e in -2..=2 {
                    let r = (e as f32) * 0.27;
                    let t = (1.0 - r * r).sqrt();
                    let mut pts = Vec::with_capacity(19);
                    for w in -9..=9 {
                        let c = (w as f32 / 9.0) * 0.86;
                        let mut p = [0.0_f32; 3];
                        p[i] = r;
                        p[v] = sign * t * c.cos();
                        p[k] = t * c.sin();
                        if p[v].abs() >= p[i].abs().max(p[k].abs()) - 0.03 {
                            pts.push(p);
                        }
                    }
                    if pts.len() > 1 {
                        strands.push(pts);
                    }
                }
            }
        }
        strands
    })
}

fn draw_yarn_ball(
    pixmap: &mut Pixmap,
    hx: f32,
    hy: f32,
    dpi: f32,
    s: f32,
    physics: &PointerPhysicsSnapshot,
    opacity: f32,
) {
    let presence = finite_or(physics.presence, 1.0).clamp(0.0, 1.0);
    let hover = finite_or(physics.hover_emphasis, 0.0).clamp(0.0, 1.0);
    let s = s * (1.0 + 0.065 * hover);
    let radius = YARN_RADIUS * s * dpi;
    if !radius.is_finite() || radius <= 0.0 {
        return;
    }

    let squish = finite_vec(physics.squish);
    let sqx = squish.x.clamp(0.55, 1.45);
    let sqy = squish.y.clamp(0.55, 1.45);
    let body_xf = Transform::from_row(sqx * radius, 0.0, 0.0, sqy * radius, hx, hy);
    let m = if physics.yarn_matrix.iter().all(|v| v.is_finite()) {
        physics.yarn_matrix
    } else {
        YARN_REST_MATRIX
    };

    let yarn_gold = rgba(233, 181, 58, 1.0, opacity);
    let yarn_groove = rgba(176, 126, 22, 1.0, opacity);
    let paper = rgba(PAPER.0, PAPER.1, PAPER.2, 1.0, opacity);

    // 1. Soft elliptical ground shadow under the ball and wavy thread.
    let shadow_opacity = opacity * presence * (1.0 - 0.22 * hover);
    if shadow_opacity > 0.01 {
        if let Some(path) = transformed_circle(
            radius * (1.12 - 0.06 * hover),
            Transform::from_row(
                sqx * 1.18,
                0.0,
                0.0,
                sqy * 0.42,
                hx + 1.8 * s * dpi,
                hy + radius * 0.88 + 1.0 * hover * dpi,
            ),
        ) {
            fill_path(
                pixmap,
                &path,
                rgba(20, 20, 22, 0.13, shadow_opacity),
                Transform::identity(),
            );
        }
    }

    // 2. Wavy S-curve trailing yarn thread with white sticker halo.
    // Smoothly tucks inward toward the ball center while retracting for a semantic cursor.
    let tail_retract = 0.28 + 0.72 * smoothstep(presence);
    let thread_opacity = opacity * (0.20 + 0.80 * presence);
    let tail = finite_vec_or(physics.tail_offset, YARN_TAIL_FALLBACK) * tail_retract;
    let tail_len = tail.length();
    let tail_dir = if tail_len > 1e-4 {
        tail * (1.0 / tail_len)
    } else {
        Vec2::new(0.92, 0.38).normalized_or_zero()
    };
    let perp = Vec2::new(-tail_dir.y, tail_dir.x);
    let start = Vec2::new(tail_dir.x * radius * 0.35, radius * 0.84);
    let end = Vec2::new(tail.x * s * dpi, tail.y * s * dpi + radius * 0.38);
    let span = end - start;
    let wave_amp = (radius * 0.46).min(span.length() * 0.32);
    let c1 = start + span * 0.34 + perp * wave_amp;
    let c2 = start + span * 0.68 - perp * wave_amp;
    let mut thread = PathBuilder::new();
    thread.move_to(hx + start.x, hy + start.y);
    thread.cubic_to(
        hx + c1.x,
        hy + c1.y,
        hx + c2.x,
        hy + c2.y,
        hx + end.x,
        hy + end.y,
    );
    if let Some(thread) = thread.finish() {
        stroke_path(
            pixmap,
            &thread,
            rgba(PAPER.0, PAPER.1, PAPER.2, 1.0, thread_opacity),
            3.9 * s * dpi,
            true,
            Transform::identity(),
        );
        stroke_path(
            pixmap,
            &thread,
            rgba(233, 181, 58, 1.0, thread_opacity),
            1.85 * s * dpi,
            true,
            Transform::identity(),
        );
    }

    // 3. White sticker halo around the ball.
    fill_transformed_circle(pixmap, 0.0, 0.0, 1.0 + 1.85 / YARN_RADIUS, body_xf, paper);

    // 4. Ball interior clipped to the exact squished sphere via an anti-aliased Mask.
    let Some(sphere_path) = transformed_circle(1.0, body_xf) else {
        return;
    };
    let mut mask = Mask::new(pixmap.width(), pixmap.height());
    if let Some(ref mut mk) = mask {
        mk.fill_path(&sphere_path, FillRule::Winding, true, Transform::identity());
    }
    let mask_ref = mask.as_ref();

    // Base warm mustard gold fill.
    let mut base_paint = Paint::default();
    base_paint.set_color(yarn_gold);
    base_paint.anti_alias = true;
    pixmap.fill_path(
        &sphere_path,
        &base_paint,
        FillRule::Winding,
        Transform::identity(),
        mask_ref,
    );

    // 5. True 3D-projected cube-sphere yarn strands rotated by `yarn_matrix`.
    let mut strands_pb = PathBuilder::new();
    for strand in yarn_sphere_strands() {
        let mut pen_down = false;
        for w in strand {
            let rx = m[0] * w[0] + m[1] * w[1] + m[2] * w[2];
            let ry = m[3] * w[0] + m[4] * w[1] + m[5] * w[2];
            let rz = m[6] * w[0] + m[7] * w[1] + m[8] * w[2];
            if rz < -0.04 {
                pen_down = false;
                continue;
            }
            let sx = hx + rx * sqx * radius;
            let sy = hy + ry * sqy * radius;
            if pen_down {
                strands_pb.line_to(sx, sy);
            } else {
                strands_pb.move_to(sx, sy);
                pen_down = true;
            }
        }
    }
    if let Some(strands_path) = strands_pb.finish() {
        let mut groove_paint = Paint::default();
        groove_paint.set_color(yarn_groove);
        groove_paint.anti_alias = true;
        let groove_stroke = Stroke {
            width: (0.105 * radius).max(1.05 * dpi),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(
            &strands_path,
            &groove_paint,
            &groove_stroke,
            Transform::identity(),
            mask_ref,
        );
    }

    // 6. Studio 3D spherical lighting overlay (stays fixed to top-left while ball rolls).
    let shade_stops = vec![
        GradientStop::new(0.0, rgba(255, 240, 185, 0.20, opacity)),
        GradientStop::new(0.45, rgba(255, 240, 185, 0.0, opacity)),
        GradientStop::new(0.80, rgba(135, 86, 10, 0.16, opacity)),
        GradientStop::new(1.0, rgba(115, 72, 6, 0.34, opacity)),
    ];
    if let Some(shader) = RadialGradient::new(
        Point::from_xy(-0.26, -0.28),
        Point::from_xy(0.0, 0.0),
        1.15,
        shade_stops,
        SpreadMode::Pad,
        body_xf,
    ) {
        let shade_paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pixmap.fill_path(
            &sphere_path,
            &shade_paint,
            FillRule::Winding,
            Transform::identity(),
            mask_ref,
        );
    }

    // 7. Subtle ochre outer contour so all strands meet the silhouette cleanly.
    stroke_path(
        pixmap,
        &sphere_path,
        rgba(168, 119, 24, 0.65, opacity),
        0.9 * dpi,
        false,
        Transform::identity(),
    );
    if hover > 0.01 {
        stroke_path(
            pixmap,
            &sphere_path,
            rgba(255, 245, 205, 0.38 * hover, opacity),
            1.15 * dpi,
            false,
            Transform::identity(),
        );
    }
}

fn draw_bone(
    pixmap: &mut Pixmap,
    hx: f32,
    hy: f32,
    dpi: f32,
    s: f32,
    physics: &PointerPhysicsSnapshot,
    opacity: f32,
) {
    let press = finite_or(physics.press_scale, 1.0).clamp(0.5, 1.25);
    let presence = finite_or(physics.presence, 1.0).clamp(0.0, 1.0);
    let hover = finite_or(physics.hover_emphasis, 0.0).clamp(0.0, 1.0);
    let unit = s * press * (1.0 + 0.055 * hover) * dpi;
    if !unit.is_finite() || unit <= 0.0 {
        return;
    }
    let tilt = finite_or(physics.bone_tilt, 0.0).clamp(-1.0, 1.0);
    let retract_twist = -(1.0 - smoothstep(presence)) * 0.28;
    let hover_perk = 0.11 * hover;
    let angle = BONE_REST_ANGLE + tilt + retract_twist + hover_perk;
    let (sin, cos) = angle.sin_cos();
    let xf = Transform::from_row(cos, sin, -sin, cos, hx, hy);
    let shadow_xf = Transform::from_row(cos, sin, -sin, cos, hx, hy + (1.3 + 0.6 * hover) * unit);

    let Some(outline) = bone_path(unit, 1.35 * unit) else {
        return;
    };
    let Some(body) = bone_path(unit, 0.0) else {
        return;
    };

    fill_path(
        pixmap,
        &outline,
        rgba(20, 20, 22, 0.16 * (1.0 - 0.20 * hover), opacity * presence),
        shadow_xf,
    );
    fill_path(
        pixmap,
        &outline,
        rgba(PAPER.0, PAPER.1, PAPER.2, 1.0, opacity),
        xf,
    );
    stroke_path(
        pixmap,
        &body,
        rgba(184, 167, 142, 1.0, opacity),
        1.7 * dpi,
        true,
        xf,
    );
    fill_path(pixmap, &body, rgba(247, 239, 224, 1.0, opacity), xf);

    if let Some(shaft_shade) = Rect::from_xywh(-4.1 * unit, 0.82 * unit, 8.2 * unit, 1.05 * unit)
        .and_then(rounded_bar_path)
        .and_then(|path| path.transform(xf))
    {
        fill_path(
            pixmap,
            &shaft_shade,
            rgba(226, 212, 188, 1.0, opacity),
            Transform::identity(),
        );
    }
    for x in [-5.5_f32, 5.5] {
        fill_transformed_circle(
            pixmap,
            x * unit,
            2.65 * unit,
            1.85 * unit,
            xf,
            rgba(226, 212, 188, 1.0, opacity),
        );
    }
    if let Some(highlight) = Rect::from_xywh(-3.4 * unit, -1.5 * unit, 6.8 * unit, 0.72 * unit)
        .and_then(rounded_bar_path)
        .and_then(|path| path.transform(xf))
    {
        fill_path(
            pixmap,
            &highlight,
            rgba(255, 255, 255, 0.65, opacity),
            Transform::identity(),
        );
    }
}

fn bone_path(unit: f32, expand: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    let half_len = 5.2 * unit + expand;
    let half_h = 2.35 * unit + expand;
    let shaft = Rect::from_xywh(-half_len, -half_h, half_len * 2.0, half_h * 2.0)?;
    pb.push_rect(shaft);
    let knob_r = 2.75 * unit + expand;
    for x in [-5.5_f32, 5.5] {
        for y in [-2.5_f32, 2.5] {
            pb.push_circle(x * unit, y * unit, knob_r);
        }
    }
    pb.finish()
}

fn draw_semantic_scanlines(
    pixmap: &mut Pixmap,
    hx: f32,
    hy: f32,
    params: &CursorDrawParams,
    dpi: f32,
    opacity: f32,
) {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity < 0.02 {
        return;
    }
    let rim = params.dot_rim.clamp(0.5, 8.0) * dpi;
    let row_h = (1.15 * dpi).max(1.0);
    let pad = (rim * 0.85).max(1.0);
    let halo_color = Color::from_rgba8(255, 255, 255, (235.0 * opacity).round() as u8);
    let core_color = Color::from_rgba8(28, 30, 36, (235.0 * opacity).round() as u8);

    for row in &params.shape_rows {
        let y = hy + row.y * dpi;
        if !y.is_finite() {
            continue;
        }
        for span in &row.spans {
            if !span.x_start.is_finite() || !span.x_end.is_finite() {
                continue;
            }
            let x0 = hx + span.x_start * dpi - pad;
            let x1 = hx + span.x_end * dpi + pad;
            let w = (x1 - x0).max(1.0);
            let h = row_h + pad * 2.0;
            if let Some(rect) = Rect::from_xywh(x0, y - h * 0.5, w, h) {
                if let Some(path) = rounded_bar_path(rect) {
                    fill_path(pixmap, &path, halo_color, Transform::identity());
                }
            }
        }
    }

    for row in &params.shape_rows {
        let y = hy + row.y * dpi;
        if !y.is_finite() {
            continue;
        }
        for span in &row.spans {
            if !span.x_start.is_finite() || !span.x_end.is_finite() {
                continue;
            }
            let x0 = hx + span.x_start * dpi;
            let x1 = hx + span.x_end * dpi;
            let w = (x1 - x0).max(1.0 * dpi);
            let h = (row_h * 1.15).max(1.0);
            if let Some(rect) = Rect::from_xywh(x0, y - h * 0.5, w, h) {
                let path = PathBuilder::from_rect(rect);
                fill_path(pixmap, &path, core_color, Transform::identity());
            }
        }
    }
}

fn rounded_bar_path(rect: Rect) -> Option<Path> {
    let r = (rect.height() * 0.45).min(rect.width() * 0.45);
    let x0 = rect.left();
    let y0 = rect.top();
    let x1 = rect.right();
    let y1 = rect.bottom();
    let mut pb = PathBuilder::new();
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
    pb.finish()
}

fn transformed_circle(radius: f32, xf: Transform) -> Option<Path> {
    if !radius.is_finite() || radius <= 0.0 || !xf.is_finite() {
        return None;
    }
    PathBuilder::from_circle(0.0, 0.0, radius)?.transform(xf)
}

fn fill_transformed_circle(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    xf: Transform,
    color: Color,
) {
    if let Some(path) = PathBuilder::from_circle(cx, cy, radius).and_then(|path| path.transform(xf))
    {
        fill_path(pixmap, &path, color, Transform::identity());
    }
}

fn fill_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, radius: f32, color: Color) {
    if !cx.is_finite() || !cy.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return;
    }
    if let Some(path) = PathBuilder::from_circle(cx, cy, radius) {
        fill_path(pixmap, &path, color, Transform::identity());
    }
}

fn fill_path(pixmap: &mut Pixmap, path: &Path, color: Color, transform: Transform) {
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pixmap.fill_path(path, &paint, FillRule::Winding, transform, None);
}

#[allow(clippy::too_many_arguments)]
fn stroke_path(
    pixmap: &mut Pixmap,
    path: &Path,
    color: Color,
    width: f32,
    round: bool,
    transform: Transform,
) {
    if !width.is_finite() || width <= 0.0 {
        return;
    }
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = if round {
        Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        }
    } else {
        Stroke {
            width,
            ..Stroke::default()
        }
    };
    pixmap.stroke_path(path, &paint, &stroke, transform, None);
}

fn rgba(r: u8, g: u8, b: u8, alpha: f32, opacity: f32) -> Color {
    let a = (alpha.clamp(0.0, 1.0) * opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::from_rgba8(r, g, b, a)
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

fn finite_vec(value: Vec2) -> Vec2 {
    finite_vec_or(value, Vec2::ZERO)
}

fn finite_vec_or(value: Vec2, fallback: Vec2) -> Vec2 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use petxcursor_core::cursor_morph::{CursorKind, CursorShape};

    fn render_style(style: PointerStyle, morph_t: f32, pointer_scale: f32) -> (Pixmap, f64, f64) {
        let mut pixmap = Pixmap::new(96, 96).expect("96x96 pixmap");
        let shape = CursorShape::for_kind(CursorKind::IBeam);
        let params = CursorDrawParams {
            hotspot_pos: Vec2::new(48.0, 48.0),
            style,
            pointer_scale,
            dot_radius: 5.0,
            dot_rim: 2.5,
            morph_t,
            shape_rows: shape.rows,
            physics: PointerPhysicsSnapshot::default(),
        };
        draw_cursor(&mut pixmap, &params, 1.0);

        let mut weight = 0.0_f64;
        let mut sum_x = 0.0_f64;
        let mut sum_y = 0.0_f64;
        let width = pixmap.width() as usize;
        for (index, px) in pixmap.data().as_chunks::<4>().0.iter().enumerate() {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
            let alpha = px[3] as f64;
            if alpha > 0.0 {
                let x = (index % width) as f64 + 0.5;
                let y = (index / width) as f64 + 0.5;
                if matches!(index % width, 0 | 95) || index / width == 0 || index / width == 95 {
                    assert_eq!(px[3], 0, "pointer clipped at canvas border");
                }
                weight += alpha;
                sum_x += x * alpha;
                sum_y += y * alpha;
            }
        }
        assert!(weight > 0.0, "style {style:?} rendered empty");
        (pixmap, sum_x / weight, sum_y / weight)
    }

    #[test]
    fn all_custom_pointer_styles_render_centered_at_rest_and_morphed_phases() {
        for style in [
            PointerStyle::SoftDot,
            PointerStyle::LaserDot,
            PointerStyle::YarnBall,
            PointerStyle::Bone,
        ] {
            for morph_t in [0.0_f32, 0.5, 1.0] {
                for pointer_scale in [1.0_f32, 1.6] {
                    let (_, cx, cy) = render_style(style, morph_t, pointer_scale);
                    let distance = (cx - 48.0).hypot(cy - 48.0);
                    assert!(
                        distance < 10.0,
                        "style={style:?} morph={morph_t} scale={pointer_scale} centroid=({cx:.2},{cy:.2})"
                    );
                }
            }
        }
    }

    #[test]
    fn pointer_presence_retract_fades_cleanly_and_hover_emphasis_stays_in_bounds() {
        for style in [
            PointerStyle::SoftDot,
            PointerStyle::LaserDot,
            PointerStyle::YarnBall,
            PointerStyle::Bone,
        ] {
            let mut full = Pixmap::new(96, 96).expect("full pixmap");
            let mut mid = Pixmap::new(96, 96).expect("mid pixmap");
            let mut hidden = Pixmap::new(96, 96).expect("hidden pixmap");
            let mut hovered = Pixmap::new(96, 96).expect("hovered pixmap");

            let base_params = |physics: PointerPhysicsSnapshot| CursorDrawParams {
                hotspot_pos: Vec2::new(48.0, 48.0),
                style,
                pointer_scale: 1.0,
                dot_radius: 5.0,
                dot_rim: 2.5,
                morph_t: 0.0,
                shape_rows: Vec::new(),
                physics,
            };

            draw_cursor(
                &mut full,
                &base_params(PointerPhysicsSnapshot::default()),
                1.0,
            );
            draw_cursor(
                &mut mid,
                &base_params(PointerPhysicsSnapshot {
                    presence: 0.5,
                    presence_scale: 0.72,
                    ..Default::default()
                }),
                1.0,
            );
            draw_cursor(
                &mut hidden,
                &base_params(PointerPhysicsSnapshot {
                    presence: 0.0,
                    presence_scale: 0.42,
                    ..Default::default()
                }),
                1.0,
            );
            draw_cursor(
                &mut hovered,
                &base_params(PointerPhysicsSnapshot {
                    hover_emphasis: 1.0,
                    ..Default::default()
                }),
                1.0,
            );

            let alpha_sum = |pm: &Pixmap| -> u64 {
                pm.data()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| p[3] as u64)
                    .sum()
            };
            let full_sum = alpha_sum(&full);
            let mid_sum = alpha_sum(&mid);
            let hidden_sum = alpha_sum(&hidden);
            let hovered_sum = alpha_sum(&hovered);

            assert!(
                full_sum > mid_sum && mid_sum > 0,
                "{style:?}: full={full_sum}, mid={mid_sum}"
            );
            assert_eq!(
                hidden_sum, 0,
                "{style:?} should be completely transparent at presence=0"
            );
            assert!(
                hovered_sum > full_sum,
                "{style:?} hover emphasis should gently enrich pointer"
            );
        }
    }
}
