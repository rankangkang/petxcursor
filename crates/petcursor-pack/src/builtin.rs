use crate::atlas::{AnimationClip, LoadedPetPack, PackSummary, SpriteFrame};
use crate::manifest::{
    AnimationSpec, CursorConfig, DirectionMode, DisplayConfig, FilterMode, FollowConfig,
    PackManifest, PackMeta, ShadowConfig, SheetSpec, PACK_SCHEMA_VERSION,
};
use petcursor_core::state_machine::PetAction;
use std::collections::BTreeMap;
use std::f32::consts::PI;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform,
};

pub const BUILTIN_BLACK_CAT_ID: &str = "builtin-black-cat";
pub const BUILTIN_ORANGE_CAT_ID: &str = "builtin-orange-cat";

const FRAME_SIZE: u32 = 128;
const SHEET_COLS: u32 = 8;
const SHEET_ROWS: u32 = 9;
const SHEET_WIDTH: u32 = FRAME_SIZE * SHEET_COLS;
const SHEET_HEIGHT: u32 = FRAME_SIZE * SHEET_ROWS;

#[derive(Debug, Clone, Copy)]
struct CatPalette {
    body: Color,
    body_dark: Color,
    belly: Color,
    stripe: Option<Color>,
    paw_tip: Color,
    inner_ear: Color,
    nose: Color,
    eye: Color,
    pupil: Color,
    cheek: Color,
    whisker: Color,
    outline: Color,
    mouth: Color,
}

impl CatPalette {
    fn black_cat() -> Self {
        Self {
            body: Color::from_rgba8(34, 38, 48, 255),
            body_dark: Color::from_rgba8(22, 25, 33, 255),
            belly: Color::from_rgba8(54, 60, 74, 255),
            stripe: None,
            paw_tip: Color::from_rgba8(44, 49, 61, 255),
            inner_ear: Color::from_rgba8(242, 152, 166, 255),
            nose: Color::from_rgba8(246, 158, 172, 255),
            eye: Color::from_rgba8(248, 192, 48, 255),
            pupil: Color::from_rgba8(20, 22, 28, 255),
            cheek: Color::from_rgba8(244, 130, 154, 145),
            whisker: Color::from_rgba8(218, 224, 236, 220),
            outline: Color::from_rgba8(255, 255, 255, 255),
            mouth: Color::from_rgba8(218, 222, 232, 230),
        }
    }

    fn orange_cat() -> Self {
        Self {
            body: Color::from_rgba8(242, 146, 60, 255),
            body_dark: Color::from_rgba8(210, 114, 38, 255),
            belly: Color::from_rgba8(255, 240, 214, 255),
            stripe: Some(Color::from_rgba8(194, 88, 24, 255)),
            paw_tip: Color::from_rgba8(255, 244, 224, 255),
            inner_ear: Color::from_rgba8(248, 154, 156, 255),
            nose: Color::from_rgba8(236, 120, 126, 255),
            eye: Color::from_rgba8(72, 188, 108, 255),
            pupil: Color::from_rgba8(24, 32, 26, 255),
            cheek: Color::from_rgba8(248, 126, 128, 140),
            whisker: Color::from_rgba8(116, 62, 26, 215),
            outline: Color::from_rgba8(255, 255, 255, 255),
            mouth: Color::from_rgba8(112, 58, 26, 235),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct BuiltinRowDef {
    action: PetAction,
    row: u32,
    frames: u32,
    fps: f32,
    looping: bool,
    next: Option<PetAction>,
}

const BUILTIN_ROWS: [BuiltinRowDef; 9] = [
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
        action: PetAction::Sleep,
        row: 4,
        frames: 4,
        fps: 4.0,
        looping: true,
        next: None,
    },
    BuiltinRowDef {
        action: PetAction::PawLeft,
        row: 5,
        frames: 4,
        fps: 16.0,
        looping: false,
        next: Some(PetAction::Idle),
    },
    BuiltinRowDef {
        action: PetAction::PawRight,
        row: 6,
        frames: 4,
        fps: 16.0,
        looping: false,
        next: Some(PetAction::Idle),
    },
    BuiltinRowDef {
        action: PetAction::Purr,
        row: 7,
        frames: 6,
        fps: 10.0,
        looping: true,
        next: None,
    },
    BuiltinRowDef {
        action: PetAction::Fall,
        row: 8,
        frames: 6,
        fps: 12.0,
        looping: false,
        next: Some(PetAction::Idle),
    },
];

pub fn builtin_pack_ids() -> &'static [&'static str] {
    &[BUILTIN_BLACK_CAT_ID, BUILTIN_ORANGE_CAT_ID]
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

/// Builds a `PackManifest` for one of the zero-copyright built-in procedural cat packs.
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
            anchor: [0.5, 0.78],
            shadow: ShadowConfig::default(),
        },
        follow: FollowConfig::default(),
        cursor: CursorConfig::default(),
        sheets,
        animations,
        sounds: BTreeMap::new(),
    })
}

