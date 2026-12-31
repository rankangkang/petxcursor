use crate::atlas::{AnimationClip, LoadedPetPack, PackSummary, SpriteFrame};
use crate::manifest::{
    AnimationSpec, CursorConfig, DirectionMode, DisplayConfig, FilterMode, FollowConfig,
    PackManifest, PackMeta, ShadowConfig, SheetSpec, PACK_SCHEMA_VERSION,
};
use crate::sdf_baker::{bake_cat_frame, bake_cat_icon, CatStyle};
use petxcursor_core::state_machine::PetAction;
use std::collections::BTreeMap;
use tiny_skia::{Pixmap, PixmapPaint, PixmapRef, Transform};

pub const BUILTIN_BLACK_CAT_ID: &str = "builtin-black-cat";
pub const BUILTIN_ORANGE_CAT_ID: &str = "builtin-orange-cat";
pub const BUILTIN_TUXEDO_CAT_ID: &str = "builtin-tuxedo-cat";
pub const BUILTIN_CALICO_CAT_ID: &str = "builtin-calico-cat";
pub const BUILTIN_SHIBA_YELLOW_ID: &str = "builtin-shiba-yellow";
pub const BUILTIN_SHIBA_BLACK_ID: &str = "builtin-shiba-black";
pub const BUILTIN_GOLDEN_HAMSTER_ID: &str = "builtin-golden-hamster";
pub const BUILTIN_SCARF_PENGUIN_ID: &str = "builtin-scarf-penguin";
pub const BUILTIN_SNOW_GHOST_ID: &str = "builtin-snow-ghost";
pub const BUILTIN_MINT_SLIME_ID: &str = "builtin-mint-slime";

const BUILTIN_V2_PACKS: [(&str, &str); 4] = [
    (
        BUILTIN_GOLDEN_HAMSTER_ID,
        include_str!("../builtins/golden-hamster/pack.toml"),
    ),
    (
        BUILTIN_SCARF_PENGUIN_ID,
        include_str!("../builtins/scarf-penguin/pack.toml"),
    ),
    (
        BUILTIN_SNOW_GHOST_ID,
        include_str!("../builtins/snow-ghost/pack.toml"),
    ),
    (
        BUILTIN_MINT_SLIME_ID,
        include_str!("../builtins/mint-slime/pack.toml"),
    ),
];

pub(crate) fn builtin_v2_manifest_raw(id: &str) -> Option<&'static str> {
    BUILTIN_V2_PACKS
        .iter()
        .find(|(entry_id, _)| *entry_id == id)
        .map(|(_, raw)| *raw)
}

fn builtin_v2_manifest(id: &str) -> Option<PackManifest> {
    let raw = builtin_v2_manifest_raw(id)?;
    let manifest: PackManifest = toml::from_str(raw).ok()?;
    debug_assert_eq!(manifest.meta.id, id);
    debug_assert!(manifest.rig.is_some());
    Some(manifest)
}

/// Returns `true` for the embedded PetPack v2 built-in 3D procedural packs.
pub fn is_builtin_v2_pack_id(id: &str) -> bool {
    BUILTIN_V2_PACKS.iter().any(|(entry_id, _)| *entry_id == id)
}

const FRAME_SIZE: u32 = 128;
const SHEET_COLS: u32 = 8;
const SHEET_ROWS: u32 = 10;
const SHEET_WIDTH: u32 = FRAME_SIZE * SHEET_COLS;
const SHEET_HEIGHT: u32 = FRAME_SIZE * SHEET_ROWS;

#[derive(Debug, Clone, Copy)]
struct BuiltinRowDef {
    action: PetAction,
    row: u32,
    frames: u32,
    fps: f32,
    looping: bool,
    next: Option<PetAction>,
}

