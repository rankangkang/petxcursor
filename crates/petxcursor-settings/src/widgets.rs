use crate::fonts;
use crate::i18n::Lang;
use crate::theme::{layout, palette};
use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, TextureId, Ui, Vec2,
};
use petxcursor_core::config::PointerStyle;
use std::f32::consts::FRAC_PI_4;
use std::ops::RangeInclusive;

/// Paints the minimalist black-cat cursor emblem with `#F6F6F3` sticker halo and `#E9B53A` eyes.
pub fn draw_cat_logo_mark(painter: &Painter, rect: Rect) {
    let s = rect.width().min(rect.height());
    let cx = rect.center().x;
    let cy = rect.center().y;

    let pt = |nx: f32, ny: f32| -> Pos2 {
        Pos2::new(cx + (nx - 0.5) * s * 0.92, cy + (ny - 0.5) * s * 0.92)
    };

    // Compact pointed-ear cat silhouette with subtle right tail curl.
    let silhouette = vec![
        pt(0.16, 0.14), // Left ear tip
        pt(0.38, 0.31), // Crown left
        pt(0.60, 0.30), // Crown right
        pt(0.80, 0.16), // Right ear tip
        pt(0.82, 0.50), // Right cheek
        pt(0.76, 0.72), // Right body
        pt(0.88, 0.76), // Tail curl outer
        pt(0.82, 0.88), // Tail curl bottom
        pt(0.62, 0.84), // Bottom right
        pt(0.26, 0.84), // Bottom left
        pt(0.15, 0.66), // Left cheek
    ];

    // Soft paper sticker halo first.
    painter.add(Shape::convex_polygon(
        silhouette.clone(),
        palette::PAPER,
        Stroke::new((s * 0.11).max(2.5), palette::PAPER),
    ));
    // Crisp ink cat fill.
    painter.add(Shape::convex_polygon(
        silhouette,
        palette::INK,
        Stroke::NONE,
    ));

    // Iconic twin hollow amber eyes.
    let eye_r = (s * 0.088).max(2.2);
    let eye_stroke = Stroke::new((s * 0.055).max(1.4), palette::AMBER);
    painter.circle_stroke(pt(0.37, 0.56), eye_r, eye_stroke);
    painter.circle_stroke(pt(0.61, 0.55), eye_r, eye_stroke);
}

/// Borderless warm studio pill button (`#F6F6F3` inactive, `#E9B53A` amber active).
pub fn pill_button(ui: &mut Ui, label: &str, active: bool) -> Response {
    pill_button_sized(ui, label, active, layout::CONTROL_H, 14.0, 13.5)
}

/// Compact borderless warm pill button for secondary toolbars & tags.
pub fn compact_pill_button(ui: &mut Ui, label: &str, active: bool) -> Response {
    pill_button_sized(ui, label, active, layout::COMPACT_CONTROL_H, 12.0, 12.5)
}

/// Header-height borderless warm pill button (matches circular header controls cleanly).
pub fn header_pill_button(ui: &mut Ui, label: &str, active: bool) -> Response {
    pill_button_sized(ui, label, active, layout::HEADER_CONTROL_H, 12.0, 12.5)
}

/// Centers a fixed-max-width column cleanly without introducing accidental `item_spacing.x` shift.
pub fn centered_column(ui: &mut Ui, max_w: f32, add_contents: impl FnOnce(&mut Ui)) {
    let avail_w = ui.available_width();
    let col_w = max_w.min(avail_w).max(0.0);
    let pad_x = ((avail_w - col_w) * 0.5).max(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if pad_x > 0.0 {
            ui.add_space(pad_x);
        }
        ui.vertical(|ui| {
            ui.set_width(col_w);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            add_contents(ui);
        });
    });
}

/// Renders text using a real Medium weight family when `bold` is true,
/// avoiding blurry horizontal double-draw fake bold on Retina displays.
pub fn paint_text_weighted(
    painter: &Painter,
    pos: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    bold: bool,
) {
    let resolved = if bold {
        fonts::medium_font(font.size)
    } else {
        font
    };
    painter.text(pos, align, text, resolved, color);
}

