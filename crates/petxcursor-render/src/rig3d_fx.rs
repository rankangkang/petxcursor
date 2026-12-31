//! 3D skull facial decals (eyes, dizzy spirals, happy arcs, open mouth with tongue & fangs,
//! 8-spoke forehead loading spinner), sticker-outlined procedural FX (`Zzz`, amber hearts,
//! 3D depth-sorted orbiting stars, flanking purr arcs, directional paw bursts, boiling
//! `"MEOW!"` vector cloud + hand-drawn stroke font), and color-coded skeleton debug (`xV`).

use std::f64::consts::PI;

use petxcursor_core::controller::{COS_ELEV, SIN_ELEV};
use petxcursor_core::pose::{clamp_f64, mix_f64, smoothstep_f64, CatPose};
use petxcursor_core::RigArchetype;
use petxcursor_pack::{EyeStyle, NoseStyle, RigVoice};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::rig3d::{
    rgba, rgba_alpha, CoatPalette, ResolvedFaceConfig, AMBER_RGBA, INK_RGBA, PART_MUZZLE,
    PART_SKULL, STICKER_RGBA,
};
use crate::skeleton3d::{project_22, SkeletonDebug, SolvedSkeleton, Vec3, TWO_PI};

const SPIN_EL: f64 = 0.99;
const SPIN_R: f64 = 7.4;
const SPOKE_L: f64 = 5.4;
const SPOKE_W: f64 = 3.5;

