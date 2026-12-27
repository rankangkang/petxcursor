use crate::cursor_draw::{draw_cursor, CursorDrawParams};
use crate::effects::{draw_effects, PositionedEffect};
use crate::rig3d::{
    draw_click_ripple, draw_distant_hotspot_dot, ProceduralCoat, Rig3dOptions, Rig3dRenderer,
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
    /// When `true`, Shiba bark speech bubble uses `"汪!"` instead of `"WOOF!"`.
    pub bubble_zh: bool,
    /// Optional hotspot cursor overlay in Replace mode.
    pub cursor_overlay: Option<CursorDrawParams>,
    /// Optional distant 3-ring hotspot cue dot `(logical_pos, alpha)` when cat lags cursor.
    pub distant_hotspot: Option<(Vec2, f32)>,
    /// Expanding click ripples already translated into local canvas logical coordinates.
    pub click_ripples: Vec<ClickRipple>,
}

/// Pure-CPU local canvas compositor backed by a single reusable `tiny_skia::Pixmap`
/// and a pre-allocated `Rig3dRenderer` for built-in procedural cats.
pub struct Compositor {
    pixmap: Option<Pixmap>,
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

        // 4. Hotspot dot / morphed cursor silhouette drawn topmost so the pointer is never occluded.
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
            bubble_zh: req.bubble_zh,
            view_bounds: Some([0.0, 0.0, lw as f32, lh as f32]),
        };
        let skel_debug = self.rig3d.draw(pixmap, pose, &opts);
        self.last_skeleton = Some(skel_debug);

        // 3. Distant 3-ring hotspot cue dot when cat lags behind the pointer.
        if let Some((pos, alpha)) = req.distant_hotspot {
            draw_distant_hotspot_dot(pixmap, pos.x, pos.y, alpha, dpi);
        }

        // 4. Hotspot dot / morphed cursor silhouette drawn topmost in Replace mode.
        if let Some(cursor) = &req.cursor_overlay {
            draw_cursor(pixmap, cursor, dpi);
        }

        Ok(pixmap.as_ref())
    }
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
    use petxcursor_core::cursor_morph::{CursorKind, CursorMorph};
    use petxcursor_core::state_machine::{OverlayEffect, PetAction};
    use petxcursor_core::Direction8;
    use petxcursor_pack::{builtin_pack, BUILTIN_BLACK_CAT_ID};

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
            cursor_overlay: Some(CursorDrawParams {
                hotspot_pos: Vec2::new(150.0, 100.0),
                dot_radius: 5.0,
                dot_rim: 2.5,
                morph_t: morph.progress(),
                shape_rows: morph.sample_rows(),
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

    #[test]
    fn procedural_3d_renderer_covers_all_coats_and_reuses_buffers() {
        use petxcursor_core::clips::{eval_clip, ClipId, DEFAULT_PAW_YAW};

        let mut compositor = Compositor::new();
        for coat in [
            ProceduralCoat::Black,
            ProceduralCoat::Orange,
            ProceduralCoat::Tuxedo,
            ProceduralCoat::Calico,
            ProceduralCoat::Pidan,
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
                bubble_zh: coat == ProceduralCoat::Pidan,
                cursor_overlay: None,
                distant_hotspot: Some((Vec2::new(190.0, 140.0), 0.8)),
                click_ripples: vec![ClickRipple {
                    screen_pos: Vec2::new(165.0, 155.0),
                    progress: 0.3,
                }],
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
}
