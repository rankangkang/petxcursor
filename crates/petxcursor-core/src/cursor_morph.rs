use crate::Vec2;
use serde::{Deserialize, Serialize};

/// Semantic system cursor shapes supported by hotspot Morph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorKind {
    #[default]
    Arrow,
    IBeam,
    PointingHand,
    Crosshair,
    ResizeNS,
    ResizeEW,
    ResizeNWSE,
    ResizeNESW,
    NotAllowed,
    Wait,
    Custom,
}

/// One horizontal opaque segment relative to the cursor hotspot (x = 0 is hotspot X).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScanSpan {
    pub x_start: f32,
    pub x_end: f32,
}

impl ScanSpan {
    #[inline]
    pub const fn new(x_start: f32, x_end: f32) -> Self {
        Self { x_start, x_end }
    }

    #[inline]
    pub fn width(self) -> f32 {
        (self.x_end - self.x_start).max(0.0)
    }

    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self::new(
            self.x_start + (other.x_start - self.x_start) * t,
            self.x_end + (other.x_end - self.x_end) * t,
        )
    }
}

/// One scanline row of horizontal spans relative to the cursor hotspot (y = 0 is hotspot Y).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScanRow {
    pub y: f32,
    pub spans: Vec<ScanSpan>,
}

/// Scanline representation of a cursor silhouette anchored at its true OS hotspot `(0, 0)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CursorShape {
    pub width: u32,
    pub height: u32,
    pub hotspot: Vec2,
    pub rows: Vec<ScanRow>,
    pub content_hash: u64,
}

impl CursorShape {
    /// Extracts scanline spans from an alpha mask (`width * height` bytes) relative to `hotspot`.
    pub fn from_alpha_bitmap(
        width: u32,
        height: u32,
        hotspot: Vec2,
        alpha: &[u8],
        threshold: u8,
    ) -> Self {
        let mut rows = Vec::new();
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let expected = (width as usize).saturating_mul(height as usize);
        if width == 0 || height == 0 || alpha.len() < expected {
            return Self {
                width,
                height,
                hotspot,
                rows,
                content_hash: hash,
            };
        }

        for py in 0..height {
            let row_offset = (py as usize) * (width as usize);
            let mut spans = Vec::new();
            let mut x = 0u32;
            while x < width {
                if alpha[row_offset + x as usize] >= threshold {
                    let start = x;
                    while x < width && alpha[row_offset + x as usize] >= threshold {
                        x += 1;
                    }
                    let span = ScanSpan::new(start as f32 - hotspot.x, x as f32 - hotspot.x);
                    hash = fnv1a_step(hash, py as u64);
                    hash = fnv1a_step(hash, start as u64);
                    hash = fnv1a_step(hash, x as u64);
                    spans.push(span);
                } else {
                    x += 1;
                }
            }
            if !spans.is_empty() {
                rows.push(ScanRow {
                    y: py as f32 - hotspot.y,
                    spans,
                });
            }
        }

        Self {
            width,
            height,
            hotspot,
            rows,
            content_hash: hash,
        }
    }

