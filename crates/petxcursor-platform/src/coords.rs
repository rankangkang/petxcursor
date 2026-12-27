use crate::ScreenInfo;
use petxcursor_core::Vec2;

/// Converts a macOS Cocoa screen point (bottom-left origin of primary display, +Y up)
/// into petxcursor's canonical top-left-origin logical coordinate space (+X right, +Y down).
#[inline]
pub fn cocoa_point_to_logical(cocoa_x: f64, cocoa_y: f64, primary_height: f64) -> Vec2 {
    Vec2::new(cocoa_x as f32, (primary_height - cocoa_y) as f32)
}

/// Converts a canonical top-left-origin logical rectangle `(origin, logical_size)`
/// into a macOS Cocoa `NSRect` tuple `(x, y_bottom, width, height)`.
#[inline]
pub fn logical_rect_to_cocoa(
    origin: Vec2,
    logical_size: (u32, u32),
    primary_height: f64,
) -> (f64, f64, f64, f64) {
    let w = logical_size.0 as f64;
    let h = logical_size.1 as f64;
    let x = origin.x as f64;
    let y_bottom = primary_height - (origin.y as f64 + h);
    (x, y_bottom, w, h)
}

/// Converts a macOS Cocoa screen frame `(x, y_bottom, w, h)` into canonical `ScreenInfo`.
#[inline]
pub fn cocoa_screen_to_info(
    cocoa_x: f64,
    cocoa_y_bottom: f64,
    width: f64,
    height: f64,
    dpi_scale: f32,
    is_primary: bool,
    primary_height: f64,
) -> ScreenInfo {
    let top_y = primary_height - (cocoa_y_bottom + height);
    ScreenInfo {
        origin: Vec2::new(cocoa_x as f32, top_y as f32),
        size: Vec2::new(width as f32, height as f32),
        dpi_scale: sanitize_dpi(dpi_scale),
        is_primary,
    }
}

/// Raw physical display descriptor queried from Windows `EnumDisplayMonitors` + `GetDpiForMonitor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalMonitor {
    pub phys_left: i32,
    pub phys_top: i32,
    pub phys_right: i32,
    pub phys_bottom: i32,
    pub dpi_scale: f32,
    pub is_primary: bool,
}

impl PhysicalMonitor {
    #[inline]
    pub fn phys_width(self) -> i32 {
        (self.phys_right - self.phys_left).max(1)
    }

    #[inline]
    pub fn phys_height(self) -> i32 {
        (self.phys_bottom - self.phys_top).max(1)
    }

