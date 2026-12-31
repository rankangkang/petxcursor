//! Shared studio app-icon renderer producing the warm minimalist squircle badge
//! (`#F6F6F3` -> `#E6E6E2` + tilted turntable disc) with either a 3D procedural
//! built-in pet (`Rig3dRenderer`) or any custom `PetPack v1` sprite/icon frame.

use petxcursor_core::clips::{eval_clip_for_rig_shape, ClipId};
use petxcursor_core::state_machine::PetAction;
use petxcursor_pack::{LoadedPetPack, SpriteFrame};
use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap,
    PixmapPaint, PixmapRef, Point, Rect, SpreadMode, Transform,
};

use crate::{ProceduralCoat, ProceduralStyle, Rig3dOptions, Rig3dRenderer};

/// Renders the studio squircle badge background and soft 22° turntable floor disc.
fn new_studio_badge_pixmap(size: u32) -> Option<Pixmap> {
    let size = size.clamp(16, 1024);
    let mut pm = Pixmap::new(size, size)?;
    let s = size as f32;

    // Warm minimalist studio squircle badge (`#F6F6F3` -> `#E6E6E2`).
    let pad = s * 0.08;
    let inner = s - pad * 2.0;
    let radius = inner * 0.225;
    let k = radius * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(pad + radius, pad);
    pb.line_to(pad + inner - radius, pad);
    pb.cubic_to(
        pad + inner - radius + k,
        pad,
        pad + inner,
        pad + radius - k,
        pad + inner,
        pad + radius,
    );
    pb.line_to(pad + inner, pad + inner - radius);
    pb.cubic_to(
        pad + inner,
        pad + inner - radius + k,
        pad + inner - radius + k,
        pad + inner,
        pad + inner - radius,
        pad + inner,
    );
    pb.line_to(pad + radius, pad + inner);
    pb.cubic_to(
        pad + radius - k,
        pad + inner,
        pad,
        pad + inner - radius + k,
        pad,
        pad + inner - radius,
    );
    pb.line_to(pad, pad + radius);
    pb.cubic_to(
        pad,
        pad + radius - k,
        pad + radius - k,
        pad,
        pad + radius,
        pad,
    );
    pb.close();

    if let Some(badge) = pb.finish() {
        let bg_paint = Paint {
            anti_alias: true,
            shader: LinearGradient::new(
                Point::from_xy(0.0, pad),
                Point::from_xy(s, s - pad),
                vec![
                    GradientStop::new(0.0, Color::from_rgba8(0xF6, 0xF6, 0xF3, 255)),
                    GradientStop::new(1.0, Color::from_rgba8(0xE6, 0xE6, 0xE2, 255)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            )?,
            ..Paint::default()
        };
        pm.fill_path(
            &badge,
            &bg_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // Soft 22° turntable floor disc (`#DDDDD9`) beneath the pet.
    if let Some(oval_rect) = Rect::from_xywh(s * 0.20, s * 0.68, s * 0.60, s * 0.16) {
        if let Some(oval) = PathBuilder::from_oval(oval_rect) {
            let mut disc_paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            disc_paint.set_color(Color::from_rgba8(0xDD, 0xDD, 0xD9, 255));
            pm.fill_path(
                &oval,
                &disc_paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    Some(pm)
}

/// Renders the studio app icon `Pixmap` for a built-in 3D procedural pet coat.
pub fn render_studio_app_icon_pixmap(coat: ProceduralCoat, size: u32) -> Option<Pixmap> {
    render_studio_style_app_icon_pixmap(ProceduralStyle::from_coat(coat), size)
}

/// Renders the studio app icon `Pixmap` for any data-driven procedural style.
pub fn render_studio_style_app_icon_pixmap(style: ProceduralStyle, size: u32) -> Option<Pixmap> {
    let size = size.clamp(16, 1024);
    let mut pm = new_studio_badge_pixmap(size)?;
    let s = size as f32;

    let mut pose = eval_clip_for_rig_shape(
        style.profile.archetype,
        style.profile.walk_stance,
        style.profile.torso_shape,
        ClipId::Sit,
        0.0,
        -0.55,
    );
    pose.root.yaw = -0.55;
    let mut rig = Rig3dRenderer::new();
    let opts = Rig3dOptions {
        x: s * 0.51,
        y: s * 0.77,
        scale: s / 145.0,
        dpi_scale: 1.0,
        coat: ProceduralCoat::Black,
        outline: true,
        rim: true,
        shadow: true,
        fx: false,
        debug_bones: false,
        view_bounds: Some([0.0, 0.0, s, s]),
        ..Rig3dOptions::default()
    };
    let _ = rig.draw_with_style(&mut pm, &pose, &opts, Some(style));
    Some(pm)
}

/// Renders the studio app icon `Pixmap` for any pet pack:
/// - Built-in procedural packs use the full-resolution 3D vector `Rig3dRenderer`.
/// - Custom sprite packs cleanly aspect-fit their `icon` (or first `idle` frame) onto the studio badge.
pub fn render_pack_app_icon_pixmap(pack: &LoadedPetPack, size: u32) -> Option<Pixmap> {
    if let Some(style) = ProceduralStyle::from_pack(pack) {
        return render_studio_style_app_icon_pixmap(style, size);
    }
    let frame = pack.icon.as_ref().or_else(|| {
        pack.clips
            .get(&PetAction::Idle)
            .and_then(|c| c.rows.first())
            .and_then(|r| r.first())
    })?;
    render_sprite_app_icon_pixmap(frame, size)
}

/// Renders a custom premultiplied sprite frame centered on the studio squircle badge.
pub fn render_sprite_app_icon_pixmap(frame: &SpriteFrame, size: u32) -> Option<Pixmap> {
    if frame.width == 0 || frame.height == 0 {
        return None;
    }
    let expected = (frame.width as usize)
        .checked_mul(frame.height as usize)?
        .checked_mul(4)?;
    if frame.premul_rgba.len() != expected {
        return None;
    }

    let size = size.clamp(16, 1024);
    let mut pm = new_studio_badge_pixmap(size)?;
    let s = size as f32;

    let src = PixmapRef::from_bytes(&frame.premul_rgba, frame.width, frame.height)?;
    let max_dim = s * 0.68;
    let scale = (max_dim / frame.width as f32).min(max_dim / frame.height as f32);
    let draw_w = frame.width as f32 * scale;
    let draw_h = frame.height as f32 * scale;
    let tx = (s - draw_w) * 0.5;
    let ty = s * 0.77 - draw_h * 0.90;

    let paint = PixmapPaint {
        quality: FilterQuality::Bicubic,
        ..PixmapPaint::default()
    };
    let transform = Transform::from_scale(scale, scale).post_translate(tx, ty);
    pm.draw_pixmap(0, 0, src, &paint, transform, None);
    Some(pm)
}

fn resolve_builtin_style(pack_id: &str) -> Option<ProceduralStyle> {
    if let Some(coat) = ProceduralCoat::from_pack_id(pack_id) {
        return Some(ProceduralStyle::from_coat(coat));
    }
    let pack = petxcursor_pack::builtin_pack_light(pack_id)?;
    ProceduralStyle::from_pack(&pack)
}

/// Encodes the studio app icon for a built-in pack ID as PNG bytes.
pub fn render_studio_app_icon_png(pack_id: &str, size: u32) -> Option<Vec<u8>> {
    let style = resolve_builtin_style(pack_id)?;
    render_studio_style_app_icon_pixmap(style, size)?
        .encode_png()
        .ok()
}

/// Encodes the studio app icon for any loaded pet pack (built-in or custom) as PNG bytes.
pub fn render_pack_app_icon_png(pack: &LoadedPetPack, size: u32) -> Option<Vec<u8>> {
    render_pack_app_icon_pixmap(pack, size)?.encode_png().ok()
}

/// Encodes a multi-size Windows `.ico` file (16, 32, 48, 256 px PNG entries) for a built-in pack ID.
pub fn render_studio_app_icon_ico(pack_id: &str) -> Option<Vec<u8>> {
    let style = resolve_builtin_style(pack_id)?;
    encode_ico_from_renderer(|sz| {
        render_studio_style_app_icon_pixmap(style.clone(), sz)?
            .encode_png()
            .ok()
    })
}

/// Encodes a multi-size Windows `.ico` file (16, 32, 48, 256 px PNG entries) for any loaded pet pack.
pub fn render_pack_app_icon_ico(pack: &LoadedPetPack) -> Option<Vec<u8>> {
    encode_ico_from_renderer(|sz| render_pack_app_icon_png(pack, sz))
}

fn encode_ico_from_renderer(mut render_png: impl FnMut(u32) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    const SIZES: [u32; 4] = [16, 32, 48, 256];
    let mut pngs = Vec::with_capacity(SIZES.len());
    for &sz in &SIZES {
        pngs.push((sz, render_png(sz)?));
    }

    let count = pngs.len() as u16;
    let header_len = 6usize + (pngs.len() * 16);
    let total_payload: usize = pngs.iter().map(|(_, b)| b.len()).sum();
    let mut out = Vec::with_capacity(header_len + total_payload);

    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for &(sz, ref bytes) in &pngs {
        let dim_byte = if sz >= 256 { 0u8 } else { sz as u8 };
        out.push(dim_byte);
        out.push(dim_byte);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset = offset.checked_add(bytes.len() as u32)?;
    }
    for (_, bytes) in pngs {
        out.extend_from_slice(&bytes);
    }
    Some(out)
}

/// Renders a crisp, anti-aliased paw-print silhouette centered on a transparent square `Pixmap`.
/// Used for both the macOS menu bar / system tray template icon and the Settings header logo mark.
pub fn render_paw_mark_pixmap(size: u32, color: [u8; 4]) -> Option<Pixmap> {
    let size = size.clamp(16, 512);
    let mut pm = Pixmap::new(size, size)?;
    let s = size as f32 / 100.0;

    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(color[0], color[1], color[2], color[3]));
    paint.anti_alias = true;

    // Four arched toe beans tilted outward for a soft, organic paw silhouette.
    let toes: [(f32, f32, f32, f32, f32); 4] = [
        (18.0, 46.5, 8.6, 12.0, -28.0),
        (36.8, 25.5, 9.3, 13.0, -10.0),
        (63.2, 25.5, 9.3, 13.0, 10.0),
        (82.0, 46.5, 8.6, 12.0, 28.0),
    ];
    for (cx, cy, rx, ry, deg) in toes {
        if let Some(rect) = Rect::from_xywh(-rx, -ry, rx * 2.0, ry * 2.0) {
            if let Some(oval) = PathBuilder::from_oval(rect) {
                let tf = Transform::from_rotate(deg)
                    .post_translate(cx, cy)
                    .post_scale(s, s);
                pm.fill_path(&oval, &paint, FillRule::Winding, tf, None);
            }
        }
    }

    // Soft plump metacarpal palm pad with a gentle lower curve.
    let mut pb = PathBuilder::new();
    pb.move_to(50.0, 45.0);
    pb.cubic_to(61.0, 45.0, 69.0, 55.0, 74.5, 67.5);
    pb.cubic_to(79.0, 78.0, 73.5, 87.5, 62.0, 87.0);
    pb.cubic_to(56.5, 86.7, 53.0, 82.0, 50.0, 82.0);
    pb.cubic_to(47.0, 82.0, 43.5, 86.7, 38.0, 87.0);
    pb.cubic_to(26.5, 87.5, 21.0, 78.0, 25.5, 67.5);
    pb.cubic_to(31.0, 55.0, 39.0, 45.0, 50.0, 45.0);
    pb.close();
    if let Some(pad) = pb.finish() {
        pm.fill_path(
            &pad,
            &paint,
            FillRule::Winding,
            Transform::from_scale(s, s),
            None,
        );
    }

    Some(pm)
}

/// Converts a premultiplied-alpha RGBA8 `tiny_skia::Pixmap` to straight RGBA8 bytes
/// suitable for `egui::IconData` and `tray_icon::Icon::from_rgba`.
pub fn pixmap_to_straight_rgba(pm: &Pixmap) -> Vec<u8> {
    let mut straight = vec![0u8; pm.data().len()];
    for (s, d) in pm
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(straight.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = s[3];
        if a == 0 {
            d.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            d.copy_from_slice(s);
        } else {
            let af = a as f32 / 255.0;
            d[0] = ((s[0] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            d[1] = ((s[1] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            d[2] = ((s[2] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            d[3] = a;
        }
    }
    straight
}

#[cfg(test)]
mod tests {
    use super::*;
    use petxcursor_pack::{
        builtin_pack_ids, builtin_pack_light, LoadedPetPack, RigPreset, RigSpec,
        BUILTIN_BLACK_CAT_ID,
    };
    use std::collections::BTreeMap;

    #[test]
    fn renders_valid_png_and_ico_for_all_builtin_pets() {
        for id in builtin_pack_ids() {
            let png = render_studio_app_icon_png(id, 64).expect("png");
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "valid png for {id}");
            let ico = render_studio_app_icon_ico(id).expect("ico");
            assert_eq!(&ico[0..4], &[0, 0, 1, 0], "valid ico header for {id}");
        }
    }

    #[test]
    fn renders_custom_sprite_frame_on_studio_badge() {
        let mut pixels = vec![0u8; 4 * 4 * 4];
        for px in pixels.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[230, 120, 40, 255]);
        }
        let frame = SpriteFrame::from_premul(4, 4, pixels);
        let pm = render_sprite_app_icon_pixmap(&frame, 64).expect("custom badge");
        let straight = pixmap_to_straight_rgba(&pm);
        assert_eq!(straight.len(), 64 * 64 * 4);
        assert!(pm.encode_png().expect("encode").starts_with(b"\x89PNG"));
    }

    #[test]
    fn renders_crisp_paw_mark_with_transparent_margin() {
        let pm = render_paw_mark_pixmap(36, [20, 20, 24, 255]).expect("paw pixmap");
        assert_eq!(pm.width(), 36);
        assert_eq!(pm.height(), 36);
        let data = pm.data();
        // Corners remain transparent; center palm pad is solid.
        assert_eq!(data[3], 0);
        let center_idx = ((24 * 36) + 18) * 4 + 3;
        assert_eq!(data[center_idx], 255);
    }

    #[test]
    fn custom_rig_pack_renders_as_full_resolution_studio_icon() {
        let spec = RigSpec {
            preset: RigPreset::Hamster,
            cheek_blush: Some("#F2A6A0".to_string()),
            ..RigSpec::default()
        };
        let mut manifest = builtin_pack_light(BUILTIN_BLACK_CAT_ID)
            .expect("builtin manifest")
            .manifest;
        manifest.meta.id = "custom-golden-hamster".to_string();
        manifest.rig = Some(spec.clone());
        manifest.sheets.clear();
        manifest.animations.clear();
        let pack = LoadedPetPack {
            manifest,
            clips: BTreeMap::new(),
            icon: None,
            total_pixels: 0,
            source_path: None,
        };

        let pm = render_pack_app_icon_pixmap(&pack, 128).expect("custom rig icon");
        let direct =
            render_studio_style_app_icon_pixmap(ProceduralStyle::from_rig_spec(&spec), 128)
                .expect("direct styled icon");
        assert_eq!(pm.width(), 128);
        assert_eq!(pm.height(), 128);
        assert_eq!(pm.data(), direct.data());
        let mut opaque = 0usize;
        for px in pm.data().as_chunks::<4>().0 {
            assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
            if px[3] > 200 {
                opaque += 1;
            }
        }
        assert!(opaque > 8_000);
    }
}
