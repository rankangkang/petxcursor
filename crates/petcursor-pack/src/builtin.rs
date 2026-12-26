use crate::atlas::{AnimationClip, LoadedPetPack, PackSummary, SpriteFrame};
use crate::manifest::{
    AnimationSpec, CursorConfig, DirectionMode, DisplayConfig, FilterMode, FollowConfig,
    PackManifest, PackMeta, ShadowConfig, SheetSpec, PACK_SCHEMA_VERSION,
};
use crate::sdf_baker::{bake_cat_frame, bake_cat_icon, CatStyle};
use petcursor_core::state_machine::PetAction;
use std::collections::BTreeMap;
use tiny_skia::{Pixmap, PixmapPaint, PixmapRef, Transform};

pub const BUILTIN_BLACK_CAT_ID: &str = "builtin-black-cat";
pub const BUILTIN_ORANGE_CAT_ID: &str = "builtin-orange-cat";
pub const BUILTIN_TUXEDO_CAT_ID: &str = "builtin-tuxedo-cat";
pub const BUILTIN_CALICO_CAT_ID: &str = "builtin-calico-cat";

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
    ]
}

pub fn builtin_summaries() -> Vec<PackSummary> {
    builtin_pack_ids()
        .iter()
        .map(|&id| {
            let manifest = builtin_manifest(id).expect("valid builtin id");
            PackSummary {
                meta: manifest.meta,
                builtin: true,
                source_path: None,
                animation_count: manifest.animations.len(),
            }
        })
        .collect()
}

/// Builds a `PackManifest` for one of the zero-copyright built-in procedural SDF cat packs.
pub fn builtin_manifest(id: &str) -> Option<PackManifest> {
    let meta = match id {
        BUILTIN_BLACK_CAT_ID => PackMeta {
            id: BUILTIN_BLACK_CAT_ID.to_string(),
            name: "Midnight Cat".to_string(),
            name_zh: Some("小黑猫".to_string()),
            author: "PetCursor".to_string(),
            version: "1.0.0".to_string(),
            license: "MIT".to_string(),
        },
        BUILTIN_ORANGE_CAT_ID => PackMeta {
            id: BUILTIN_ORANGE_CAT_ID.to_string(),
            name: "Marmalade Cat".to_string(),
            name_zh: Some("小橘猫".to_string()),
            author: "PetCursor".to_string(),
            version: "1.0.0".to_string(),
            license: "MIT".to_string(),
        },
        BUILTIN_TUXEDO_CAT_ID => PackMeta {
            id: BUILTIN_TUXEDO_CAT_ID.to_string(),
            name: "Tuxedo Cat".to_string(),
            name_zh: Some("奶牛猫".to_string()),
            author: "PetCursor".to_string(),
            version: "1.0.0".to_string(),
            license: "MIT".to_string(),
        },
        BUILTIN_CALICO_CAT_ID => PackMeta {
            id: BUILTIN_CALICO_CAT_ID.to_string(),
            name: "Calico Cat".to_string(),
            name_zh: Some("三花猫".to_string()),
            author: "PetCursor".to_string(),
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
        sheets,
        animations,
        sounds: BTreeMap::new(),
    })
}

/// Bakes a complete `LoadedPetPack` in memory using our pure-Rust 3D capsule SDF + `smin` + 4x RGSS AA baker.
pub fn builtin_pack(id: &str) -> Option<LoadedPetPack> {
    let manifest = builtin_manifest(id)?;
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

fn style_for_id(id: &str) -> Option<CatStyle> {
    match id {
        BUILTIN_BLACK_CAT_ID => Some(CatStyle::midnight_black()),
        BUILTIN_ORANGE_CAT_ID => Some(CatStyle::marmalade_orange()),
        BUILTIN_TUXEDO_CAT_ID => Some(CatStyle::tuxedo()),
        BUILTIN_CALICO_CAT_ID => Some(CatStyle::calico()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate_manifest;

    #[test]
    fn all_builtin_cats_validate_and_preserve_premul_invariants() {
        assert_eq!(builtin_pack_ids().len(), 4);
        for &id in builtin_pack_ids() {
            let pack = builtin_pack(id).expect("builtin pack builds");
            let issues = validate_manifest(&pack.manifest);
            assert!(issues.is_empty(), "{id} manifest issues: {issues:?}");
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
}
