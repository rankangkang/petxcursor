use crate::cursor_draw::{draw_cursor, CursorDrawParams};
use crate::effects::{draw_effects, PositionedEffect};
use crate::rig3d::{
    draw_click_ripple, draw_distant_hotspot_dot, ProceduralCoat, ProceduralStyle, Rig3dOptions,
    Rig3dRenderer,
};
use crate::skeleton3d::SkeletonDebug;
use petxcursor_core::controller::ClickRipple;
use petxcursor_core::pose::CatPose;
use petxcursor_core::Vec2;
use petxcursor_pack::{FilterMode, ShadowConfig, SpriteFrame};
use thiserror::Error;
use tiny_skia::{
    Color, FillRule, FilterQuality, Paint, PathBuilder, Pixmap, PixmapPaint, PixmapRef, Transform,
};

/// Upper bound on local logical canvas width/height to guarantee low memory & CPU overhead.
pub const MAX_LOGICAL_CANVAS_SIZE: u32 = 512;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("invalid logical canvas size {0}x{1}")]
    InvalidCanvasSize(u32, u32),
    #[error("invalid DPI scale {0}")]
    InvalidDpiScale(f32),
    #[error("invalid sprite frame buffer dimensions {0}x{1}")]
    InvalidSpriteFrame(u32, u32),
    #[error("failed to allocate pixmap {0}x{1}")]
    AllocationFailed(u32, u32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotlightFade {
    pub center_local: Vec2,
    pub inner_radius: f32,
    pub outer_radius: f32,
    pub min_opacity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetOpacityParams {
    pub opacity: f32,
    pub spotlight: Option<SpotlightFade>,
}

impl Default for PetOpacityParams {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            spotlight: None,
        }
    }
}

/// Complete per-frame render parameters in logical canvas coordinates.
#[derive(Debug, Clone)]
pub struct RenderRequest {
    pub logical_size: (u32, u32),
    pub dpi_scale: f32,
    /// Anchor position of the pet inside the local canvas (logical px).
    pub pet_pos: Vec2,
    pub pet_scale: f32,
    pub flip_x: bool,
    pub filter: FilterMode,
    /// Normalized anchor `[ax, ay]` inside the sprite frame (from `pack.toml`).
    pub anchor: [f32; 2],
    pub shadow: ShadowConfig,
    pub pet_opacity: PetOpacityParams,
    /// Present in `Replace` mode to draw the anti-aliased hotspot dot or morphed OS cursor.
    pub cursor_overlay: Option<CursorDrawParams>,
    pub effects: Vec<PositionedEffect>,
}

/// Per-frame parameters for live 60 FPS procedural 3D cat vector rendering.
#[derive(Debug, Clone)]
pub struct ProceduralRenderRequest {
    pub logical_size: (u32, u32),
    pub dpi_scale: f32,
    /// Root position of the 3D cat inside the local canvas (logical px).
    pub pet_pos: Vec2,
    /// Uniform rig-to-logical-px scale (`1.0` = ~85px tall cat).
    pub pet_scale: f32,
    pub coat: ProceduralCoat,
    pub outline: bool,
    pub rim: bool,
    pub shadow: bool,
    pub fx: bool,
    pub debug_bones: bool,
    pub pet_opacity: PetOpacityParams,
    /// Optional toy pointer drawn beneath the procedural cat (paws on top).
    pub under_pet_cursor: Option<CursorDrawParams>,
    /// Optional hotspot cursor overlay in Replace mode.
    pub cursor_overlay: Option<CursorDrawParams>,
    /// Optional distant 3-ring hotspot cue dot `(logical_pos, alpha)` when cat lags cursor.
    pub distant_hotspot: Option<(Vec2, f32)>,
    /// Expanding click ripples already translated into local canvas logical coordinates.
    pub click_ripples: Vec<ClickRipple>,
    /// Monotonic continuous animation phase in radians for secondary part motion.
    pub anim_phase: f64,
    /// Normalized movement speed in `0.0..=1.0` for secondary part motion.
    pub speed_norm: f64,
}

/// Pure-CPU local canvas compositor backed by a single reusable `tiny_skia::Pixmap`
/// and a pre-allocated `Rig3dRenderer` for built-in procedural cats.
pub struct Compositor {
    pixmap: Option<Pixmap>,
    cursor_pixmap: Option<Pixmap>,
    under_cursor_pixmap: Option<Pixmap>,
    reallocations: usize,
    rig3d: Rig3dRenderer,
    last_skeleton: Option<SkeletonDebug>,
}

impl Default for Compositor {
    fn default() -> Self {
        Self::new()
    }
}

impl Compositor {
    pub fn new() -> Self {
        Self {
            pixmap: None,
            cursor_pixmap: None,
            under_cursor_pixmap: None,
            reallocations: 0,
            rig3d: Rig3dRenderer::new(),
            last_skeleton: None,
        }
    }

    /// Most recently solved 2D projected skeleton from `render_procedural()`.
    pub fn last_skeleton(&self) -> Option<&SkeletonDebug> {
        self.last_skeleton.as_ref()
    }

    /// Number of times the backing `Pixmap` had to be (re)allocated — useful for zero-alloc tests.
    pub fn reallocations(&self) -> usize {
        self.reallocations
    }

    /// Renders a single frame into the reusable `Pixmap` and returns a borrowed view of premultiplied RGBA8 pixels.
    pub fn render(
        &mut self,
        sprite: &SpriteFrame,
        req: &RenderRequest,
    ) -> Result<PixmapRef<'_>, RenderError> {
        let (lw, lh) = req.logical_size;
        if lw == 0 || lh == 0 || lw > MAX_LOGICAL_CANVAS_SIZE || lh > MAX_LOGICAL_CANVAS_SIZE {
            return Err(RenderError::InvalidCanvasSize(lw, lh));
        }
        if !req.dpi_scale.is_finite() || req.dpi_scale <= 0.0 || req.dpi_scale > 4.0 {
            return Err(RenderError::InvalidDpiScale(req.dpi_scale));
        }

        let phys_w = ((lw as f32) * req.dpi_scale).round().max(1.0) as u32;
        let phys_h = ((lh as f32) * req.dpi_scale).round().max(1.0) as u32;

