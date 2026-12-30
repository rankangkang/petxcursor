use crate::manifest::{DirectionMode, PackManifest, PackMeta, RigSpec};
use petxcursor_core::state_machine::{resolve_action, PetAction};
use petxcursor_core::Direction8;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Single animation frame stored in premultiplied-alpha RGBA8 layout
/// for direct zero-conversion blitting with `tiny-skia`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteFrame {
    pub width: u32,
    pub height: u32,
    pub premul_rgba: Vec<u8>,
}

impl SpriteFrame {
    pub fn from_premul(width: u32, height: u32, premul_rgba: Vec<u8>) -> Self {
        debug_assert_eq!(premul_rgba.len(), (width as usize) * (height as usize) * 4);
        Self {
            width,
            height,
            premul_rgba,
        }
    }

    pub fn from_straight_rgba(width: u32, height: u32, straight: &[u8]) -> Self {
        Self::from_premul(width, height, premultiply_rgba8(straight))
    }

    /// Slices a rectangular region `(x, y, w, h)` from a straight-RGBA8 sheet and premultiplies it.
    pub fn slice_from_straight_sheet(
        sheet_rgba: &[u8],
        sheet_w: u32,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    ) -> Self {
        let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
        let src_stride = (sheet_w as usize) * 4;
        let dst_stride = (w as usize) * 4;
        for row in 0..(h as usize) {
            let src_start = ((y as usize) + row) * src_stride + (x as usize) * 4;
            let dst_start = row * dst_stride;
            let src_row = &sheet_rgba[src_start..src_start + dst_stride];
            let dst_row = &mut out[dst_start..dst_start + dst_stride];
            premultiply_row_into(src_row, dst_row);
        }
        Self {
            width: w,
            height: h,
            premul_rgba: out,
        }
    }

    /// Slices a rectangular region `(x, y, w, h)` from an already-premultiplied RGBA8 sheet.
    pub fn slice_from_premul_sheet(
        sheet_premul: &[u8],
        sheet_w: u32,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    ) -> Self {
        let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
        let src_stride = (sheet_w as usize) * 4;
        let dst_stride = (w as usize) * 4;
        for row in 0..(h as usize) {
            let src_start = ((y as usize) + row) * src_stride + (x as usize) * 4;
            let dst_start = row * dst_stride;
            out[dst_start..dst_start + dst_stride]
                .copy_from_slice(&sheet_premul[src_start..src_start + dst_stride]);
        }
        Self {
            width: w,
            height: h,
            premul_rgba: out,
        }
    }
}

/// Converts straight RGBA8 bytes into premultiplied RGBA8 with exact rounding (zero dark fringes).
pub fn premultiply_rgba8(straight: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; straight.len()];
    premultiply_row_into(straight, &mut out);
    out
}

#[inline]
fn premultiply_row_into(src: &[u8], dst: &mut [u8]) {
    for (s, d) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = s[3] as u16;
        if a == 255 {
            d.copy_from_slice(s);
        } else if a == 0 {
            d.copy_from_slice(&[0, 0, 0, 0]);
        } else {
            d[0] = ((s[0] as u16 * a + 127) / 255) as u8;
            d[1] = ((s[1] as u16 * a + 127) / 255) as u8;
            d[2] = ((s[2] as u16 * a + 127) / 255) as u8;
            d[3] = s[3];
        }
    }
}

/// Decoded animation clip containing one or more directional rows of premultiplied frames.
#[derive(Debug, Clone)]
pub struct AnimationClip {
    pub action: PetAction,
    pub directions: DirectionMode,
    pub fps: f32,
    pub looping: bool,
    pub next: Option<PetAction>,
    pub sound: Option<String>,
    /// Indexed as `rows[dir_row][frame_index]`.
    pub rows: Vec<Vec<SpriteFrame>>,
}

impl AnimationClip {
    pub fn frame_count(&self) -> usize {
        self.rows.first().map_or(0, Vec::len)
    }

    pub fn dir_row_and_flip(&self, dir: Direction8, facing_left: bool) -> (usize, bool) {
        match self.directions {
            DirectionMode::OneFlip => (0, facing_left),
            DirectionMode::TwoLR => {
                let left = dir.is_left().unwrap_or(facing_left);
                (usize::from(left), false)
            }
            DirectionMode::FourDir => (
                dir.row_index_4dir().min(self.rows.len().saturating_sub(1)),
                false,
            ),
            DirectionMode::EightDir => (
                dir.row_index_8dir().min(self.rows.len().saturating_sub(1)),
                false,
            ),
        }
    }
}