/// Paints single-line text truncated cleanly with `…` if wider than `max_width`.
pub fn paint_truncated_text(
    painter: &Painter,
    pos: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) {
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if full.size().x <= max_width || max_width <= 8.0 {
        painter.galley(align.anchor_size(pos, full.size()).min, full, color);
        return;
    }

    let ellipsis = "…";
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    let mut best = ellipsis.to_owned();
    while lo <= hi {
        let mid = (lo + hi) / 2;
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push_str(ellipsis);
        let g = painter.layout_no_wrap(candidate.clone(), font.clone(), color);
        if g.size().x <= max_width {
            best = candidate;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    let g = painter.layout_no_wrap(best, font, color);
    painter.galley(align.anchor_size(pos, g.size()).min, g, color);
}

/// Shared bilingual pointer-style picker used by both Preferences and the Stage toolbar.
pub fn pointer_style_picker(
    ui: &mut Ui,
    selected: &mut PointerStyle,
    lang: Lang,
    compact: bool,
) -> bool {
    let mut changed = false;
    let height = if compact { 30.0 } else { 34.0 };
    let pad_x = if compact { 11.0 } else { 14.0 };
    let font_size = if compact { 12.5 } else { 13.5 };
    let icon_size = 16.0;
    let icon_gap = if compact { 6.0 } else { 7.0 };
    let spacing = if compact { 6.0 } else { 8.0 };

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(spacing, 6.0);
        for style in PointerStyle::ALL {
            let label = pointer_style_label(style, lang);
            let font = FontId::proportional(font_size);
            let galley = ui
                .painter()
                .layout_no_wrap(label.to_owned(), font.clone(), palette::INK);
            let width = (pad_x * 2.0 + icon_size + icon_gap + galley.size().x).max(height);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
            let active = *selected == style;
            if resp.clicked() && !active {
                *selected = style;
                changed = true;
            }

            if ui.is_rect_visible(rect) {
                let bg = if active {
                    if resp.hovered() {
                        palette::AMBER_HOVER
                    } else {
                        palette::AMBER
                    }
                } else if resp.is_pointer_button_down_on() {
                    palette::LINE
                } else if resp.hovered() {
                    palette::PAPER_HOVER
                } else {
                    palette::PAPER
                };
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same((height * 0.5).round() as u8),
                    bg,
                );

                let icon_center = Pos2::new(rect.min.x + pad_x + icon_size * 0.5, rect.center().y);
                paint_pointer_style_icon(ui.painter(), icon_center, icon_size, style);

                let text_pos =
                    Pos2::new(rect.min.x + pad_x + icon_size + icon_gap, rect.center().y);
                let text_color = if active || resp.hovered() {
                    palette::INK
                } else {
                    palette::INK_SUBTLE
                };
                paint_text_weighted(
                    ui.painter(),
                    text_pos,
                    Align2::LEFT_CENTER,
                    label,
                    font,
                    text_color,
                    active,
                );
            }

            resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(label);
        }
    });

    changed
}

fn pointer_style_label(style: PointerStyle, lang: Lang) -> &'static str {
    match style {
        PointerStyle::System => lang.t("系统光标", "System"),
        PointerStyle::SoftDot => lang.t("柔和圆点", "Soft dot"),
        PointerStyle::LaserDot => lang.t("激光点", "Laser"),
        PointerStyle::YarnBall => lang.t("毛线球", "Yarn ball"),
        PointerStyle::Bone => lang.t("小骨头", "Bone"),
    }
}

