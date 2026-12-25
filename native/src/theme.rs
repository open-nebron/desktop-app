use egui::{Color32, Margin, Stroke, Style, Visuals};

/// Nebron Native Design Tokens (exact match to web dark palette)
pub mod colors {
    use egui::Color32;

    pub const BG: Color32 = Color32::from_rgb(10, 10, 10);           // --home-canvas (#0a0a0a OLED)
    pub const RAIL: Color32 = Color32::from_rgb(8, 8, 8);            // deeper left rail
    pub const SIDEBAR: Color32 = Color32::from_rgb(13, 13, 13);      // subtle sidebar
    pub const CARD: Color32 = Color32::from_rgb(17, 17, 17);         // --home-surface (#111111)
    pub const SURFACE: Color32 = Color32::from_rgb(26, 26, 26);      // --home-surface-subtle
    pub const SURFACE_HOVER: Color32 = Color32::from_rgb(34, 34, 34);
    pub const BORDER: Color32 = Color32::from_rgb(40, 40, 40);       // --home-hairline
    pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(32, 32, 32);

    pub const TEXT: Color32 = Color32::from_rgb(250, 250, 250);      // #fafafa
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(220, 220, 224);
    pub const MUTED: Color32 = Color32::from_rgb(152, 152, 160);
    pub const DIM: Color32 = Color32::from_rgb(108, 108, 116);

    pub const ACCENT: Color32 = Color32::from_rgb(235, 235, 235);    // --home-accent
    pub const INDIGO: Color32 = Color32::from_rgb(99, 102, 241);     // #6366f1
    pub const INDIGO_SOFT: Color32 = Color32::from_rgba_premultiplied(99, 102, 241, 36);
    pub const CYAN: Color32 = Color32::from_rgb(34, 211, 238);       // #22d3ee
    pub const EMERALD: Color32 = Color32::from_rgb(52, 211, 153);    // #34d399
    pub const AMBER: Color32 = Color32::from_rgb(251, 191, 36);
    pub const DANGER: Color32 = Color32::from_rgb(248, 113, 113);
    pub const ROSE: Color32 = Color32::from_rgb(244, 63, 94);

    pub const SKELETON_BASE: Color32 = Color32::from_rgb(24, 24, 24);
    pub const SKELETON_HIGHLIGHT: Color32 = Color32::from_rgb(38, 38, 38);
}

pub fn apply_nebron_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = colors::BG;
    visuals.window_fill = colors::CARD;
    visuals.extreme_bg_color = colors::BG;
    visuals.faint_bg_color = colors::SURFACE;
    visuals.selection.bg_fill = colors::INDIGO_SOFT;
    visuals.selection.stroke = Stroke::new(1.0_f32, colors::INDIGO);

    visuals.widgets.noninteractive.bg_fill = colors::CARD;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, colors::TEXT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, colors::BORDER);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(8.0);

    visuals.widgets.inactive.bg_fill = colors::SURFACE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, colors::TEXT_SECONDARY);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, colors::BORDER);
    visuals.widgets.inactive.rounding = egui::Rounding::same(8.0);

    visuals.widgets.hovered.bg_fill = colors::SURFACE_HOVER;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, colors::TEXT);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, colors::INDIGO);
    visuals.widgets.hovered.rounding = egui::Rounding::same(8.0);

    visuals.widgets.active.bg_fill = colors::INDIGO;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.active.rounding = egui::Rounding::same(8.0);

    visuals.window_rounding = egui::Rounding::same(12.0);
    visuals.window_stroke = Stroke::new(1.0_f32, colors::BORDER);

    let mut style = Style {
        visuals,
        ..Default::default()
    };
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.window_margin = Margin::same(14.0);
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.floating = true;

    ctx.set_style(style);
}