const BUILTIN_ROWS: [BuiltinRowDef; 10] = [
    BuiltinRowDef {
        action: PetAction::Idle,
        row: 0,
        frames: 6,
        fps: 8.0,
        looping: true,
        next: None,
    },
    BuiltinRowDef {
        action: PetAction::Walk,
        row: 1,
        frames: 8,
        fps: 14.0,
        looping: true,
        next: None,
    },
    BuiltinRowDef {
        action: PetAction::Run,
        row: 2,
        frames: 6,
        fps: 18.0,
        looping: true,
        next: None,
    },
    BuiltinRowDef {
        action: PetAction::Sit,
        row: 3,
        frames: 6,
        fps: 6.0,
        looping: true,
        next: None,
    },
    BuiltinRowDef {
        action: PetAction::Stretch,
        row: 4,
        frames: 6,
        fps: 8.0,
        looping: false,
        next: Some(PetAction::Sit),
    },
    BuiltinRowDef {
        action: PetAction::Sleep,
        row: 5,
        frames: 4,
        fps: 4.0,
        looping: true,
        next: None,
    },
    BuiltinRowDef {
        action: PetAction::PawLeft,
        row: 6,
        frames: 4,
        fps: 16.0,
        looping: false,
        next: Some(PetAction::Idle),
    },
    BuiltinRowDef {
        action: PetAction::PawRight,
        row: 7,
        frames: 4,
        fps: 16.0,
        looping: false,
        next: Some(PetAction::Idle),
    },
    BuiltinRowDef {
        action: PetAction::Purr,
        row: 8,
        frames: 6,
        fps: 10.0,
        looping: true,
        next: None,
    },
    BuiltinRowDef {
        action: PetAction::Fall,
        row: 9,
        frames: 6,
        fps: 12.0,
        looping: false,
        next: Some(PetAction::Idle),
    },
];

pub fn builtin_pack_ids() -> &'static [&'static str] {
    &[
        BUILTIN_BLACK_CAT_ID,
        BUILTIN_ORANGE_CAT_ID,
        BUILTIN_TUXEDO_CAT_ID,
        BUILTIN_CALICO_CAT_ID,
        BUILTIN_SHIBA_YELLOW_ID,
        BUILTIN_SHIBA_BLACK_ID,
        BUILTIN_GOLDEN_HAMSTER_ID,
        BUILTIN_SCARF_PENGUIN_ID,
        BUILTIN_SNOW_GHOST_ID,
        BUILTIN_MINT_SLIME_ID,
    ]
}

pub fn builtin_summaries() -> Vec<PackSummary> {
    builtin_pack_ids()
        .iter()
        .map(|&id| {
            let manifest = builtin_manifest(id).expect("valid builtin id");
            let animation_count = if manifest.rig.is_some() && manifest.animations.is_empty() {
                16
            } else {
                manifest.animations.len()
            };
            PackSummary {
                meta: manifest.meta,
                builtin: true,
                source_path: None,
                animation_count,
                rig: manifest.rig,
            }
        })
        .collect()
}

