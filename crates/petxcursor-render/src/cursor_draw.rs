use petxcursor_core::cursor_morph::ScanRow;
use petxcursor_core::Vec2;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};

/// Parameters controlling anti-aliased hotspot dot and morphed cursor silhouette rendering.
#[derive(Debug, Clone)]
pub struct CursorDrawParams {
    /// Hotspot position in logical canvas coordinates.
    pub hotspot_pos: Vec2,
    pub dot_radius: f32,
    pub dot_rim: f32,
    /// `0.0` draws an analytic anti-aliased black-core/white-rim dot; `> 0.0` draws morphed scanlines.
    pub morph_t: f32,
    pub shape_rows: Vec<ScanRow>,
}

/// Renders either the clean resting dot or the morphed OS cursor silhouette with crisp white rim + black core.
pub fn draw_cursor(pixmap: &mut Pixmap, params: &CursorDrawParams, dpi: f32) {
    let hx = params.hotspot_pos.x * dpi;
    let hy = params.hotspot_pos.y * dpi;
    if !hx.is_finite() || !hy.is_finite() {
        return;
    }

    let rim = params.dot_rim.clamp(0.5, 8.0) * dpi;
    let mut white_paint = Paint::default();
    white_paint.set_color(Color::WHITE);
    white_paint.anti_alias = true;

    let mut black_paint = Paint::default();
    black_paint.set_color(Color::from_rgba8(18, 20, 26, 255));
    black_paint.anti_alias = true;

    if params.morph_t <= 0.02 || params.shape_rows.is_empty() {
        // Pure analytic anti-aliased dot centered precisely on the hotspot.
        let r = params.dot_radius.clamp(1.5, 24.0) * dpi;
        if let Some(outer) = PathBuilder::from_circle(hx, hy, r + rim) {
            pixmap.fill_path(
                &outer,
                &white_paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        if let Some(inner) = PathBuilder::from_circle(hx, hy, r) {
            pixmap.fill_path(
                &inner,
                &black_paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        return;
    }

    // Pass 1: White outer halo around every scanline span.
    let row_h = (1.15 * dpi).max(1.0);
    let pad = (rim * 0.85).max(1.0);
    for row in &params.shape_rows {
        let y = hy + row.y * dpi;
        for span in &row.spans {
            let x0 = hx + span.x_start * dpi - pad;
            let x1 = hx + span.x_end * dpi + pad;
            let w = (x1 - x0).max(1.0);
            let h = row_h + pad * 2.0;
            if let Some(rect) = Rect::from_xywh(x0, y - h * 0.5, w, h) {
                if let Some(p) = rounded_bar_path(rect) {
                    pixmap.fill_path(
                        &p,
                        &white_paint,
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
    }

    // Pass 2: Solid black inner core aligned to true hotspot `(hx, hy)`.
    for row in &params.shape_rows {
        let y = hy + row.y * dpi;
        for span in &row.spans {
            let x0 = hx + span.x_start * dpi;
            let x1 = hx + span.x_end * dpi;
            let w = (x1 - x0).max(1.0 * dpi);
            let h = (row_h * 1.15).max(1.0);
            if let Some(rect) = Rect::from_xywh(x0, y - h * 0.5, w, h) {
                let p = PathBuilder::from_rect(rect);
                pixmap.fill_path(
                    &p,
                    &black_paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}

fn rounded_bar_path(rect: Rect) -> Option<tiny_skia::Path> {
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
