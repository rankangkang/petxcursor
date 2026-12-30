use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Vec2};

/// Warm minimalist studio palette extracted from the reference design language.
pub mod palette {
    use egui::Color32;

    /// Warm neutral stone-gray window & stage canvas (`#EAEAEA`).
    pub const GROUND: Color32 = Color32::from_rgb(0xEA, 0xEA, 0xEA);
    /// Warm off-white floating surfaces, pills, and cat sticker halo (`#F6F6F3`).
    pub const PAPER: Color32 = Color32::from_rgb(0xF6, 0xF6, 0xF3);
    /// Bright hover lift on paper pills (`#FFFFFF`).
    pub const PAPER_HOVER: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
    /// Subtle warm press / hover / segmented-track surface (`#E2E2DD`).
    pub const WARM_HOVER: Color32 = Color32::from_rgb(0xE2, 0xE2, 0xDD);
    /// Slightly deeper track / pressed fill (`#DCDCD9`).
    pub const DIM: Color32 = Color32::from_rgb(0xDC, 0xDC, 0xD9);
    /// Crisp 1px section hairlines & toggle-off track (`#D4D4D1`).
    pub const LINE: Color32 = Color32::from_rgb(0xD4, 0xD4, 0xD1);
    /// Tilted 22° circular studio turntable floor disc (`#E0E0DD`).
    pub const STAGE_DISC: Color32 = Color32::from_rgb(0xE0, 0xE0, 0xDD);
    /// Flat slider runnable track (`#CFCFCC`).
    pub const TRACK: Color32 = Color32::from_rgb(0xCF, 0xCF, 0xCC);
    /// Inactive perimeter compass dots (`#BDBDBA`).
    pub const DOT_INACTIVE: Color32 = Color32::from_rgb(0xBD, 0xBD, 0xBA);
    /// Primary crisp ink text & icons (`#050505`).
    pub const INK: Color32 = Color32::from_rgb(0x05, 0x05, 0x05);
    /// Secondary muted ink (`#6E6E6A`).
    pub const INK_MUTED: Color32 = Color32::from_rgb(0x6E, 0x6E, 0x6A);
    /// Mid-contrast body ink (`#4C4C4A`).
    pub const INK_SUBTLE: Color32 = Color32::from_rgb(0x4C, 0x4C, 0x4A);
    /// Sole warm amber-gold brand accent (`#E9B53A`).
    pub const AMBER: Color32 = Color32::from_rgb(0xE9, 0xB5, 0x3A);
    /// Warm amber hover lift (`#F0C04B`).
    pub const AMBER_HOVER: Color32 = Color32::from_rgb(0xF0, 0xC0, 0x4B);
    /// Soft amber tint for subtle callouts (`#F4E6C1`).
    pub const AMBER_SOFT: Color32 = Color32::from_rgb(0xF4, 0xE6, 0xC1);
    /// Restrained warm success toast fill & ink.
    pub const SUCCESS_BG: Color32 = Color32::from_rgb(0xE7, 0xEF, 0xE3);
    pub const SUCCESS_FG: Color32 = Color32::from_rgb(0x27, 0x56, 0x32);
    /// Restrained warm error toast fill & ink.
    pub const ERROR_BG: Color32 = Color32::from_rgb(0xF5, 0xDF, 0xDD);
    pub const ERROR_FG: Color32 = Color32::from_rgb(0x94, 0x29, 0x29);
    /// Idle pack tile fill on `#EAEAEA` ground.
    pub const TILE_IDLE: Color32 = Color32::from_rgb(0xF0, 0xF0, 0xEC);
}

/// Shared layout geometry tokens keeping header, Stage, Settings, and Packs on one grid.
pub mod layout {
    /// Consistent horizontal outer page padding (header + central workspace).
    pub const PAGE_PAD_X: f32 = 28.0;
    /// Uniform height of interactive controls in the header bar.
    pub const HEADER_CONTROL_H: f32 = 36.0;
    /// Minimum header bar height.
    pub const HEADER_H: f32 = 40.0;
    /// Standard pill button / segmented control / text input height.
    pub const CONTROL_H: f32 = 34.0;
    /// Compact secondary pill button height.
    pub const COMPACT_CONTROL_H: f32 = 30.0;
    /// Standard Settings form row height.
    pub const ROW_H: f32 = 34.0;
    /// Fixed label column width in Settings slider/input rows (fits ZH & EN without clipping).
    pub const SETTINGS_LABEL_W: f32 = 180.0;
    /// Fixed right-aligned readout width in Settings slider rows (prevents jitter).
    pub const SETTINGS_READOUT_W: f32 = 62.0;
    /// Left indent for nested conditional sub-options in Settings.
    pub const SETTINGS_INDENT_X: f32 = 16.0;
}

/// Applies the borderless warm minimalist studio theme to `egui`.
pub fn apply_studio_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::light();

    visuals.window_fill = palette::GROUND;
    visuals.panel_fill = palette::GROUND;
    visuals.faint_bg_color = palette::WARM_HOVER;
    visuals.extreme_bg_color = palette::PAPER;
    visuals.override_text_color = Some(palette::INK);
    visuals.hyperlink_color = palette::INK;

    visuals.selection.bg_fill = palette::AMBER;
    visuals.selection.stroke = Stroke::new(1.0, palette::INK);

    visuals.widgets.noninteractive.bg_fill = palette::GROUND;
    visuals.widgets.noninteractive.weak_bg_fill = palette::GROUND;
    visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette::INK);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(12);

    visuals.widgets.inactive.bg_fill = palette::PAPER;
    visuals.widgets.inactive.weak_bg_fill = palette::PAPER;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, palette::INK);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(16);

    visuals.widgets.hovered.bg_fill = palette::PAPER_HOVER;
    visuals.widgets.hovered.weak_bg_fill = palette::PAPER_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, palette::INK);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(16);
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = palette::WARM_HOVER;
    visuals.widgets.active.weak_bg_fill = palette::WARM_HOVER;
    visuals.widgets.active.bg_stroke = Stroke::NONE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, palette::INK);
    visuals.widgets.active.corner_radius = CornerRadius::same(16);
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = palette::PAPER;
    visuals.widgets.open.bg_stroke = Stroke::NONE;
    visuals.widgets.open.corner_radius = CornerRadius::same(16);

    visuals.window_stroke = Stroke::NONE;
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(24),
    };

    let mut style = (*ctx.style_of(egui::Theme::Light)).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(14.0, 7.0);
    style.spacing.slider_width = 220.0;
    style.spacing.scroll = egui::style::ScrollStyle::floating();

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(19.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(12.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );

    ctx.set_style_of(egui::Theme::Light, style);
    ctx.set_theme(egui::Theme::Light);
}
