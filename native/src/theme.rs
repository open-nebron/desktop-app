use egui::{Color32, Margin, Stroke, Style, Visuals};

/// Nebron Native Design Tokens (exact match to web dark palette)
pub mod colors {
    use egui::Color32;

    pub const BG: Color32 = Color32::from_rgb(9, 9, 11);           // #09090b
    pub const RAIL: Color32 = Color32::from_rgb(12, 12, 16);       // #0c0c10
    pub const SIDEBAR: Color32 = Color32::from_rgb(15, 15, 19);    // #0f0f13
    pub const CARD: Color32 = Color32::from_rgb(18, 18, 22);       // #121216
    pub const SURFACE: Color32 = Color32::from_rgb(24, 24, 27);    // #18181b
    pub const SURFACE_HOVER: Color32 = Color32::from_rgb(33, 33, 38);
    pub const BORDER: Color32 = Color32::from_rgb(39, 39, 42);     // #27272a
    pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(28, 28, 32);

    pub const TEXT: Color32 = Color32::from_rgb(250, 250, 250);    // #fafafa
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(212, 212, 216); // #d4d4d8
    pub const MUTED: Color32 = Color32::from_rgb(148, 148, 158);
    pub const DIM: Color32 = Color32::from_rgb(100, 100, 110);

    pub const INDIGO: Color32 = Color32::from_rgb(99, 102, 241);   // #6366f1
    pub const INDIGO_HOVER: Color32 = Color32::from_rgb(79, 70, 229);
    pub const INDIGO_SOFT: Color32 = Color32::from_rgba_premultiplied(99, 102, 241, 36);
    pub const CYAN: Color32 = Color32::from_rgb(34, 211, 238);     // #22d3ee
    pub const EMERALD: Color32 = Color32::from_rgb(52, 211, 153);  // #34d399
    pub const AMBER: Color32 = Color32::from_rgb(251, 191, 36);
    pub const DANGER: Color32 = Color32::from_rgb(248, 113, 113);
    pub const ROSE: Color32 = Color32::from_rgb(244, 63, 94);

    pub const SKELETON_BASE: Color32 = Color32::from_rgb(27, 27, 32);
    pub const SKELETON_HIGHLIGHT: Color32 = Color32::from_rgb(44, 44, 52);
}

pub fn apply_nebron_theme(ctx: &egui::Context) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = colors::BG;
    visuals.window_fill = colors::CARD;
    visuals.extreme_bg_color = colors::BG;
    visuals.faint_bg_color = colors::SURFACE;
    visuals.selection.bg_fill = colors::INDIGO_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, colors::INDIGO);

    visuals.widgets.noninteractive.bg_fill = colors::CARD;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, colors::TEXT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, colors::BORDER);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(8.0);

    visuals.widgets.inactive.bg_fill = colors::SURFACE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, colors::TEXT_SECONDARY);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, colors::BORDER);
    visuals.widgets.inactive.rounding = egui::Rounding::same(8.0);

    visuals.widgets.hovered.bg_fill = colors::SURFACE_HOVER;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, colors::TEXT);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, colors::INDIGO);
    visuals.widgets.hovered.rounding = egui::Rounding::same(8.0);

    visuals.widgets.active.bg_fill = colors::INDIGO;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.rounding = egui::Rounding::same(8.0);

    visuals.window_rounding = egui::Rounding::same(12.0);
    visuals.window_stroke = Stroke::new(1.0, colors::BORDER);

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
