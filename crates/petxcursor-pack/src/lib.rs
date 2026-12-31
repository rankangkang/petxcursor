pub mod atlas;
pub mod builtin;
pub mod loader;
pub mod manifest;
mod sdf_baker;

pub use atlas::{
    premultiply_rgba8, AnimationClip, LoadedPetPack, PackCache, PackSummary, SampledFrame,
    SpriteFrame,
};
pub use builtin::{
    builtin_pack, builtin_pack_ids, builtin_pack_light, builtin_summaries, is_builtin_v2_pack_id,
    render_builtin_app_icon_ico, render_builtin_app_icon_png, BUILTIN_BLACK_CAT_ID,
    BUILTIN_CALICO_CAT_ID, BUILTIN_GOLDEN_HAMSTER_ID, BUILTIN_MINT_SLIME_ID, BUILTIN_ORANGE_CAT_ID,
    BUILTIN_SCARF_PENGUIN_ID, BUILTIN_SHIBA_BLACK_ID, BUILTIN_SHIBA_YELLOW_ID,
    BUILTIN_SNOW_GHOST_ID, BUILTIN_TUXEDO_CAT_ID,
};
pub use loader::{
    delete_pack_from_dir, export_pack_template, format_pack_error, import_pack_to_dir,
    list_all_pack_summaries, load_pack, load_pack_from_archive, load_pack_from_dir,
    load_with_fallback, scan_archive_summary, scan_pack_summary, ExportedTemplate, PackError,
    MAX_ARCHIVE_BYTES, MAX_ENTRY_BYTES,
};
pub use manifest::{
    parse_hex_rgba, validate_manifest, validate_relative_asset_path, validate_sheet_bounds,
    AnimationSpec, CoatPattern, CursorConfig, DirectionMode, DisplayConfig, EarShape, EyeStyle,
    FilterMode, FollowConfig, MarkingAxis, MarkingShape, MarkingTarget, NoseStyle, PackManifest,
    PackMeta, PartBlendMode, PartMotionSpec, PartShape, RigArchetype, RigBone, RigFaceSpec,
    RigMarkingSpec, RigPartSpec, RigPreset, RigSpec, RigVoice, ShadowConfig, SheetSpec, TailShape,
    ValidationIssue, WalkStance, MAX_PACK_PIXELS, MAX_SHEET_DIMENSION, PACK_SCHEMA_VERSION,
    PACK_SCHEMA_VERSION_V2,
};
