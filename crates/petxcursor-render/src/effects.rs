use petxcursor_core::state_machine::OverlayEffect;
use petxcursor_core::Vec2;
use std::f32::consts::PI;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform,
};

/// An overlay particle/effect anchored at a logical position inside the local canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionedEffect {
    pub origin: Vec2,
    pub effect: OverlayEffect,
}

/// Renders lightweight procedural overlay particles (`Zzz`, hearts, dizzy stars, paw impact, meow bubble).
pub fn draw_effects(pixmap: &mut Pixmap, effects: &[PositionedEffect], dpi: f32) {
    for item in effects {
        let ox = item.origin.x * dpi;
        let oy = item.origin.y * dpi;
        match item.effect {
            OverlayEffect::SleepZzz { phase } => draw_sleep_zzz(pixmap, ox, oy, phase, dpi),
            OverlayEffect::PurrHearts { phase } => draw_purr_hearts(pixmap, ox, oy, phase, dpi),
            OverlayEffect::DizzyStars { phase } => draw_dizzy_stars(pixmap, ox, oy, phase, dpi),
            OverlayEffect::PawImpact { phase } => draw_paw_impact(pixmap, ox, oy, phase, dpi),
            OverlayEffect::MeowBubble { phase } => draw_meow_bubble(pixmap, ox, oy, phase, dpi),
        }
    }
}

fn draw_sleep_zzz(pixmap: &mut Pixmap, ox: f32, oy: f32, phase: f32, dpi: f32) {
    for i in 0..3 {
        let t = (phase * 0.45 + (i as f32) * 0.33).fract();
        let alpha = (1.0 - (t - 0.5).abs() * 1.9).clamp(0.0, 1.0);
        if alpha <= 0.02 {
            continue;
        }
        let rise = t * 34.0 * dpi;
        let sway = (t * 2.0 * PI + i as f32).sin() * 5.0 * dpi;
        let size = (5.5 + t * 5.0) * dpi;
        let x = ox + sway + (i as f32) * 4.5 * dpi;
        let y = oy - rise;

        let mut pb = PathBuilder::new();
        pb.move_to(x - size * 0.5, y - size * 0.5);
        pb.line_to(x + size * 0.5, y - size * 0.5);
        pb.line_to(x - size * 0.5, y + size * 0.5);
        pb.line_to(x + size * 0.5, y + size * 0.5);
        let Some(path) = pb.finish() else { continue };

        // White backing rim for readability on dark desktops.
        let mut rim_paint = Paint::default();
        rim_paint
            .set_color(Color::from_rgba(1.0, 1.0, 1.0, alpha * 0.92).unwrap_or(Color::TRANSPARENT));
        rim_paint.anti_alias = true;
        pixmap.stroke_path(
            &path,
            &rim_paint,
            &round_stroke(4.2 * dpi),
            Transform::identity(),
            None,
        );

        let mut fill_paint = Paint::default();
        fill_paint
            .set_color(Color::from_rgba(0.32, 0.52, 0.92, alpha).unwrap_or(Color::TRANSPARENT));
        fill_paint.anti_alias = true;
        pixmap.stroke_path(
            &path,
            &fill_paint,
            &round_stroke(2.0 * dpi),
            Transform::identity(),
            None,
        );
    }
}