    /// Extracts scanline spans from an alpha mask whose pixel dimensions (`pixel_w x pixel_h`)
    /// may differ from its logical point size (`logical_w x logical_h`, e.g. Retina 2x cursor images),
    /// resampling into 1x logical coordinates anchored at `logical_hotspot`.
    pub fn from_alpha_bitmap_logical(
        pixel_w: u32,
        pixel_h: u32,
        logical_w: u32,
        logical_h: u32,
        logical_hotspot: Vec2,
        alpha: &[u8],
        threshold: u8,
    ) -> Self {
        if pixel_w == 0 || pixel_h == 0 || logical_w == 0 || logical_h == 0 {
            return Self::from_alpha_bitmap(0, 0, logical_hotspot, &[], threshold);
        }
        if pixel_w == logical_w && pixel_h == logical_h {
            return Self::from_alpha_bitmap(pixel_w, pixel_h, logical_hotspot, alpha, threshold);
        }

        let expected = (pixel_w as usize).saturating_mul(pixel_h as usize);
        if alpha.len() < expected {
            return Self::from_alpha_bitmap(0, 0, logical_hotspot, &[], threshold);
        }

        let mut resampled = vec![0u8; (logical_w as usize).saturating_mul(logical_h as usize)];
        let sx = pixel_w as f32 / logical_w as f32;
        let sy = pixel_h as f32 / logical_h as f32;

        for ly in 0..logical_h {
            let py0 = ((ly as f32) * sy).floor() as u32;
            let py1 = (((ly + 1) as f32) * sy).ceil().min(pixel_h as f32) as u32;
            for lx in 0..logical_w {
                let px0 = ((lx as f32) * sx).floor() as u32;
                let px1 = (((lx + 1) as f32) * sx).ceil().min(pixel_w as f32) as u32;
                let mut sum: u32 = 0;
                let mut count: u32 = 0;
                for py in py0..py1.max(py0 + 1).min(pixel_h) {
                    let row_off = (py as usize) * (pixel_w as usize);
                    for px in px0..px1.max(px0 + 1).min(pixel_w) {
                        sum += alpha[row_off + px as usize] as u32;
                        count += 1;
                    }
                }
                resampled[(ly as usize) * (logical_w as usize) + lx as usize] =
                    sum.checked_div(count).unwrap_or(0) as u8;
            }
        }

        Self::from_alpha_bitmap(logical_w, logical_h, logical_hotspot, &resampled, threshold)
    }

    /// Returns `(min_x, min_y, max_x, max_y)` of opaque spans relative to hotspot `(0, 0)`.
    pub fn bounding_box(&self) -> Option<(f32, f32, f32, f32)> {
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for row in &self.rows {
            if row.spans.is_empty() {
                continue;
            }
            min_y = min_y.min(row.y);
            max_y = max_y.max(row.y);
            for span in &row.spans {
                min_x = min_x.min(span.x_start);
                max_x = max_x.max(span.x_end);
            }
        }
        if min_x.is_finite() && max_x.is_finite() && min_y.is_finite() && max_y.is_finite() {
            Some((min_x, min_y, max_x, max_y))
        } else {
            None
        }
    }