/// Generates a complete `LoadedPetPack` in memory using pure-Rust `tiny-skia` vector drawing.
pub fn builtin_pack(id: &str) -> Option<LoadedPetPack> {
    let manifest = builtin_manifest(id)?;
    let palette = palette_for_id(id)?;
    let sheet_pixmap = render_builtin_sheet(palette);
    let icon_pixmap = render_builtin_icon(palette);

    let mut clips = BTreeMap::new();
    for def in BUILTIN_ROWS {
        let mut frames = Vec::with_capacity(def.frames as usize);
        for col in 0..def.frames {
            frames.push(SpriteFrame::slice_from_premul_sheet(
                sheet_pixmap.data(),
                SHEET_WIDTH,
                col * FRAME_SIZE,
                def.row * FRAME_SIZE,
                FRAME_SIZE,
                FRAME_SIZE,
            ));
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

    let icon = Some(SpriteFrame::from_premul(
        FRAME_SIZE,
        FRAME_SIZE,
        icon_pixmap.data().to_vec(),
    ));

    Some(LoadedPetPack {
        manifest,
        clips,
        icon,
        total_pixels: (SHEET_WIDTH as u64) * (SHEET_HEIGHT as u64),
        source_path: None,
    })
}

/// Renders the full procedural sprite sheet PNG bytes (straight RGBA PNG) for template export.
pub(crate) fn builtin_sheet_png(id: &str) -> Option<Vec<u8>> {
    let palette = palette_for_id(id)?;
    let pixmap = render_builtin_sheet(palette);
    pixmap.encode_png().ok()
}

/// Renders the `128x128` portrait icon PNG bytes for template export.
pub(crate) fn builtin_icon_png(id: &str) -> Option<Vec<u8>> {
    let palette = palette_for_id(id)?;
    let pixmap = render_builtin_icon(palette);
    pixmap.encode_png().ok()
}

fn palette_for_id(id: &str) -> Option<CatPalette> {
    match id {
        BUILTIN_BLACK_CAT_ID => Some(CatPalette::black_cat()),
        BUILTIN_ORANGE_CAT_ID => Some(CatPalette::orange_cat()),
        _ => None,
    }
}

fn render_builtin_sheet(palette: CatPalette) -> Pixmap {
    let mut sheet = Pixmap::new(SHEET_WIDTH, SHEET_HEIGHT).expect("allocate builtin sheet");
    for def in BUILTIN_ROWS {
        for col in 0..def.frames {
            let mut frame = Pixmap::new(FRAME_SIZE, FRAME_SIZE).expect("allocate frame");
            let phase = (col as f32) / (def.frames.max(1) as f32);
            draw_cat_action(&mut frame, palette, def.action, phase, col);
            let dst_x = (col * FRAME_SIZE) as i32;
            let dst_y = (def.row * FRAME_SIZE) as i32;
            sheet.draw_pixmap(
                dst_x,
                dst_y,
                frame.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
    sheet
}

fn render_builtin_icon(palette: CatPalette) -> Pixmap {
    let mut icon = Pixmap::new(FRAME_SIZE, FRAME_SIZE).expect("allocate icon");
    // Draw a friendly portrait head close-up centered in the 128x128 icon.
    let head_x = 64.0;
    let head_y = 68.0;
    let head_rx = 34.0;
    let head_ry = 29.0;

    let mut white_paint = solid_paint(palette.outline);
    let outline_stroke = round_stroke(9.0);

    // Unified white outer silhouette for ears + head.
    let left_ear = triangle_path(
        (head_x - 28.0, head_y - 10.0),
        (head_x - 32.0, head_y - 48.0),
        (head_x - 4.0, head_y - 24.0),
    );
    let right_ear = triangle_path(
        (head_x + 28.0, head_y - 10.0),
        (head_x + 32.0, head_y - 48.0),
        (head_x + 4.0, head_y - 24.0),
    );
    let head = ellipse_path(head_x, head_y, head_rx, head_ry);

    for p in [&left_ear, &right_ear, &head] {
        icon.stroke_path(
            p,
            &white_paint,
            &outline_stroke,
            Transform::identity(),
            None,
        );
        icon.fill_path(
            p,
            &white_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // Fill ears and head.
    let body_paint = solid_paint(palette.body);
    let ear_inner_paint = solid_paint(palette.inner_ear);
    icon.fill_path(
        &left_ear,
        &body_paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    icon.fill_path(
        &right_ear,
        &body_paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    let left_inner = triangle_path(
        (head_x - 24.0, head_y - 14.0),
        (head_x - 27.0, head_y - 40.0),
        (head_x - 9.0, head_y - 23.0),
    );
    let right_inner = triangle_path(
        (head_x + 24.0, head_y - 14.0),
        (head_x + 27.0, head_y - 40.0),
        (head_x + 9.0, head_y - 23.0),
    );
    icon.fill_path(
        &left_inner,
        &ear_inner_paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    icon.fill_path(
        &right_inner,
        &ear_inner_paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    icon.fill_path(
        &head,
        &body_paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    // Forehead tabby stripes for orange cat.
    if let Some(stripe_col) = palette.stripe {
        let sp = solid_paint(stripe_col);
        let st = round_stroke(3.8);
        for dx in [-9.0, 0.0, 9.0] {
            let line = line_path(
                (head_x + dx, head_y - 25.0),
                (head_x + dx * 0.7, head_y - 13.0),
            );
            icon.stroke_path(&line, &sp, &st, Transform::identity(), None);
        }
    }

    // Eyes, nose, mouth, cheeks, whiskers.
    draw_open_eye(
        &mut icon,
        palette,
        head_x - 13.0,
        head_y - 2.0,
        6.4,
        7.2,
        0.0,
    );
    draw_open_eye(
        &mut icon,
        palette,
        head_x + 13.0,
        head_y - 2.0,
        6.4,
        7.2,
        0.0,
    );
    draw_cheeks(
        &mut icon,
        palette,
        head_x - 21.0,
        head_y + 7.0,
        head_x + 21.0,
        head_y + 7.0,
        6.0,
    );
    draw_nose_and_mouth(&mut icon, palette, head_x, head_y + 6.0, 1.35);
    draw_whiskers(&mut icon, palette, head_x, head_y + 8.0, 1.35);

    white_paint.anti_alias = true;
    icon
}

#[derive(Debug, Clone, Copy)]
enum EyeMood {
    Open,
    Blink,
    Sleep,
    Happy,
    Dizzy,
}

#[derive(Debug, Clone, Copy)]
struct CatPose {
    body_cx: f32,
    body_cy: f32,
    body_rx: f32,
    body_ry: f32,
    body_rot_deg: f32,
    head_cx: f32,
    head_cy: f32,
    head_rx: f32,
    head_ry: f32,
    head_rot_deg: f32,
    tail_p0: (f32, f32),
    tail_p1: (f32, f32),
    tail_p2: (f32, f32),
    tail_p3: (f32, f32),
    back_far_paw: (f32, f32),
    back_near_paw: (f32, f32),
    front_far_paw: (f32, f32),
    front_near_paw: (f32, f32),
    show_legs: bool,
    show_paw_pad_front_near: bool,
    ear_tilt: f32,
    eye_mood: EyeMood,
    blush: bool,
    pupil_shift_x: f32,
}

fn draw_cat_action(
    pixmap: &mut Pixmap,
    palette: CatPalette,
    action: PetAction,
    phase: f32,
    frame_idx: u32,
) {
    let angle = phase * 2.0 * PI;
    let pose = match action {
        PetAction::Idle => {
            let breath = angle.sin() * 1.4;
            let wag = angle.sin() * 7.0;
            CatPose {
                body_cx: 56.0,
                body_cy: 78.0 - breath * 0.5,
                body_rx: 23.0,
                body_ry: 15.0 + breath * 0.4,
                body_rot_deg: -4.0,
                head_cx: 81.0,
                head_cy: 53.0 - breath,
                head_rx: 21.0,
                head_ry: 17.5,
                head_rot_deg: angle.sin() * 2.0,
                tail_p0: (35.0, 74.0),
                tail_p1: (20.0, 68.0 - wag * 0.5),
                tail_p2: (16.0, 44.0 + wag * 0.4),
                tail_p3: (26.0 + wag * 0.6, 36.0 - wag * 0.3),
                back_far_paw: (41.0, 96.0),
                back_near_paw: (49.0, 98.0),
                front_far_paw: (68.0, 96.0),
                front_near_paw: (76.0, 98.0),
                show_legs: true,
                show_paw_pad_front_near: false,
                ear_tilt: 0.0,
                eye_mood: if frame_idx == 4 {
                    EyeMood::Blink
                } else {
                    EyeMood::Open
                },
                blush: false,
                pupil_shift_x: 1.5,
            }
        }
        PetAction::Walk => {
            let stride = angle.sin();
            let lift_a = (-angle.cos()).max(0.0) * 6.5;
            let lift_b = angle.cos().max(0.0) * 6.5;
            let bob = (angle * 2.0).sin() * 2.4;
            let wag = angle.cos() * 8.0;
            CatPose {
                body_cx: 56.0,
                body_cy: 76.0 - bob,
                body_rx: 24.0,
                body_ry: 14.5,
                body_rot_deg: -2.0 + stride * 3.0,
                head_cx: 83.0,
                head_cy: 52.0 - bob * 1.15,
                head_rx: 20.5,
                head_ry: 17.0,
                head_rot_deg: stride * 3.5,
                tail_p0: (33.0, 72.0 - bob),
                tail_p1: (18.0, 62.0),
                tail_p2: (14.0 + wag * 0.4, 38.0),
                tail_p3: (27.0 + wag * 0.7, 30.0),
                back_far_paw: (43.0 - stride * 9.0, 97.0 - lift_b),
                back_near_paw: (46.0 + stride * 9.0, 98.0 - lift_a),
                front_far_paw: (71.0 + stride * 9.5, 97.0 - lift_a),
                front_near_paw: (74.0 - stride * 9.5, 98.0 - lift_b),
                show_legs: true,
                show_paw_pad_front_near: false,
                ear_tilt: 2.0,
                eye_mood: EyeMood::Open,
                blush: false,
                pupil_shift_x: 2.2,
            }
        }
        PetAction::Run => {
            let stride = angle.sin();
            let stretch = angle.cos();
            let hop = stretch * 4.5;
            CatPose {
                body_cx: 55.0,
                body_cy: 74.0 - hop,
                body_rx: 27.0 + stretch * 2.0,
                body_ry: 13.0,
                body_rot_deg: -6.0 + stride * 7.0,
                head_cx: 86.0,
                head_cy: 53.0 - hop * 0.9,
                head_rx: 20.0,
                head_ry: 16.5,
                head_rot_deg: 5.0 + stride * 4.0,
                tail_p0: (29.0, 72.0 - hop),
                tail_p1: (18.0, 66.0 - stride * 5.0),
                tail_p2: (10.0, 56.0 + stride * 6.0),
                tail_p3: (6.0, 48.0 - stride * 5.0),
                back_far_paw: (36.0 - stride * 14.0, 95.0 - (-stride).max(0.0) * 10.0),
                back_near_paw: (42.0 - stride * 11.0, 97.0 - (-stride).max(0.0) * 8.0),
                front_far_paw: (79.0 + stride * 14.0, 95.0 - stride.max(0.0) * 10.0),
                front_near_paw: (84.0 + stride * 11.0, 97.0 - stride.max(0.0) * 8.0),
                show_legs: true,
                show_paw_pad_front_near: false,
                ear_tilt: 8.0,
                eye_mood: EyeMood::Open,
                blush: false,
                pupil_shift_x: 3.0,
            }
        }
        PetAction::Sit => {
            let breath = angle.sin() * 1.1;
            let wag = angle.sin() * 10.0;
            CatPose {
                body_cx: 58.0,
                body_cy: 78.0 - breath * 0.4,
                body_rx: 19.5,
                body_ry: 21.5,
                body_rot_deg: 10.0,
                head_cx: 72.0,
                head_cy: 48.0 - breath,
                head_rx: 21.0,
                head_ry: 17.5,
                head_rot_deg: angle.sin() * 2.5,
                tail_p0: (41.0, 91.0),
                tail_p1: (25.0, 96.0),
                tail_p2: (18.0 + wag * 0.3, 80.0),
                tail_p3: (24.0 + wag * 0.8, 66.0 - wag * 0.2),
                back_far_paw: (46.0, 97.0),
                back_near_paw: (53.0, 98.0),
                front_far_paw: (67.0, 98.0),
                front_near_paw: (75.0, 99.0),
                show_legs: true,
                show_paw_pad_front_near: false,
                ear_tilt: -2.0,
                eye_mood: if frame_idx == 3 {
                    EyeMood::Blink
                } else {
                    EyeMood::Open
                },
                blush: false,
                pupil_shift_x: 1.0,
            }
        }
        PetAction::Sleep => {
            let breath = angle.sin() * 1.8;
            CatPose {
                body_cx: 60.0,
                body_cy: 85.0 - breath * 0.4,
                body_rx: 29.0 + breath * 0.6,
                body_ry: 14.5 + breath * 0.5,
                body_rot_deg: 0.0,
                head_cx: 82.0,
                head_cy: 82.0 - breath * 0.2,
                head_rx: 19.5,
                head_ry: 15.5,
                head_rot_deg: 8.0,
                tail_p0: (33.0, 88.0),
                tail_p1: (28.0, 100.0),
                tail_p2: (52.0, 103.0),
                tail_p3: (68.0 + breath * 0.5, 96.0),
                back_far_paw: (48.0, 98.0),
                back_near_paw: (56.0, 98.0),
                front_far_paw: (74.0, 98.0),
                front_near_paw: (84.0, 98.0),
                show_legs: false,
                show_paw_pad_front_near: false,
                ear_tilt: 6.0,
                eye_mood: EyeMood::Sleep,
                blush: true,
                pupil_shift_x: 0.0,
            }
        }
        PetAction::PawLeft | PetAction::PawRight => {
            let tap = (phase * PI).sin();
            let reach_x = if action == PetAction::PawLeft {
                104.0
            } else {
                108.0
            };
            let reach_y = if action == PetAction::PawLeft {
                76.0 - tap * 10.0
            } else {
                68.0 - tap * 12.0
            };
            CatPose {
                body_cx: 56.0 + tap * 3.0,
                body_cy: 76.0 - tap * 3.0,
                body_rx: 23.0,
                body_ry: 15.5,
                body_rot_deg: -10.0 * tap,
                head_cx: 80.0 + tap * 4.0,
                head_cy: 50.0 - tap * 3.0,
                head_rx: 21.0,
                head_ry: 17.5,
                head_rot_deg: 6.0 * tap,
                tail_p0: (34.0, 74.0),
                tail_p1: (20.0, 62.0),
                tail_p2: (16.0, 38.0),
                tail_p3: (29.0, 30.0 - tap * 5.0),
                back_far_paw: (40.0, 97.0),
                back_near_paw: (48.0, 98.0),
                front_far_paw: if action == PetAction::PawRight {
                    (reach_x, reach_y)
                } else {
                    (69.0, 97.0)
                },
                front_near_paw: if action == PetAction::PawLeft {
                    (reach_x, reach_y)
                } else {
                    (74.0, 98.0)
                },
                show_legs: true,
                show_paw_pad_front_near: action == PetAction::PawLeft && tap > 0.35,
                ear_tilt: -3.0,
                eye_mood: EyeMood::Open,
                blush: false,
                pupil_shift_x: 2.8,
            }
        }
        PetAction::Purr => {
            let sway = angle.sin();
            CatPose {
                body_cx: 58.0 + sway * 2.5,
                body_cy: 78.0 - sway.abs() * 2.0,
                body_rx: 22.0,
                body_ry: 17.0,
                body_rot_deg: sway * 6.0,
                head_cx: 76.0 + sway * 3.5,
                head_cy: 50.0 - sway.abs() * 2.0,
                head_rx: 21.5,
                head_ry: 18.0,
                head_rot_deg: sway * 9.0,
                tail_p0: (38.0, 78.0),
                tail_p1: (20.0, 70.0),
                tail_p2: (18.0 + sway * 8.0, 46.0),
                tail_p3: (30.0 + sway * 11.0, 38.0),
                back_far_paw: (43.0, 97.0),
                back_near_paw: (51.0, 98.0),
                front_far_paw: (67.0, 97.0),
                front_near_paw: (75.0, 98.0),
                show_legs: true,
                show_paw_pad_front_near: false,
                ear_tilt: -3.0,
                eye_mood: EyeMood::Happy,
                blush: true,
                pupil_shift_x: 0.0,
            }
        }
        PetAction::Fall => {
            let wobble = (angle * 1.5).sin();
            let roll = (phase * PI).sin();
            CatPose {
                body_cx: 60.0 + wobble * 3.0,
                body_cy: 84.0 - roll * 5.0,
                body_rx: 24.0,
                body_ry: 14.5,
                body_rot_deg: -18.0 + wobble * 10.0,
                head_cx: 81.0 + wobble * 2.5,
                head_cy: 64.0 + roll * 5.0,
                head_rx: 20.5,
                head_ry: 17.0,
                head_rot_deg: 20.0 + wobble * 12.0,
                tail_p0: (37.0, 82.0),
                tail_p1: (20.0, 80.0 + wobble * 8.0),
                tail_p2: (14.0, 62.0 - wobble * 6.0),
                tail_p3: (24.0, 52.0 + wobble * 6.0),
                back_far_paw: (35.0, 91.0 - roll * 3.0),
                back_near_paw: (45.0, 97.0),
                front_far_paw: (70.0, 86.0 - roll * 4.0),
                front_near_paw: (78.0, 97.0),
                show_legs: true,
                show_paw_pad_front_near: false,
                ear_tilt: 12.0,
                eye_mood: EyeMood::Dizzy,
                blush: false,
                pupil_shift_x: 0.0,
            }
        }
        _ => unreachable!("only 9 built-in rows are rendered"),
    };

    render_cat_pose(pixmap, palette, pose);
}

fn render_cat_pose(pixmap: &mut Pixmap, palette: CatPalette, p: CatPose) {
    let tail_path = cubic_path(p.tail_p0, p.tail_p1, p.tail_p2, p.tail_p3);
    let body_xf = Transform::from_rotate_at(p.body_rot_deg, p.body_cx, p.body_cy);
    let head_xf = Transform::from_rotate_at(p.head_rot_deg, p.head_cx, p.head_cy);

    let body_path = ellipse_path(p.body_cx, p.body_cy, p.body_rx, p.body_ry);
    let head_path = ellipse_path(p.head_cx, p.head_cy, p.head_rx, p.head_ry);

    let ear_l = triangle_path(
        (p.head_cx - 17.0, p.head_cy - 6.0),
        (
            p.head_cx - 18.0 - p.ear_tilt * 0.4,
            p.head_cy - 30.0 + p.ear_tilt * 0.25,
        ),
        (p.head_cx - 2.0, p.head_cy - 15.0),
    );
    let ear_r = triangle_path(
        (p.head_cx + 16.0, p.head_cy - 6.0),
        (
            p.head_cx + 15.0 - p.ear_tilt * 0.3,
            p.head_cy - 29.0 + p.ear_tilt * 0.25,
        ),
        (p.head_cx + 2.0, p.head_cy - 15.0),
    );

    let back_hip = (p.body_cx - p.body_rx * 0.55, p.body_cy + p.body_ry * 0.45);
    let front_shoulder = (p.body_cx + p.body_rx * 0.55, p.body_cy + p.body_ry * 0.38);

    let leg_bf = line_path(back_hip, p.back_far_paw);
    let leg_bn = line_path((back_hip.0 + 4.0, back_hip.1), p.back_near_paw);
    let leg_ff = line_path(front_shoulder, p.front_far_paw);
    let leg_fn = line_path((front_shoulder.0 + 3.0, front_shoulder.1), p.front_near_paw);

    // ------------------------------------------------------------------
    // PASS 1: Unified crisp white sticker outer silhouette (no inner seams)
    // ------------------------------------------------------------------
    let white = solid_paint(palette.outline);
    let outline_fill_stroke = round_stroke(7.0);
    let tail_outline_stroke = round_stroke(15.0);
    let leg_outline_stroke = round_stroke(15.5);

    pixmap.stroke_path(
        &tail_path,
        &white,
        &tail_outline_stroke,
        Transform::identity(),
        None,
    );
    if p.show_legs {
        for leg in [&leg_bf, &leg_ff, &leg_bn, &leg_fn] {
            pixmap.stroke_path(
                leg,
                &white,
                &leg_outline_stroke,
                Transform::identity(),
                None,
            );
        }
    }
    pixmap.stroke_path(&body_path, &white, &outline_fill_stroke, body_xf, None);
    pixmap.fill_path(&body_path, &white, FillRule::Winding, body_xf, None);
    pixmap.stroke_path(&ear_l, &white, &outline_fill_stroke, head_xf, None);
    pixmap.stroke_path(&ear_r, &white, &outline_fill_stroke, head_xf, None);
    pixmap.fill_path(&ear_l, &white, FillRule::Winding, head_xf, None);
    pixmap.fill_path(&ear_r, &white, FillRule::Winding, head_xf, None);
    pixmap.stroke_path(&head_path, &white, &outline_fill_stroke, head_xf, None);
    pixmap.fill_path(&head_path, &white, FillRule::Winding, head_xf, None);

    // ------------------------------------------------------------------
    // PASS 2: Colored layers (back-to-front depth ordering)
    // ------------------------------------------------------------------
    let body_paint = solid_paint(palette.body);
    let dark_paint = solid_paint(palette.body_dark);
    let belly_paint = solid_paint(palette.belly);
    let paw_tip_paint = solid_paint(palette.paw_tip);
    let leg_stroke = round_stroke(9.0);
    let tail_stroke = round_stroke(8.8);

    // Far legs (slightly darker for 3D depth).
    if p.show_legs {
        pixmap.stroke_path(
            &leg_bf,
            &dark_paint,
            &leg_stroke,
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &leg_ff,
            &dark_paint,
            &leg_stroke,
            Transform::identity(),
            None,
        );
        let tip_bf = circle_path(p.back_far_paw.0, p.back_far_paw.1, 4.4);
        let tip_ff = circle_path(p.front_far_paw.0, p.front_far_paw.1, 4.4);
        pixmap.fill_path(
            &tip_bf,
            &paw_tip_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.fill_path(
            &tip_ff,
            &paw_tip_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // Tail + tabby tail rings if striped.
    pixmap.stroke_path(
        &tail_path,
        &body_paint,
        &tail_stroke,
        Transform::identity(),
        None,
    );
    if let Some(stripe_col) = palette.stripe {
        let sp = solid_paint(stripe_col);
        for t in [0.35_f32, 0.62, 0.85] {
            let pt = eval_cubic(p.tail_p0, p.tail_p1, p.tail_p2, p.tail_p3, t);
            let ring = circle_path(pt.0, pt.1, 3.8);
            pixmap.fill_path(&ring, &sp, FillRule::Winding, Transform::identity(), None);
        }
    }

    // Main torso + belly patch + tabby back stripes.
    pixmap.fill_path(&body_path, &body_paint, FillRule::Winding, body_xf, None);
    let belly_path = ellipse_path(
        p.body_cx + p.body_rx * 0.14,
        p.body_cy + p.body_ry * 0.30,
        p.body_rx * 0.56,
        p.body_ry * 0.46,
    );
    pixmap.fill_path(&belly_path, &belly_paint, FillRule::Winding, body_xf, None);

    if let Some(stripe_col) = palette.stripe {
        let sp = solid_paint(stripe_col);
        let st = round_stroke(3.2);
        for dx in [-10.0_f32, -2.0, 6.0] {
            let band = line_path(
                (p.body_cx + dx, p.body_cy - p.body_ry * 0.82),
                (p.body_cx + dx - 2.0, p.body_cy - p.body_ry * 0.15),
            );
            pixmap.stroke_path(&band, &sp, &st, body_xf, None);
        }
    }

    // Near legs + paws.
    if p.show_legs {
        pixmap.stroke_path(
            &leg_bn,
            &body_paint,
            &leg_stroke,
            Transform::identity(),
            None,
        );
        pixmap.stroke_path(
            &leg_fn,
            &body_paint,
            &leg_stroke,
            Transform::identity(),
            None,
        );
        let tip_bn = circle_path(p.back_near_paw.0, p.back_near_paw.1, 4.6);
        let tip_fn = circle_path(p.front_near_paw.0, p.front_near_paw.1, 4.8);
        pixmap.fill_path(
            &tip_bn,
            &paw_tip_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pixmap.fill_path(
            &tip_fn,
            &paw_tip_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        if p.show_paw_pad_front_near {
            let pad = circle_path(p.front_near_paw.0 + 1.0, p.front_near_paw.1, 2.5);
            let pad_paint = solid_paint(palette.nose);
            pixmap.fill_path(
                &pad,
                &pad_paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // Ears + pink inner ears.
    pixmap.fill_path(&ear_l, &body_paint, FillRule::Winding, head_xf, None);
    pixmap.fill_path(&ear_r, &body_paint, FillRule::Winding, head_xf, None);
    let inner_ear_paint = solid_paint(palette.inner_ear);
    let inner_l = triangle_path(
        (p.head_cx - 14.5, p.head_cy - 9.0),
        (
            p.head_cx - 15.5 - p.ear_tilt * 0.35,
            p.head_cy - 24.5 + p.ear_tilt * 0.25,
        ),
        (p.head_cx - 5.5, p.head_cy - 14.5),
    );
    let inner_r = triangle_path(
        (p.head_cx + 13.5, p.head_cy - 9.0),
        (
            p.head_cx + 12.5 - p.ear_tilt * 0.25,
            p.head_cy - 23.5 + p.ear_tilt * 0.25,
        ),
        (p.head_cx + 4.5, p.head_cy - 14.5),
    );
    pixmap.fill_path(&inner_l, &inner_ear_paint, FillRule::Winding, head_xf, None);
    pixmap.fill_path(&inner_r, &inner_ear_paint, FillRule::Winding, head_xf, None);

    // Head + muzzle + tabby forehead "M".
    pixmap.fill_path(&head_path, &body_paint, FillRule::Winding, head_xf, None);
    let muzzle = ellipse_path(p.head_cx + 3.0, p.head_cy + 5.5, 9.5, 6.2);
    pixmap.fill_path(&muzzle, &belly_paint, FillRule::Winding, head_xf, None);

    if let Some(stripe_col) = palette.stripe {
        let sp = solid_paint(stripe_col);
        let st = round_stroke(2.5);
        for dx in [-5.5_f32, 0.0, 5.5] {
            let mark = line_path(
                (p.head_cx + dx, p.head_cy - 15.5),
                (p.head_cx + dx * 0.75, p.head_cy - 8.0),
            );
            pixmap.stroke_path(&mark, &sp, &st, head_xf, None);
        }
    }

    // Eyes (transformed with head tilt!).
    let eye_lx = p.head_cx - 5.0;
    let eye_rx = p.head_cx + 10.0;
    let eye_y = p.head_cy - 1.5;

    match p.eye_mood {
        EyeMood::Open => {
            draw_open_eye_xf(
                pixmap,
                palette,
                eye_lx,
                eye_y,
                4.1,
                4.8,
                p.pupil_shift_x,
                head_xf,
            );
            draw_open_eye_xf(
                pixmap,
                palette,
                eye_rx,
                eye_y,
                4.1,
                4.8,
                p.pupil_shift_x,
                head_xf,
            );
        }
        EyeMood::Blink => {
            let lp = solid_paint(palette.mouth);
            let st = round_stroke(2.2);
            let b1 = line_path((eye_lx - 3.5, eye_y), (eye_lx + 3.5, eye_y));
            let b2 = line_path((eye_rx - 3.5, eye_y), (eye_rx + 3.5, eye_y));
            pixmap.stroke_path(&b1, &lp, &st, head_xf, None);
            pixmap.stroke_path(&b2, &lp, &st, head_xf, None);
        }
        EyeMood::Sleep => {
            let lp = solid_paint(palette.mouth);
            let st = round_stroke(2.2);
            let u1 = quad_path(
                (eye_lx - 3.8, eye_y - 0.5),
                (eye_lx, eye_y + 4.0),
                (eye_lx + 3.8, eye_y - 0.5),
            );
            let u2 = quad_path(
                (eye_rx - 3.8, eye_y - 0.5),
                (eye_rx, eye_y + 4.0),
                (eye_rx + 3.8, eye_y - 0.5),
            );
            pixmap.stroke_path(&u1, &lp, &st, head_xf, None);
            pixmap.stroke_path(&u2, &lp, &st, head_xf, None);
        }
        EyeMood::Happy => {
            let lp = solid_paint(palette.mouth);
            let st = round_stroke(2.3);
            let h1 = quad_path(
                (eye_lx - 4.0, eye_y + 1.5),
                (eye_lx, eye_y - 4.2),
                (eye_lx + 4.0, eye_y + 1.5),
            );
            let h2 = quad_path(
                (eye_rx - 4.0, eye_y + 1.5),
                (eye_rx, eye_y - 4.2),
                (eye_rx + 4.0, eye_y + 1.5),
            );
            pixmap.stroke_path(&h1, &lp, &st, head_xf, None);
            pixmap.stroke_path(&h2, &lp, &st, head_xf, None);
        }
        EyeMood::Dizzy => {
            let lp = solid_paint(palette.eye);
            let st = round_stroke(2.1);
            for cx in [eye_lx, eye_rx] {
                let d1 = line_path((cx - 3.2, eye_y - 3.2), (cx + 3.2, eye_y + 3.2));
                let d2 = line_path((cx + 3.2, eye_y - 3.2), (cx - 3.2, eye_y + 3.2));
                pixmap.stroke_path(&d1, &lp, &st, head_xf, None);
                pixmap.stroke_path(&d2, &lp, &st, head_xf, None);
            }
        }
    }

    if p.blush {
        draw_cheeks_xf(
            pixmap,
            palette,
            p.head_cx - 11.5,
            p.head_cy + 4.5,
            p.head_cx + 15.0,
            p.head_cy + 4.5,
            4.2,
            head_xf,
        );
    }

    // Nose, mouth, whiskers.
    draw_nose_and_mouth_xf(
        pixmap,
        palette,
        p.head_cx + 3.2,
        p.head_cy + 3.6,
        1.0,
        head_xf,
    );
    draw_whiskers_xf(
        pixmap,
        palette,
        p.head_cx + 2.5,
        p.head_cy + 4.5,
        0.95,
        head_xf,
    );
}

fn draw_open_eye(
    pixmap: &mut Pixmap,
    palette: CatPalette,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    pupil_shift_x: f32,
) {
    draw_open_eye_xf(
        pixmap,
        palette,
        cx,
        cy,
        rx,
        ry,
        pupil_shift_x,
        Transform::identity(),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_open_eye_xf(
    pixmap: &mut Pixmap,
    palette: CatPalette,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    pupil_shift_x: f32,
    xf: Transform,
) {
    let iris = ellipse_path(cx, cy, rx, ry);
    let iris_paint = solid_paint(palette.eye);
    pixmap.fill_path(&iris, &iris_paint, FillRule::Winding, xf, None);

    let pupil = ellipse_path(cx + pupil_shift_x * 0.35, cy, rx * 0.44, ry * 0.78);
    let pupil_paint = solid_paint(palette.pupil);
    pixmap.fill_path(&pupil, &pupil_paint, FillRule::Winding, xf, None);

    // Crisp white specular catchlight.
    let glint = circle_path(cx - rx * 0.30, cy - ry * 0.32, (rx * 0.32).max(1.2));
    let white = solid_paint(Color::WHITE);
    pixmap.fill_path(&glint, &white, FillRule::Winding, xf, None);
}

fn draw_cheeks(
    pixmap: &mut Pixmap,
    palette: CatPalette,
    lx: f32,
    ly: f32,
    rx: f32,
    ry: f32,
    radius: f32,
) {
    draw_cheeks_xf(
        pixmap,
        palette,
        lx,
        ly,
        rx,
        ry,
        radius,
        Transform::identity(),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_cheeks_xf(
    pixmap: &mut Pixmap,
    palette: CatPalette,
    lx: f32,
    ly: f32,
    rx: f32,
    ry: f32,
    radius: f32,
    xf: Transform,
) {
    let paint = solid_paint(palette.cheek);
    let cl = ellipse_path(lx, ly, radius, radius * 0.65);
    let cr = ellipse_path(rx, ry, radius, radius * 0.65);
    pixmap.fill_path(&cl, &paint, FillRule::Winding, xf, None);
    pixmap.fill_path(&cr, &paint, FillRule::Winding, xf, None);
}

fn draw_nose_and_mouth(pixmap: &mut Pixmap, palette: CatPalette, cx: f32, cy: f32, scale: f32) {
    draw_nose_and_mouth_xf(pixmap, palette, cx, cy, scale, Transform::identity());
}

fn draw_nose_and_mouth_xf(
    pixmap: &mut Pixmap,
    palette: CatPalette,
    cx: f32,
    cy: f32,
    scale: f32,
    xf: Transform,
) {
    let nose = triangle_path(
        (cx - 2.6 * scale, cy - 1.2 * scale),
        (cx + 2.6 * scale, cy - 1.2 * scale),
        (cx, cy + 2.0 * scale),
    );
    let nose_paint = solid_paint(palette.nose);
    pixmap.fill_path(&nose, &nose_paint, FillRule::Winding, xf, None);

    // Cute `:3` cat mouth.
    let mouth_paint = solid_paint(palette.mouth);
    let stroke = round_stroke(1.4 * scale);
    let ml = quad_path(
        (cx, cy + 2.0 * scale),
        (cx - 2.0 * scale, cy + 5.2 * scale),
        (cx - 4.2 * scale, cy + 3.0 * scale),
    );
    let mr = quad_path(
        (cx, cy + 2.0 * scale),
        (cx + 2.0 * scale, cy + 5.2 * scale),
        (cx + 4.2 * scale, cy + 3.0 * scale),
    );
    pixmap.stroke_path(&ml, &mouth_paint, &stroke, xf, None);
    pixmap.stroke_path(&mr, &mouth_paint, &stroke, xf, None);
}

fn draw_whiskers(pixmap: &mut Pixmap, palette: CatPalette, cx: f32, cy: f32, scale: f32) {
    draw_whiskers_xf(pixmap, palette, cx, cy, scale, Transform::identity());
}

fn draw_whiskers_xf(
    pixmap: &mut Pixmap,
    palette: CatPalette,
    cx: f32,
    cy: f32,
    scale: f32,
    xf: Transform,
) {
    let wp = solid_paint(palette.whisker);
    let st = round_stroke(1.25 * scale);
    let lines = [
        (
            (cx - 12.0 * scale, cy - 1.0 * scale),
            (cx - 22.0 * scale, cy - 3.0 * scale),
        ),
        (
            (cx - 12.0 * scale, cy + 2.0 * scale),
            (cx - 22.0 * scale, cy + 3.5 * scale),
        ),
        (
            (cx + 12.0 * scale, cy - 1.0 * scale),
            (cx + 22.0 * scale, cy - 3.0 * scale),
        ),
        (
            (cx + 12.0 * scale, cy + 2.0 * scale),
            (cx + 22.0 * scale, cy + 3.5 * scale),
        ),
    ];
    for (a, b) in lines {
        let lp = line_path(a, b);
        pixmap.stroke_path(&lp, &wp, &st, xf, None);
    }
}

fn solid_paint(color: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color);
    p.anti_alias = true;
    p
}

fn round_stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

fn circle_path(cx: f32, cy: f32, r: f32) -> Path {
    PathBuilder::from_circle(cx, cy, r).expect("valid circle")
}

fn ellipse_path(cx: f32, cy: f32, rx: f32, ry: f32) -> Path {
    let rect = tiny_skia::Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0)
        .expect("valid ellipse rect");
    PathBuilder::from_oval(rect).expect("valid ellipse")
}

fn triangle_path(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> Path {
    let mut pb = PathBuilder::new();
    pb.move_to(a.0, a.1);
    pb.line_to(b.0, b.1);
    pb.line_to(c.0, c.1);
    pb.close();
    pb.finish().expect("valid triangle")
}

fn line_path(a: (f32, f32), b: (f32, f32)) -> Path {
    let mut pb = PathBuilder::new();
    pb.move_to(a.0, a.1);
    pb.line_to(b.0, b.1);
    pb.finish().expect("valid line")
}

fn quad_path(a: (f32, f32), ctrl: (f32, f32), b: (f32, f32)) -> Path {
    let mut pb = PathBuilder::new();
    pb.move_to(a.0, a.1);
    pb.quad_to(ctrl.0, ctrl.1, b.0, b.1);
    pb.finish().expect("valid quad")
}

fn cubic_path(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) -> Path {
    let mut pb = PathBuilder::new();
    pb.move_to(p0.0, p0.1);
    pb.cubic_to(p1.0, p1.1, p2.0, p2.1, p3.0, p3.1);
    pb.finish().expect("valid cubic")
}

fn eval_cubic(
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    p3: (f32, f32),
    t: f32,
) -> (f32, f32) {
    let u = 1.0 - t;
    let tt = t * t;
    let uu = u * u;
    let uuu = uu * u;
    let ttt = tt * t;
    let x = uuu * p0.0 + 3.0 * uu * t * p1.0 + 3.0 * u * tt * p2.0 + ttt * p3.0;
    let y = uuu * p0.1 + 3.0 * uu * t * p1.1 + 3.0 * u * tt * p2.1 + ttt * p3.1;
    (x, y)
}