    #[inline]
    pub fn contains_phys(self, px: i32, py: i32) -> bool {
        px >= self.phys_left && px < self.phys_right && py >= self.phys_top && py < self.phys_bottom
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct MappedMonitor {
    phys: PhysicalMonitor,
    logical_origin: Vec2,
    logical_size: Vec2,
}

impl MappedMonitor {
    #[inline]
    fn contains_logical(self, pos: Vec2) -> bool {
        pos.x >= self.logical_origin.x
            && pos.x <= self.logical_origin.x + self.logical_size.x
            && pos.y >= self.logical_origin.y
            && pos.y <= self.logical_origin.y + self.logical_size.y
    }

    #[inline]
    fn dist_sq_to_logical(self, pos: Vec2) -> f32 {
        let cx = pos.x.clamp(
            self.logical_origin.x,
            self.logical_origin.x + self.logical_size.x,
        );
        let cy = pos.y.clamp(
            self.logical_origin.y,
            self.logical_origin.y + self.logical_size.y,
        );
        let dx = pos.x - cx;
        let dy = pos.y - cy;
        dx * dx + dy * dy
    }

    #[inline]
    fn dist_sq_to_phys(self, px: i32, py: i32) -> i64 {
        let cx = px.clamp(self.phys.phys_left, self.phys.phys_right - 1) as i64;
        let cy = py.clamp(self.phys.phys_top, self.phys.phys_bottom - 1) as i64;
        let dx = px as i64 - cx;
        let dy = py as i64 - cy;
        dx * dx + dy * dy
    }

    #[inline]
    fn to_screen_info(self) -> ScreenInfo {
        ScreenInfo {
            origin: self.logical_origin,
            size: self.logical_size,
            dpi_scale: self.phys.dpi_scale,
            is_primary: self.phys.is_primary,
        }
    }
}

/// Maps between Windows Per-Monitor DPI V2 virtual physical coordinates and continuous
/// petxcursor logical screen coordinates across mixed-DPI multi-monitor topologies.
#[derive(Debug, Clone)]
pub struct MonitorLayout {
    monitors: Vec<MappedMonitor>,
}

impl Default for MonitorLayout {
    fn default() -> Self {
        Self::from_physical(&[PhysicalMonitor {
            phys_left: 0,
            phys_top: 0,
            phys_right: 1920,
            phys_bottom: 1080,
            dpi_scale: 1.0,
            is_primary: true,
        }])
    }
}

impl MonitorLayout {
    /// Builds a contiguous logical layout from Windows physical monitor rectangles.
    /// The primary monitor is anchored at logical `(0, 0)`, and adjacent monitors are placed
    /// seamlessly along shared physical edges so crossing between 100% and 150%/200% displays
    /// produces zero cursor coordinate jumps.
    pub fn from_physical(raw: &[PhysicalMonitor]) -> Self {
        if raw.is_empty() {
            return Self::default();
        }

        let mut normalized: Vec<PhysicalMonitor> = raw
            .iter()
            .copied()
            .map(|mut m| {
                m.dpi_scale = sanitize_dpi(m.dpi_scale);
                m
            })
            .collect();

        let primary_idx = normalized
            .iter()
            .position(|m| m.is_primary)
            .or_else(|| {
                normalized
                    .iter()
                    .position(|m| m.phys_left == 0 && m.phys_top == 0)
            })
            .unwrap_or(0);
        normalized[primary_idx].is_primary = true;

        let mut placed: Vec<Option<MappedMonitor>> = vec![None; normalized.len()];
        let primary = normalized[primary_idx];
        placed[primary_idx] = Some(MappedMonitor {
            phys: primary,
            logical_origin: Vec2::ZERO,
            logical_size: Vec2::new(
                primary.phys_width() as f32 / primary.dpi_scale,
                primary.phys_height() as f32 / primary.dpi_scale,
            ),
        });

        // Iteratively anchor remaining monitors against already-placed neighbors sharing an edge.
        let mut progress = true;
        while progress {
            progress = false;
            for i in 0..normalized.len() {
                if placed[i].is_some() {
                    continue;
                }
                let cand = normalized[i];
                let logical_size = Vec2::new(
                    cand.phys_width() as f32 / cand.dpi_scale,
                    cand.phys_height() as f32 / cand.dpi_scale,
                );

                if let Some(origin) = find_adjacent_logical_origin(cand, logical_size, &placed) {
                    placed[i] = Some(MappedMonitor {
                        phys: cand,
                        logical_origin: origin,
                        logical_size,
                    });
                    progress = true;
                }
            }
        }

        // Fallback for any disconnected monitor: scale offset relative to primary DPI.
        let primary_scale = primary.dpi_scale;
        for (i, slot) in placed.iter_mut().enumerate() {
            if slot.is_none() {
                let m = normalized[i];
                let logical_size = Vec2::new(
                    m.phys_width() as f32 / m.dpi_scale,
                    m.phys_height() as f32 / m.dpi_scale,
                );
                let origin = Vec2::new(
                    (m.phys_left - primary.phys_left) as f32 / primary_scale,
                    (m.phys_top - primary.phys_top) as f32 / primary_scale,
                );
                *slot = Some(MappedMonitor {
                    phys: m,
                    logical_origin: origin,
                    logical_size,
                });
            }
        }

        Self {
            monitors: placed.into_iter().flatten().collect(),
        }
    }

    /// Converts a physical desktop point `(px, py)` into continuous logical coordinates.
    pub fn phys_to_logical(&self, px: i32, py: i32) -> Vec2 {
        let Some(m) = self.monitor_at_phys(px, py) else {
            return Vec2::new(px as f32, py as f32);
        };
        let lx = m.logical_origin.x + (px - m.phys.phys_left) as f32 / m.phys.dpi_scale;
        let ly = m.logical_origin.y + (py - m.phys.phys_top) as f32 / m.phys.dpi_scale;
        Vec2::new(lx, ly)
    }

    /// Converts a logical top-left origin back into Windows physical virtual desktop coordinates.
    /// Uses `anchor_logical` (typically window center) to pick the governing monitor cleanly.
    pub fn logical_to_phys(&self, origin: Vec2, anchor_logical: Vec2) -> (i32, i32) {
        let Some(m) = self.monitor_at_logical(anchor_logical) else {
            return (origin.x.round() as i32, origin.y.round() as i32);
        };
        let px = m.phys.phys_left as f32 + (origin.x - m.logical_origin.x) * m.phys.dpi_scale;
        let py = m.phys.phys_top as f32 + (origin.y - m.logical_origin.y) * m.phys.dpi_scale;
        (px.round() as i32, py.round() as i32)
    }

    /// Returns `ScreenInfo` for the display containing (or closest to) `pos` in logical coords.
    pub fn screen_at_logical(&self, pos: Vec2) -> ScreenInfo {
        self.monitor_at_logical(pos)
            .map(MappedMonitor::to_screen_info)
            .unwrap_or_default()
    }

    /// Returns the union logical rectangle `(min, max)` enclosing all connected monitors.
    pub fn virtual_desktop_bounds(&self) -> (Vec2, Vec2) {
        let mut iter = self.monitors.iter();
        let Some(first) = iter.next() else {
            let def = ScreenInfo::default();
            return (def.origin, def.origin + def.size);
        };
        let mut min_x = first.logical_origin.x;
        let mut min_y = first.logical_origin.y;
        let mut max_x = first.logical_origin.x + first.logical_size.x;
        let mut max_y = first.logical_origin.y + first.logical_size.y;
        for m in iter {
            min_x = min_x.min(m.logical_origin.x);
            min_y = min_y.min(m.logical_origin.y);
            max_x = max_x.max(m.logical_origin.x + m.logical_size.x);
            max_y = max_y.max(m.logical_origin.y + m.logical_size.y);
        }
        (Vec2::new(min_x, min_y), Vec2::new(max_x, max_y))
    }

    fn monitor_at_phys(&self, px: i32, py: i32) -> Option<MappedMonitor> {
        self.monitors
            .iter()
            .copied()
            .find(|m| m.phys.contains_phys(px, py))
            .or_else(|| {
                self.monitors
                    .iter()
                    .copied()
                    .min_by_key(|m| m.dist_sq_to_phys(px, py))
            })
    }

    fn monitor_at_logical(&self, pos: Vec2) -> Option<MappedMonitor> {
        self.monitors
            .iter()
            .copied()
            .find(|m| m.contains_logical(pos))
            .or_else(|| {
                self.monitors.iter().copied().min_by(|a, b| {
                    a.dist_sq_to_logical(pos)
                        .total_cmp(&b.dist_sq_to_logical(pos))
                })
            })
    }
}

fn find_adjacent_logical_origin(
    cand: PhysicalMonitor,
    cand_logical_size: Vec2,
    placed: &[Option<MappedMonitor>],
) -> Option<Vec2> {
    const EDGE_TOL: i32 = 2;
    for anchor in placed.iter().flatten() {
        let ap = anchor.phys;
        // Candidate is immediately to the RIGHT of anchor.
        if (cand.phys_left - ap.phys_right).abs() <= EDGE_TOL {
            let x = anchor.logical_origin.x + anchor.logical_size.x;
            let y = anchor.logical_origin.y + (cand.phys_top - ap.phys_top) as f32 / ap.dpi_scale;
            return Some(Vec2::new(x, y));
        }
        // Candidate is immediately to the LEFT of anchor.
        if (cand.phys_right - ap.phys_left).abs() <= EDGE_TOL {
            let x = anchor.logical_origin.x - cand_logical_size.x;
            let y = anchor.logical_origin.y + (cand.phys_top - ap.phys_top) as f32 / ap.dpi_scale;
            return Some(Vec2::new(x, y));
        }
        // Candidate is immediately BELOW anchor.
        if (cand.phys_top - ap.phys_bottom).abs() <= EDGE_TOL {
            let x = anchor.logical_origin.x + (cand.phys_left - ap.phys_left) as f32 / ap.dpi_scale;
            let y = anchor.logical_origin.y + anchor.logical_size.y;
            return Some(Vec2::new(x, y));
        }
        // Candidate is immediately ABOVE anchor.
        if (cand.phys_bottom - ap.phys_top).abs() <= EDGE_TOL {
            let x = anchor.logical_origin.x + (cand.phys_left - ap.phys_left) as f32 / ap.dpi_scale;
            let y = anchor.logical_origin.y - cand_logical_size.y;
            return Some(Vec2::new(x, y));
        }
    }
    None
}

#[inline]
pub fn sanitize_dpi(dpi: f32) -> f32 {
    if dpi.is_finite() && dpi > 0.25 && dpi <= 4.0 {
        dpi
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cocoa_conversion_round_trips_primary_and_upper_secondary_display() {
        let primary_h = 1080.0;
        // Top-left of primary screen in Cocoa is (0, 1080) -> logical (0, 0).
        let pt = cocoa_point_to_logical(120.0, 1060.0, primary_h);
        assert!((pt.x - 120.0).abs() < 1e-3);
        assert!((pt.y - 20.0).abs() < 1e-3);

        // A 160x160 window at logical top (120, 0) lands at Cocoa y = 920..1080.
        let (cx, cy, cw, ch) = logical_rect_to_cocoa(Vec2::new(120.0, 0.0), (160, 160), primary_h);
        assert_eq!((cx, cy, cw, ch), (120.0, 920.0, 160.0, 160.0));

        // Secondary display directly ABOVE primary: Cocoa y in [1080, 1980] -> logical y in [-900, 0].
        let upper = cocoa_screen_to_info(0.0, 1080.0, 1440.0, 900.0, 2.0, false, primary_h);
        assert_eq!(upper.origin, Vec2::new(0.0, -900.0));
        assert_eq!(upper.size, Vec2::new(1440.0, 900.0));
        assert_eq!(upper.dpi_scale, 2.0);

        let (ux, uy, _, _) = logical_rect_to_cocoa(Vec2::new(50.0, -900.0), (160, 160), primary_h);
        assert_eq!((ux, uy), (50.0, 1820.0));
    }

    #[test]
    fn windows_mixed_dpi_layout_is_continuous_across_monitor_boundary() {
        // Primary: 1920x1080 @ 100% ([0, 1920) x [0, 1080))
        // Right secondary: 2880x1620 @ 150% ([1920, 4800) x [0, 1620)) -> logical width 1920
        let layout = MonitorLayout::from_physical(&[
            PhysicalMonitor {
                phys_left: 0,
                phys_top: 0,
                phys_right: 1920,
                phys_bottom: 1080,
                dpi_scale: 1.0,
                is_primary: true,
            },
            PhysicalMonitor {
                phys_left: 1920,
                phys_top: 0,
                phys_right: 4800,
                phys_bottom: 1620,
                dpi_scale: 1.5,
                is_primary: false,
            },
        ]);

        let left_edge = layout.phys_to_logical(1919, 500);
        let right_edge = layout.phys_to_logical(1920, 500);
        assert!(
            (right_edge.x - left_edge.x).abs() <= 1.5,
            "crossing 100% -> 150% monitor should not jump: left={left_edge:?}, right={right_edge:?}"
        );

        let right_screen = layout.screen_at_logical(Vec2::new(2500.0, 300.0));
        assert!((right_screen.dpi_scale - 1.5).abs() < 1e-4);
        assert!(!right_screen.is_primary);

        // Round-trip logical -> physical on the 150% secondary monitor.
        let sample_phys = (2520, 450);
        let sample_logical = layout.phys_to_logical(sample_phys.0, sample_phys.1);
        let back = layout.logical_to_phys(sample_logical, sample_logical);
        assert_eq!(back, sample_phys);
    }

    #[test]
    fn windows_left_secondary_monitor_places_negative_logical_x() {
        let layout = MonitorLayout::from_physical(&[
            PhysicalMonitor {
                phys_left: 0,
                phys_top: 0,
                phys_right: 1920,
                phys_bottom: 1080,
                dpi_scale: 1.0,
                is_primary: true,
            },
            PhysicalMonitor {
                phys_left: -2560,
                phys_top: 0,
                phys_right: 0,
                phys_bottom: 1440,
                dpi_scale: 2.0,
                is_primary: false,
            },
        ]);

        let left_screen = layout.screen_at_logical(Vec2::new(-500.0, 200.0));
        assert_eq!(left_screen.origin, Vec2::new(-1280.0, 0.0));
        assert_eq!(left_screen.size, Vec2::new(1280.0, 720.0));
        assert_eq!(left_screen.dpi_scale, 2.0);
        let (vmin, vmax) = layout.virtual_desktop_bounds();
        assert_eq!(vmin, Vec2::new(-1280.0, 0.0));
        assert_eq!(vmax, Vec2::new(1920.0, 1080.0));
    }
}