    /// Geometric fallback classifier for OS cursor bitmaps whose exact system handle/hash is unknown.
    pub fn classify_kind(&self) -> CursorKind {
        let Some((min_x, min_y, max_x, max_y)) = self.bounding_box() else {
            return CursorKind::Arrow;
        };
        let w = (max_x - min_x).max(1.0);
        let h = (max_y - min_y).max(1.0);
        let cx = 0.5 * (min_x + max_x);
        let cy = 0.5 * (min_y + max_y);

        // Top-left hotspot with body extending down and right -> classic pointer arrow.
        if min_x >= -2.5 && min_y >= -2.5 && max_x > 4.0 && max_y > 6.0 {
            return CursorKind::Arrow;
        }

        // Hotspot near center of silhouette.
        let hotspot_centered = cx.abs() <= w * 0.3 && cy.abs() <= h * 0.3;
        if hotspot_centered {
            // Compute average opaque width near vertical center (within +/-25% of height).
            let mut center_w_sum = 0.0f32;
            let mut center_rows = 0usize;
            let mut outer_w_max = 0.0f32;
            for row in &self.rows {
                let total_span_w: f32 = row.spans.iter().map(|s| s.width()).sum();
                if (row.y - cy).abs() <= h * 0.25 {
                    center_w_sum += total_span_w;
                    center_rows += 1;
                } else {
                    outer_w_max = outer_w_max.max(total_span_w);
                }
            }
            let avg_center_w = if center_rows > 0 {
                center_w_sum / center_rows as f32
            } else {
                w
            };

            // Wide & short centered cursor -> horizontal resize.
            if w >= h * 1.35 {
                return CursorKind::ResizeEW;
            }
            // Tall & narrow centered cursor -> distinguish I-Beam vs ResizeNS.
            if h >= w * 1.35 {
                if avg_center_w <= 4.5 && outer_w_max >= avg_center_w * 1.4 {
                    // I-Beam has wider serifs at the very top & bottom tips, whereas ResizeNS
                    // flares inside arrowheads then tapers to a 1-2px tip at top/bottom.
                    let tip_w = self
                        .rows
                        .first()
                        .map(|r| r.spans.iter().map(|s| s.width()).sum::<f32>())
                        .unwrap_or(0.0);
                    let tip_end_w = self
                        .rows
                        .last()
                        .map(|r| r.spans.iter().map(|s| s.width()).sum::<f32>())
                        .unwrap_or(0.0);
                    if tip_w >= 4.0 && tip_end_w >= 4.0 {
                        return CursorKind::IBeam;
                    }
                    return CursorKind::ResizeNS;
                }
                return CursorKind::IBeam;
            }

            // Roughly square centered cursor with a wide horizontal bar near y=0 -> Crosshair.
            let near_zero_w = self
                .rows
                .iter()
                .filter(|r| r.y.abs() <= 1.5)
                .map(|r| r.spans.iter().map(|s| s.width()).sum::<f32>())
                .fold(0.0f32, f32::max);
            if near_zero_w >= w * 0.8 && avg_center_w < w * 0.75 {
                return CursorKind::Crosshair;
            }
        }

        // Hotspot near top edge with body mostly below and spanning both sides of x=0 -> PointingHand.
        if min_y >= -3.0 && max_y > 8.0 && min_x < -1.0 && max_x > 2.0 {
            return CursorKind::PointingHand;
        }

        CursorKind::Custom
    }

    /// Generates a centered circular dot silhouette anchored at `(0, 0)`.
    pub fn dot(radius: f32) -> Self {
        let r = radius.clamp(1.0, 32.0);
        let ir = r.ceil() as i32;
        let mut rows = Vec::with_capacity((ir * 2 + 1) as usize);
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

        for dy in -ir..=ir {
            let yf = dy as f32;
            let under = r * r - yf * yf;
            if under >= 0.0 {
                let half_w = under.sqrt().max(0.5);
                hash = fnv1a_step(hash, (dy + 1024) as u64);
                rows.push(ScanRow {
                    y: yf,
                    spans: vec![ScanSpan::new(-half_w, half_w)],
                });
            }
        }

        let dim = (ir * 2 + 1) as u32;
        Self {
            width: dim,
            height: dim,
            hotspot: Vec2::new(ir as f32, ir as f32),
            rows,
            content_hash: hash,
        }
    }

    /// Procedural fallback cursor silhouettes for all standard `CursorKind` variants.
    pub fn for_kind(kind: CursorKind) -> Self {
        match kind {
            CursorKind::Arrow => Self::procedural_arrow(),
            CursorKind::IBeam => Self::procedural_ibeam(),
            CursorKind::PointingHand => Self::procedural_hand(),
            CursorKind::Crosshair => Self::procedural_crosshair(),
            CursorKind::ResizeNS => Self::procedural_resize_ns(),
            CursorKind::ResizeEW => Self::procedural_resize_ew(),
            CursorKind::ResizeNWSE | CursorKind::ResizeNESW => {
                Self::procedural_resize_diag(matches!(kind, CursorKind::ResizeNESW))
            }
            CursorKind::NotAllowed | CursorKind::Wait | CursorKind::Custom => Self::dot(6.0),
        }
    }

    fn procedural_arrow() -> Self {
        let mut rows = Vec::new();
        for y in 0..=16 {
            let yf = y as f32;
            let right = if y <= 11 {
                (y as f32 * 0.78).max(1.2)
            } else {
                // Stem tail
                let t = (y - 11) as f32;
                (4.0 + t * 0.45).min(7.5)
            };
            let left = if y <= 11 {
                0.0
            } else {
                ((y - 11) as f32 * 0.45).max(1.5)
            };
            rows.push(ScanRow {
                y: yf,
                spans: vec![ScanSpan::new(left, right)],
            });
        }
        Self {
            width: 12,
            height: 17,
            hotspot: Vec2::ZERO,
            rows,
            content_hash: 0xA220_0001,
        }
    }