/// Builds a `PackManifest` for one of the built-in procedural pet packs (legacy 6 cats/dogs + 4 v2 rigs).
pub fn builtin_manifest(id: &str) -> Option<PackManifest> {
    if let Some(manifest) = builtin_v2_manifest(id) {
        return Some(manifest);
    }
    let meta = match id {
        BUILTIN_BLACK_CAT_ID => PackMeta {
            id: BUILTIN_BLACK_CAT_ID.to_string(),
            name: "Midnight Cat".to_string(),
            name_zh: Some("小黑猫".to_string()),
            author: "petxcursor".to_string(),
            version: "1.0.0".to_string(),
            license: "MIT".to_string(),
        },
        BUILTIN_ORANGE_CAT_ID => PackMeta {
            id: BUILTIN_ORANGE_CAT_ID.to_string(),
            name: "Marmalade Cat".to_string(),
            name_zh: Some("小橘猫".to_string()),
            author: "petxcursor".to_string(),
            version: "1.0.0".to_string(),
            license: "MIT".to_string(),
        },
        BUILTIN_TUXEDO_CAT_ID => PackMeta {
            id: BUILTIN_TUXEDO_CAT_ID.to_string(),
            name: "Tuxedo Cat".to_string(),
            name_zh: Some("奶牛猫".to_string()),
            author: "petxcursor".to_string(),
            version: "1.0.0".to_string(),
            license: "MIT".to_string(),
        },
        BUILTIN_CALICO_CAT_ID => PackMeta {
            id: BUILTIN_CALICO_CAT_ID.to_string(),
            name: "Calico Cat".to_string(),
            name_zh: Some("三花猫".to_string()),
            author: "petxcursor".to_string(),
            version: "1.0.0".to_string(),
            license: "MIT".to_string(),
        },
        BUILTIN_SHIBA_YELLOW_ID => PackMeta {
            id: BUILTIN_SHIBA_YELLOW_ID.to_string(),
            name: "Shiba Inu".to_string(),
            name_zh: Some("黄柴犬".to_string()),
            author: "petxcursor".to_string(),
            version: "1.0.0".to_string(),
            license: "MIT".to_string(),
        },
        BUILTIN_SHIBA_BLACK_ID => PackMeta {
            id: BUILTIN_SHIBA_BLACK_ID.to_string(),
            name: "Black Mameshiba".to_string(),
            name_zh: Some("黑豆柴".to_string()),
            author: "petxcursor".to_string(),
            version: "1.0.0".to_string(),
            license: "MIT".to_string(),
        },
        _ => return None,
    };

    let mut sheets = BTreeMap::new();
    sheets.insert(
        "main".to_string(),
        SheetSpec {
            file: "sprites/sheet.png".to_string(),
            frame_width: FRAME_SIZE,
            frame_height: FRAME_SIZE,
            directions: DirectionMode::OneFlip,
        },
    );

    let mut animations = BTreeMap::new();
    for def in BUILTIN_ROWS {
        animations.insert(
            def.action.as_str().to_string(),
            AnimationSpec {
                sheet: "main".to_string(),
                row: def.row,
                frames: def.frames,
                fps: def.fps,
                loop_anim: def.looping,
                next: def.next.map(|a| a.as_str().to_string()),
                sound: None,
            },
        );
    }

    Some(PackManifest {
        schema_version: PACK_SCHEMA_VERSION,
        meta,
        display: DisplayConfig {
            scale: 1.0,
            filter: FilterMode::Bilinear,
            anchor: [0.5, 0.80],
            shadow: ShadowConfig::default(),
        },
        follow: FollowConfig::default(),
        cursor: CursorConfig::default(),
        rig: None,
        sheets,
        animations,
        sounds: BTreeMap::new(),
    })
}

/// Bakes a complete `LoadedPetPack` in memory using our pure-Rust 3D capsule SDF + `smin` + 4x RGSS AA baker.
pub fn builtin_pack(id: &str) -> Option<LoadedPetPack> {
    let manifest = builtin_manifest(id)?;
    if is_builtin_v2_pack_id(id) {
        return Some(LoadedPetPack {
            manifest,
            clips: BTreeMap::new(),
            icon: None,
            total_pixels: 0,
            source_path: None,
        });
    }
    let style = style_for_id(id)?;

    let mut clips = BTreeMap::new();
    for def in BUILTIN_ROWS {
        let mut frames = Vec::with_capacity(def.frames as usize);
        for col in 0..def.frames {
            let phase = (col as f32) / (def.frames.max(1) as f32);
            let bytes = bake_cat_frame(style, def.action, phase, col, FRAME_SIZE);
            frames.push(SpriteFrame::from_premul(FRAME_SIZE, FRAME_SIZE, bytes));
        }
        clips.insert(
            def.action,
            AnimationClip {
                action: def.action,
                directions: DirectionMode::OneFlip,
                fps: def.fps,
                looping: def.looping,
                next: def.next,
                sound: None,
                rows: vec![frames],
            },
        );
    }

    let icon_bytes = bake_cat_icon(style, FRAME_SIZE);
    let icon = Some(SpriteFrame::from_premul(FRAME_SIZE, FRAME_SIZE, icon_bytes));

    Some(LoadedPetPack {
        manifest,
        clips,
        icon,
        total_pixels: (SHEET_WIDTH as u64) * (SHEET_HEIGHT as u64),
        source_path: None,
    })
}

/// Builds manifest-only built-in pack metadata without baking procedural sprite frames.
pub fn builtin_pack_light(id: &str) -> Option<LoadedPetPack> {
    Some(LoadedPetPack {
        manifest: builtin_manifest(id)?,
        clips: BTreeMap::new(),
        icon: None,
        total_pixels: 0,
        source_path: None,
    })
}