/// Sampled frame returned for rendering.
#[derive(Debug, Clone, Copy)]
pub struct SampledFrame<'a> {
    pub frame: &'a SpriteFrame,
    pub resolved_action: PetAction,
    pub flip_x: bool,
    pub frame_index: usize,
}

/// Fully validated, decoded pet pack ready for zero-allocation rendering.
#[derive(Debug, Clone)]
pub struct LoadedPetPack {
    pub manifest: PackManifest,
    pub clips: BTreeMap<PetAction, AnimationClip>,
    pub icon: Option<SpriteFrame>,
    pub total_pixels: u64,
    pub source_path: Option<PathBuf>,
}

impl LoadedPetPack {
    pub fn id(&self) -> &str {
        &self.manifest.meta.id
    }

    pub fn is_procedural(&self) -> bool {
        self.manifest.rig.is_some() || crate::builtin::builtin_pack_ids().contains(&self.id())
    }

    pub fn has_action(&self, action: PetAction) -> bool {
        self.clips.contains_key(&action)
    }

    /// Resolves a requested action through the canonical fallback chain, returning the clip and playback multiplier.
    /// Only sprite-backed packs may call this; rig-only procedural packs have no animation clips.
    #[track_caller]
    pub fn resolve_clip(&self, requested: PetAction) -> (&AnimationClip, f32) {
        assert!(
            !self.clips.is_empty(),
            "rig-only procedural packs have no sprite clips; render them with Rig3dRenderer"
        );
        let resolved = resolve_action(requested, |a| self.clips.contains_key(&a));
        let clip = self
            .clips
            .get(&resolved.resolved)
            .or_else(|| self.clips.get(&PetAction::Idle))
            .expect("sprite pet pack must contain an idle animation");
        (clip, resolved.speed_multiplier)
    }

    /// Samples the appropriate frame for the given semantic action, facing direction, and elapsed time.
    /// Only sprite-backed packs may call this; rig-only procedural packs have no sprite frames.
    pub fn sample_frame(
        &self,
        action: PetAction,
        dir: Direction8,
        facing_left: bool,
        elapsed_secs: f32,
    ) -> SampledFrame<'_> {
        let (clip, speed_mult) = self.resolve_clip(action);
        let (row_idx, flip_x) = clip.dir_row_and_flip(dir, facing_left);
        let row = &clip.rows[row_idx];
        let count = row.len().max(1);
        let effective_fps = (clip.fps * speed_mult).max(0.1);
        let raw_idx = if elapsed_secs.is_finite() && elapsed_secs > 0.0 {
            (elapsed_secs * effective_fps).floor() as usize
        } else {
            0
        };
        let frame_index = if clip.looping {
            raw_idx % count
        } else {
            raw_idx.min(count - 1)
        };

        SampledFrame {
            frame: &row[frame_index],
            resolved_action: clip.action,
            flip_x,
            frame_index,
        }
    }
}

/// Lightweight pack metadata scanned without decoding full sprite sheets (for settings lists).
#[derive(Debug, Clone, PartialEq)]
pub struct PackSummary {
    pub meta: PackMeta,
    pub builtin: bool,
    pub source_path: Option<PathBuf>,
    pub animation_count: usize,
    pub rig: Option<RigSpec>,
}

impl PackSummary {
    pub fn is_procedural(&self) -> bool {
        self.rig.is_some() || self.builtin
    }
}

/// Single-active-pack cache ensuring the resident process holds at most one decoded atlas in RAM.
#[derive(Debug, Default)]
pub struct PackCache {
    active: Option<LoadedPetPack>,
}

impl PackCache {
    pub fn new() -> Self {
        Self { active: None }
    }

    pub fn active(&self) -> Option<&LoadedPetPack> {
        self.active.as_ref()
    }

    pub fn active_id(&self) -> Option<&str> {
        self.active.as_ref().map(LoadedPetPack::id)
    }

    /// Replaces the currently cached pack, dropping any previously loaded textures immediately.
    pub fn set_active(&mut self, pack: LoadedPetPack) -> &LoadedPetPack {
        self.active = Some(pack);
        self.active.as_ref().expect("just inserted")
    }

    pub fn clear(&mut self) {
        self.active = None;
    }
}