        let needs_alloc = self
            .pixmap
            .as_ref()
            .is_none_or(|p| p.width() != phys_w || p.height() != phys_h);
        if needs_alloc {
            let pm =
                Pixmap::new(phys_w, phys_h).ok_or(RenderError::AllocationFailed(phys_w, phys_h))?;
            self.pixmap = Some(pm);
            self.reallocations += 1;
        }

        let pixmap = self.pixmap.as_mut().expect("pixmap ensured");
        pixmap.fill(Color::TRANSPARENT);

        let dpi = req.dpi_scale;
        let scale = if req.pet_scale.is_finite() && req.pet_scale > 0.0 {
            req.pet_scale
        } else {
            1.0
        };

        // 1. Soft feathered ground ellipse shadow under pet anchor.
        if req.shadow.enabled && req.shadow.alpha > 0.0 {
            draw_ground_shadow(pixmap, req.pet_pos, scale, dpi, &req.shadow);
        }

        // 2. Premultiplied sprite frame aligned so `(anchor_x * fw, anchor_y * fh)` lands at `pet_pos`.
        let sprite_ref = PixmapRef::from_bytes(&sprite.premul_rgba, sprite.width, sprite.height)
            .ok_or(RenderError::InvalidSpriteFrame(sprite.width, sprite.height))?;

        let anchor_px_x = req.anchor[0].clamp(0.0, 1.0) * (sprite.width as f32);
        let anchor_px_y = req.anchor[1].clamp(0.0, 1.0) * (sprite.height as f32);

        let sx = if req.flip_x {
            -scale * dpi
        } else {
            scale * dpi
        };
        let sy = scale * dpi;
        let tx = req.pet_pos.x * dpi - anchor_px_x * sx;
        let ty = req.pet_pos.y * dpi - anchor_px_y * sy;

        let transform = Transform::from_row(sx, 0.0, 0.0, sy, tx, ty);
        let paint = PixmapPaint {
            opacity: 1.0,
            blend_mode: tiny_skia::BlendMode::SourceOver,
            quality: match req.filter {
                FilterMode::Nearest => FilterQuality::Nearest,
                FilterMode::Bilinear => FilterQuality::Bilinear,
            },
        };
        pixmap.draw_pixmap(0, 0, sprite_ref, &paint, transform, None);

        // 3. Lightweight procedural overlay effects (Zzz, hearts, dizzy stars, paw impact, meow).
        if !req.effects.is_empty() {
            draw_effects(pixmap, &req.effects, dpi);
        }

        // 4. Fade only pet content so cursor overlays never inherit the pet's alpha.
        apply_pet_opacity(pixmap, &req.pet_opacity, dpi);

        // 5. Hotspot dot / morphed cursor silhouette drawn topmost so the pointer is never occluded.
        if let Some(cursor) = &req.cursor_overlay {
            draw_cursor(pixmap, cursor, dpi);
        }

