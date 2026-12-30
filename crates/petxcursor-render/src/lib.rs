pub mod app_icon;
pub mod compositor;
pub mod cursor_draw;
pub mod effects;
pub mod rig3d;
pub mod rig3d_fx;
pub mod skeleton3d;

pub use app_icon::{
    pixmap_to_straight_rgba, render_pack_app_icon_ico, render_pack_app_icon_pixmap,
    render_pack_app_icon_png, render_paw_mark_pixmap, render_sprite_app_icon_pixmap,
    render_studio_app_icon_ico, render_studio_app_icon_pixmap, render_studio_app_icon_png,
    render_studio_style_app_icon_pixmap,
};
pub use compositor::{
    rgba_to_bgra_in_place, Compositor, PetOpacityParams, ProceduralRenderRequest, RenderError,
    RenderRequest, SpotlightFade, MAX_LOGICAL_CANVAS_SIZE,
};
pub use cursor_draw::{draw_cursor, CursorDrawParams};
pub use effects::{draw_effects, PositionedEffect};
pub use rig3d::{
    draw_click_ripple, draw_distant_hotspot_dot, estimate_rig_budget,
    estimate_rig_budget_for_extras, estimate_rig_budget_for_style, validate_rig_budget,
    CoatPalette, CompiledMarking, CompiledPart, CompiledPartMotion, CompiledRig, CompiledRigExtras,
    CompiledSolidPart, ProceduralCoat, ProceduralStyle, ResolvedFaceConfig, Rig3dOptions,
    Rig3dRenderer, RigBudget, RigBudgetSource,
};
pub use skeleton3d::{
    eval_ear_slice_for_profile, project_22, solve_skeleton, solve_skeleton_for_profile,
    solve_skeleton_for_species, tail_radius_for_profile, ProjectedPt, RigProfile, SkeletonDebug,
    SolvedSkeleton, SpeciesRig, Vec3,
};