    fn procedural_ibeam() -> Self {
        let mut rows = Vec::new();
        for y in -9i32..=9 {
            let yf = y as f32;
            let spans = if y.abs() >= 8 {
                vec![ScanSpan::new(-4.0, -0.5), ScanSpan::new(0.5, 4.0)]
            } else if y.abs() == 7 {
                vec![ScanSpan::new(-2.0, 2.0)]
            } else {
                vec![ScanSpan::new(-0.9, 0.9)]
            };
            rows.push(ScanRow { y: yf, spans });
        }
        Self {
            width: 9,
            height: 19,
            hotspot: Vec2::new(4.0, 9.0),
            rows,
            content_hash: 0x1BEA_0002,
        }
    }

    fn procedural_hand() -> Self {
        let mut rows = Vec::new();
        // Index finger tip at hotspot (0, 0), palm widening underneath.
        for y in 0i32..=16 {
            let yf = y as f32;
            let (l, r) = match y {
                0..=1 => (-1.5, 1.5),
                2..=6 => (-1.8, 1.8),
                7..=9 => (-3.5, 6.2),
                10..=13 => (-4.8, 6.5),
                _ => (-3.2, 5.2),
            };
            rows.push(ScanRow {
                y: yf,
                spans: vec![ScanSpan::new(l, r)],
            });
        }
        Self {
            width: 13,
            height: 17,
            hotspot: Vec2::new(5.0, 0.0),
            rows,
            content_hash: 0x4A1D_0003,
        }
    }

    fn procedural_crosshair() -> Self {
        let mut rows = Vec::new();
        for y in -8i32..=8 {
            let yf = y as f32;
            let span = if y.abs() <= 1 {
                ScanSpan::new(-8.0, 8.0)
            } else {
                ScanSpan::new(-1.0, 1.0)
            };
            rows.push(ScanRow {
                y: yf,
                spans: vec![span],
            });
        }
        Self {
            width: 17,
            height: 17,
            hotspot: Vec2::new(8.0, 8.0),
            rows,
            content_hash: 0xC205_0004,
        }
    }

    fn procedural_resize_ns() -> Self {
        let mut rows = Vec::new();
        for y in -9i32..=9 {
            let ay = y.abs();
            let half = if ay >= 5 {
                (9 - ay) as f32 * 0.9 + 0.8
            } else {
                1.2
            };
            rows.push(ScanRow {
                y: y as f32,
                spans: vec![ScanSpan::new(-half, half)],
            });
        }
        Self {
            width: 10,
            height: 19,
            hotspot: Vec2::new(5.0, 9.0),
            rows,
            content_hash: 0x5E51_0005,
        }
    }

    fn procedural_resize_ew() -> Self {
        let mut rows = Vec::new();
        for y in -4i32..=4 {
            let ay = y.abs();
            let spans = if ay <= 1 {
                vec![ScanSpan::new(-9.0, 9.0)]
            } else {
                let inset = (ay - 1) as f32 * 1.4;
                vec![
                    ScanSpan::new(-9.0 + inset, -4.5),
                    ScanSpan::new(4.5, 9.0 - inset),
                ]
            };
            rows.push(ScanRow { y: y as f32, spans });
        }
        Self {
            width: 19,
            height: 9,
            hotspot: Vec2::new(9.0, 4.0),
            rows,
            content_hash: 0x5E52_0006,
        }
    }