        Ok(pixmap.as_ref())
    }

    /// Renders a live procedural 3D cat vector frame into the reusable `Pixmap`.
    pub fn render_procedural(
        &mut self,
        pose: &CatPose,
        req: &ProceduralRenderRequest,
    ) -> Result<PixmapRef<'_>, RenderError> {
        self.render_procedural_with_style(pose, req, None)
    }

    /// Renders a procedural 3D frame with an optional custom `[rig]` style.
    pub fn render_procedural_with_style(
        &mut self,
        pose: &CatPose,
        req: &ProceduralRenderRequest,
        custom_style: Option<ProceduralStyle>,
    ) -> Result<PixmapRef<'_>, RenderError> {
        let (lw, lh) = req.logical_size;
        if lw == 0 || lh == 0 || lw > MAX_LOGICAL_CANVAS_SIZE || lh > MAX_LOGICAL_CANVAS_SIZE {
            return Err(RenderError::InvalidCanvasSize(lw, lh));
        }
        if !req.dpi_scale.is_finite() || req.dpi_scale <= 0.0 || req.dpi_scale > 4.0 {
            return Err(RenderError::InvalidDpiScale(req.dpi_scale));
        }

        let phys_w = ((lw as f32) * req.dpi_scale).round().max(1.0) as u32;
        let phys_h = ((lh as f32) * req.dpi_scale).round().max(1.0) as u32;

        let needs_alloc = self
            .pixmap
            .as_ref()
            .is_none_or(|p| p.width() != phys_w || p.height() != phys_h);
        if needs_alloc {
            let pm =
                Pixmap::new(phys_w, phys_h).ok_or(RenderError::AllocationFailed(phys_w, phys_h))?;
            self.pixmap = Some(pm);
            self.reallocations += 1;
        }

        let pixmap = self.pixmap.as_mut().expect("pixmap ensured");
        pixmap.fill(Color::TRANSPARENT);

        let dpi = req.dpi_scale;
        let scale = if req.pet_scale.is_finite() && req.pet_scale > 0.0 {
            req.pet_scale
        } else {
            1.0
        };

        // 1. Expanding click ripples underneath the cat.
        for ripple in &req.click_ripples {
            draw_click_ripple(
                pixmap,
                ripple.screen_pos.x,
                ripple.screen_pos.y,
                ripple.progress,
                dpi,
            );
        }

        // 2. Real-time procedural 3D vector cat (shadow, back FX, SDF sticker + fur, stripes/coat,
        //    3D skull decals, depth-tested internal creases, front FX, optional debug bones).
        let opts = Rig3dOptions {
            x: req.pet_pos.x,
            y: req.pet_pos.y,
            scale,
            dpi_scale: dpi,
            coat: req.coat,
            outline: req.outline,
            rim: req.rim,
            shadow: req.shadow,
            fx: req.fx,
            debug_bones: req.debug_bones,
            view_bounds: Some([0.0, 0.0, lw as f32, lh as f32]),
            anim_phase: req.anim_phase,
            speed_norm: req.speed_norm,
        };
        let skel_debug = self
            .rig3d
            .draw_with_style(pixmap, pose, &opts, custom_style);
        self.last_skeleton = Some(skel_debug);

        // 3. Fade the complete cat frame before compositing cursor layers so pointers stay crisp.
        apply_pet_opacity(pixmap, &req.pet_opacity, dpi);

        // 4. Toy pointers behind/under the cat composite via DestinationOver:
        //    an opaque cat naturally occludes the toy, while a hover-faded cat reveals it crisply.
        if let Some(under_cursor) = &req.under_pet_cursor {
            const UNDER_SCRATCH_LOGICAL: f32 = 128.0;
            let scratch_phys = (UNDER_SCRATCH_LOGICAL * dpi).round().max(1.0) as u32;
            let needs_under_alloc = self
                .under_cursor_pixmap
                .as_ref()
                .is_none_or(|p| p.width() != scratch_phys || p.height() != scratch_phys);
            if needs_under_alloc {
                let pm = Pixmap::new(scratch_phys, scratch_phys)
                    .ok_or(RenderError::AllocationFailed(scratch_phys, scratch_phys))?;
                self.under_cursor_pixmap = Some(pm);
            }
            let under_pm = self
                .under_cursor_pixmap
                .as_mut()
                .expect("under_cursor_pixmap ensured");
            under_pm.fill(Color::TRANSPARENT);

            let half_l = UNDER_SCRATCH_LOGICAL * 0.5;
            let dst_x = ((under_cursor.hotspot_pos.x - half_l) * dpi).round() as i32;
            let dst_y = ((under_cursor.hotspot_pos.y - half_l) * dpi).round() as i32;
            let mut local_cursor = under_cursor.clone();
            local_cursor.hotspot_pos = Vec2::new(
                under_cursor.hotspot_pos.x - (dst_x as f32) / dpi,
                under_cursor.hotspot_pos.y - (dst_y as f32) / dpi,
            );
            draw_cursor(under_pm, &local_cursor, dpi);

            let paint = PixmapPaint {
                opacity: 1.0,
                blend_mode: tiny_skia::BlendMode::DestinationOver,
                quality: FilterQuality::Nearest,
            };
            pixmap.draw_pixmap(
                dst_x,
                dst_y,
                under_pm.as_ref(),
                &paint,
                Transform::identity(),
                None,
            );
        }

        // 5. Distant 3-ring hotspot cue dot when cat lags behind the pointer.
        if req.cursor_overlay.is_none() && req.under_pet_cursor.is_none() {
            if let Some((pos, alpha)) = req.distant_hotspot {
                draw_distant_hotspot_dot(pixmap, pos.x, pos.y, alpha, dpi);
            }
        }

        // 6. Hotspot dot / morphed cursor silhouette drawn topmost in Replace mode.
        if let Some(cursor) = &req.cursor_overlay {
            draw_cursor(pixmap, cursor, dpi);
        }

        Ok(pixmap.as_ref())
    }

    /// Renders a compact cursor-only overlay without touching the cat pixmap or allocation count.
    pub fn render_cursor_only(
        &mut self,
        logical_size: (u32, u32),
        dpi_scale: f32,
        cursor_overlay: &CursorDrawParams,
        distant_hotspot: Option<(Vec2, f32)>,
    ) -> Result<PixmapRef<'_>, RenderError> {
        let (lw, lh) = logical_size;
        if lw == 0 || lh == 0 || lw > MAX_LOGICAL_CANVAS_SIZE || lh > MAX_LOGICAL_CANVAS_SIZE {
            return Err(RenderError::InvalidCanvasSize(lw, lh));
        }
        if !dpi_scale.is_finite() || dpi_scale <= 0.0 || dpi_scale > 4.0 {
            return Err(RenderError::InvalidDpiScale(dpi_scale));
        }

        let phys_w = ((lw as f32) * dpi_scale).round().max(1.0) as u32;
        let phys_h = ((lh as f32) * dpi_scale).round().max(1.0) as u32;
        let needs_alloc = self
            .cursor_pixmap
            .as_ref()
            .is_none_or(|p| p.width() != phys_w || p.height() != phys_h);
        if needs_alloc {
            let pm =
                Pixmap::new(phys_w, phys_h).ok_or(RenderError::AllocationFailed(phys_w, phys_h))?;
            self.cursor_pixmap = Some(pm);
        }

        let pixmap = self.cursor_pixmap.as_mut().expect("cursor pixmap ensured");
        pixmap.fill(Color::TRANSPARENT);
        if !cursor_overlay.style.is_custom() {
            if let Some((pos, alpha)) = distant_hotspot {
                draw_distant_hotspot_dot(pixmap, pos.x, pos.y, alpha, dpi_scale);
            }
        }
        draw_cursor(pixmap, cursor_overlay, dpi_scale);
        Ok(pixmap.as_ref())
    }
}

fn apply_pet_opacity(pixmap: &mut Pixmap, params: &PetOpacityParams, dpi: f32) {
    let opacity = params.opacity.clamp(0.0, 1.0);
    if opacity >= 0.998 && params.spotlight.is_none() {
        return;
    }

    let width = pixmap.width() as usize;
    let height = pixmap.height() as usize;
    let inv_dpi = 1.0 / dpi;
    let data = pixmap.data_mut();
    if let Some(spotlight) = params.spotlight {
        let min_opacity = spotlight.min_opacity.clamp(0.0, 1.0);
        let inner = spotlight.inner_radius.max(0.0);
        let outer = spotlight.outer_radius.max(inner);
        let inner_sq = inner * inner;
        let outer_sq = outer * outer;
        let inv_span = if outer > inner {
            1.0 / (outer - inner)
        } else {
            0.0
        };
        for (y, row) in data.chunks_exact_mut(width * 4).take(height).enumerate() {
            let ly = (y as f32 + 0.5) * inv_dpi;
            let dy = ly - spotlight.center_local.y;
            let dy_sq = dy * dy;
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if px[3] == 0 {
                    continue;
                }
                let lx = (x as f32 + 0.5) * inv_dpi;
                let dx = lx - spotlight.center_local.x;
                let dist_sq = dx * dx + dy_sq;
                let spot_alpha = if dist_sq >= outer_sq {
                    if opacity >= 0.998 {
                        continue;
                    }
                    1.0
                } else if dist_sq <= inner_sq {
                    min_opacity
                } else {
                    let dist = dist_sq.sqrt();
                    let t = ((dist - inner) * inv_span).clamp(0.0, 1.0);
                    let smooth = t * t * (3.0 - 2.0 * t);
                    min_opacity + (1.0 - min_opacity) * smooth
                };
                scale_premultiplied_pixel(px, opacity * spot_alpha);
            }
        }
    } else {
        for px in data.as_chunks_mut::<4>().0.iter_mut() {
            if px[3] != 0 {
                scale_premultiplied_pixel(px, opacity);
            }
        }
    }
}