fn draw_purr_hearts(pixmap: &mut Pixmap, ox: f32, oy: f32, phase: f32, dpi: f32) {
    for i in 0..3 {
        let t = (phase * 0.7 + (i as f32) * 0.33).fract();
        let alpha = (1.0 - (t - 0.45).abs() * 1.9).clamp(0.0, 1.0);
        if alpha <= 0.02 {
            continue;
        }
        let x = ox + ((i as f32) - 1.0) * 14.0 * dpi + (t * 4.0).sin() * 4.0 * dpi;
        let y = oy - t * 28.0 * dpi;
        let s = (5.0 + (t * PI).sin() * 3.0) * dpi;

        if let Some(heart) = heart_path(x, y, s) {
            let mut rim = Paint::default();
            rim.set_color(
                Color::from_rgba(1.0, 1.0, 1.0, alpha * 0.9).unwrap_or(Color::TRANSPARENT),
            );
            rim.anti_alias = true;
            pixmap.stroke_path(
                &heart,
                &rim,
                &round_stroke(2.8 * dpi),
                Transform::identity(),
                None,
            );

            let mut pink = Paint::default();
            pink.set_color(Color::from_rgba(0.96, 0.35, 0.54, alpha).unwrap_or(Color::TRANSPARENT));
            pink.anti_alias = true;
            pixmap.fill_path(
                &heart,
                &pink,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}

fn draw_dizzy_stars(pixmap: &mut Pixmap, ox: f32, oy: f32, phase: f32, dpi: f32) {
    let rx = 20.0 * dpi;
    let ry = 7.0 * dpi;
    for i in 0..3 {
        let theta = phase * 4.5 + (i as f32) * (2.0 * PI / 3.0);
        let x = ox + theta.cos() * rx;
        let y = oy + theta.sin() * ry;
        let r = (5.2 + theta.sin() * 1.2) * dpi;

        if let Some(star) = four_point_star_path(x, y, r, r * 0.38) {
            let mut rim = Paint::default();
            rim.set_color(Color::WHITE);
            rim.anti_alias = true;
            pixmap.stroke_path(
                &star,
                &rim,
                &round_stroke(2.5 * dpi),
                Transform::identity(),
                None,
            );

            let mut gold = Paint::default();
            gold.set_color(Color::from_rgba8(252, 198, 42, 255));
            gold.anti_alias = true;
            pixmap.fill_path(&star, &gold, FillRule::Winding, Transform::identity(), None);
        }
    }
}

fn draw_paw_impact(pixmap: &mut Pixmap, ox: f32, oy: f32, phase: f32, dpi: f32) {
    let t = phase.clamp(0.0, 1.0);
    let alpha = (1.0 - t).clamp(0.0, 1.0);
    if alpha <= 0.02 {
        return;
    }

    let inner_r = (6.0 + t * 8.0) * dpi;
    let outer_r = (13.0 + t * 14.0) * dpi;
    let rays = 6;

    let mut white = Paint::default();
    white.set_color(Color::from_rgba(1.0, 1.0, 1.0, alpha * 0.9).unwrap_or(Color::TRANSPARENT));
    white.anti_alias = true;

    let mut accent = Paint::default();
    accent.set_color(Color::from_rgba(0.98, 0.56, 0.28, alpha).unwrap_or(Color::TRANSPARENT));
    accent.anti_alias = true;

    for i in 0..rays {
        let a = (i as f32) * (2.0 * PI / (rays as f32)) + 0.25;
        let x0 = ox + a.cos() * inner_r;
        let y0 = oy + a.sin() * inner_r;
        let x1 = ox + a.cos() * outer_r;
        let y1 = oy + a.sin() * outer_r;
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(ray) = pb.finish() {
            pixmap.stroke_path(
                &ray,
                &white,
                &round_stroke(4.0 * dpi),
                Transform::identity(),
                None,
            );
            pixmap.stroke_path(
                &ray,
                &accent,
                &round_stroke(2.0 * dpi),
                Transform::identity(),
                None,
            );
        }
    }
}

fn draw_meow_bubble(pixmap: &mut Pixmap, ox: f32, oy: f32, phase: f32, dpi: f32) {
    let alpha = (1.0 - (phase * 0.9).clamp(0.0, 1.0)).max(0.2);
    let rx = 16.0 * dpi;
    let ry = 11.0 * dpi;
    let Some(rect) = tiny_skia::Rect::from_xywh(ox - rx, oy - ry, rx * 2.0, ry * 2.0) else {
        return;
    };
    let Some(oval) = PathBuilder::from_oval(rect) else {
        return;
    };
    let mut fill = Paint::default();
    fill.set_color(Color::from_rgba(1.0, 1.0, 1.0, alpha * 0.95).unwrap_or(Color::TRANSPARENT));
    fill.anti_alias = true;
    pixmap.fill_path(&oval, &fill, FillRule::Winding, Transform::identity(), None);

    let mut border = Paint::default();
    border.set_color(Color::from_rgba(0.18, 0.2, 0.26, alpha).unwrap_or(Color::TRANSPARENT));
    border.anti_alias = true;
    pixmap.stroke_path(
        &oval,
        &border,
        &round_stroke(1.8 * dpi),
        Transform::identity(),
        None,
    );

    // Small wave stroke inside the bubble.
    let mut pb = PathBuilder::new();
    pb.move_to(ox - 7.0 * dpi, oy + 1.0 * dpi);
    pb.quad_to(ox - 3.5 * dpi, oy - 5.0 * dpi, ox, oy + 1.0 * dpi);
    pb.quad_to(
        ox + 3.5 * dpi,
        oy + 6.0 * dpi,
        ox + 7.0 * dpi,
        oy - 1.0 * dpi,
    );
    if let Some(wave) = pb.finish() {
        pixmap.stroke_path(
            &wave,
            &border,
            &round_stroke(1.8 * dpi),
            Transform::identity(),
            None,
        );
    }
}

fn heart_path(cx: f32, cy: f32, s: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy + s * 0.85);
    pb.cubic_to(
        cx - s * 1.15,
        cy + s * 0.1,
        cx - s * 0.95,
        cy - s * 0.95,
        cx,
        cy - s * 0.28,
    );
    pb.cubic_to(
        cx + s * 0.95,
        cy - s * 0.95,
        cx + s * 1.15,
        cy + s * 0.1,
        cx,
        cy + s * 0.85,
    );
    pb.close();
    pb.finish()
}

fn four_point_star_path(cx: f32, cy: f32, outer_r: f32, inner_r: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for i in 0..8 {
        let a = (i as f32) * (PI / 4.0) - PI / 2.0;
        let r = if i % 2 == 0 { outer_r } else { inner_r };
        let x = cx + a.cos() * r;
        let y = cy + a.sin() * r;
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    pb.finish()
}

fn round_stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}