    fn procedural_resize_diag(flip_x: bool) -> Self {
        let mut rows = Vec::new();
        let sign = if flip_x { -1.0 } else { 1.0 };
        for y in -7i32..=7 {
            let cx = (y as f32) * sign;
            let half = if y.abs() >= 4 { 3.0 } else { 1.4 };
            rows.push(ScanRow {
                y: y as f32,
                spans: vec![ScanSpan::new(cx - half, cx + half)],
            });
        }
        Self {
            width: 18,
            height: 15,
            hotspot: Vec2::new(9.0, 7.0),
            rows,
            content_hash: if flip_x { 0x5E54_0008 } else { 0x5E53_0007 },
        }
    }
}

/// Smoothly morphs between the resting hotspot dot and a semantic/captured OS cursor silhouette.
#[derive(Debug, Clone)]
pub struct CursorMorph {
    dot_radius: f32,
    dot_shape: CursorShape,
    target_kind: CursorKind,
    target_shape: CursorShape,
    /// Progress `0.0` = pure dot, `1.0` = full target cursor silhouette.
    progress: f32,
    morph_speed: f32,
}

impl CursorMorph {
    pub fn new(dot_radius: f32) -> Self {
        let r = dot_radius.clamp(1.5, 24.0);
        Self {
            dot_radius: r,
            dot_shape: CursorShape::dot(r),
            target_kind: CursorKind::Arrow,
            target_shape: CursorShape::for_kind(CursorKind::Arrow),
            progress: 0.0,
            morph_speed: 10.0,
        }
    }

    pub fn dot_radius(&self) -> f32 {
        self.dot_radius
    }

    pub fn set_dot_radius(&mut self, radius: f32) {
        let r = radius.clamp(1.5, 24.0);
        if (r - self.dot_radius).abs() > 1e-3 {
            self.dot_radius = r;
            self.dot_shape = CursorShape::dot(r);
        }
    }

    pub fn progress(&self) -> f32 {
        self.progress
    }

    pub fn target_kind(&self) -> CursorKind {
        self.target_kind
    }

    pub fn target_shape_hash(&self) -> u64 {
        self.target_shape.content_hash
    }

    /// Returns `true` while the morph transition is still interpolating toward its goal.
    pub fn is_animating(&self) -> bool {
        let goal = if self.target_kind == CursorKind::Arrow {
            0.0
        } else {
            1.0
        };
        (self.progress - goal).abs() > 1e-3
    }

    /// Sets the target cursor kind (and optional OS-captured silhouette).
    /// Ordinary `Arrow` morphs back to the clean dot (`goal = 0.0`); specialized cursors
    /// (I-beam, hand, resize, crosshair, etc.) morph toward their silhouette (`goal = 1.0`).
    pub fn set_target(&mut self, kind: CursorKind, custom_shape: Option<CursorShape>) {
        self.target_kind = kind;
        if let Some(shape) = custom_shape {
            if !shape.rows.is_empty() {
                self.target_shape = shape;
                return;
            }
        }
        if kind != CursorKind::Arrow {
            self.target_shape = CursorShape::for_kind(kind);
        }
    }