#[inline]
fn scale_premultiplied_pixel(px: &mut [u8], factor: f32) {
    let f = (factor.clamp(0.0, 1.0) * 256.0).round() as u32;
    let alpha = ((px[3] as u32 * f + 128) >> 8).min(255) as u8;
    let alpha_u32 = alpha as u32;
    px[0] = ((px[0] as u32 * f + 128) >> 8).min(alpha_u32) as u8;
    px[1] = ((px[1] as u32 * f + 128) >> 8).min(alpha_u32) as u8;
    px[2] = ((px[2] as u32 * f + 128) >> 8).min(alpha_u32) as u8;
    px[3] = alpha;
}

fn draw_ground_shadow(
    pixmap: &mut Pixmap,
    pet_pos: Vec2,
    pet_scale: f32,
    dpi: f32,
    shadow: &ShadowConfig,
) {
    let cx = pet_pos.x * dpi;
    let cy = (pet_pos.y + shadow.offset_y * pet_scale) * dpi;
    let base_rx = (shadow.radius_x * pet_scale * dpi).max(1.0);
    let base_ry = (shadow.radius_y * pet_scale * dpi).max(1.0);
    let base_alpha = shadow.alpha.clamp(0.0, 1.0);

    // Three concentric soft ellipses simulate a smooth feathered contact shadow cheaply on CPU.
    let layers = [(1.18_f32, 0.25_f32), (0.95, 0.42), (0.68, 0.55)];
    for (r_mul, a_mul) in layers {
        let rx = base_rx * r_mul;
        let ry = base_ry * r_mul;
        let Some(rect) = tiny_skia::Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0) else {
            continue;
        };
        let Some(path) = PathBuilder::from_oval(rect) else {
            continue;
        };
        let mut paint = Paint::default();
        paint.set_color(
            Color::from_rgba(0.04, 0.05, 0.08, base_alpha * a_mul).unwrap_or(Color::TRANSPARENT),
        );
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// Converts premultiplied RGBA8 pixels into premultiplied BGRA8 in place
/// (required by Windows `UpdateLayeredWindow` `CreateDIBSection` and macOS `kCGBitmapByteOrder32Little`).
pub fn rgba_to_bgra_in_place(bytes: &mut [u8]) {
    for px in bytes.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use petxcursor_core::config::PointerStyle;
    use petxcursor_core::cursor_morph::{CursorKind, CursorMorph};
    use petxcursor_core::pointer_physics::PointerPhysicsSnapshot;
    use petxcursor_core::state_machine::{OverlayEffect, PetAction};
    use petxcursor_core::Direction8;
    use petxcursor_pack::{
        builtin_pack, CoatPattern, EarShape, RigPreset, RigSpec, RigVoice, TailShape,
        BUILTIN_BLACK_CAT_ID,
    };

    #[test]
    fn compositor_reuses_pixmap_and_renders_valid_premultiplied_pixels() {
        let pack = builtin_pack(BUILTIN_BLACK_CAT_ID).expect("builtin black cat");
        let sampled = pack.sample_frame(PetAction::Idle, Direction8::East, false, 0.0);

        let mut compositor = Compositor::new();
        let mut morph = CursorMorph::new(5.0);
        morph.set_target(CursorKind::IBeam, None);
        morph.set_progress(0.0); // Pure dot

        let req = RenderRequest {
            logical_size: (200, 200),
            dpi_scale: 1.0,
            pet_pos: Vec2::new(100.0, 140.0),
            pet_scale: 1.0,
            flip_x: false,
            filter: FilterMode::Bilinear,
            anchor: pack.manifest.display.anchor,
            shadow: pack.manifest.display.shadow,
            pet_opacity: PetOpacityParams::default(),
            cursor_overlay: Some(CursorDrawParams {
                hotspot_pos: Vec2::new(150.0, 100.0),
                style: PointerStyle::System,
                pointer_scale: 1.0,
                dot_radius: 5.0,
                dot_rim: 2.5,
                morph_t: morph.progress(),
                shape_rows: morph.sample_rows(),
                physics: PointerPhysicsSnapshot::default(),
            }),
            effects: vec![PositionedEffect {
                origin: Vec2::new(125.0, 80.0),
                effect: OverlayEffect::SleepZzz { phase: 0.4 },
            }],
        };

        {
            let frame1 = compositor.render(sampled.frame, &req).expect("render 1");
            assert_eq!(frame1.width(), 200);
            assert_eq!(frame1.height(), 200);

            // Check premultiplied alpha invariant and non-empty coverage.
            let mut opaque_count = 0usize;
            for px in frame1.data().as_chunks::<4>().0 {
                assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
                if px[3] > 200 {
                    opaque_count += 1;
                }
            }
            assert!(
                opaque_count > 500,
                "expected substantial cat + cursor pixel coverage"
            );
        }
        assert_eq!(compositor.reallocations(), 1);

        // Second render at same size must NOT reallocate Pixmap.
        let _frame2 = compositor.render(sampled.frame, &req).expect("render 2");
        assert_eq!(compositor.reallocations(), 1);

        // Verify hotspot center (150, 100) has pure black core, and rim (156, 100) has white pixels.
        let frame3 = compositor.render(sampled.frame, &req).expect("render 3");
        let idx = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * frame3.width() + x) * 4) as usize;
            [
                frame3.data()[i],
                frame3.data()[i + 1],
                frame3.data()[i + 2],
                frame3.data()[i + 3],
            ]
        };
        let center = idx(150, 100);
        assert!(center[3] > 240 && center[0] < 30 && center[1] < 30 && center[2] < 30);
        let rim = idx(156, 100);
        assert!(rim[3] > 200 && rim[0] > 200 && rim[1] > 200 && rim[2] > 200);
    }

    #[test]
    fn rgba_to_bgra_swaps_red_and_blue_channels() {
        let mut px = [10u8, 20, 30, 255, 1, 2, 3, 128];
        rgba_to_bgra_in_place(&mut px);
        assert_eq!(px, [30, 20, 10, 255, 3, 2, 1, 128]);
    }

    fn cursor_params(hotspot_pos: Vec2) -> CursorDrawParams {
        let mut morph = CursorMorph::new(5.0);
        morph.set_target(CursorKind::IBeam, None);
        morph.set_progress(0.0);
        CursorDrawParams {
            hotspot_pos,
            style: PointerStyle::System,
            pointer_scale: 1.0,
            dot_radius: 5.0,
            dot_rim: 2.5,
            morph_t: 0.0,
            shape_rows: morph.sample_rows(),
            physics: PointerPhysicsSnapshot::default(),
        }
    }

    #[test]
    fn whole_cat_opacity_fades_pet_but_keeps_cursor_opaque() {
        let pack = builtin_pack(BUILTIN_BLACK_CAT_ID).expect("builtin black cat");
        let sampled = pack.sample_frame(PetAction::Idle, Direction8::East, false, 0.0);
        let mut compositor = Compositor::new();
        let base = RenderRequest {
            logical_size: (200, 200),
            dpi_scale: 1.0,
            pet_pos: Vec2::new(100.0, 140.0),
            pet_scale: 1.0,
            flip_x: false,
            filter: FilterMode::Bilinear,
            anchor: pack.manifest.display.anchor,
            shadow: pack.manifest.display.shadow,
            pet_opacity: PetOpacityParams::default(),
            cursor_overlay: None,
            effects: Vec::new(),
        };
        let baseline = compositor
            .render(sampled.frame, &base)
            .expect("baseline render")
            .data()
            .to_vec();

        let cursor_pos = Vec2::new(170.0, 40.0);
        let mut faded_req = base.clone();
        faded_req.pet_opacity = PetOpacityParams {
            opacity: 0.5,
            spotlight: None,
        };
        faded_req.cursor_overlay = Some(cursor_params(cursor_pos));
        let faded = compositor
            .render(sampled.frame, &faded_req)
            .expect("faded render")
            .data()
            .to_vec();

        let mut opaque_req = base.clone();
        opaque_req.cursor_overlay = Some(cursor_params(cursor_pos));
        let opaque = compositor
            .render(sampled.frame, &opaque_req)
            .expect("opaque cursor render")
            .data()
            .to_vec();

        let mut checked_cat_pixels = 0usize;
        for i in (0..baseline.len()).step_by(4) {
            let x = ((i / 4) % 200) as f32;
            let y = ((i / 4) / 200) as f32;
            let base_px = &baseline[i..i + 4];
            let fade_px = &faded[i..i + 4];
            assert!(fade_px[0] <= fade_px[3]);
            assert!(fade_px[1] <= fade_px[3]);
            assert!(fade_px[2] <= fade_px[3]);
            if base_px[3] > 0 && (x - cursor_pos.x).hypot(y - cursor_pos.y) > 20.0 {
                checked_cat_pixels += 1;
                assert!(
                    (fade_px[3] as i16 - ((base_px[3] as f32) * 0.5).round() as i16).abs() <= 1
                );
            }
        }
        assert!(
            checked_cat_pixels > 100,
            "expected substantial cat pixels to inspect"
        );

        let cursor_i = ((cursor_pos.y as usize) * 200 + cursor_pos.x as usize) * 4;
        assert!(faded[cursor_i + 3] > 240);
        assert_eq!(
            &faded[cursor_i..cursor_i + 4],
            &opaque[cursor_i..cursor_i + 4]
        );
    }

    #[test]
    fn spotlight_fade_is_strongest_at_cursor_and_opaque_beyond_outer_radius() {
        let pack = builtin_pack(BUILTIN_BLACK_CAT_ID).expect("builtin black cat");
        let sampled = pack.sample_frame(PetAction::Idle, Direction8::East, false, 0.0);
        let mut compositor = Compositor::new();
        let center = Vec2::new(100.0, 132.0);
        let base = RenderRequest {
            logical_size: (200, 200),
            dpi_scale: 1.0,
            pet_pos: Vec2::new(100.0, 140.0),
            pet_scale: 1.0,
            flip_x: false,
            filter: FilterMode::Bilinear,
            anchor: pack.manifest.display.anchor,
            shadow: pack.manifest.display.shadow,
            pet_opacity: PetOpacityParams::default(),
            cursor_overlay: None,
            effects: Vec::new(),
        };
        let baseline = compositor
            .render(sampled.frame, &base)
            .expect("baseline render")
            .data()
            .to_vec();

        let mut spot_req = base.clone();
        spot_req.pet_opacity = PetOpacityParams {
            opacity: 1.0,
            spotlight: Some(SpotlightFade {
                center_local: center,
                inner_radius: 18.0,
                outer_radius: 42.0,
                min_opacity: 0.25,
            }),
        };
        let faded = compositor
            .render(sampled.frame, &spot_req)
            .expect("spotlight render")
            .data()
            .to_vec();

        let mut checked_near = false;
        let mut checked_far = false;
        for i in (0..baseline.len()).step_by(4) {
            let base_px = &baseline[i..i + 4];
            let fade_px = &faded[i..i + 4];
            assert!(fade_px[0] <= fade_px[3]);
            assert!(fade_px[1] <= fade_px[3]);
            assert!(fade_px[2] <= fade_px[3]);
            if base_px[3] < 150 {
                continue;
            }
            let x = ((i / 4) % 200) as f32 + 0.5;
            let y = ((i / 4) / 200) as f32 + 0.5;
            let dist = (x - center.x).hypot(y - center.y);
            if dist <= 10.0 {
                checked_near = true;
                let expected = ((base_px[3] as f32) * 0.25).round() as u8;
                assert!(
                    (fade_px[3] as i16 - expected as i16).abs() <= 2,
                    "near pixel alpha {} expected about {}",
                    fade_px[3],
                    expected
                );
            } else if dist >= 48.0 {
                checked_far = true;
                assert_eq!(fade_px, base_px);
            }
        }
        assert!(
            checked_near,
            "expected an opaque cat pixel near the spotlight"
        );
        assert!(
            checked_far,
            "expected an opaque cat pixel outside the spotlight"
        );
    }

    #[test]
    fn cursor_only_render_is_crisp_without_reallocating_cat_pixmap() {
        let pack = builtin_pack(BUILTIN_BLACK_CAT_ID).expect("builtin black cat");
        let sampled = pack.sample_frame(PetAction::Idle, Direction8::East, false, 0.0);
        let mut compositor = Compositor::new();
        let req = RenderRequest {
            logical_size: (200, 200),
            dpi_scale: 1.0,
            pet_pos: Vec2::new(100.0, 140.0),
            pet_scale: 1.0,
            flip_x: false,
            filter: FilterMode::Bilinear,
            anchor: pack.manifest.display.anchor,
            shadow: pack.manifest.display.shadow,
            pet_opacity: PetOpacityParams::default(),
            cursor_overlay: None,
            effects: Vec::new(),
        };
        let first_cat = compositor
            .render(sampled.frame, &req)
            .expect("first cat render")
            .data()
            .to_vec();
        assert_eq!(compositor.reallocations(), 1);

        let cursor = cursor_params(Vec2::new(48.0, 48.0));
        let cursor_frame = compositor
            .render_cursor_only((96, 96), 1.0, &cursor, Some((Vec2::new(48.0, 48.0), 0.8)))
            .expect("cursor-only render");
        assert_eq!((cursor_frame.width(), cursor_frame.height()), (96, 96));
        let center_i = (48 * 96 + 48) * 4;
        assert!(cursor_frame.data()[center_i + 3] > 240);
        assert_eq!(compositor.reallocations(), 1);

        let second_cat = compositor
            .render(sampled.frame, &req)
            .expect("second cat render")
            .data()
            .to_vec();
        assert_eq!(compositor.reallocations(), 1);
        assert_eq!(first_cat, second_cat);
    }

    #[test]
    fn custom_cursor_only_render_suppresses_distant_hotspot_ghost() {
        let mut compositor = Compositor::new();
        let distant = Some((Vec2::new(80.0, 20.0), 1.0));
        let alpha_around_distant = |frame: &PixmapRef<'_>| -> u8 {
            let mut max_alpha = 0;
            for y in 18..23 {
                for x in 78..83 {
                    max_alpha =
                        max_alpha.max(frame.pixels()[(y * frame.width() + x) as usize].alpha());
                }
            }
            max_alpha
        };

        let system = cursor_params(Vec2::new(48.0, 48.0));
        let system_alpha = {
            let frame = compositor
                .render_cursor_only((96, 96), 1.0, &system, distant)
                .expect("system cursor-only");
            alpha_around_distant(&frame)
        };
        assert!(system_alpha > 0);

        let mut custom = cursor_params(Vec2::new(48.0, 48.0));
        custom.style = PointerStyle::SoftDot;
        let custom_alpha = {
            let frame = compositor
                .render_cursor_only((96, 96), 1.0, &custom, distant)
                .expect("custom cursor-only");
            alpha_around_distant(&frame)
        };
        assert_eq!(custom_alpha, 0);
    }

    #[test]
    fn procedural_3d_renderer_covers_all_coats_and_reuses_buffers() {
        use petxcursor_core::clips::{eval_clip, ClipId, DEFAULT_PAW_YAW};

        let mut compositor = Compositor::new();
        for coat in [
            ProceduralCoat::Black,
            ProceduralCoat::Orange,
            ProceduralCoat::Tuxedo,
            ProceduralCoat::Calico,
            ProceduralCoat::ShibaYellow,
            ProceduralCoat::ShibaBlack,
        ] {
            let mut pose = eval_clip(ClipId::Meow, 0.45, DEFAULT_PAW_YAW);
            pose.root.yaw = DEFAULT_PAW_YAW;
            let req = ProceduralRenderRequest {
                logical_size: (240, 240),
                dpi_scale: 1.0,
                pet_pos: Vec2::new(120.0, 155.0),
                pet_scale: 1.0,
                coat,
                outline: true,
                rim: true,
                shadow: true,
                fx: true,
                debug_bones: coat == ProceduralCoat::Black,
                pet_opacity: PetOpacityParams::default(),
                under_pet_cursor: None,
                cursor_overlay: None,
                distant_hotspot: Some((Vec2::new(190.0, 140.0), 0.8)),
                click_ripples: vec![ClickRipple {
                    screen_pos: Vec2::new(165.0, 155.0),
                    progress: 0.3,
                }],
                anim_phase: 0.0,
                speed_norm: 0.0,
            };
            let frame = compositor
                .render_procedural(&pose, &req)
                .expect("procedural render");
            let mut opaque = 0usize;
            for px in frame.data().as_chunks::<4>().0 {
                assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
                if px[3] > 200 {
                    opaque += 1;
                }
            }
            assert!(
                opaque > 1500,
                "expected substantial 3D procedural cat pixels for {:?}, got {}",
                coat,
                opaque
            );
            assert!(compositor.last_skeleton().is_some());
        }
        assert_eq!(
            compositor.reallocations(),
            1,
            "pixmap must not reallocate across frames"
        );
    }

    #[test]
    fn under_pet_cursor_is_occluded_by_cat_while_cursor_overlay_stays_topmost() {
        use petxcursor_core::clips::{eval_clip, ClipId};

        let mut compositor = Compositor::new();
        let mut pose = eval_clip(ClipId::Idle, 0.0, -0.35);
        pose.root.yaw = -0.35;
        let base_req = ProceduralRenderRequest {
            logical_size: (240, 240),
            dpi_scale: 1.0,
            pet_pos: Vec2::new(120.0, 155.0),
            pet_scale: 1.0,
            coat: ProceduralCoat::Orange,
            outline: true,
            rim: true,
            shadow: true,
            fx: true,
            debug_bones: false,
            pet_opacity: PetOpacityParams::default(),
            under_pet_cursor: None,
            cursor_overlay: None,
            distant_hotspot: None,
            click_ripples: Vec::new(),
            anim_phase: 0.0,
            speed_norm: 0.0,
        };
        let baseline = compositor
            .render_procedural(&pose, &base_req)
            .expect("baseline procedural render")
            .data()
            .to_vec();

        let mut solid_overlap = None;
        'search: for y in 60..180 {
            for x in 60..180 {
                let solid = (y - 2..=y + 2)
                    .all(|yy| (x - 2..=x + 2).all(|xx| baseline[(yy * 240 + xx) * 4 + 3] == 255));
                if solid {
                    solid_overlap = Some((x, y));
                    break 'search;
                }
            }
        }
        let (cx, cy) = solid_overlap.expect("expected a solid opaque cat interior pixel");
        let hotspot = Vec2::new(cx as f32 + 0.5, cy as f32 + 0.5);
        let cursor = CursorDrawParams {
            hotspot_pos: hotspot,
            style: PointerStyle::LaserDot,
            pointer_scale: 1.0,
            dot_radius: 5.0,
            dot_rim: 2.5,
            morph_t: 0.0,
            shape_rows: Vec::new(),
            physics: PointerPhysicsSnapshot::default(),
        };

        let mut under_req = base_req.clone();
        under_req.under_pet_cursor = Some(cursor.clone());
        let under = compositor
            .render_procedural(&pose, &under_req)
            .expect("under-pet procedural render")
            .data()
            .to_vec();

        let mut overlay_req = base_req.clone();
        overlay_req.cursor_overlay = Some(cursor);
        let overlay = compositor
            .render_procedural(&pose, &overlay_req)
            .expect("overlay procedural render")
            .data()
            .to_vec();

        let i = (cy * 240 + cx) * 4;
        assert_eq!(&baseline[i..i + 4], &under[i..i + 4]);
        assert_ne!(
            &baseline[i..i + 4],
            &overlay[i..i + 4],
            "cursor_overlay must draw on top of the opaque cat"
        );
        assert!(
            under != baseline,
            "under-pet cursor should remain visible outside the cat silhouette"
        );
    }

    fn custom_procedural_req(
        logical_size: (u32, u32),
        pet_pos: Vec2,
        pet_scale: f32,
        fx: bool,
    ) -> ProceduralRenderRequest {
        ProceduralRenderRequest {
            logical_size,
            dpi_scale: 1.0,
            pet_pos,
            pet_scale,
            coat: ProceduralCoat::Black,
            outline: true,
            rim: true,
            shadow: true,
            fx,
            debug_bones: false,
            pet_opacity: PetOpacityParams::default(),
            under_pet_cursor: None,
            cursor_overlay: None,
            distant_hotspot: None,
            click_ripples: Vec::new(),
            anim_phase: 0.0,
            speed_norm: 0.0,
        }
    }

    fn assert_valid_premul(frame: &PixmapRef<'_>, min_visible: usize) -> usize {
        let mut visible = 0usize;
        for px in frame.data().as_chunks::<4>().0 {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
            if px[3] > 32 {
                visible += 1;
            }
        }
        assert!(
            visible >= min_visible,
            "expected at least {min_visible} visible pixels, got {visible}"
        );
        visible
    }

    fn hamster_style(blush: Option<&str>) -> ProceduralStyle {
        ProceduralStyle::from_rig_spec(&RigSpec {
            preset: RigPreset::Hamster,
            voice: Some(RigVoice::Squeak),
            ear_shape: Some(EarShape::Round),
            tail_shape: Some(TailShape::Pom),
            cheek_blush: blush.map(str::to_string),
            ..RigSpec::default()
        })
    }

    #[test]
    fn custom_rig_renders_hamster_round_pom_blush_and_squeak_bubble_cleanly() {
        use petxcursor_core::clips::{eval_clip, ClipId, DEFAULT_PAW_YAW};

        let style = hamster_style(Some("#F2A6A0"));
        let mut pose = eval_clip(ClipId::Meow, 0.45, DEFAULT_PAW_YAW);
        pose.root.yaw = DEFAULT_PAW_YAW;
        pose.fx.meow = 1.0;
        pose.fx.loud = 0.9;
        pose.fx.boil = 0.35;
        pose.fx.phase = 0.4;

        let mut compositor = Compositor::new();
        let with_fx = custom_procedural_req((300, 300), Vec2::new(150.0, 205.0), 1.35, true);
        let frame = compositor
            .render_procedural_with_style(&pose, &with_fx, Some(style.clone()))
            .expect("custom hamster render");
        assert_valid_premul(&frame, 2_000);
        let with_fx_pixels = frame.data().to_vec();
        assert!(compositor.last_skeleton().is_some());

        let no_fx = custom_procedural_req((300, 300), Vec2::new(150.0, 205.0), 1.35, false);
        let baseline = compositor
            .render_procedural_with_style(&pose, &no_fx, Some(style.clone()))
            .expect("custom hamster baseline render");
        let baseline_pixels = baseline.data().to_vec();
        let mut bubble_pixels = 0usize;
        for y in 0..130usize {
            for x in 0..300usize {
                let i = (y * 300 + x) * 4;
                if with_fx_pixels[i..i + 4] != baseline_pixels[i..i + 4]
                    && with_fx_pixels[i + 3] > 8
                {
                    bubble_pixels += 1;
                }
            }
        }
        assert!(
            bubble_pixels > 250,
            "expected a visible SQUEAK speech cloud, changed pixels={bubble_pixels}"
        );

        let mut no_blush_style = style;
        no_blush_style.cheek_blush = None;
        let no_blush_data = compositor
            .render_procedural_with_style(&pose, &no_fx, Some(no_blush_style))
            .expect("custom hamster without blush")
            .data()
            .to_vec();
        let blush_pixels = baseline_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(no_blush_data.as_chunks::<4>().0.iter())
            .filter(|(with_blush, without_blush)| with_blush != without_blush)
            .count();
        assert!(
            blush_pixels > 20,
            "expected cheek blush to change visible pixels, changed={blush_pixels}"
        );
    }

    #[test]
    fn custom_rig_long_ears_and_hidden_tail_render_in_direct_renderer() {
        use petxcursor_core::clips::{eval_clip, ClipId, DEFAULT_PAW_YAW};

        let style = ProceduralStyle::from_rig_spec(&RigSpec {
            preset: RigPreset::Cat,
            voice: Some(RigVoice::Cat),
            ear_shape: Some(EarShape::Long),
            ear_height: Some(32.0),
            tail_shape: Some(TailShape::None),
            tail_len: Some(0.0),
            pattern: Some(CoatPattern::Solid),
            cheek_blush: Some("#F2A6A0".to_string()),
            ..RigSpec::default()
        });
        let mut pose = eval_clip(ClipId::Sit, 0.25, DEFAULT_PAW_YAW);
        pose.root.yaw = DEFAULT_PAW_YAW;
        let opts = Rig3dOptions {
            x: 130.0,
            y: 195.0,
            scale: 1.2,
            dpi_scale: 1.0,
            coat: ProceduralCoat::Black,
            outline: true,
            rim: true,
            shadow: true,
            fx: true,
            debug_bones: false,
            view_bounds: Some([0.0, 0.0, 260.0, 260.0]),
            ..Rig3dOptions::default()
        };
        let mut pm = Pixmap::new(260, 260).expect("pixmap");
        let mut renderer = Rig3dRenderer::new();
        let debug = renderer.draw_with_style(&mut pm, &pose, &opts, Some(style));
        assert_eq!(debug.tail.len(), 14);
        assert_valid_premul(&pm.as_ref(), 1_500);
    }

    #[test]
    #[ignore]
    fn bench_procedural_coats_frame_time() {
        use petxcursor_core::clips::{eval_clip, ClipId, DEFAULT_PAW_YAW};
        use std::time::Instant;

        const FRAMES: usize = 60;
        const WARMUP_FRAMES: usize = 3;

        struct Scenario {
            name: &'static str,
            logical_size: (u32, u32),
            dpi: f32,
            pet_pos: Vec2,
            pet_scale: f32,
            spotlight: Option<SpotlightFade>,
        }

        let scenarios = [
            Scenario {
                name: "desktop-retina",
                logical_size: (256, 256),
                dpi: 2.0,
                pet_pos: Vec2::new(128.0, 170.0),
                pet_scale: 1.0,
                spotlight: None,
            },
            Scenario {
                name: "desktop-retina-spotlight",
                logical_size: (256, 256),
                dpi: 2.0,
                pet_pos: Vec2::new(128.0, 170.0),
                pet_scale: 1.0,
                spotlight: Some(SpotlightFade {
                    center_local: Vec2::new(150.0, 145.0),
                    inner_radius: 28.0,
                    outer_radius: 86.0,
                    min_opacity: 0.25,
                }),
            },
            Scenario {
                name: "settings-preview",
                logical_size: (440, 340),
                dpi: 2.0,
                pet_pos: Vec2::new(220.0, 246.5),
                pet_scale: 2.15,
                spotlight: None,
            },
        ];
        let coats = [
            ProceduralCoat::Black,
            ProceduralCoat::Orange,
            ProceduralCoat::Tuxedo,
            ProceduralCoat::Calico,
            ProceduralCoat::ShibaYellow,
            ProceduralCoat::ShibaBlack,
        ];
        let walk_duration = ClipId::Walk.spec().duration;

        for scenario in &scenarios {
            println!(
                "\n[{}] logical={}x{} dpi={:.1} scale={:.2} spotlight={}",
                scenario.name,
                scenario.logical_size.0,
                scenario.logical_size.1,
                scenario.dpi,
                scenario.pet_scale,
                scenario.spotlight.is_some(),
            );
            for coat in coats {
                let mut compositor = Compositor::new();
                let req = ProceduralRenderRequest {
                    logical_size: scenario.logical_size,
                    dpi_scale: scenario.dpi,
                    pet_pos: scenario.pet_pos,
                    pet_scale: scenario.pet_scale,
                    coat,
                    outline: true,
                    rim: true,
                    shadow: true,
                    fx: true,
                    debug_bones: false,
                    pet_opacity: PetOpacityParams {
                        opacity: 1.0,
                        spotlight: scenario.spotlight,
                    },
                    under_pet_cursor: None,
                    cursor_overlay: None,
                    distant_hotspot: None,
                    click_ripples: Vec::new(),
                    anim_phase: 0.0,
                    speed_norm: 0.0,
                };
                let pose_at = |frame: usize| {
                    let phase = ((frame as f64 / 60.0) % walk_duration) / walk_duration;
                    let mut pose = eval_clip(ClipId::Walk, phase, DEFAULT_PAW_YAW);
                    pose.root.yaw = DEFAULT_PAW_YAW;
                    pose
                };
                for frame in 0..WARMUP_FRAMES {
                    let pose = pose_at(frame);
                    let rendered = compositor
                        .render_procedural(&pose, &req)
                        .expect("warmup procedural render");
                    std::hint::black_box(rendered.data()[0]);
                }

                let mut frame_times_ms = Vec::with_capacity(FRAMES);
                for frame in 0..FRAMES {
                    let pose = pose_at(frame);
                    let started = Instant::now();
                    let rendered = compositor
                        .render_procedural(&pose, &req)
                        .expect("benchmark procedural render");
                    frame_times_ms.push(started.elapsed().as_secs_f64() * 1000.0);
                    std::hint::black_box(rendered.data()[0]);
                }
                frame_times_ms.sort_by(f64::total_cmp);
                let avg_ms = frame_times_ms.iter().sum::<f64>() / FRAMES as f64;
                let p95_idx = ((FRAMES as f64 * 0.95).ceil() as usize)
                    .saturating_sub(1)
                    .min(FRAMES - 1);
                let p95_ms = frame_times_ms[p95_idx];
                println!("  {coat:?}: avg {avg_ms:.3} ms, p95 {p95_ms:.3} ms ({FRAMES} frames)");
            }
        }
    }
}