fn fill_path_checked(pixmap: &mut Pixmap, path: &Path, paint: &Paint, xf: Transform) {
    let bounds = path.bounds();
    if bounds.width() > 1e-4 && bounds.height() > 1e-4 {
        pixmap.fill_path(path, paint, FillRule::Winding, xf, None);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxLayer {
    Back,
    Front,
}

#[derive(Debug, Clone, Copy)]
struct DecalPt {
    u: f64,
    v: f64,
    f: f64,
    ok: bool,
}

/// Projects tangent-plane `(bx, by)` offsets onto the 3D skull ellipsoid (`CV` in `app.js`).
fn make_skull_decal<'a, D>(
    skel: &'a SolvedSkeleton,
    az: f64,
    el: f64,
    bias: f64,
    depth_at: &'a D,
) -> impl Fn(f64, f64) -> DecalPt + 'a
where
    D: Fn(f64, f64, u32) -> f64,
{
    let k = skel.profile.skull_radii;
    let head_scale = skel.profile.head_scale;
    let dx = az.sin() * el.cos();
    let dy = el.sin();
    let dz = az.cos() * el.cos();
    let inv = 1.0 / ((dx / k[0]).powi(2) + (dy / k[1]).powi(2) + (dz / k[2]).powi(2)).sqrt();
    let gx = dx * inv;
    let gy = dy * inv;
    let gz = dz * inv;
    let n = Vec3::new(gx / (k[0] * k[0]), gy / (k[1] * k[1]), gz / (k[2] * k[2]))
        .norm_or(Vec3::new(0.0, 0.0, 1.0));
    let tan_x = Vec3::new(n.z, 0.0, -n.x).norm_or(Vec3::new(1.0, 0.0, 0.0));
    let tan_y = n.cross(tan_x);
    let excl = (1u32 << PART_SKULL) | (1u32 << PART_MUZZLE);

    move |bx: f64, by: f64| {
        let mut lx = gx + tan_x.x * bx + tan_y.x * by;
        let mut ly = gy + tan_x.y * bx + tan_y.y * by;
        let mut lz = gz + tan_x.z * bx + tan_y.z * by;
        let s = 1.0 / ((lx / k[0]).powi(2) + (ly / k[1]).powi(2) + (lz / k[2]).powi(2)).sqrt();
        lx *= s;
        ly *= s;
        lz *= s;

        let nx = lx / (k[0] * k[0]);
        let ny = ly / (k[1] * k[1]);
        let nz = lz / (k[2] * k[2]);
        let nlen = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-9);
        let ha = &skel.head_axes;
        let wy = ha.x.y * nx + ha.y.y * ny + ha.z.y * nz;
        let wz = ha.x.z * nx + ha.y.z * ny + ha.z.z * nz;
        let world = skel.head_pt(lx, ly, lz);
        let facing = (wy * SIN_ELEV + wz * COS_ELEV) / nlen / head_scale;
        let u = world.x;
        let v = world.z * SIN_ELEV - world.y * COS_ELEV;
        let depth = world.z * COS_ELEV + world.y * SIN_ELEV;
        DecalPt {
            u,
            v,
            f: facing,
            ok: facing > 0.06 && depth_at(u, v, excl) < depth + bias,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_decal(
    pixmap: &mut Pixmap,
    pts: &[DecalPt],
    closed: bool,
    width: f64,
    min_w: f64,
    color: [u8; 4],
    alpha: f32,
    xf: Transform,
) {
    let n = pts.len();
    let mut sum_f = 0.0;
    let mut vis = 0usize;
    for p in pts {
        if p.ok {
            sum_f += p.f;
            vis += 1;
        }
    }
    if vis < 2 {
        return;
    }
    let lw = min_w.max(width * (0.45 + 0.55 * clamp_f64((sum_f / vis as f64) * 1.15, 0.0, 1.0)));
    let mut pb = PathBuilder::new();
    if closed && vis == n {
        for (i, p) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(p.u as f32, p.v as f32);
            } else {
                pb.line_to(p.u as f32, p.v as f32);
            }
        }
        pb.close();
    } else {
        let mut start = 0usize;
        if closed {
            while start < n && pts[start].ok {
                start += 1;
            }
        }
        let mut down = false;
        for s in 0..n {
            let p = pts[(start + s) % n];
            if p.ok {
                if down {
                    pb.line_to(p.u as f32, p.v as f32);
                } else {
                    pb.move_to(p.u as f32, p.v as f32);
                }
                down = true;
            } else {
                down = false;
            }
        }
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(rgba_alpha(color, alpha));
        paint.anti_alias = true;
        let stroke = Stroke {
            width: lw as f32,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, xf, None);
    }
}

/// Extra outward azimuth used only while the lids are closed.
///
/// Close-set cartoon eyes can keep their open size and placement, then slide
/// apart as the lids shut so the two closed strokes do not merge at the midline.
fn closed_eye_az_spread(skull_rx: f64, eye_az: f64, eye_el: f64, eye_r: f64, eye_w: f64) -> f64 {
    let rx = skull_rx.max(1.0);
    let el_cos = eye_el.cos().abs().max(0.20);
    let center_x = rx * eye_az.sin() * el_cos;
    let closed_half = eye_r * 0.92 + eye_w * 0.58;
    let gap = 2.0 * (center_x - closed_half);
    const MIN_GAP: f64 = 3.4;
    let need = (MIN_GAP - gap).max(0.0);
    if need <= 0.0 {
        return 0.0;
    }
    ((need * 0.5) / (rx * el_cos)).min(0.18)
}

/// Renders 3D skull eyes, open mouth (with tongue & fangs), and forehead loading spinner (`DV`).
#[allow(clippy::too_many_arguments)]
pub fn draw_face_decals<D>(
    pixmap: &mut Pixmap,
    skel: &SolvedSkeleton,
    pose: &CatPose,
    palette: &CoatPalette,
    face: ResolvedFaceConfig,
    eff_scale: f64,
    hi_detail: bool,
    xf: Transform,
    depth_at: D,
) where
    D: Fn(f64, f64, u32) -> f64,
{
    let min_w = 0.95 / eff_scale.max(0.25);
    let has_muzzle = skel.profile.has_muzzle;
    let eyes = &pose.eyes;
    let open = clamp_f64(eyes.open, 0.0, 1.25);
    let happy = clamp_f64(eyes.happy, 0.0, 1.0);
    let dizzy = clamp_f64(eyes.dizzy, 0.0, 1.0);

    let eye_r = palette.eye_r;
    let eye_w = palette.eye_w;
    let lid_w = happy.max(1.0 - smoothstep_f64(0.3, 0.55, open));
    let lid_t = smoothstep_f64(0.35, 0.65, lid_w);
    let closed_spread = closed_eye_az_spread(
        skel.profile.skull_radii[0],
        face.eye_az,
        face.eye_el,
        eye_r,
        eye_w,
    );
    let eye_az = (face.eye_az + lid_t * closed_spread).min(0.90);

    // Eyes (left + right)
    for side in [1.0, -1.0] {
        let proj = make_skull_decal(
            skel,
            side * eye_az + clamp_f64(eyes.look_x, -1.0, 1.0) * 0.09,
            face.eye_el + clamp_f64(eyes.look_y, -1.0, 1.0) * 0.09,
            if has_muzzle { 4.2 } else { 0.3 },
            &depth_at,
        );
        let alpha = smoothstep_f64(0.08, 0.26, proj(0.0, 0.0).f) as f32;
        if alpha <= 0.0 {
            continue;
        }
        let stroke_col = if dizzy > 0.5 || lid_w > 0.5 {
            palette.lid
        } else {
            palette.eye
        };

        if dizzy > 0.5 {
            let segs = if hi_detail { 44 } else { 30 };
            let phase = eyes.phase * side;
            let r_max = eye_r + 0.5;
            let mut pts = Vec::with_capacity(segs + 1);
            for i in 0..=segs {
                let u = i as f64 / segs as f64;
                let ang = u * TWO_PI * 2.15 + phase;
                let r = r_max * (0.06 + 0.94 * u);
                pts.push(proj(ang.cos() * r * side, ang.sin() * r));
            }
            stroke_decal(
                pixmap,
                &pts,
                false,
                eye_w * 0.92,
                min_w,
                stroke_col,
                alpha,
                xf,
            );
            continue;
        }

        let r = eye_r * mix_f64(1.0, 0.75, dizzy * 2.0);
        let segs = if hi_detail { 40 } else { 26 };
        let p = open.min(1.0);
        let mut top = if p > 0.12 {
            mix_f64(0.3, 1.0, (p - 0.12) / 0.88)
        } else {
            mix_f64(-0.5, 0.3, p / 0.12)
        };
        let mut bot = mix_f64(-0.5, -1.0, (p / 0.3).min(1.0));
        let tilt = 0.16
            * smoothstep_f64(0.0, 0.3, p)
            * (1.0 - smoothstep_f64(0.45, 0.95, p))
            * (1.0 - happy)
            * side;
        if open > 1.0 {
            top = open;
            bot = -open;
        }
        top = mix_f64(top, 0.62, happy);
        bot = mix_f64(bot, 0.62, happy);
        let y_off = mix_f64(mix_f64(1.2, 0.0, p), -2.0, happy);
        let closed_x = if closed_spread > 0.0 { 0.92 } else { 1.04 };
        let x_scale = mix_f64(1.0, closed_x, happy.max(1.0 - p));
        let y_aspect = mix_f64(face.eye_aspect, mix_f64(1.0, face.eye_aspect, 0.35), lid_t);

        let mut pts = Vec::with_capacity(segs);
        for k in 0..segs {
            let ang = k as f64 / segs as f64 * TWO_PI;
            let sa = ang.sin();
            let ca = ang.cos();
            let dy = if sa > 0.0 {
                top * sa - tilt * ca * sa
            } else {
                -bot * sa
            };
            pts.push(proj(ca * r * x_scale, y_off + r * dy * y_aspect));
        }

        if face.eye_style == EyeStyle::Cartoon && lid_w <= 0.5 {
            let fill_pts = |pixmap: &mut Pixmap,
                            poly: &[DecalPt],
                            min_pts: usize,
                            col: [u8; 4],
                            a_mul: f32|
             -> bool {
                let mut pb = PathBuilder::new();
                let mut count = 0usize;
                for pt in poly {
                    if pt.ok {
                        if count == 0 {
                            pb.move_to(pt.u as f32, pt.v as f32);
                        } else {
                            pb.line_to(pt.u as f32, pt.v as f32);
                        }
                        count += 1;
                    }
                }
                if count > min_pts {
                    pb.close();
                    if let Some(path) = pb.finish() {
                        let mut paint = Paint::default();
                        paint.set_color(rgba_alpha(col, alpha * a_mul));
                        paint.anti_alias = true;
                        fill_path_checked(pixmap, &path, &paint, xf);
                        return true;
                    }
                }
                false
            };

            // Draw solid sclera oval (`palette.eye`); only draw pupil & glint if sclera rendered.
            if fill_pts(pixmap, &pts, 5, palette.eye, 1.0) {
                let pupil_col = palette.pupil.unwrap_or([0x0A, 0x0A, 0x0D, 0xFF]);
                // Keep pupil strictly inside the live [bot, top] aperture (including happy lower lid).
                let ap_bot = bot * y_aspect * r;
                let ap_top = top * y_aspect * r;
                let ap_h = (ap_top - ap_bot).max(0.0);
                if ap_h > 0.35 {
                    let ap_mid = 0.5 * (ap_bot + ap_top);
                    let pr_x = r * 0.44 * x_scale;
                    let pr_y = (r * 0.50 * y_aspect * p.clamp(0.35, 1.0)).min(ap_h * 0.44);
                    let max_gy = (ap_h * 0.5 - pr_y).max(0.0);
                    let max_gx = (r * x_scale - pr_x).max(0.0);
                    let gaze_x = clamp_f64(eyes.look_x * r * 0.22, -max_gx, max_gx);
                    let gaze_y =
                        ap_mid + clamp_f64(eyes.look_y * r * 0.22 * y_aspect, -max_gy, max_gy);
                    let mut pupil_pts = Vec::with_capacity(segs);
                    for k in 0..segs {
                        let ang = k as f64 / segs as f64 * TWO_PI;
                        pupil_pts.push(proj(
                            gaze_x + ang.cos() * pr_x,
                            y_off + gaze_y + ang.sin() * pr_y,
                        ));
                    }
                    if fill_pts(pixmap, &pupil_pts, 5, pupil_col, 1.0) {
                        // Tiny crisp specular highlight dot bounded safely inside the pupil.
                        let min_pr = pr_x.min(pr_y);
                        let glint_r = (r * 0.14).min(min_pr * 0.36);
                        if glint_r > 0.12 {
                            let gx = gaze_x - side * (r * 0.10).min((pr_x - glint_r).max(0.0));
                            let gy = y_off + gaze_y + (pr_y * 0.32).min((pr_y - glint_r).max(0.0));
                            let mut glint_pts = Vec::with_capacity(12);
                            for k in 0..12 {
                                let ang = k as f64 / 12.0 * TWO_PI;
                                glint_pts
                                    .push(proj(gx + ang.cos() * glint_r, gy + ang.sin() * glint_r));
                            }
                            fill_pts(pixmap, &glint_pts, 2, palette.eye, 0.92);
                        }
                    }
                }
            }
            continue;
        }

        if let Some(pupil_col) = palette.pupil {
            if lid_w <= 0.5 {
                let mut pb = PathBuilder::new();
                let mut count = 0usize;
                for pt in &pts {
                    if pt.ok {
                        if count == 0 {
                            pb.move_to(pt.u as f32, pt.v as f32);
                        } else {
                            pb.line_to(pt.u as f32, pt.v as f32);
                        }
                        count += 1;
                    }
                }
                if count > 5 {
                    pb.close();
                    if let Some(path) = pb.finish() {
                        let mut paint = Paint::default();
                        paint.set_color(rgba_alpha(pupil_col, alpha));
                        paint.anti_alias = true;
                        fill_path_checked(pixmap, &path, &paint, xf);
                    }
                }
            }
        }
        stroke_decal(
            pixmap,
            &pts,
            true,
            eye_w * mix_f64(1.0, 1.12, happy),
            min_w,
            stroke_col,
            alpha,
            xf,
        );
    }

    // Cute 3D nose decal (dark button nose on muzzle tip for Shibas, petite pink nose for Tuxedo/Calico)
    let nose_scale = face.nose_scale;
    match face.nose_style {
        NoseStyle::None | NoseStyle::Beak => {}
        NoseStyle::Button => {
            let nose_col = palette.nose.unwrap_or([0x2B, 0x23, 0x20, 0xFF]);
            if has_muzzle {
                let hz_n = skel.head_axes.z.norm_or(Vec3::new(0.0, 0.0, 1.0));
                let hx_n = skel.head_axes.x.norm_or(Vec3::new(1.0, 0.0, 0.0));
                let hy_n = skel.head_axes.y.norm_or(Vec3::new(0.0, 1.0, 0.0));
                let nose_w = skel
                    .muzzle_tip
                    .add_scaled(hz_n, skel.muzzle_r1 * 0.88)
                    .add_scaled(hy_n, 0.85);
                let facing = hz_n.y * SIN_ELEV + hz_n.z * COS_ELEV;
                let np = project_22(nose_w);
                let excl = (1u32 << PART_SKULL) | (1u32 << PART_MUZZLE);
                let alpha = smoothstep_f64(-0.10, 0.22, facing) as f32;
                if alpha > 0.02 && depth_at(np.x, np.y, excl) < np.depth + 8.5 {
                    let mut pb = PathBuilder::new();
                    let segs = 24;
                    for i in 0..segs {
                        let ang = i as f64 / segs as f64 * TWO_PI;
                        let ca = ang.cos();
                        let sa = ang.sin();
                        let widen = 1.0 + 0.05 * sa;
                        let pt = project_22(
                            nose_w
                                .add_scaled(hx_n, ca * 3.6 * widen * nose_scale)
                                .add_scaled(hy_n, sa * 2.9 * nose_scale),
                        );
                        if i == 0 {
                            pb.move_to(pt.x as f32, pt.y as f32);
                        } else {
                            pb.line_to(pt.x as f32, pt.y as f32);
                        }
                    }
                    pb.close();
                    if let Some(path) = pb.finish() {
                        let mut paint = Paint::default();
                        paint.set_color(rgba_alpha(nose_col, alpha));
                        paint.anti_alias = true;
                        fill_path_checked(pixmap, &path, &paint, xf);
                    }
                }
            } else {
                let proj = make_skull_decal(skel, 0.0, -0.17, 1.0, &depth_at);
                let alpha = smoothstep_f64(0.10, 0.28, proj(0.0, 0.0).f) as f32;
                if alpha > 0.02 {
                    let mut pb = PathBuilder::new();
                    let segs = 24;
                    for i in 0..segs {
                        let ang = i as f64 / segs as f64 * TWO_PI;
                        let ca = ang.cos();
                        let sa = ang.sin();
                        let widen = if sa > 0.0 { 1.10 } else { 0.94 };
                        let pt = proj(ca * 2.55 * widen * nose_scale, sa * 2.0 * nose_scale);
                        if i == 0 {
                            pb.move_to(pt.u as f32, pt.v as f32);
                        } else {
                            pb.line_to(pt.u as f32, pt.v as f32);
                        }
                    }
                    pb.close();
                    if let Some(path) = pb.finish() {
                        let mut paint = Paint::default();
                        paint.set_color(rgba_alpha(nose_col, alpha));
                        paint.anti_alias = true;
                        fill_path_checked(pixmap, &path, &paint, xf);
                    }
                }
            }
        }
        NoseStyle::Default => {
            if let Some(nose_col) = palette.nose {
                if has_muzzle {
                    let hz_n = skel.head_axes.z.norm_or(Vec3::new(0.0, 0.0, 1.0));
                    let hx_n = skel.head_axes.x.norm_or(Vec3::new(1.0, 0.0, 0.0));
                    let hy_n = skel.head_axes.y.norm_or(Vec3::new(0.0, 1.0, 0.0));
                    let nose_w = skel
                        .muzzle_tip
                        .add_scaled(hz_n, skel.muzzle_r1 * 0.88)
                        .add_scaled(hy_n, 0.85);
                    let facing = hz_n.y * SIN_ELEV + hz_n.z * COS_ELEV;
                    let np = project_22(nose_w);
                    let excl = (1u32 << PART_SKULL) | (1u32 << PART_MUZZLE);
                    let alpha = smoothstep_f64(-0.10, 0.22, facing) as f32;
                    if alpha > 0.02 && depth_at(np.x, np.y, excl) < np.depth + 8.5 {
                        let mut pb = PathBuilder::new();
                        let segs = 20;
                        for i in 0..segs {
                            let ang = i as f64 / segs as f64 * TWO_PI;
                            let ca = ang.cos();
                            let sa = ang.sin();
                            // Soft rounded-triangular Shiba button nose slightly wider on top.
                            let widen = if sa > 0.0 { 1.08 } else { 0.86 };
                            let pt = project_22(
                                nose_w
                                    .add_scaled(hx_n, ca * 3.7 * widen * nose_scale)
                                    .add_scaled(hy_n, sa * 2.55 * nose_scale),
                            );
                            if i == 0 {
                                pb.move_to(pt.x as f32, pt.y as f32);
                            } else {
                                pb.line_to(pt.x as f32, pt.y as f32);
                            }
                        }
                        pb.close();
                        if let Some(path) = pb.finish() {
                            let mut paint = Paint::default();
                            paint.set_color(rgba_alpha(nose_col, alpha));
                            paint.anti_alias = true;
                            fill_path_checked(pixmap, &path, &paint, xf);
                        }
                    }
                } else {
                    let proj = make_skull_decal(skel, 0.0, -0.17, 1.0, &depth_at);
                    let alpha = smoothstep_f64(0.10, 0.28, proj(0.0, 0.0).f) as f32;
                    if alpha > 0.02 {
                        let mut pb = PathBuilder::new();
                        let segs = 16;
                        for i in 0..segs {
                            let ang = i as f64 / segs as f64 * TWO_PI;
                            let ca = ang.cos();
                            let sa = ang.sin();
                            let widen = if sa > 0.0 { 1.12 } else { 0.72 };
                            let pt = proj(ca * 2.1 * widen * nose_scale, sa * 1.45 * nose_scale);
                            if i == 0 {
                                pb.move_to(pt.u as f32, pt.v as f32);
                            } else {
                                pb.line_to(pt.u as f32, pt.v as f32);
                            }
                        }
                        pb.close();
                        if let Some(path) = pb.finish() {
                            let mut paint = Paint::default();
                            paint.set_color(rgba_alpha(nose_col, alpha));
                            paint.anti_alias = true;
                            fill_path_checked(pixmap, &path, &paint, xf);
                        }
                    }
                }
            }
        }
    }

    // Open 3D mouth with pink tongue and white fangs
    let mouth_open = clamp_f64(pose.mouth.open, 0.0, 1.15);
    if mouth_open > 0.03 && face.nose_style != NoseStyle::Beak {
        let proj = make_skull_decal(
            skel,
            0.0,
            face.mouth_el,
            if has_muzzle { 10.0 } else { 0.6 },
            &depth_at,
        );
        let alpha = smoothstep_f64(0.06, 0.24, proj(0.0, 0.0).f) as f32;
        if alpha > 0.0 {
            let hz_n = skel.head_axes.z.norm_or(Vec3::new(0.0, 0.0, 1.0));
            let hx_n = skel.head_axes.x.norm_or(Vec3::new(1.0, 0.0, 0.0));
            let hy_n = skel.head_axes.y.norm_or(Vec3::new(0.0, 1.0, 0.0));
            let rx = mix_f64(
                2.5,
                if has_muzzle { 5.6 } else { 8.0 },
                mouth_open.min(1.0).sqrt(),
            );
            let ry = (if has_muzzle { 9.2 } else { 12.5 }) * mouth_open;
            let qy = 3.2;
            let segs = if hi_detail { 36 } else { 22 };
            let dog_mouth_origin = skel
                .muzzle_base
                .lerp(skel.muzzle_tip, 0.48)
                .add_scaled(hy_n, -3.6 + (face.mouth_el + 0.34) * 18.0)
                .add_scaled(hz_n, 2.8);

            let fill_poly = |pixmap: &mut Pixmap, pts: &[(f64, f64)], col: [u8; 4]| {
                let mut pb = PathBuilder::new();
                let mut vis = 0usize;
                for &(bx, by) in pts {
                    if has_muzzle {
                        let p = project_22(
                            dog_mouth_origin
                                .add_scaled(hx_n, bx)
                                .add_scaled(hy_n, by - 2.6),
                        );
                        if vis == 0 {
                            pb.move_to(p.x as f32, p.y as f32);
                        } else {
                            pb.line_to(p.x as f32, p.y as f32);
                        }
                        vis += 1;
                    } else {
                        let pt = proj(bx, by);
                        if pt.ok {
                            if vis == 0 {
                                pb.move_to(pt.u as f32, pt.v as f32);
                            } else {
                                pb.line_to(pt.u as f32, pt.v as f32);
                            }
                            vis += 1;
                        }
                    }
                }
                if vis >= 3 {
                    pb.close();
                    if let Some(path) = pb.finish() {
                        let mut paint = Paint::default();
                        paint.set_color(rgba_alpha(col, alpha));
                        paint.anti_alias = true;
                        fill_path_checked(pixmap, &path, &paint, xf);
                    }
                }
            };

            let mut mouth_pts = Vec::with_capacity(segs);
            let mut tongue_pts = Vec::with_capacity(segs);
            for i in 0..segs {
                let ang = i as f64 / segs as f64 * TWO_PI;
                let sa = ang.sin();
                let ca = ang.cos();
                let w_mod = if sa < 0.0 { 1.0 - 0.1 * sa * sa } else { 1.0 };
                let my = qy - 1.6 * mouth_open + sa * if sa > 0.0 { 2.2 * mouth_open } else { ry };
                mouth_pts.push((ca * rx * w_mod, my));

                let ty =
                    qy - 1.6 * mouth_open - ry * 0.72 + sa * ry * if sa > 0.0 { 0.26 } else { 0.2 };
                tongue_pts.push((ca * rx * 0.62, ty));
            }
            fill_poly(pixmap, &mouth_pts, palette.mouth);
            fill_poly(pixmap, &tongue_pts, [0xF2, 0x87, 0x8C, 0xFF]);

            if mouth_open > 0.35 && skel.profile.voice == RigVoice::Cat && !has_muzzle {
                for side in [1.0, -1.0] {
                    fill_poly(
                        pixmap,
                        &[
                            (side * rx * 0.74, qy - 0.5 * mouth_open),
                            (side * rx * 0.34, qy + 0.3 * mouth_open),
                            (side * rx * 0.52, qy - 4.2 * mouth_open),
                        ],
                        [0xFF, 0xFF, 0xFF, 0xFF],
                    );
                }
            }
        }
    }

    if face.nose_style == NoseStyle::Beak {
        let beak_col = palette.nose.unwrap_or([0xF2, 0x9F, 0x3D, 0xFF]);
        let shade = |col: [u8; 4], mul: f32| -> [u8; 4] {
            [
                (col[0] as f32 * mul).round().clamp(0.0, 255.0) as u8,
                (col[1] as f32 * mul).round().clamp(0.0, 255.0) as u8,
                (col[2] as f32 * mul).round().clamp(0.0, 255.0) as u8,
                col[3],
            ]
        };
        let lower_col = shade(beak_col, 0.80);
        let line_col = shade(beak_col, 0.48);
        let cavity_col = shade(palette.mouth, 0.72);
        let s = nose_scale;
        let open = mouth_open.min(1.15);
        let gap = open * 5.2 * s;
        let beak_el = (face.mouth_el + 0.22).clamp(-0.34, 0.10);
        let proj = make_skull_decal(
            skel,
            0.0,
            beak_el,
            if has_muzzle { 10.0 } else { 0.6 },
            &depth_at,
        );
        let alpha = smoothstep_f64(0.06, 0.24, proj(0.0, 0.0).f) as f32;
        if alpha > 0.01 {
            let fill_poly =
                |pixmap: &mut Pixmap, pts: &[(f64, f64)], col: [u8; 4], alpha_mul: f32| {
                    let mut pb = PathBuilder::new();
                    let mut vis = 0usize;
                    for &(bx, by) in pts {
                        let pt = proj(bx, by);
                        if pt.ok {
                            if vis == 0 {
                                pb.move_to(pt.u as f32, pt.v as f32);
                            } else {
                                pb.line_to(pt.u as f32, pt.v as f32);
                            }
                            vis += 1;
                        }
                    }
                    if vis >= 3 {
                        pb.close();
                        if let Some(path) = pb.finish() {
                            let mut paint = Paint::default();
                            paint.set_color(rgba_alpha(col, alpha * alpha_mul));
                            paint.anti_alias = true;
                            fill_path_checked(pixmap, &path, &paint, xf);
                        }
                    }
                };
            let rounded_diamond =
                |ca: f64, sa: f64, hw: f64, top_h: f64, bot_h: f64, cy: f64| -> (f64, f64) {
                    const EXP: f64 = 1.48;
                    let x = ca.signum() * ca.abs().powf(EXP) * hw;
                    let y =
                        sa.signum() * sa.abs().powf(EXP) * if sa >= 0.0 { top_h } else { bot_h };
                    (x, cy + y)
                };

            if open > 0.03 {
                let mut cavity = [(0.0_f64, 0.0_f64); 20];
                let cy = -2.2 * s - gap * 0.45;
                let rx = (2.4 + 0.3 * open) * s;
                let ry = (0.9 + 1.6 * open) * s;
                const CAVITY_N: usize = 20;
                for (i, slot) in cavity.iter_mut().enumerate() {
                    let ang = i as f64 / CAVITY_N as f64 * TWO_PI;
                    *slot = (ang.cos() * rx, cy + ang.sin() * ry);
                }
                fill_poly(pixmap, &cavity, cavity_col, 1.0);
            }

            let mut lower = [(0.0_f64, 0.0_f64); 24];
            let lower_scale = 1.0 + 0.08 * open;
            const BEAK_N: usize = 24;
            for (i, slot) in lower.iter_mut().enumerate() {
                let ang = i as f64 / BEAK_N as f64 * TWO_PI;
                *slot = rounded_diamond(
                    ang.cos(),
                    ang.sin(),
                    2.9 * s * lower_scale,
                    1.25 * s * lower_scale,
                    1.75 * s * lower_scale,
                    -2.15 * s - gap,
                );
            }
            fill_poly(pixmap, &lower, lower_col, 1.0);

            let mut upper = [(0.0_f64, 0.0_f64); 24];
            for (i, slot) in upper.iter_mut().enumerate() {
                let ang = i as f64 / BEAK_N as f64 * TWO_PI;
                *slot =
                    rounded_diamond(ang.cos(), ang.sin(), 3.65 * s, 2.15 * s, 2.65 * s, 0.15 * s);
            }
            fill_poly(pixmap, &upper, beak_col, 1.0);

            if open <= 0.03 {
                let fold = [
                    proj(-2.25 * s, -1.55 * s),
                    proj(0.0, -1.80 * s),
                    proj(2.25 * s, -1.55 * s),
                ];
                stroke_decal(
                    pixmap,
                    &fold,
                    false,
                    0.78 * s,
                    min_w,
                    line_col,
                    alpha * 0.72,
                    xf,
                );
            }
        }
    }

    if face.whiskers {
        let whisk_col = [
            (palette.rim[0] as f32 * 0.68).round() as u8,
            (palette.rim[1] as f32 * 0.68).round() as u8,
            (palette.rim[2] as f32 * 0.68).round() as u8,
            0xFF,
        ];
        for side in [1.0, -1.0] {
            let proj = make_skull_decal(
                skel,
                side * 0.95,
                -0.20,
                if has_muzzle { 4.2 } else { 0.4 },
                &depth_at,
            );
            for (j, y0) in [-0.35, 1.05, 2.45].into_iter().enumerate() {
                let len = 8.4 - 0.85 * (j as f64 - 1.0).abs();
                let droop = (j as f64 - 1.0) * 1.35;
                let pts = [
                    proj(side * 1.2, y0),
                    proj(side * (1.2 + len * 0.5), y0 + droop * 0.4 - 0.18),
                    proj(side * (1.2 + len), y0 + droop),
                ];
                stroke_decal(pixmap, &pts, false, 0.82, min_w, whisk_col, 0.55, xf);
            }
        }
    }

    // 8-spoke forehead loading spinner
    let spin_alpha = clamp_f64(pose.spinner.alpha, 0.0, 1.0)
        * smoothstep_f64(
            -0.5,
            -0.15,
            skel.head_axes.z.y * SIN_ELEV + skel.head_axes.z.z * COS_ELEV,
        );
    if spin_alpha > 0.01 {
        let proj = make_skull_decal(skel, 0.0, SPIN_EL, 5.0, &depth_at);
        let half_len = (SPOKE_L - SPOKE_W) * 0.5;
        let half_w = SPOKE_W * 0.5;
        let phase = ((pose.spinner.phase % 1.0) + 1.0) % 1.0;

        for q in 0..8 {
            let ang = q as f64 / 8.0 * TWO_PI;
            let sa = ang.sin();
            let ca = ang.cos();
            let spoke_pt =
                |r_off: f64, t_off: f64| proj(-(sa * r_off) - ca * t_off, ca * r_off - sa * t_off);
            let mid = spoke_pt(SPIN_R, 0.0);
            let vis = if mid.ok {
                smoothstep_f64(0.16, 0.42, mid.f)
            } else {
                0.0
            };
            if vis < 0.02 {
                continue;
            }
            let k = ((phase - q as f64 / 8.0) % 1.0 + 1.0) % 1.0;
            let fade = smoothstep_f64(0.12, 0.98, k);
            let col = [
                mix_f64(palette.spin_hi[0] as f64, palette.spin_lo[0] as f64, fade).round() as u8,
                mix_f64(palette.spin_hi[1] as f64, palette.spin_lo[1] as f64, fade).round() as u8,
                mix_f64(palette.spin_hi[2] as f64, palette.spin_lo[2] as f64, fade).round() as u8,
                255,
            ];
            let mut pb = PathBuilder::new();
            for o in 0..14 {
                let end_sign = if o < 7 { 1.0 } else { -1.0 };
                let theta =
                    (o % 7) as f64 / 6.0 * PI - PI * 0.5 + if end_sign < 0.0 { PI } else { 0.0 };
                let pt = spoke_pt(
                    SPIN_R + end_sign * half_len + theta.cos() * half_w,
                    theta.sin() * half_w,
                );
                if o == 0 {
                    pb.move_to(pt.u as f32, pt.v as f32);
                } else {
                    pb.line_to(pt.u as f32, pt.v as f32);
                }
            }
            pb.close();
            if let Some(path) = pb.finish() {
                let mut paint = Paint::default();
                paint.set_color(rgba_alpha(col, (spin_alpha * vis) as f32));
                paint.anti_alias = true;
                fill_path_checked(pixmap, &path, &paint, xf);
            }
        }
    }
}

// --- Sticker-outlined FX & boiling "MEOW!" cloud ---

fn draw_sticker_shape(
    pixmap: &mut Pixmap,
    path: &Path,
    fill: Option<[u8; 4]>,
    stroke: Option<([u8; 4], f32)>,
    alpha: f32,
    xf: Transform,
) {
    let mut paint = Paint {
        anti_alias: true,
        ..Default::default()
    };

    let outline_w = stroke.map_or(0.0, |(_, w)| w) + 2.6;
    paint.set_color(rgba_alpha(STICKER_RGBA, alpha));
    let outline_st = Stroke {
        width: outline_w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(path, &paint, &outline_st, xf, None);

    if let Some(fc) = fill {
        paint.set_color(rgba_alpha(fc, alpha));
        fill_path_checked(pixmap, path, &paint, xf);
    }
    if let Some((sc, sw)) = stroke {
        paint.set_color(rgba_alpha(sc, alpha));
        let st = Stroke {
            width: sw,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(path, &paint, &st, xf, None);
    }
}

#[inline]
fn hash_noise(seed: f64) -> f64 {
    let r = (seed * 127.1 + 3.7).sin() * 43_758.545_3;
    (r - r.floor()) * 2.0 - 1.0
}

/// Variable-width ink ribbon stroke (`cV` in `app.js`).
fn fill_ink_ribbon<W>(
    pixmap: &mut Pixmap,
    pts: &[(f64, f64)],
    width_fn: W,
    alpha: f32,
    xf: Transform,
) where
    W: Fn(f64) -> f64,
{
    let n = pts.len();
    if n < 2 {
        return;
    }
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    for (i, &(px, py)) in pts.iter().enumerate() {
        let a = pts[i.saturating_sub(1)];
        let b = pts[(i + 1).min(n - 1)];
        let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-6);
        let hw = width_fn(i as f64 / (n - 1) as f64) * 0.5;
        let nx = -(b.1 - a.1) / len * hw;
        let ny = (b.0 - a.0) / len * hw;
        left.push((px + nx, py + ny));
        right.push((px - nx, py - ny));
    }
    let mut pb = PathBuilder::new();
    for (i, &(x, y)) in left.iter().enumerate() {
        if i == 0 {
            pb.move_to(x as f32, y as f32);
        } else {
            pb.line_to(x as f32, y as f32);
        }
    }
    for &(x, y) in right.iter().rev() {
        pb.line_to(x as f32, y as f32);
    }
    pb.close();
    pb.push_circle(
        pts[0].0 as f32,
        pts[0].1 as f32,
        (width_fn(0.0) * 0.5) as f32,
    );
    pb.push_circle(
        pts[n - 1].0 as f32,
        pts[n - 1].1 as f32,
        (width_fn(1.0) * 0.5) as f32,
    );
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(rgba_alpha(INK_RGBA, alpha));
        paint.anti_alias = true;
        fill_path_checked(pixmap, &path, &paint, xf);
    }
}

fn letter_glyph(ch: char) -> (f64, &'static [&'static [(f64, f64)]]) {
    const M_S0: &[(f64, f64)] = &[
        (0.2, 10.3),
        (0.9, 0.1),
        (4.7, 6.6),
        (8.5, -0.3),
        (9.5, 10.0),
    ];
    const M_STROKES: &[&[(f64, f64)]] = &[M_S0];

    const E_S0: &[(f64, f64)] = &[(6.3, 0.2), (0.5, 0.0), (0.0, 9.8), (6.6, 10.1)];
    const E_S1: &[(f64, f64)] = &[(-0.3, 5.1), (5.3, 4.6)];
    const E_STROKES: &[&[(f64, f64)]] = &[E_S0, E_S1];

    const O_S0: &[(f64, f64)] = &[
        (5.4, -0.2),
        (1.5, 0.9),
        (-0.1, 5.2),
        (1.8, 9.4),
        (5.2, 10.1),
        (8.8, 8.0),
        (9.3, 4.0),
        (7.3, 0.6),
        (4.0, 0.1),
    ];
    const O_STROKES: &[&[(f64, f64)]] = &[O_S0];

    const W_S0: &[(f64, f64)] = &[
        (0.0, -0.2),
        (2.8, 10.1),
        (6.0, 2.6),
        (8.9, 9.8),
        (12.1, -0.6),
    ];
    const W_STROKES: &[&[(f64, f64)]] = &[W_S0];

    const F_S0: &[(f64, f64)] = &[(6.4, 0.2), (0.6, 0.0), (0.1, 10.2)];
    const F_S1: &[(f64, f64)] = &[(-0.2, 5.1), (5.2, 4.7)];
    const F_STROKES: &[&[(f64, f64)]] = &[F_S0, F_S1];

    const BANG_S0: &[(f64, f64)] = &[(0.9, -0.9), (0.4, 6.3)];
    const BANG_S1: &[(f64, f64)] = &[(0.1, 9.7), (0.4, 10.0)];
    const BANG_STROKES: &[&[(f64, f64)]] = &[BANG_S0, BANG_S1];

    const S_S0: &[(f64, f64)] = &[
        (7.0, 1.2),
        (4.8, 0.0),
        (1.5, 1.1),
        (1.0, 3.7),
        (3.5, 5.0),
        (6.4, 5.8),
        (7.2, 7.6),
        (5.0, 9.8),
        (1.2, 9.0),
    ];
    const S_STROKES: &[&[(f64, f64)]] = &[S_S0];

    const Q_S0: &[(f64, f64)] = O_S0;
    const Q_S1: &[(f64, f64)] = &[(5.8, 6.2), (9.2, 9.8)];
    const Q_STROKES: &[&[(f64, f64)]] = &[Q_S0, Q_S1];

    const U_S0: &[(f64, f64)] = &[
        (0.8, 0.0),
        (0.5, 6.8),
        (1.8, 9.4),
        (4.0, 10.1),
        (6.2, 9.4),
        (7.5, 6.8),
        (7.2, 0.0),
    ];
    const U_STROKES: &[&[(f64, f64)]] = &[U_S0];

    const A_S0: &[(f64, f64)] = &[(0.5, 10.0), (4.8, -0.2)];
    const A_S1: &[(f64, f64)] = &[(4.8, -0.2), (9.4, 10.0)];
    const A_S2: &[(f64, f64)] = &[(2.4, 6.4), (7.3, 6.4)];
    const A_STROKES: &[&[(f64, f64)]] = &[A_S0, A_S1, A_S2];

    const K_S0: &[(f64, f64)] = &[(0.8, 0.0), (0.3, 10.0)];
    const K_S1: &[(f64, f64)] = &[(7.7, 0.0), (0.9, 5.6)];
    const K_S2: &[(f64, f64)] = &[(2.0, 5.2), (8.2, 10.0)];
    const K_STROKES: &[&[(f64, f64)]] = &[K_S0, K_S1, K_S2];

    match ch {
        'M' => (10.6, M_STROKES),
        'E' => (6.6, E_STROKES),
        'O' => (9.4, O_STROKES),
        'W' => (12.0, W_STROKES),
        'F' => (6.6, F_STROKES),
        'S' => (7.4, S_STROKES),
        'Q' => (9.4, Q_STROKES),
        'U' => (8.0, U_STROKES),
        'A' => (9.6, A_STROKES),
        'K' => (8.4, K_STROKES),
        _ => (1.2, BANG_STROKES),
    }
}

