//! 3D skull facial decals (eyes, dizzy spirals, happy arcs, open mouth with tongue & fangs,
//! 8-spoke forehead loading spinner), sticker-outlined procedural FX (`Zzz`, amber hearts,
//! 3D depth-sorted orbiting stars, flanking purr arcs, directional paw bursts, boiling
//! `"MEOW!"` vector cloud + hand-drawn stroke font), and color-coded skeleton debug (`xV`).

use std::f64::consts::PI;

use petxcursor_core::controller::{COS_ELEV, SIN_ELEV};
use petxcursor_core::pose::{clamp_f64, mix_f64, smoothstep_f64, CatPose};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::rig3d::{rgba, rgba_alpha, CoatPalette, AMBER_RGBA, INK_RGBA, PART_SKULL, STICKER_RGBA};
use crate::skeleton3d::{
    project_22, SkeletonDebug, SolvedSkeleton, Vec3, HEAD_SCALE, SHIBA_HEAD_SCALE, SKULL_RADII,
    TWO_PI,
};

const EYE_AZ: f64 = 0.485;
const EYE_EL: f64 = 0.12;
const EYE_R: f64 = 5.6;
const EYE_W: f64 = 1.5;
const SPIN_EL: f64 = 0.99;
const SPIN_R: f64 = 7.4;
const SPOKE_L: f64 = 5.4;
const SPOKE_W: f64 = 3.5;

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
    let k = SKULL_RADII;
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
        let facing = (wy * SIN_ELEV + wz * COS_ELEV) / nlen / HEAD_SCALE;
        let u = world.x;
        let v = world.z * SIN_ELEV - world.y * COS_ELEV;
        let depth = world.z * COS_ELEV + world.y * SIN_ELEV;
        DecalPt {
            u,
            v,
            f: facing,
            ok: facing > 0.06 && depth_at(u, v, 1 << PART_SKULL) < depth + bias,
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

/// Renders 3D skull eyes, open mouth (with tongue & fangs), and forehead loading spinner (`DV`).
#[allow(clippy::too_many_arguments)]
pub fn draw_face_decals<D>(
    pixmap: &mut Pixmap,
    skel: &SolvedSkeleton,
    pose: &CatPose,
    palette: &CoatPalette,
    eff_scale: f64,
    hi_detail: bool,
    xf: Transform,
    depth_at: D,
) where
    D: Fn(f64, f64, u32) -> f64,
{
    let min_w = 0.95 / eff_scale.max(0.25);
    let eyes = &pose.eyes;
    let open = clamp_f64(eyes.open, 0.0, 1.25);
    let happy = clamp_f64(eyes.happy, 0.0, 1.0);
    let dizzy = clamp_f64(eyes.dizzy, 0.0, 1.0);

    // Eyes (left + right)
    for side in [1.0, -1.0] {
        let proj = make_skull_decal(
            skel,
            side * EYE_AZ + clamp_f64(eyes.look_x, -1.0, 1.0) * 0.09,
            EYE_EL + clamp_f64(eyes.look_y, -1.0, 1.0) * 0.09,
            0.3,
            &depth_at,
        );
        let alpha = smoothstep_f64(0.08, 0.26, proj(0.0, 0.0).f) as f32;
        if alpha <= 0.0 {
            continue;
        }
        let lid_w = happy.max(1.0 - smoothstep_f64(0.3, 0.55, open));
        let stroke_col = if dizzy > 0.5 || lid_w > 0.5 {
            palette.lid
        } else {
            palette.eye
        };

        if dizzy > 0.5 {
            let segs = if hi_detail { 44 } else { 30 };
            let phase = eyes.phase * side;
            let r_max = EYE_R + 0.5;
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
                EYE_W * 0.92,
                min_w,
                stroke_col,
                alpha,
                xf,
            );
            continue;
        }

        let r = EYE_R * mix_f64(1.0, 0.75, dizzy * 2.0);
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
        let x_scale = mix_f64(1.0, 1.04, happy.max(1.0 - p));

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
            pts.push(proj(ca * r * x_scale, y_off + r * dy));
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
                        pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
                    }
                }
            }
        }
        stroke_decal(
            pixmap,
            &pts,
            true,
            EYE_W * mix_f64(1.0, 1.12, happy),
            min_w,
            stroke_col,
            alpha,
            xf,
        );
    }

    // Open 3D mouth with pink tongue and white fangs
    let mouth_open = clamp_f64(pose.mouth.open, 0.0, 1.15);
    if mouth_open > 0.03 {
        let proj = make_skull_decal(skel, 0.0, -0.3, 0.6, &depth_at);
        let alpha = smoothstep_f64(0.06, 0.24, proj(0.0, 0.0).f) as f32;
        if alpha > 0.0 {
            let rx = mix_f64(2.8, 8.0, mouth_open.min(1.0).sqrt());
            let ry = 12.5 * mouth_open;
            let qy = 3.2;
            let segs = if hi_detail { 36 } else { 22 };

            let fill_poly = |pixmap: &mut Pixmap, pts: &[(f64, f64)], col: [u8; 4]| {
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
                        paint.set_color(rgba_alpha(col, alpha));
                        paint.anti_alias = true;
                        pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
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

            if mouth_open > 0.35 {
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

    // 8-spoke forehead loading spinner (shared between Cat and Shiba)
    draw_loading_spinner(pixmap, skel, pose, palette, xf, &depth_at);
}

fn draw_loading_spinner<D>(
    pixmap: &mut Pixmap,
    skel: &SolvedSkeleton,
    pose: &CatPose,
    palette: &CoatPalette,
    xf: Transform,
    depth_at: &D,
) where
    D: Fn(f64, f64, u32) -> f64,
{
    let spin_alpha = clamp_f64(pose.spinner.alpha, 0.0, 1.0)
        * smoothstep_f64(
            -0.5,
            -0.15,
            skel.head_axes.z.y * SIN_ELEV + skel.head_axes.z.z * COS_ELEV,
        );
    if spin_alpha > 0.01 {
        let proj = make_skull_decal(skel, 0.0, SPIN_EL, 5.0, depth_at);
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
                pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
            }
        }
    }
}

/// Renders Shiba-specific facial features for `皮蛋` (`builtin-pidan`):
/// twin warm tan/apricot bean eyebrows (豆豆眉), glossy dark eyes with bright catchlights,
/// glossy black rounded-triangle nose on the snout (no cat whiskers), cheerful open-mouth
/// smile with pink tongue (`#E97E9E`), and relaxed closed arcs when sleeping.
#[allow(clippy::too_many_arguments)]
pub fn draw_shiba_face_decals<D>(
    pixmap: &mut Pixmap,
    skel: &SolvedSkeleton,
    pose: &CatPose,
    palette: &CoatPalette,
    eff_scale: f64,
    hi_detail: bool,
    xf: Transform,
    depth_at: D,
) where
    D: Fn(f64, f64, u32) -> f64,
{
    let min_w = 0.95 / eff_scale.max(0.25);
    let eyes = &pose.eyes;
    let open = clamp_f64(eyes.open, 0.0, 1.25);
    let happy = clamp_f64(eyes.happy, 0.0, 1.0);
    let dizzy = clamp_f64(eyes.dizzy, 0.0, 1.0);
    let sleep_w = clamp_f64(pose.fx.zzz, 0.0, 1.0);

    // 1. Iconic twin warm tan/apricot bean-shaped eyebrow spots (豆豆眉 / 麻吕眉)
    let brow_fade = (1.0 - clamp_f64(pose.spinner.alpha, 0.0, 1.0) * 0.75) as f32;
    if brow_fade > 0.05 {
        for side in [1.0_f64, -1.0] {
            let proj = make_skull_decal(skel, side * 0.40, 0.62, 2.2, &depth_at);
            let center = proj(0.0, 0.0);
            let alpha = (smoothstep_f64(0.08, 0.30, center.f) as f32) * brow_fade;
            if alpha <= 0.01 {
                continue;
            }
            let draw_bean = |pixmap: &mut Pixmap, rx: f64, ry: f64, oy: f64, col: [u8; 4]| {
                let mut pb = PathBuilder::new();
                let segs = 18;
                let tilt = -side * 0.36;
                let ct = tilt.cos();
                let st = tilt.sin();
                let mut vis = 0usize;
                for k in 0..segs {
                    let a = k as f64 / segs as f64 * TWO_PI;
                    let lx = a.cos() * rx;
                    let ly = a.sin() * ry + oy;
                    let pt = proj(lx * ct - ly * st, lx * st + ly * ct);
                    if pt.ok {
                        if vis == 0 {
                            pb.move_to(pt.u as f32, pt.v as f32);
                        } else {
                            pb.line_to(pt.u as f32, pt.v as f32);
                        }
                        vis += 1;
                    }
                }
                if vis >= 4 {
                    pb.close();
                    if let Some(path) = pb.finish() {
                        let mut paint = Paint {
                            anti_alias: true,
                            ..Default::default()
                        };
                        paint.set_color(rgba_alpha(col, alpha));
                        pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
                    }
                }
            };
            // Warm apricot-tan bean + softer cream-tan inner sheen matching reference photos
            draw_bean(pixmap, 4.9, 3.0, 0.0, [0xD9, 0xA8, 0x76, 0xFF]);
            draw_bean(pixmap, 3.3, 1.9, 0.2, [0xEC, 0xC8, 0x9C, 0xFF]);
        }
    }

    // 2. Glossy dark Shiba eyes with lively catchlights (or relaxed closed arcs / dizzy spirals)
    for side in [1.0_f64, -1.0] {
        let proj = make_skull_decal(
            skel,
            side * 0.44 + clamp_f64(eyes.look_x, -1.0, 1.0) * 0.08,
            0.16 + clamp_f64(eyes.look_y, -1.0, 1.0) * 0.08,
            2.4,
            &depth_at,
        );
        let center = proj(0.0, 0.0);
        let alpha = smoothstep_f64(0.08, 0.28, center.f) as f32;
        if alpha <= 0.0 {
            continue;
        }
        let lid_w = happy.max(1.0 - smoothstep_f64(0.28, 0.52, open));

        if dizzy > 0.5 {
            let segs = if hi_detail { 42 } else { 28 };
            let phase = eyes.phase * side;
            let r_max = 5.0;
            let mut pts = Vec::with_capacity(segs + 1);
            for i in 0..=segs {
                let u = i as f64 / segs as f64;
                let ang = u * TWO_PI * 2.1 + phase;
                let r = r_max * (0.08 + 0.92 * u);
                pts.push(proj(ang.cos() * r * side, ang.sin() * r));
            }
            stroke_decal(
                pixmap,
                &pts,
                false,
                1.45,
                min_w,
                [0xEB, 0xDB, 0xC3, 0xFF],
                alpha,
                xf,
            );
            continue;
        }

        if lid_w > 0.5 {
            // Relaxed sleeping downward arc or cheerful happy upward arc
            let mut pts = Vec::with_capacity(14);
            let bend = if happy > 0.5 { 2.8 } else { -2.2 };
            let y_base = if happy > 0.5 { -1.2 } else { 0.8 };
            for k in 0..=12 {
                let u = (k as f64 / 12.0) * 2.0 - 1.0;
                pts.push(proj(u * 4.5, y_base + bend * (1.0 - u * u)));
            }
            stroke_decal(
                pixmap,
                &pts,
                false,
                1.85,
                min_w,
                [0x24, 0x22, 0x28, 0xFF],
                alpha,
                xf,
            );
            continue;
        }

        // Open glossy dark oval eye with charcoal outer rim & crisp white catchlights
        let rx = 4.5 * mix_f64(0.95, 1.06, open.min(1.0));
        let ry = 4.9 * mix_f64(0.55, 1.05, open.min(1.0));
        let segs = if hi_detail { 30 } else { 20 };
        let mut pb = PathBuilder::new();
        let mut pts = Vec::with_capacity(segs);
        let mut vis = 0usize;
        for k in 0..segs {
            let ang = k as f64 / segs as f64 * TWO_PI;
            let pt = proj(ang.cos() * rx, ang.sin() * ry);
            if pt.ok {
                if vis == 0 {
                    pb.move_to(pt.u as f32, pt.v as f32);
                } else {
                    pb.line_to(pt.u as f32, pt.v as f32);
                }
                vis += 1;
            }
            pts.push(pt);
        }
        if vis >= 6 {
            pb.close();
            if let Some(path) = pb.finish() {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                // Subtle warm dark sclera halo so eyes pop crisply against dark fur
                paint.set_color(rgba_alpha([0x3A, 0x30, 0x2A, 0xFF], alpha * 0.9));
                let rim_st = Stroke {
                    width: (min_w.max(1.1)) as f32,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &rim_st, xf, None);

                paint.set_color(rgba_alpha([0x0D, 0x0C, 0x10, 0xFF], alpha));
                pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
            }
        }
        // Bright primary + secondary catchlights
        for (cx, cy, cr, ca) in [(-1.35, 1.65, 1.55, 0.96_f32), (1.3, -1.45, 0.72, 0.78)] {
            let sp = proj(cx, cy);
            if sp.ok {
                let mut pb = PathBuilder::new();
                pb.push_circle(sp.u as f32, sp.v as f32, cr as f32);
                if let Some(path) = pb.finish() {
                    let mut paint = Paint {
                        anti_alias: true,
                        ..Default::default()
                    };
                    paint.set_color(rgba_alpha([255, 255, 255, 255], alpha * ca));
                    pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
                }
            }
        }
    }

    // 3. Cute glossy black rounded-triangle Shiba nose on snout front (NO cat whiskers!)
    let hz = skel.head_axes.z;
    let nose_facing = (hz.y * SIN_ELEV + hz.z * COS_ELEV) / SHIBA_HEAD_SCALE;
    if nose_facing > 0.04 {
        let nose_w = skel.head_pt(0.0, -2.4, 29.2);
        let np = project_22(nose_w);
        if depth_at(np.x, np.y, 1 << PART_SKULL) < np.depth + 8.5 {
            let n_alpha = smoothstep_f64(0.04, 0.25, nose_facing) as f32;
            let ha_x = skel.head_axes.x;
            let ha_y = skel.head_axes.y;
            let snout_pt = |lx: f64, ly: f64, lz: f64| {
                project_22(Vec3::new(
                    nose_w.x + ha_x.x * lx + ha_y.x * ly + hz.x * lz,
                    nose_w.y + ha_x.y * lx + ha_y.y * ly + hz.y * lz,
                    nose_w.z + ha_x.z * lx + ha_y.z * ly + hz.z * lz,
                ))
            };
            let n_pts = [
                snout_pt(-4.8, 1.5, 0.6),
                snout_pt(0.0, 2.7, 1.2),
                snout_pt(4.8, 1.5, 0.6),
                snout_pt(4.1, -1.6, 0.4),
                snout_pt(0.0, -3.5, 0.6),
                snout_pt(-4.1, -1.6, 0.4),
            ];
            let mut pb = PathBuilder::new();
            pb.move_to(n_pts[0].x as f32, n_pts[0].y as f32);
            pb.quad_to(
                n_pts[1].x as f32,
                n_pts[1].y as f32,
                n_pts[2].x as f32,
                n_pts[2].y as f32,
            );
            pb.quad_to(
                n_pts[3].x as f32,
                n_pts[3].y as f32,
                n_pts[4].x as f32,
                n_pts[4].y as f32,
            );
            pb.quad_to(
                n_pts[5].x as f32,
                n_pts[5].y as f32,
                n_pts[0].x as f32,
                n_pts[0].y as f32,
            );
            pb.close();
            if let Some(path) = pb.finish() {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                paint.set_color(rgba_alpha([0x12, 0x11, 0x15, 0xFF], n_alpha));
                pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
            }
            // Glossy nose specular highlight
            let spec = snout_pt(-1.6, 1.1, 1.4);
            let mut spb = PathBuilder::new();
            spb.push_circle(spec.x as f32, spec.y as f32, 1.35);
            if let Some(spath) = spb.finish() {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                paint.set_color(rgba_alpha([0xF2, 0xF2, 0xF8, 0xFF], n_alpha * 0.72));
                pixmap.fill_path(&spath, &paint, FillRule::Winding, xf, None);
            }

            // 4. Cheerful Shiba smile with bright pink tongue (`#E97E9E`)
            let active_smile =
                (pose.fx.purr.max(pose.fx.hearts) + pose.fx.meow + happy * 0.7).clamp(0.0, 1.0);
            let base_smile = if sleep_w > 0.15 || open < 0.28 {
                0.0
            } else {
                0.38
            };
            let smile_open = clamp_f64(
                pose.mouth.open.max(mix_f64(base_smile, 0.88, active_smile)),
                0.0,
                1.1,
            );

            // Cute philtrum stem from nose down
            let stem_a = snout_pt(0.0, -3.2, 0.3);
            let stem_b = snout_pt(0.0, -5.8, -0.3);
            let mut pb_line = PathBuilder::new();
            pb_line.move_to(stem_a.x as f32, stem_a.y as f32);
            pb_line.line_to(stem_b.x as f32, stem_b.y as f32);
            if let Some(path) = pb_line.finish() {
                let mut paint = Paint {
                    anti_alias: true,
                    ..Default::default()
                };
                paint.set_color(rgba_alpha([0x18, 0x12, 0x16, 0xFF], n_alpha * 0.92));
                let st = Stroke {
                    width: min_w.max(1.25) as f32,
                    line_cap: LineCap::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &st, xf, None);
            }

            if smile_open > 0.08 {
                // Dark open smiling mouth cavity shaped like a cheerful wide 'V/U' grin
                let mw = mix_f64(5.4, 9.6, smile_open.min(1.0));
                let mh = mix_f64(3.0, 11.2, smile_open.min(1.0));
                let m_l = snout_pt(-mw, -4.4, -2.0);
                let m_c_top = snout_pt(0.0, -5.6, -0.4);
                let m_r = snout_pt(mw, -4.4, -2.0);
                let m_b_r = snout_pt(mw * 0.56, -5.8 - mh, -1.6);
                let m_b = snout_pt(0.0, -6.5 - mh, -1.3);
                let m_b_l = snout_pt(-mw * 0.56, -5.8 - mh, -1.6);

                let mut mpb = PathBuilder::new();
                mpb.move_to(m_l.x as f32, m_l.y as f32);
                mpb.quad_to(
                    m_c_top.x as f32,
                    m_c_top.y as f32,
                    m_r.x as f32,
                    m_r.y as f32,
                );
                mpb.quad_to(m_b_r.x as f32, m_b_r.y as f32, m_b.x as f32, m_b.y as f32);
                mpb.quad_to(m_b_l.x as f32, m_b_l.y as f32, m_l.x as f32, m_l.y as f32);
                mpb.close();
                if let Some(mpath) = mpb.finish() {
                    let mut paint = Paint {
                        anti_alias: true,
                        ..Default::default()
                    };
                    paint.set_color(rgba_alpha([0x24, 0x10, 0x16, 0xFF], n_alpha));
                    pixmap.fill_path(&mpath, &paint, FillRule::Winding, xf, None);
                }

                // Bright pink Shiba tongue (`#E97E9E`) joyfully sticking out!
                let tw = mw * 0.56;
                let th = mh * mix_f64(0.85, 1.12, smile_open.min(1.0));
                let t_tl = snout_pt(-tw, -6.4, -0.7);
                let t_tr = snout_pt(tw, -6.4, -0.7);
                let t_br = snout_pt(tw * 0.92, -6.8 - th, 0.2);
                let t_bot = snout_pt(0.0, -8.2 - th, 0.45);
                let t_bl = snout_pt(-tw * 0.92, -6.8 - th, 0.2);

                let mut tpb = PathBuilder::new();
                tpb.move_to(t_tl.x as f32, t_tl.y as f32);
                tpb.line_to(t_tr.x as f32, t_tr.y as f32);
                tpb.quad_to(t_br.x as f32, t_br.y as f32, t_bot.x as f32, t_bot.y as f32);
                tpb.quad_to(t_bl.x as f32, t_bl.y as f32, t_tl.x as f32, t_tl.y as f32);
                tpb.close();
                if let Some(tpath) = tpb.finish() {
                    let mut paint = Paint {
                        anti_alias: true,
                        ..Default::default()
                    };
                    paint.set_color(rgba_alpha([0xE9, 0x7E, 0x9E, 0xFF], n_alpha));
                    pixmap.fill_path(&tpath, &paint, FillRule::Winding, xf, None);
                }

                // Soft central tongue crease line
                let cr_a = snout_pt(0.0, -7.2, -0.2);
                let cr_b = snout_pt(0.0, -6.6 - th * 0.72, 0.35);
                let mut cpb = PathBuilder::new();
                cpb.move_to(cr_a.x as f32, cr_a.y as f32);
                cpb.line_to(cr_b.x as f32, cr_b.y as f32);
                if let Some(cpath) = cpb.finish() {
                    let mut paint = Paint {
                        anti_alias: true,
                        ..Default::default()
                    };
                    paint.set_color(rgba_alpha([0xCF, 0x5C, 0x7F, 0xFF], n_alpha * 0.65));
                    let st = Stroke {
                        width: (min_w * 0.85).max(0.75) as f32,
                        line_cap: LineCap::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&cpath, &paint, &st, xf, None);
                }

                // Crisp smile corner curves extending past the open grin
                let cl = snout_pt(-mw - 1.5, -3.6, -2.5);
                let cr = snout_pt(mw + 1.5, -3.6, -2.5);
                let mut sp_smile = PathBuilder::new();
                sp_smile.move_to(cl.x as f32, cl.y as f32);
                sp_smile.line_to(m_l.x as f32, m_l.y as f32);
                sp_smile.move_to(cr.x as f32, cr.y as f32);
                sp_smile.line_to(m_r.x as f32, m_r.y as f32);
                if let Some(spath) = sp_smile.finish() {
                    let mut paint = Paint {
                        anti_alias: true,
                        ..Default::default()
                    };
                    paint.set_color(rgba_alpha([0x18, 0x12, 0x16, 0xFF], n_alpha));
                    let st = Stroke {
                        width: min_w.max(1.25) as f32,
                        line_cap: LineCap::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&spath, &paint, &st, xf, None);
                }
            } else {
                // Peaceful closed Shiba smile curve while sleeping
                let l_pt = snout_pt(-5.0, -5.2, -1.6);
                let r_pt = snout_pt(5.0, -5.2, -1.6);
                let c_l = snout_pt(-2.5, -7.2, -0.7);
                let c_r = snout_pt(2.5, -7.2, -0.7);
                let mut sp_closed = PathBuilder::new();
                sp_closed.move_to(l_pt.x as f32, l_pt.y as f32);
                sp_closed.quad_to(c_l.x as f32, c_l.y as f32, stem_b.x as f32, stem_b.y as f32);
                sp_closed.quad_to(c_r.x as f32, c_r.y as f32, r_pt.x as f32, r_pt.y as f32);
                if let Some(path) = sp_closed.finish() {
                    let mut paint = Paint {
                        anti_alias: true,
                        ..Default::default()
                    };
                    paint.set_color(rgba_alpha([0x24, 0x1A, 0x20, 0xFF], n_alpha * 0.9));
                    let st = Stroke {
                        width: min_w.max(1.15) as f32,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&path, &paint, &st, xf, None);
                }
            }
        }
    }

    // 5. 8-spoke forehead loading spinner
    draw_loading_spinner(pixmap, skel, pose, palette, xf, &depth_at);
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
        pixmap.fill_path(path, &paint, FillRule::Winding, xf, None);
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
        pixmap.fill_path(&path, &paint, FillRule::Winding, xf, None);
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

    const F_S0: &[(f64, f64)] = &[(6.6, 0.1), (0.5, 0.0), (0.1, 10.0)];
    const F_S1: &[(f64, f64)] = &[(-0.2, 5.0), (5.2, 4.7)];
    const F_STROKES: &[&[(f64, f64)]] = &[F_S0, F_S1];

    // Hand-drawn Chinese "汪" (氵+ 王) matching the boiling sticker stroke font aesthetic
    const WANG_S0: &[(f64, f64)] = &[(0.8, 1.0), (2.5, 2.2)];
    const WANG_S1: &[(f64, f64)] = &[(0.2, 4.7), (2.0, 5.8)];
    const WANG_S2: &[(f64, f64)] = &[(0.7, 9.6), (2.4, 7.0)];
    const WANG_S3: &[(f64, f64)] = &[(4.2, 1.1), (10.6, 0.8)];
    const WANG_S4: &[(f64, f64)] = &[(4.6, 5.2), (10.2, 5.0)];
    const WANG_S5: &[(f64, f64)] = &[(7.4, 1.1), (7.3, 9.6)];
    const WANG_S6: &[(f64, f64)] = &[(3.7, 9.8), (11.2, 9.5)];
    const WANG_STROKES: &[&[(f64, f64)]] = &[
        WANG_S0, WANG_S1, WANG_S2, WANG_S3, WANG_S4, WANG_S5, WANG_S6,
    ];

    const BANG_S0: &[(f64, f64)] = &[(0.9, -0.9), (0.4, 6.3)];
    const BANG_S1: &[(f64, f64)] = &[(0.1, 9.7), (0.4, 10.0)];
    const BANG_STROKES: &[&[(f64, f64)]] = &[BANG_S0, BANG_S1];

    match ch {
        'M' => (10.6, M_STROKES),
        'E' => (6.6, E_STROKES),
        'F' => (6.8, F_STROKES),
        'O' => (9.4, O_STROKES),
        'W' => (12.0, W_STROKES),
        '汪' => (11.6, WANG_STROKES),
        _ => (1.2, BANG_STROKES),
    }
}

/// Hand-drawn boiling `"MEOW!"` / `"WOOF!"` / `"汪!"` speech cloud with trailing tail bubbles.
fn draw_meow_bubble(
    pixmap: &mut Pixmap,
    skel: &SolvedSkeleton,
    pose: &CatPose,
    xf: Transform,
    rig_view: Option<[f64; 4]>,
    bubble_word: Option<&'static str>,
) {
    let loud = clamp_f64(pose.fx.loud, 0.0, 1.0);
    let meow = clamp_f64(pose.fx.meow, 0.0, 1.0);
    let alpha = smoothstep_f64(0.05, 0.4, meow) as f32;
    if alpha <= 0.01 {
        return;
    }

    let word = if let Some(custom) = bubble_word {
        custom
    } else if loud > 0.5 {
        "MEOW!"
    } else {
        "MEOW"
    };
    let gap = 3.1;
    let boil = pose.fx.boil * 31.0;
    let sc = mix_f64(0.72, 1.0, loud) * mix_f64(0.35, 1.0, meow);
    let word_w: f64 = word.chars().map(|c| letter_glyph(c).0 + gap).sum::<f64>() - gap;
    let rx = (word_w * 0.5 + 10.5) * sc;
    let ry = 13.6 * sc;

    let head_p = project_22(skel.head);
    let side_bias = clamp_f64(skel.head_axes.z.x / HEAD_SCALE * 1.5, -1.0, 1.0);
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
            pixmap.fill_path(&fill_path, &paint, FillRule::Winding, xf, None);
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
                if ch == 'O' {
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
    bubble_word: Option<&'static str>,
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
                pixmap.fill_path(&path, &paint, FillRule::Winding, local_xf, None);
            }
        }
    }

    // 4. Boiling "MEOW!" / "WOOF!" / "汪!" speech cloud
    if is_front && fx.meow > 0.01 {
        draw_meow_bubble(pixmap, skel, pose, xf, rig_view, bubble_word);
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
        let spots: [(f64, Vec3); 2] = if both {
            [
                (il.max(ir), skel.legs[0].foot.lerp(skel.legs[1].foot, 0.5)),
                (0.0, Vec3::default()),
            ]
        } else {
            [(il, skel.legs[0].foot), (ir, skel.legs[1].foot)]
        };
        let heading = fwd.x.atan2(fwd.z);
        let root_y = pose.root.y;
        for (val, pt) in spots {
            if val < 0.01 {
                continue;
            }
            let r0 = (if both { 17.0 } else { 11.0 }) + (1.0 - val) * 7.0;
            let len = (3.0 + 5.0 * val) * if both { 1.15 } else { 1.0 };
            let alpha = clamp_f64(val * 1.8, 0.0, 1.0) as f32;
            let mut pb = PathBuilder::new();
            for d in -2..=2 {
                let ang = heading + d as f64 * 0.62;
                let k = if (d & 1) != 0 { 0.6 } else { 1.0 };
                let s = ang.sin();
                let c = ang.cos();
                pb.move_to(
                    (pt.x + s * r0) as f32,
                    ((pt.z + c * r0) * SIN_ELEV - root_y * COS_ELEV) as f32,
                );
                pb.line_to(
                    (pt.x + s * (r0 + len * k)) as f32,
                    ((pt.z + c * (r0 + len * k)) * SIN_ELEV - root_y * COS_ELEV) as f32,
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
                pixmap.fill_path(&jp, &paint, FillRule::Winding, xf, None);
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