fn paint_pointer_style_icon(painter: &Painter, center: Pos2, size: f32, style: PointerStyle) {
    match style {
        PointerStyle::System => {
            let p = |x: f32, y: f32| Pos2::new(center.x + x * size, center.y + y * size);
            painter.add(Shape::convex_polygon(
                vec![p(-0.34, -0.38), p(-0.34, 0.25), p(0.10, -0.04)],
                palette::INK,
                Stroke::NONE,
            ));
            painter.line_segment(
                [p(-0.12, 0.06), p(0.14, 0.40)],
                Stroke::new(2.2, palette::INK),
            );
        }
        PointerStyle::SoftDot => {
            painter.circle_filled(
                center,
                size * 0.38,
                Color32::from_rgba_unmultiplied(108, 110, 114, 34),
            );
            painter.circle_filled(
                center,
                size * 0.26,
                Color32::from_rgba_unmultiplied(108, 110, 114, 132),
            );
        }
        PointerStyle::LaserDot => {
            painter.circle_filled(
                center,
                size * 0.42,
                Color32::from_rgba_unmultiplied(255, 42, 42, 42),
            );
            painter.circle_filled(
                center,
                size * 0.28,
                Color32::from_rgba_unmultiplied(255, 52, 52, 96),
            );
            painter.circle_filled(center, size * 0.17, Color32::from_rgb(255, 64, 58));
            painter.circle_filled(
                Pos2::new(center.x - size * 0.04, center.y - size * 0.05),
                size * 0.07,
                Color32::from_rgb(255, 238, 233),
            );
        }
        PointerStyle::YarnBall => {
            let yarn_gold = Color32::from_rgb(229, 179, 57);
            let yarn_groove = Color32::from_rgb(168, 119, 24);
            let tail_start = Pos2::new(center.x + size * 0.06, center.y + size * 0.28);
            let tail_ctrl = Pos2::new(center.x + size * 0.28, center.y + size * 0.42);
            let tail_end = Pos2::new(center.x + size * 0.46, center.y + size * 0.30);
            let tail = quadratic_points(tail_start, tail_ctrl, tail_end, 8);
            painter.add(Shape::line(tail.clone(), Stroke::new(2.4, palette::PAPER)));
            painter.add(Shape::line(tail, Stroke::new(1.3, yarn_gold)));

            let r = size * 0.31;
            painter.circle_filled(center, r + 1.1, palette::PAPER);
            painter.circle_filled(center, r, yarn_gold);

            let lines = [
                (
                    Pos2::new(center.x - r * 0.72, center.y - r * 0.26),
                    Pos2::new(center.x - r * 0.22, center.y - r * 0.44),
                    Pos2::new(center.x + r * 0.05, center.y - r * 0.28),
                ),
                (
                    Pos2::new(center.x - r * 0.72, center.y + r * 0.06),
                    Pos2::new(center.x - r * 0.24, center.y + r * 0.42),
                    Pos2::new(center.x + r * 0.26, center.y + r * 0.68),
                ),
                (
                    Pos2::new(center.x - r * 0.14, center.y - r * 0.76),
                    Pos2::new(center.x - r * 0.16, center.y - r * 0.04),
                    Pos2::new(center.x + r * 0.28, center.y + r * 0.72),
                ),
                (
                    Pos2::new(center.x + r * 0.22, center.y - r * 0.72),
                    Pos2::new(center.x + r * 0.22, center.y),
                    Pos2::new(center.x + r * 0.56, center.y + r * 0.56),
                ),
            ];
            for &(a, b, c) in &lines {
                painter.add(Shape::line(
                    quadratic_points(a, b, c, 8),
                    Stroke::new(1.0, yarn_groove),
                ));
            }
            painter.circle_stroke(center, r, Stroke::new(0.8, yarn_groove));
        }
        PointerStyle::Bone => {
            let angle = -0.384_f32;
            let unit = size * 0.047;
            let map = |x: f32, y: f32| -> Pos2 {
                let (sin, cos) = angle.sin_cos();
                Pos2::new(
                    center.x + (x * cos - y * sin) * unit,
                    center.y + (x * sin + y * cos) * unit,
                )
            };
            let taupe = Color32::from_rgb(184, 167, 142);
            let cream = Color32::from_rgb(247, 239, 224);
            let expanded = |half_len: f32, half_h: f32, knob_r: f32, color: Color32| {
                painter.add(Shape::convex_polygon(
                    vec![
                        map(-half_len, -half_h),
                        map(half_len, -half_h),
                        map(half_len, half_h),
                        map(-half_len, half_h),
                    ],
                    color,
                    Stroke::NONE,
                ));
                for x in [-5.5_f32, 5.5] {
                    for y in [-2.5_f32, 2.5] {
                        painter.circle_filled(map(x, y), knob_r * unit, color);
                    }
                }
            };
            expanded(5.2 + 1.45, 2.35 + 1.45, 2.75 + 1.45, taupe);
            expanded(5.2, 2.35, 2.75, cream);
            painter.line_segment(
                [map(-3.1, -1.15), map(3.1, -1.15)],
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 165)),
            );
        }
    }
}