/// Hand-drawn boiling `"MEOW!"` speech cloud with trailing tail bubbles (`yV` in `app.js`).
fn draw_meow_bubble(
    pixmap: &mut Pixmap,
    skel: &SolvedSkeleton,
    pose: &CatPose,
    xf: Transform,
    rig_view: Option<[f64; 4]>,
) {
    let loud = clamp_f64(pose.fx.loud, 0.0, 1.0);
    let meow = clamp_f64(pose.fx.meow, 0.0, 1.0);
    let alpha = smoothstep_f64(0.05, 0.4, meow) as f32;
    if alpha <= 0.01 {
        return;
    }

    let word = match skel.profile.voice {
        RigVoice::Cat => {
            if loud > 0.5 {
                "MEOW!"
            } else {
                "MEOW"
            }
        }
        RigVoice::Dog => {
            if loud > 0.5 {
                "WOOF!"
            } else {
                "WOOF"
            }
        }
        RigVoice::Squeak => {
            if loud > 0.5 {
                "SQUEAK!"
            } else {
                "SQUEAK"
            }
        }
    };
    let gap = 3.1;
    let boil = pose.fx.boil * 31.0;
    let sc = mix_f64(0.72, 1.0, loud) * mix_f64(0.35, 1.0, meow);
    let word_w: f64 = word.chars().map(|c| letter_glyph(c).0 + gap).sum::<f64>() - gap;
    let rx = (word_w * 0.5 + 10.5) * sc;
    let ry = 13.6 * sc;

    let head_p = project_22(skel.head);
    let side_bias = clamp_f64(
        skel.head_axes.z.x / skel.profile.head_scale * 1.5,
        -1.0,
        1.0,
    );
    let mut bx = head_p.x + side_bias * 24.0;
    let mut by = head_p.y - 53.5 - 4.0 * loud;
    if let Some([vx0, vy0, vx1, vy1]) = rig_view {
        bx = clamp_f64(bx, vx0 + rx + 5.0, vx1 - rx - 5.0);
        by = clamp_f64(by, vy0 + ry + 4.5, vy1);
    }

    let cloud_pt =
        |cx: f64, cy: f64, kx: f64, ky: f64, ang: f64, seed: f64, wob: f64| -> (f64, f64) {
            let ca = ang.cos();
            let sa = ang.sin();
            let bump = 1.0
                + wob
                    * ((2.0 * ang + seed).sin() * 0.5
                        + (3.0 * ang + seed * 1.7).sin() * 0.35
                        + (5.0 * ang + seed * 2.3).sin() * 0.18);
            let exp = if kx > 9.0 * sc { 0.86 } else { 1.0 };
            (
                cx + ca.signum() * ca.abs().powf(exp) * kx * bump,
                cy + sa.signum() * sa.abs().powf(exp) * ky * bump,
            )
        };

    let draw_cloud = |pixmap: &mut Pixmap,
                      cx: f64,
                      cy: f64,
                      kx: f64,
                      ky: f64,
                      seed: f64,
                      wob: f64,
                      over: f64,
                      ink_w: f64| {
        let segs = if kx > 9.0 * sc { 64 } else { 24 };
        let start_ang = -2.2;
        let mut pb = PathBuilder::new();
        for i in 0..segs {
            let (px, py) = cloud_pt(
                cx,
                cy,
                kx,
                ky,
                start_ang + i as f64 / segs as f64 * TWO_PI,
                seed,
                wob,
            );
            if i == 0 {
                pb.move_to(px as f32, py as f32);
            } else {
                pb.line_to(px as f32, py as f32);
            }
        }
        pb.close();
        if let Some(fill_path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(rgba_alpha([255, 255, 255, 255], alpha));
            paint.anti_alias = true;
            fill_path_checked(pixmap, &fill_path, &paint, xf);
            if kx < 9.0 * sc {
                let st = Stroke {
                    width: (ink_w + 3.0 * sc) as f32,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&fill_path, &paint, &st, xf, None);
            }
        }

        let mut rim_pts = Vec::with_capacity(segs + 1);
        for i in 0..=segs {
            let u = i as f64 / segs as f64;
            let (wx, wy) = cloud_pt(cx, cy, kx, ky, start_ang + u * (TWO_PI + over), seed, wob);
            let push = 1.0
                + wob
                    * 1.5
                    * (smoothstep_f64(0.8, 1.0, u) - smoothstep_f64(0.86, 1.0, 1.0 - u) * 0.5);
            rim_pts.push((cx + (wx - cx) * push, cy + (wy - cy) * push));
        }
        fill_ink_ribbon(
            pixmap,
            &rim_pts,
            |u| {
                ink_w
                    * (0.8 + 0.3 * (u * 9.0 + seed).sin() * (u * 4.0 + 1.0).sin())
                    * (0.45 + 0.55 * smoothstep_f64(0.0, 0.09, u.min(1.0 - u)))
            },
            alpha,
            xf,
        );
    };

    let qx = head_p.x + side_bias * 5.0;
    let mx = bx + clamp_f64((qx - bx) * 0.55, -rx * 0.62, rx * 0.62);
    let edge_y = ry * (1.0 - ((mx - bx) / rx).powi(2)).max(0.0).sqrt() + 1.2 * sc;
    let jx = clamp_f64(qx - mx, -8.0, 8.0) * sc;

    draw_cloud(
        pixmap,
        mx + jx * 0.35,
        by + edge_y + 4.6 * sc,
        3.9 * sc,
        3.0 * sc,
        1.3 + boil,
        0.1,
        0.4,
        1.7 * sc,
    );
    draw_cloud(
        pixmap,
        mx + jx,
        by + edge_y + 11.2 * sc,
        2.2 * sc,
        1.8 * sc,
        4.1 + boil,
        0.1,
        0.4,
        1.4 * sc,
    );
    draw_cloud(
        pixmap,
        bx,
        by,
        rx,
        ry,
        0.6 + boil * 0.4,
        0.045,
        0.3,
        3.0 * sc,
    );

    const LETTER_JITTER: [(f64, f64); 5] = [
        (-7.0, 0.7),
        (4.0, -0.8),
        (-3.0, 0.5),
        (6.0, -0.3),
        (9.0, -0.9),
    ];

    let mut cur_x = bx - word_w * 0.5 * sc;
    let mut paint = Paint::default();
    paint.set_color(rgba_alpha(INK_RGBA, alpha));
    paint.anti_alias = true;

    for (ci, ch) in word.chars().enumerate() {
        let (gw, strokes) = letter_glyph(ch);
        let (rot_deg, y_nudge) = LETTER_JITTER[ci % LETTER_JITTER.len()];
        let ang = (rot_deg + 1.6 * hash_noise(ci as f64 + boil)) * PI / 180.0;
        let ca = ang.cos();
        let sa = ang.sin();

        for (si, st_pts) in strokes.iter().enumerate() {
            let mut pts = Vec::with_capacity(st_pts.len());
            for (pi, &(lx, ly)) in st_pts.iter().enumerate() {
                let seed = ci as f64 * 40.0 + si as f64 * 9.0 + pi as f64 + boil;
                let wx = (lx - gw * 0.5 + hash_noise(seed) * 0.32) * sc;
                let wy = (ly - 5.0 + hash_noise(seed + 0.5) * 0.32) * sc;
                pts.push((
                    cur_x + gw * 0.5 * sc + wx * ca - wy * sa,
                    by + y_nudge * sc + wx * sa + wy * ca,
                ));
            }
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0].0 as f32, pts[0].1 as f32);
            for i in 1..pts.len() {
                let a = pts[i - 1];
                let b = pts[i];
                if matches!(ch, 'O' | 'Q') {
                    if let Some(&c) = pts.get(i + 1) {
                        pb.quad_to(
                            b.0 as f32,
                            b.1 as f32,
                            ((b.0 + c.0) * 0.5) as f32,
                            ((b.1 + c.1) * 0.5) as f32,
                        );
                    } else {
                        pb.line_to(b.0 as f32, b.1 as f32);
                    }
                } else {
                    let bend = 0.045 * hash_noise(ci as f64 * 7.0 + si as f64 * 3.0 + i as f64);
                    pb.quad_to(
                        ((a.0 + b.0) * 0.5 - (b.1 - a.1) * bend) as f32,
                        ((a.1 + b.1) * 0.5 + (b.0 - a.0) * bend) as f32,
                        b.0 as f32,
                        b.1 as f32,
                    );
                }
            }
            if let Some(path) = pb.finish() {
                let st = Stroke {
                    width: ((2.45 + 0.35 * hash_noise(ci as f64 * 3.0 + si as f64)) * sc) as f32,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &st, xf, None);
            }
        }
        cur_x += (gw + gap) * sc;
    }
}

