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

    /// Advances morph interpolation by `dt` seconds.
    pub fn update(&mut self, is_dragging: bool, raw_dt: f32) -> f32 {
        let dt = if raw_dt.is_finite() && raw_dt > 0.0 {
            raw_dt.min(0.25)
        } else {
            0.0
        };

        let goal = if self.target_kind == CursorKind::Arrow && !is_dragging {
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
            morph.update(false, 0.016);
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
        for _ in 0..20 {
            morph.update(false, 0.016);
        }
        assert!(morph.progress() < 1e-4);
    }
}