fn quadratic_points(a: Pos2, b: Pos2, c: Pos2, segments: usize) -> Vec<Pos2> {
    (0..=segments)
        .map(|i| {
            let t = i as f32 / segments as f32;
            let u = 1.0 - t;
            Pos2::new(
                u * u * a.x + 2.0 * u * t * b.x + t * t * c.x,
                u * u * a.y + 2.0 * u * t * b.y + t * t * c.y,
            )
        })
        .collect()
}

fn pill_button_sized(
    ui: &mut Ui,
    label: &str,
    active: bool,
    height: f32,
    pad_x: f32,
    font_size: f32,
) -> Response {
    let font = FontId::proportional(font_size);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), palette::INK);
    let width = (galley.size().x + pad_x * 2.0).max(height);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());

    if ui.is_rect_visible(rect) {
        let bg = if active {
            if resp.hovered() {
                palette::AMBER_HOVER
            } else {
                palette::AMBER
            }
        } else if resp.is_pointer_button_down_on() {
            palette::LINE
        } else if resp.hovered() {
            palette::PAPER_HOVER
        } else {
            palette::PAPER
        };

        let radius = CornerRadius::same((height * 0.5).round() as u8);
        ui.painter().rect_filled(rect, radius, bg);

        let text_color = if active || resp.hovered() {
            palette::INK
        } else {
            palette::INK_SUBTLE
        };

        // Bold simulation for active pills keeps high contrast without needing a second font family.
        paint_text_weighted(
            ui.painter(),
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            text_color,
            active,
        );
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Circular studio button (`#F6F6F3` paper or `#E9B53A` amber when active) with custom vector icon.
pub fn icon_circle_button(
    ui: &mut Ui,
    diameter: f32,
    active: bool,
    draw_icon: impl FnOnce(&Painter, Pos2, f32, Color32),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if active {
            if resp.hovered() {
                palette::AMBER_HOVER
            } else {
                palette::AMBER
            }
        } else if resp.is_pointer_button_down_on() {
            palette::LINE
        } else if resp.hovered() {
            palette::PAPER_HOVER
        } else {
            palette::PAPER
        };

        let r = diameter * 0.5;
        ui.painter().circle_filled(rect.center(), r, bg);
        let icon_color = palette::INK;
        draw_icon(ui.painter(), rect.center(), r * 0.48, icon_color);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Ghost circular header icon button (transparent idle, `#E2E2DD` hover, `#D4D4D1` active).
pub fn ghost_circle_button(
    ui: &mut Ui,
    diameter: f32,
    draw_icon: impl FnOnce(&Painter, Pos2, f32, Color32),
) -> Response {
    ghost_circle_button_tinted(
        ui,
        diameter,
        palette::INK,
        palette::WARM_HOVER,
        palette::LINE,
        draw_icon,
    )
}

/// Ghost circular button with customizable icon and hover/press tints (used on tinted banners).
pub fn ghost_circle_button_tinted(
    ui: &mut Ui,
    diameter: f32,
    icon_color: Color32,
    hover_bg: Color32,
    active_bg: Color32,
    draw_icon: impl FnOnce(&Painter, Pos2, f32, Color32),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if resp.is_pointer_button_down_on() {
            active_bg
        } else if resp.hovered() {
            hover_bg
        } else {
            Color32::TRANSPARENT
        };
        let r = diameter * 0.5;
        if bg != Color32::TRANSPARENT {
            ui.painter().circle_filled(rect.center(), r, bg);
        }
        draw_icon(ui.painter(), rect.center(), r * 0.48, icon_color);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Visual ring state for circular pet portraits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarRingState {
    Idle,
    Hovered,
    Pressed,
    Active,
}

/// Shared circular pet portrait renderer with proportional `2.5px #E9B53A` amber active ring.
pub fn paint_circular_avatar(
    painter: &Painter,
    center: Pos2,
    outer_diameter: f32,
    texture: Option<TextureId>,
    fallback_fill: Color32,
    ring: AvatarRingState,
) {
    let active_stroke = 2.5_f32;
    let gap = (outer_diameter * 0.036).clamp(1.4, 2.2);
    let ring_r = outer_diameter * 0.5 - active_stroke * 0.5;
    let visible_r = ring_r - active_stroke * 0.5 - gap;
    let img_d = visible_r / 0.485;

    if let Some(tex_id) = texture {
        let img_rect = Rect::from_center_size(center, Vec2::splat(img_d));
        painter.image(
            tex_id,
            img_rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.circle_filled(center, visible_r, fallback_fill);
    }

    match ring {
        AvatarRingState::Active => {
            painter.circle_stroke(center, ring_r, Stroke::new(active_stroke, palette::AMBER));
        }
        AvatarRingState::Pressed => {
            painter.circle_stroke(center, ring_r, Stroke::new(1.8, palette::INK_MUTED));
        }
        AvatarRingState::Hovered => {
            painter.circle_stroke(center, ring_r, Stroke::new(1.8, palette::DOT_INACTIVE));
        }
        AvatarRingState::Idle => {}
    }
}

/// Circular coat avatar button with crisp circular portrait and `2.5px #E9B53A` amber ring when active.
pub fn coat_avatar_button(
    ui: &mut Ui,
    diameter: f32,
    texture: Option<TextureId>,
    active: bool,
    fallback_fill: Color32,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::click());
    if ui.is_rect_visible(rect) {
        let ring = if active {
            AvatarRingState::Active
        } else if resp.is_pointer_button_down_on() {
            AvatarRingState::Pressed
        } else if resp.hovered() {
            AvatarRingState::Hovered
        } else {
            AvatarRingState::Idle
        };
        paint_circular_avatar(
            ui.painter(),
            rect.center(),
            diameter,
            texture,
            fallback_fill,
            ring,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

/// Measures the exact total width of a `segmented_control` without allocating UI space.
pub fn segmented_control_width<T: Copy + PartialEq>(
    ui: &Ui,
    options: &[(T, &str)],
    seg_pad_x: f32,
    min_seg_w: f32,
) -> f32 {
    let font = FontId::proportional(13.5);
    let inset = 3.0_f32;
    let sum: f32 = options
        .iter()
        .map(|(_, label)| {
            let g = ui
                .painter()
                .layout_no_wrap((*label).to_owned(), font.clone(), palette::INK);
            (g.size().x + seg_pad_x).max(min_seg_w)
        })
        .sum();
    sum + inset * 2.0
}

/// Warm pill segmented control (`#E2E2DD` track, `3px` inset, `#F6F6F3` active pill).
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(T, &str)],
    height: f32,
) -> bool {
    segmented_control_sized(ui, current, options, height, 28.0, 58.0)
}

/// Warm pill segmented control with explicit segment padding & minimum width.
pub fn segmented_control_sized<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(T, &str)],
    height: f32,
    seg_pad_x: f32,
    min_seg_w: f32,
) -> bool {
    let mut changed = false;
    let font = FontId::proportional(13.5);
    let inset = 3.0f32;
    let inner_h = (height - inset * 2.0).max(22.0);

    let widths: Vec<f32> = options
        .iter()
        .map(|(_, label)| {
            let g = ui
                .painter()
                .layout_no_wrap((*label).to_owned(), font.clone(), palette::INK);
            (g.size().x + seg_pad_x).max(min_seg_w)
        })
        .collect();
    let total_w: f32 = widths.iter().sum::<f32>() + inset * 2.0;

    let (track_rect, track_resp) =
        ui.allocate_exact_size(Vec2::new(total_w, height), Sense::hover());
    let track_r = CornerRadius::same((height * 0.5).round() as u8);
    if ui.is_rect_visible(track_rect) {
        ui.painter()
            .rect_filled(track_rect, track_r, palette::WARM_HOVER);
    }

    let mut x = track_rect.min.x + inset;
    let pill_r = CornerRadius::same((inner_h * 0.5).round() as u8);
    for (idx, &(value, label)) in options.iter().enumerate() {
        let w = widths[idx];
        let seg_rect = Rect::from_min_size(
            Pos2::new(x, track_rect.min.y + inset),
            Vec2::new(w, inner_h),
        );
        let seg_id = track_resp.id.with(("seg", idx));
        let resp = ui
            .interact(seg_rect, seg_id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let selected = *current == value;

        if resp.clicked() && !selected {
            *current = value;
            changed = true;
        }

        if ui.is_rect_visible(seg_rect) {
            if selected {
                ui.painter().rect_filled(seg_rect, pill_r, palette::PAPER);
            } else if resp.is_pointer_button_down_on() {
                ui.painter().rect_filled(seg_rect, pill_r, palette::LINE);
            }

            let fg = if selected || resp.hovered() {
                palette::INK
            } else {
                palette::INK_MUTED
            };
            paint_text_weighted(
                ui.painter(),
                seg_rect.center(),
                Align2::CENTER_CENTER,
                label,
                font.clone(),
                fg,
                selected,
            );
        }

        x += w;
    }

    changed
}

/// Smooth tactile pill toggle switch (`42x24px`, `#D4D4D1` off → `#E9B53A` on, `#F6F6F3` knob).
pub fn studio_toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let desired = Vec2::new(42.0, 24.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(resp.id, *on);
        let bg = lerp_color(palette::LINE, palette::AMBER, t);
        let radius = CornerRadius::same(12);
        ui.painter().rect_filled(rect, radius, bg);

        let knob_r = 9.0;
        let x_off = rect.min.x + 12.0;
        let x_on = rect.max.x - 12.0;
        let knob_center = Pos2::new(egui::lerp(x_off..=x_on, t), rect.center().y);
        ui.painter()
            .circle_filled(knob_center, knob_r, palette::PAPER);
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Slim studio slider (`6px` `#CFCFCC` pill track, optional `#E9B53A` active fill,
/// `20px` `#050505` thumb with `3.5px` `#F6F6F3` ring).
pub fn studio_slider(
    ui: &mut Ui,
    value: &mut f32,
    range: RangeInclusive<f32>,
    step: f32,
    width: f32,
    amber_fill: bool,
) -> Response {
    let height = 28.0;
    let (rect, mut resp) =
        ui.allocate_exact_size(Vec2::new(width.max(80.0), height), Sense::click_and_drag());

    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-6);
    let pad_x = 11.0;
    let track_min_x = rect.min.x + pad_x;
    let track_max_x = (rect.max.x - pad_x).max(track_min_x + 1.0);
    let track_w = track_max_x - track_min_x;

    if (resp.clicked() || resp.dragged()) && resp.interact_pointer_pos().is_some() {
        let px = resp.interact_pointer_pos().expect("checked").x;
        let norm = ((px - track_min_x) / track_w).clamp(0.0, 1.0);
        let mut next = min + norm * span;
        if step > 0.0 {
            next = (next / step).round() * step;
        }
        next = next.clamp(min, max);
        if (next - *value).abs() > 1e-5 {
            *value = next;
            resp.mark_changed();
        }
    }

    if ui.is_rect_visible(rect) {
        let norm = ((*value - min) / span).clamp(0.0, 1.0);
        let cy = rect.center().y;
        let track_h = 6.0;
        let track_rect = Rect::from_min_max(
            Pos2::new(track_min_x, cy - track_h * 0.5),
            Pos2::new(track_max_x, cy + track_h * 0.5),
        );
        ui.painter()
            .rect_filled(track_rect, CornerRadius::same(3), palette::TRACK);

        let thumb_x = track_min_x + norm * track_w;
        if amber_fill && norm > 0.001 {
            let fill_rect = Rect::from_min_max(
                Pos2::new(track_min_x, cy - track_h * 0.5),
                Pos2::new(thumb_x, cy + track_h * 0.5),
            );
            ui.painter()
                .rect_filled(fill_rect, CornerRadius::same(3), palette::AMBER);
        }

        let thumb_center = Pos2::new(thumb_x, cy);
        let thumb_fill = if resp.hovered() || resp.dragged() {
            Color32::from_rgb(0x30, 0x30, 0x2E)
        } else {
            palette::INK
        };
        // Crisp 3.5px `#F6F6F3` paper halo + `#050505` inner dot (exact `#scrub` look).
        ui.painter()
            .circle_filled(thumb_center, 10.5, palette::PAPER);
        ui.painter().circle_filled(thumb_center, 7.0, thumb_fill);
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Frameless studio text input on warm `#F6F6F3` pill surface with exact outer width/height
/// and pixel-accurate amber focus ring.
pub fn studio_text_input(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> Response {
    studio_text_input_sized(ui, value, hint, width, layout::CONTROL_H)
}

/// Sized frameless studio text input on warm `#F6F6F3` pill surface.
pub fn studio_text_input_sized(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    height: f32,
) -> Response {
    let total_w = width.max(80.0);
    let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, height), Sense::hover());
    let radius = CornerRadius::same((height * 0.5).round() as u8);
    if ui.is_rect_visible(outer_rect) {
        ui.painter().rect_filled(outer_rect, radius, palette::PAPER);
    }

    let inner_rect = outer_rect.shrink2(Vec2::new(14.0, 0.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let edit_w = inner_rect.width().max(24.0);
    let resp = child.add(
        egui::TextEdit::singleline(value)
            .frame(egui::Frame::NONE)
            .desired_width(edit_w)
            .align(egui::Align2::LEFT_CENTER)
            .hint_text(egui::RichText::new(hint).color(palette::INK_MUTED)),
    );
    if resp.has_focus() && ui.is_rect_visible(outer_rect) {
        ui.painter().rect_stroke(
            outer_rect,
            radius,
            Stroke::new(1.5, palette::AMBER),
            StrokeKind::Inside,
        );
    }
    resp
}

/// Frameless hairline-separated editorial section for the Settings & Packs views.
pub fn hairline_section(
    ui: &mut Ui,
    first: bool,
    title: &str,
    subtitle: Option<&str>,
    body: impl FnOnce(&mut Ui),
) {
    if !first {
        ui.add_space(10.0);
        let (line_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
        ui.painter()
            .rect_filled(line_rect, CornerRadius::ZERO, palette::LINE);
        ui.add_space(10.0);
    }

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(
            egui::RichText::new(title)
                .font(fonts::semibold_font(16.0))
                .color(palette::INK),
        );
        if let Some(sub) = subtitle {
            ui.label(
                egui::RichText::new(sub)
                    .size(12.5)
                    .color(palette::INK_MUTED),
            );
        }
    });
    ui.add_space(4.0);
    body(ui);
}

/// Crisp vector close (`×`) icon for dismiss buttons.
pub fn paint_close_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let d = r * 0.65;
    let st = Stroke::new(1.7, color);
    painter.line_segment(
        [
            Pos2::new(center.x - d, center.y - d),
            Pos2::new(center.x + d, center.y + d),
        ],
        st,
    );
    painter.line_segment(
        [
            Pos2::new(center.x + d, center.y - d),
            Pos2::new(center.x - d, center.y + d),
        ],
        st,
    );
}

/// Paints a crisp filled 5-point star centered at `center` with outer radius `r`.
pub fn paint_star_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let inner_r = r * 0.44;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for i in 0..10 {
        let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
        let rad = if i % 2 == 0 { r } else { inner_r };
        mesh.colored_vertex(
            Pos2::new(center.x + angle.cos() * rad, center.y + angle.sin() * rad),
            color,
        );
    }
    for i in 0..10u32 {
        let next = (i + 1) % 10;
        mesh.add_triangle(0, 1 + i, 1 + next);
    }
    painter.add(Shape::mesh(mesh));
}

/// Crisp vector trash-can icon for destructive pack actions.
pub fn paint_trash_icon(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let s = r / 6.0;
    let st = Stroke::new((1.5 * s).max(1.3), color);
    let p = |x: f32, y: f32| Pos2::new(center.x + x * s, center.y + y * s);

    painter.line_segment([p(-4.2, -3.0), p(4.2, -3.0)], st);
    painter.line_segment([p(-1.6, -5.0), p(1.6, -5.0)], st);
    painter.line_segment([p(-1.6, -5.0), p(-1.6, -3.0)], st);
    painter.line_segment([p(1.6, -5.0), p(1.6, -3.0)], st);
    painter.add(Shape::line(
        vec![
            p(-3.2, -3.0),
            p(-2.6, 4.4),
            p(-1.8, 5.4),
            p(1.8, 5.4),
            p(2.6, 4.4),
            p(3.2, -3.0),
        ],
        st,
    ));
    painter.line_segment([p(-1.0, -1.2), p(-0.8, 3.2)], st);
    painter.line_segment([p(1.0, -1.2), p(0.8, 3.2)], st);
}

/// Vector speaker icon (sound on waves or muted X).
pub fn paint_speaker_icon(painter: &Painter, center: Pos2, r: f32, color: Color32, muted: bool) {
    let s = r / 9.0;
    let p = |x: f32, y: f32| Pos2::new(center.x + x * s, center.y + y * s);

    // Filled speaker cone body.
    let body = vec![
        p(-7.5, -2.6),
        p(-4.0, -2.6),
        p(0.2, -6.2),
        p(0.2, 6.2),
        p(-4.0, 2.6),
        p(-7.5, 2.6),
    ];
    painter.add(Shape::convex_polygon(body, color, Stroke::NONE));

    let st = Stroke::new((1.9 * s).max(1.5), color);
    if muted {
        painter.line_segment([p(3.2, -2.8), p(8.0, 2.8)], st);
        painter.line_segment([p(8.0, -2.8), p(3.2, 2.8)], st);
    } else {
        // Two curved sound wave arcs.
        for (rad, half_ang) in [(3.5_f32, 0.72_f32), (6.5_f32, 0.80_f32)] {
            let mut pts = Vec::with_capacity(9);
            for i in 0..=8 {
                let a = -half_ang + (2.0 * half_ang) * (i as f32 / 8.0);
                pts.push(p(0.6 + rad * a.cos(), rad * a.sin()));
            }
            painter.add(Shape::line(pts, st));
        }
    }
}

/// Vector chevron icon (`<` or `>`).
pub fn paint_chevron_icon(
    painter: &Painter,
    center: Pos2,
    r: f32,
    color: Color32,
    pointing_right: bool,
) {
    let dir = if pointing_right { 1.0 } else { -1.0 };
    let dx = r * 0.38 * dir;
    let dy = r * 0.62;
    let st = Stroke::new(2.2, color);
    let pts = vec![
        Pos2::new(center.x - dx, center.y - dy),
        Pos2::new(center.x + dx, center.y),
        Pos2::new(center.x - dx, center.y + dy),
    ];
    painter.add(Shape::line(pts, st));
}

/// Solid play triangle or crisp dual pause bars.
pub fn paint_play_pause_icon(
    painter: &Painter,
    center: Pos2,
    r: f32,
    color: Color32,
    playing: bool,
) {
    if playing {
        let bar_w = (r * 0.34).max(2.6);
        let bar_h = r * 1.18;
        let gap = r * 0.24;
        let left = Rect::from_center_size(
            Pos2::new(center.x - gap - bar_w * 0.5, center.y),
            Vec2::new(bar_w, bar_h),
        );
        let right = Rect::from_center_size(
            Pos2::new(center.x + gap + bar_w * 0.5, center.y),
            Vec2::new(bar_w, bar_h),
        );
        painter.rect_filled(left, CornerRadius::same(1), color);
        painter.rect_filled(right, CornerRadius::same(1), color);
    } else {
        let shift = r * 0.12;
        let tri = vec![
            Pos2::new(center.x - r * 0.45 + shift, center.y - r * 0.62),
            Pos2::new(center.x + r * 0.68 + shift, center.y),
            Pos2::new(center.x - r * 0.45 + shift, center.y + r * 0.62),
        ];
        painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
    }
}

/// Rotated vector arrow icon for the 8-direction compass (`angle_rad = 0` points East `+X`,
/// `+PI/2` points South `+Y`).
pub fn paint_direction_arrow_icon(
    painter: &Painter,
    center: Pos2,
    r: f32,
    color: Color32,
    angle_rad: f32,
) {
    let dir = Vec2::new(angle_rad.cos(), angle_rad.sin());
    let perp = Vec2::new(-dir.y, dir.x);
    let len = r * 0.64;
    let tail = center - dir * len;
    let tip = center + dir * len;
    let head = r * 0.52;
    let wing_l = tip - dir * (head * FRAC_PI_4.cos()) + perp * (head * FRAC_PI_4.sin());
    let wing_r = tip - dir * (head * FRAC_PI_4.cos()) - perp * (head * FRAC_PI_4.sin());

    let st = Stroke::new(2.1, color);
    painter.line_segment([tail, tip], st);
    painter.add(Shape::line(vec![wing_l, tip, wing_r], st));
}

#[inline]
fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |u: u8, v: u8| -> u8 { (u as f32 + (v as f32 - u as f32) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}