/// Draws back or front procedural FX layer (`qV` in `app.js`).
pub fn draw_fx_layer(
    pixmap: &mut Pixmap,
    pose: &CatPose,
    skel: &SolvedSkeleton,
    layer: FxLayer,
    xf: Transform,
    rig_view: Option<[f64; 4]>,
) {
    let fx = &pose.fx;
    if !(fx.zzz > 0.01
        || fx.hearts > 0.01
        || fx.stars > 0.01
        || fx.impact_l > 0.01
        || fx.impact_r > 0.01
        || fx.purr > 0.01
        || fx.meow > 0.01)
    {
        return;
    }

    let phase = ((fx.phase % 1.0) + 1.0) % 1.0;
    let is_front = layer == FxLayer::Front;
    let is_back = layer == FxLayer::Back;
    let head_p = project_22(skel.head);

    // 1. 3D depth-sorted orbiting golden stars (spinFall)
    if fx.stars > 0.01 {
        let orbit_r = 24.0 * (0.7 + 0.3 * fx.stars);
        let y_base = skel.head.y + 40.0;
        let mut stars = [Vec3::default(); 5];
        for (i, slot) in stars.iter_mut().enumerate() {
            let p = (i as f64 / 5.0 + phase) * TWO_PI;
            *slot = Vec3::new(
                skel.head.x + p.cos() * orbit_r,
                y_base + 1.5 * (p * 2.0).sin(),
                skel.head.z + p.sin() * orbit_r,
            );
        }
        stars.sort_by(|a, b| a.z.total_cmp(&b.z));
        let alpha = clamp_f64(fx.stars * 1.5, 0.0, 1.0) as f32;
        for s in stars {
            let behind_head = s.z < skel.head.z;
            if (behind_head && !is_back) || (!behind_head && !is_front) {
                continue;
            }
            let sp = project_22(s);
            let r =
                4.1 * (0.85 + 0.15 * (s.z - skel.head.z) / orbit_r) * mix_f64(0.4, 1.0, fx.stars);
            let mut pb = PathBuilder::new();
            for d in 0..10 {
                let ang = -PI * 0.5 + d as f64 * PI / 5.0;
                let rad = if (d & 1) != 0 { r * 0.52 } else { r };
                let x = (sp.x + ang.cos() * rad) as f32;
                let y = (sp.y + ang.sin() * rad) as f32;
                if d == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
            }
            pb.close();
            if let Some(path) = pb.finish() {
                draw_sticker_shape(pixmap, &path, Some(AMBER_RGBA), None, alpha, xf);
            }
        }
    }

    // 2. Rising tilted "Zzz" (sleep / lieDown / wake)
    if is_front && fx.zzz > 0.01 {
        for b in 0..3 {
            let u = (phase + b as f64 / 3.0) % 1.0;
            let a = smoothstep_f64(0.0, 0.18, u) * (1.0 - smoothstep_f64(0.72, 1.0, u)) * fx.zzz;
            if a < 0.02 {
                continue;
            }
            let q = mix_f64(2.4, 5.4, u) as f32;
            let mx = (head_p.x + 17.0 + u * 17.0 + (u * 7.0).sin() * 2.2) as f32;
            let my = (head_p.y - 20.0 - u * 30.0) as f32;
            let rot = (-0.14 + 0.1 * (u * 6.0).sin()) as f32;
            let local_xf = xf.pre_translate(mx, my).pre_rotate(rot.to_degrees());
            let mut pb = PathBuilder::new();
            pb.move_to(-q * 0.8, -q);
            pb.line_to(q * 0.8, -q);
            pb.line_to(-q * 0.8, q);
            pb.line_to(q * 0.8, q);
            if let Some(path) = pb.finish() {
                draw_sticker_shape(
                    pixmap,
                    &path,
                    None,
                    Some(([0x3A, 0x3A, 0x3A, 0xFF], mix_f64(1.5, 2.2, u) as f32)),
                    a as f32,
                    local_xf,
                );
            }
        }
    }

    // 3. Rising amber Bézier hearts (purr360)
    if is_front && fx.hearts > 0.01 {
        for b in 0..3 {
            let u = (phase + b as f64 / 3.0) % 1.0;
            let a = smoothstep_f64(0.0, 0.15, u) * (1.0 - smoothstep_f64(0.7, 1.0, u)) * fx.hearts;
            if a < 0.02 {
                continue;
            }
            let side = if b == 1 { -1.0 } else { 1.0 };
            let sc = mix_f64(2.6, 4.8, smoothstep_f64(0.0, 0.5, u)) as f32;
            let px = (head_p.x + side * (22.0 + 9.0 * u + 2.5 * (u * 9.0 + b as f64).sin())) as f32;
            let py = (head_p.y - 14.0 - u * 32.0) as f32;
            let rot = (0.16 * (u * 8.0 + b as f64).sin()) as f32;
            let local_xf = xf
                .pre_translate(px, py)
                .pre_rotate(rot.to_degrees())
                .pre_scale(sc, sc);
            let mut pb = PathBuilder::new();
            pb.move_to(0.0, 1.0);
            pb.cubic_to(-1.5, -0.05, -1.15, -1.15, -0.5, -1.05);
            pb.cubic_to(-0.2, -1.0, 0.0, -0.75, 0.0, -0.5);
            pb.cubic_to(0.0, -0.75, 0.2, -1.0, 0.5, -1.05);
            pb.cubic_to(1.15, -1.15, 1.5, -0.05, 0.0, 1.0);
            pb.close();
            if let Some(path) = pb.finish() {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                paint.set_color(rgba_alpha(STICKER_RGBA, a as f32));
                let st = Stroke {
                    width: 2.6 / sc,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &st, local_xf, None);
                paint.set_color(rgba_alpha(AMBER_RGBA, a as f32));
                fill_path_checked(pixmap, &path, &paint, local_xf);
            }
        }
    }

    // 4. Boiling "MEOW!" speech cloud
    if is_front && fx.meow > 0.01 {
        draw_meow_bubble(pixmap, skel, pose, xf, rig_view);
    }

    // 5. Flanking grey purr vibration arcs (back layer)
    if is_back && fx.purr > 0.01 {
        let mid_p = project_22(skel.chest.lerp(skel.head, 0.15));
        let left_x = (skel.pelvis.x - 17.0)
            .min(skel.chest.x - 18.0)
            .min(head_p.x - 24.0);
        let right_x = (skel.pelvis.x + 17.0)
            .max(skel.chest.x + 18.0)
            .max(head_p.x + 24.0);
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        let st = Stroke {
            width: 1.5,
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        for side in [-1.0_f64, 1.0] {
            for j in 0..3 {
                let u = (phase * 2.0 + j as f64 / 3.0) % 1.0;
                let rad = 29.0 + u * 11.0;
                let a =
                    smoothstep_f64(0.0, 0.25, u) * (1.0 - smoothstep_f64(0.55, 1.0, u)) * fx.purr;
                if a < 0.02 {
                    continue;
                }
                let cx = if side > 0.0 {
                    right_x - 24.0
                } else {
                    left_x + 24.0
                };
                let a0 = if side > 0.0 { -0.3 } else { PI - 0.3 };
                let a1 = if side > 0.0 { 0.3 } else { PI + 0.3 };
                let mut pb = PathBuilder::new();
                for s in 0..=10 {
                    let ang = mix_f64(a0, a1, s as f64 / 10.0);
                    let px = (cx + ang.cos() * rad) as f32;
                    let py = (mid_p.y + ang.sin() * rad) as f32;
                    if s == 0 {
                        pb.move_to(px, py);
                    } else {
                        pb.line_to(px, py);
                    }
                }
                if let Some(path) = pb.finish() {
                    paint.set_color(rgba_alpha([0x8D, 0x8D, 0x8D, 0xFF], a as f32));
                    pixmap.stroke_path(&path, &paint, &st, xf, None);
                }
            }
        }
    }

    // 6. Directional paw impact bursts
    let fwd = skel.xf.dir(Vec3::new(0.0, 0.0, 1.0));
    let il = fx.impact_l;
    let ir = fx.impact_r;
    let both = il > 0.01 && ir > 0.01;
    let want_layer = if fwd.z > 0.1 { is_front } else { is_back };
    if want_layer {
        let root_y = pose.root.y;
        let is_critter = skel.profile.archetype == RigArchetype::Critter;
        let is_floater = skel.profile.archetype == RigArchetype::Floater;
        let floater_pt = {
            let mut pt = skel.chest.add_scaled(fwd, 18.0);
            pt.y = mix_f64(root_y, skel.chest.y, 0.7);
            pt
        };
        let spots: [(f64, Vec3); 2] = if is_floater {
            if both {
                [(il.max(ir), floater_pt), (0.0, Vec3::default())]
            } else {
                [(il, floater_pt), (ir, floater_pt)]
            }
        } else if both {
            [
                (il.max(ir), skel.legs[0].foot.lerp(skel.legs[1].foot, 0.5)),
                (0.0, Vec3::default()),
            ]
        } else {
            [(il, skel.legs[0].foot), (ir, skel.legs[1].foot)]
        };
        let heading = fwd.x.atan2(fwd.z);
        for (val, pt) in spots {
            if val < 0.01 {
                continue;
            }
            let mut r0 = (if both { 17.0 } else { 11.0 }) + (1.0 - val) * 7.0;
            if is_critter {
                r0 *= 0.75;
            }
            let len = (3.0 + 5.0 * val) * if both { 1.15 } else { 1.0 };
            let alpha = clamp_f64(val * 1.8, 0.0, 1.0) as f32;
            let burst_y = if is_floater {
                pt.y
            } else if is_critter {
                mix_f64(root_y, pt.y, 0.78)
            } else {
                root_y
            };
            let mut pb = PathBuilder::new();
            for d in -2..=2 {
                let ang = heading + d as f64 * 0.62;
                let k = if (d & 1) != 0 { 0.6 } else { 1.0 };
                let s = ang.sin();
                let c = ang.cos();
                pb.move_to(
                    (pt.x + s * r0) as f32,
                    ((pt.z + c * r0) * SIN_ELEV - burst_y * COS_ELEV) as f32,
                );
                pb.line_to(
                    (pt.x + s * (r0 + len * k)) as f32,
                    ((pt.z + c * (r0 + len * k)) * SIN_ELEV - burst_y * COS_ELEV) as f32,
                );
            }
            if let Some(path) = pb.finish() {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                for (col, w) in [(STICKER_RGBA, 4.4_f32), ([0x2B, 0x2B, 0x2B, 0xFF], 2.0)] {
                    paint.set_color(rgba_alpha(col, alpha));
                    let st = Stroke {
                        width: w,
                        line_cap: LineCap::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&path, &paint, &st, xf, None);
                }
            }
        }
    }
}

/// Color-coded skeleton debug overlay (`xV` in `app.js`) for `Show bones`.
pub fn draw_skeleton_debug(pixmap: &mut Pixmap, debug: &SkeletonDebug, scale: f32, xf: Transform) {
    let inv = 1.0 / scale.max(0.25);
    let draw_chain = |pixmap: &mut Pixmap, pts: &[[f32; 2]], col: [u8; 4]| {
        let mut pb = PathBuilder::new();
        for (i, &[x, y]) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        let mut paint = Paint {
            anti_alias: true,
            ..Default::default()
        };
        if let Some(path) = pb.finish() {
            paint.set_color(rgba(col));
            let st = Stroke {
                width: (1.4 * inv).max(1.1),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &paint, &st, xf, None);
        }
        let jr = (1.5 * inv).max(1.15);
        let jst = Stroke {
            width: (0.7 * inv).max(0.5),
            ..Stroke::default()
        };
        for &[x, y] in pts {
            let mut jb = PathBuilder::new();
            jb.push_circle(x, y, jr);
            if let Some(jp) = jb.finish() {
                paint.set_color(rgba([255, 255, 255, 255]));
                fill_path_checked(pixmap, &jp, &paint, xf);
                paint.set_color(rgba(col));
                pixmap.stroke_path(&jp, &paint, &jst, xf, None);
            }
        }
    };

    draw_chain(pixmap, &debug.leg_fl, [0x33, 0xB5, 0xE5, 0xFF]);
    draw_chain(pixmap, &debug.leg_bl, [0x33, 0xB5, 0xE5, 0xFF]);
    draw_chain(pixmap, &debug.leg_fr, [0xFF, 0x5D, 0x73, 0xFF]);
    draw_chain(pixmap, &debug.leg_br, [0xFF, 0x5D, 0x73, 0xFF]);
    draw_chain(pixmap, &debug.tail, [0xB0, 0x7C, 0xFF, 0xFF]);
    draw_chain(pixmap, &debug.ear_l, [0x5F, 0xD3, 0x8D, 0xFF]);
    draw_chain(pixmap, &debug.ear_r, [0x5F, 0xD3, 0x8D, 0xFF]);
    draw_chain(pixmap, &debug.spine, AMBER_RGBA);
}

#[cfg(test)]
mod tests {
    use super::{closed_eye_az_spread, letter_glyph};

    #[test]
    fn close_set_penguin_eyes_spread_only_when_the_closed_gap_would_collapse() {
        let penguin = closed_eye_az_spread(19.4, 0.25, 0.34, 4.2, 2.0);
        let hamster = closed_eye_az_spread(27.0, 0.46, 0.20, 5.3, 1.9);
        assert!(
            penguin > 0.06,
            "penguin closed eyes need a wider gap, got {penguin}"
        );
        assert_eq!(hamster, 0.0);
    }

    #[test]
    fn squeak_bubble_glyphs_have_hand_drawn_strokes() {
        for ch in "SQUEAK!".chars() {
            let (width, strokes) = letter_glyph(ch);
            assert!(width > 0.0, "glyph {ch} has no advance width");
            assert!(!strokes.is_empty(), "glyph {ch} has no strokes");
            assert!(strokes.iter().all(|stroke| stroke.len() >= 2));
        }
    }
}