/// Renders the full SDF-baked sprite sheet PNG bytes for creator template export.
pub(crate) fn builtin_sheet_png(id: &str) -> Option<Vec<u8>> {
    let style = style_for_id(id)?;
    let mut sheet = Pixmap::new(SHEET_WIDTH, SHEET_HEIGHT)?;
    for def in BUILTIN_ROWS {
        for col in 0..def.frames {
            let phase = (col as f32) / (def.frames.max(1) as f32);
            let bytes = bake_cat_frame(style, def.action, phase, col, FRAME_SIZE);
            let frame_ref = PixmapRef::from_bytes(&bytes, FRAME_SIZE, FRAME_SIZE)?;
            sheet.draw_pixmap(
                (col * FRAME_SIZE) as i32,
                (def.row * FRAME_SIZE) as i32,
                frame_ref,
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
    sheet.encode_png().ok()
}

/// Renders the `128x128` SDF-baked portrait icon PNG bytes for template export.
pub(crate) fn builtin_icon_png(id: &str) -> Option<Vec<u8>> {
    let style = style_for_id(id)?;
    let bytes = bake_cat_icon(style, FRAME_SIZE);
    let mut pm = Pixmap::new(FRAME_SIZE, FRAME_SIZE)?;
    pm.data_mut().copy_from_slice(&bytes);
    pm.encode_png().ok()
}

/// Renders a high-resolution rounded app icon PNG (with soft squircle badge + SDF cat portrait)
/// for macOS `.icns` and Windows `.ico` desktop packaging.
pub fn render_builtin_app_icon_png(id: &str, size: u32) -> Option<Vec<u8>> {
    use tiny_skia::{
        Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Point, SpreadMode,
    };

    let size = size.clamp(16, 1024);
    let style = style_for_id(id)?;
    let mut pm = Pixmap::new(size, size)?;
    let s = size as f32;

    // macOS/Windows modern rounded-square app icon badge with warm studio gradient.
    let pad = s * 0.08;
    let inner = s - pad * 2.0;
    let radius = inner * 0.225;
    if let Some(badge) = rounded_rect_path(pad, pad, inner, inner, radius) {
        let bg_paint = Paint {
            anti_alias: true,
            shader: LinearGradient::new(
                Point::from_xy(0.0, pad),
                Point::from_xy(s, s - pad),
                vec![
                    GradientStop::new(0.0, Color::from_rgba8(250, 245, 255, 255)),
                    GradientStop::new(0.55, Color::from_rgba8(232, 241, 255, 255)),
                    GradientStop::new(1.0, Color::from_rgba8(219, 234, 254, 255)),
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

        // Subtle crisp border ring.
        let mut stroke_paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        stroke_paint.set_color(Color::from_rgba8(148, 163, 184, 96));
        let stroke = tiny_skia::Stroke {
            width: (s * 0.012).max(1.0),
            ..tiny_skia::Stroke::default()
        };
        pm.stroke_path(&badge, &stroke_paint, &stroke, Transform::identity(), None);
    }

    // Soft ground shadow oval under the cat.
    if let Some(oval_rect) = tiny_skia::Rect::from_xywh(s * 0.26, s * 0.75, s * 0.48, s * 0.095) {
        if let Some(oval) = PathBuilder::from_oval(oval_rect) {
            let mut sh_paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            sh_paint.set_color(Color::from_rgba8(30, 41, 59, 42));
            pm.fill_path(
                &oval,
                &sh_paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // Bake crisp SDF cat portrait at target resolution and center it inside the badge.
    let cat_size = ((s * 0.80).round() as u32).clamp(16, size);
    let cat_bytes = bake_cat_icon(style, cat_size);
    let cat_ref = PixmapRef::from_bytes(&cat_bytes, cat_size, cat_size)?;
    let offset_x = ((size - cat_size) / 2) as i32;
    let offset_y = (((size - cat_size) as f32) * 0.54).round() as i32;
    pm.draw_pixmap(
        offset_x,
        offset_y,
        cat_ref,
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );

    pm.encode_png().ok()
}

/// Renders a standard multi-size Windows `.ico` file (16, 32, 48, 256 px PNG entries)
/// directly from the built-in SDF cat artwork with zero external tooling dependencies.
pub fn render_builtin_app_icon_ico(id: &str) -> Option<Vec<u8>> {
    const SIZES: [u32; 4] = [16, 32, 48, 256];
    let mut pngs = Vec::with_capacity(SIZES.len());
    for &sz in &SIZES {
        pngs.push((sz, render_builtin_app_icon_png(id, sz)?));
    }

    let count = pngs.len() as u16;
    let header_len = 6usize + (pngs.len() * 16);
    let total_payload: usize = pngs.iter().map(|(_, b)| b.len()).sum();
    let mut out = Vec::with_capacity(header_len + total_payload);

    // ICONDIR header: reserved(0), type(1=ICO), count.
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for &(sz, ref bytes) in &pngs {
        let dim_byte = if sz >= 256 { 0u8 } else { sz as u8 };
        out.push(dim_byte); // width
        out.push(dim_byte); // height
        out.push(0); // color count
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // color planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes()); // image byte length
        out.extend_from_slice(&offset.to_le_bytes()); // offset from start of file
        offset = offset.checked_add(bytes.len() as u32)?;
    }
    for (_, bytes) in pngs {
        out.extend_from_slice(&bytes);
    }
    Some(out)
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.5).min(h * 0.5);
    let k = r * 0.552_284_8;
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn style_for_id(id: &str) -> Option<CatStyle> {
    match id {
        BUILTIN_BLACK_CAT_ID => Some(CatStyle::midnight_black()),
        BUILTIN_ORANGE_CAT_ID => Some(CatStyle::marmalade_orange()),
        BUILTIN_TUXEDO_CAT_ID => Some(CatStyle::tuxedo()),
        BUILTIN_CALICO_CAT_ID => Some(CatStyle::calico()),
        BUILTIN_SHIBA_YELLOW_ID => Some(CatStyle::shiba_yellow()),
        BUILTIN_SHIBA_BLACK_ID => Some(CatStyle::shiba_black()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate_manifest;

    #[test]
    fn all_builtin_cats_validate_and_preserve_premul_invariants() {
        assert_eq!(builtin_pack_ids().len(), 10);
        for &id in builtin_pack_ids() {
            let pack = builtin_pack(id).expect("builtin pack builds");
            let issues = validate_manifest(&pack.manifest);
            assert!(issues.is_empty(), "{id} manifest issues: {issues:?}");
            if is_builtin_v2_pack_id(id) {
                assert!(pack.manifest.rig.is_some(), "{id} should define [rig]");
                assert!(pack.clips.is_empty(), "{id} should skip 2D sprite baking");
                continue;
            }
            assert_eq!(pack.clips.len(), BUILTIN_ROWS.len());
            assert!(pack.clips.contains_key(&PetAction::Stretch));

            let icon = pack.icon.as_ref().expect("icon present");
            assert_eq!((icon.width, icon.height), (FRAME_SIZE, FRAME_SIZE));
            for px in icon.premul_rgba.as_chunks::<4>().0 {
                assert!(px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]);
            }

            // Sample first and mid frame of each clip to confirm clean premul alpha & coverage.
            for (&action, clip) in &pack.clips {
                for frame in &clip.rows[0] {
                    let mut visible = 0usize;
                    for px in frame.premul_rgba.as_chunks::<4>().0 {
                        assert!(
                            px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3],
                            "{id}/{action:?} premul violation: {px:?}"
                        );
                        if px[3] > 32 {
                            visible += 1;
                        }
                    }
                    assert!(
                        visible > 400,
                        "{id}/{action:?} has too few visible pixels ({visible})"
                    );
                }
            }

            // Verify Stretch frame never clips at the top row (y = 0) of the 128x128 frame.
            let stretch = &pack.clips[&PetAction::Stretch].rows[0];
            for (idx, frame) in stretch.iter().enumerate() {
                let top_row = &frame.premul_rgba[..(FRAME_SIZE as usize * 4)];
                let opaque_top = top_row
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|px| px[3] > 180)
                    .count();
                assert_eq!(
                    opaque_top, 0,
                    "{id}/stretch frame {idx} clipped at top edge (opaque_top={opaque_top})"
                );
            }
        }
    }

    #[test]
    fn light_builtin_packs_skip_sprite_baking() {
        for &id in builtin_pack_ids() {
            let pack = builtin_pack_light(id).expect("light builtin pack");
            assert_eq!(pack.id(), id);
            assert!(pack.clips.is_empty());
            assert!(pack.icon.is_none());
            assert_eq!(pack.total_pixels, 0);
            assert!(pack.source_path.is_none());
        }
        assert!(builtin_pack_light("unknown-pack").is_none());
    }
}