    /// Forces morph progress directly (helpful for deterministic preview/smoke rendering).
    pub fn set_progress(&mut self, t: f32) {
        self.progress = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Advances morph interpolation by `dt` seconds. Left-button state intentionally does not
    /// influence morphing so dragging never forces a semantic arrow silhouette.
    pub fn update(&mut self, raw_dt: f32) -> f32 {
        let dt = if raw_dt.is_finite() && raw_dt > 0.0 {
            raw_dt.min(0.25)
        } else {
            0.0
        };

        let goal = if self.target_kind == CursorKind::Arrow {
            0.0
        } else {
            1.0
        };

        let step = self.morph_speed * dt;
        if self.progress < goal {
            self.progress = (self.progress + step).min(goal);
        } else if self.progress > goal {
            self.progress = (self.progress - step).max(goal);
        }
        self.progress
    }

    /// Samples the interpolated horizontal scanline rows for the current morph progress.
    pub fn sample_rows(&self) -> Vec<ScanRow> {
        let t = smoothstep(self.progress.clamp(0.0, 1.0));
        if t <= 0.001 {
            return self.dot_shape.rows.clone();
        }
        if t >= 0.999 {
            return self.target_shape.rows.clone();
        }

        interpolate_shapes(&self.dot_shape, &self.target_shape, t)
    }
}

/// Interpolates two scanline shapes row-by-row around the shared hotspot `(0, 0)`.
pub fn interpolate_shapes(a: &CursorShape, b: &CursorShape, raw_t: f32) -> Vec<ScanRow> {
    let t = raw_t.clamp(0.0, 1.0);
    let min_y = a
        .rows
        .iter()
        .chain(b.rows.iter())
        .map(|r| r.y.floor() as i32)
        .min()
        .unwrap_or(0);
    let max_y = a
        .rows
        .iter()
        .chain(b.rows.iter())
        .map(|r| r.y.ceil() as i32)
        .max()
        .unwrap_or(0);

    let mut out = Vec::new();
    for yi in min_y..=max_y {
        let yf = yi as f32;
        let row_a = find_nearest_row(&a.rows, yf, 0.75);
        let row_b = find_nearest_row(&b.rows, yf, 0.75);

        let spans = match (row_a, row_b) {
            (Some(sa), Some(sb)) => interpolate_span_lists(sa, sb, t),
            (Some(sa), None) => {
                // Shrink existing spans smoothly toward their midpoint as t -> 1.
                sa.iter()
                    .filter_map(|s| {
                        let mid = 0.5 * (s.x_start + s.x_end);
                        let collapsed = ScanSpan::new(mid, mid);
                        let lerped = s.lerp(collapsed, t);
                        (lerped.width() >= 0.35).then_some(lerped)
                    })
                    .collect()
            }
            (None, Some(sb)) => {
                // Grow target spans smoothly outward from their midpoint as t -> 1.
                sb.iter()
                    .filter_map(|s| {
                        let mid = 0.5 * (s.x_start + s.x_end);
                        let collapsed = ScanSpan::new(mid, mid);
                        let lerped = collapsed.lerp(*s, t);
                        (lerped.width() >= 0.35).then_some(lerped)
                    })
                    .collect()
            }
            (None, None) => Vec::new(),
        };

        if !spans.is_empty() {
            out.push(ScanRow { y: yf, spans });
        }
    }
    out
}

fn find_nearest_row(rows: &[ScanRow], y: f32, tol: f32) -> Option<&[ScanSpan]> {
    rows.iter()
        .find(|r| (r.y - y).abs() <= tol)
        .map(|r| r.spans.as_slice())
}

fn interpolate_span_lists(a: &[ScanSpan], b: &[ScanSpan], t: f32) -> Vec<ScanSpan> {
    let n = a.len().max(b.len());
    let mut result = Vec::with_capacity(n);
    for i in 0..n {
        let sa = a[i.min(a.len() - 1)];
        let sb = b[i.min(b.len() - 1)];
        let lerped = sa.lerp(sb, t);
        if lerped.width() >= 0.25 {
            result.push(lerped);
        }
    }
    result
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn fnv1a_step(hash: u64, value: u64) -> u64 {
    (hash ^ value).wrapping_mul(0x0000_0100_0000_01b3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_bitmap_extracts_hotspot_relative_spans() {
        // 5x3 mask with a 3px bar on row 1 (y=1, x=1..4), hotspot at (2, 1).
        let alpha = vec![
            0, 0, 0, 0, 0, // row 0
            0, 255, 255, 255, 0, // row 1
            0, 0, 255, 0, 0, // row 2
        ];
        let shape = CursorShape::from_alpha_bitmap(5, 3, Vec2::new(2.0, 1.0), &alpha, 128);
        assert_eq!(shape.rows.len(), 2);
        assert_eq!(shape.rows[0].y, 0.0);
        assert_eq!(shape.rows[0].spans, vec![ScanSpan::new(-1.0, 2.0)]);
        assert_eq!(shape.rows[1].y, 1.0);
        assert_eq!(shape.rows[1].spans, vec![ScanSpan::new(0.0, 1.0)]);
    }

    #[test]
    fn cursor_morph_transitions_smoothly_between_dot_and_ibeam() {
        let mut morph = CursorMorph::new(5.0);
        assert_eq!(morph.progress(), 0.0);

        morph.set_target(CursorKind::IBeam, None);
        for _ in 0..20 {
            morph.update(0.016);
        }
        assert!((morph.progress() - 1.0).abs() < 1e-4);

        let ibeam_rows = morph.sample_rows();
        assert!(!ibeam_rows.is_empty());
        assert!(ibeam_rows
            .iter()
            .all(|r| r.y.is_finite() && r.spans.iter().all(|s| s.x_start <= s.x_end)));

        // Midpoint morph should also produce valid finite spans.
        morph.set_progress(0.5);
        let mid_rows = morph.sample_rows();
        assert!(!mid_rows.is_empty());

        // Switching back to Arrow collapses smoothly back to dot.
        morph.set_target(CursorKind::Arrow, None);
        assert!(morph.is_animating());
        for _ in 0..20 {
            morph.update(0.016);
        }
        assert!(morph.progress() < 1e-4);
        assert!(!morph.is_animating());
    }

    #[test]
    fn left_click_never_forces_arrow_to_morph() {
        let mut morph = CursorMorph::new(5.0);
        morph.set_target(CursorKind::Arrow, None);

        // A left-button press used to be passed as `is_dragging` and forced progress to 1.0.
        // The morph input no longer carries button state; stationary Arrow stays at the clean dot.
        let _left_button_down = true;
        for _ in 0..12 {
            assert_eq!(morph.update(1.0 / 60.0), 0.0);
        }
        assert!(!morph.is_animating());

        // A semantic target remains fully morphed even while the same left button is held.
        morph.set_target(CursorKind::IBeam, None);
        for _ in 0..12 {
            morph.update(1.0 / 60.0);
        }
        assert!((morph.progress() - 1.0).abs() < 1e-4);
        assert!(!morph.is_animating());
    }

    #[test]
    fn logical_bitmap_resampling_preserves_hotspot_alignment() {
        // 2x Retina bitmap (10x6 pixels) for a 5x3 logical cursor with a horizontal bar at logical y=1.
        let mut alpha = vec![0u8; 10 * 6];
        for py in 2..4 {
            for px in 2..8 {
                alpha[py * 10 + px] = 255;
            }
        }
        let shape =
            CursorShape::from_alpha_bitmap_logical(10, 6, 5, 3, Vec2::new(2.0, 1.0), &alpha, 128);
        assert_eq!(shape.width, 5);
        assert_eq!(shape.height, 3);
        assert_eq!(shape.rows.len(), 1);
        assert_eq!(shape.rows[0].y, 0.0);
        assert_eq!(shape.rows[0].spans, vec![ScanSpan::new(-1.0, 2.0)]);
    }

    #[test]
    fn geometric_classifier_identifies_standard_cursor_silhouettes() {
        assert_eq!(
            CursorShape::for_kind(CursorKind::Arrow).classify_kind(),
            CursorKind::Arrow
        );
        assert_eq!(
            CursorShape::for_kind(CursorKind::IBeam).classify_kind(),
            CursorKind::IBeam
        );
        assert_eq!(
            CursorShape::for_kind(CursorKind::PointingHand).classify_kind(),
            CursorKind::PointingHand
        );
        assert_eq!(
            CursorShape::for_kind(CursorKind::Crosshair).classify_kind(),
            CursorKind::Crosshair
        );
        assert_eq!(
            CursorShape::for_kind(CursorKind::ResizeEW).classify_kind(),
            CursorKind::ResizeEW
        );
        assert_eq!(
            CursorShape::for_kind(CursorKind::ResizeNS).classify_kind(),
            CursorKind::ResizeNS
        );
    }
}
