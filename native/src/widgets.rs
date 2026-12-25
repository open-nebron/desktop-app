use crate::theme::colors;
use egui::{Color32, Painter, Rect, Rounding, Ui, Vec2};

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).clamp(0.0, 255.0) as u8
}

/// GPU-animated smooth shimmer color (no heavy CPU cost, 60-120 FPS fluid pulse)
pub fn shimmer_color(ctx: &egui::Context, phase_offset: f32) -> Color32 {
    let t = (ctx.input(|i| i.time) as f32 * 2.2 + phase_offset).sin() * 0.5 + 0.5;
    ctx.request_repaint();
    Color32::from_rgb(
        lerp_u8(colors::SKELETON_BASE.r(), colors::SKELETON_HIGHLIGHT.r(), t),
        lerp_u8(colors::SKELETON_BASE.g(), colors::SKELETON_HIGHLIGHT.g(), t),
        lerp_u8(colors::SKELETON_BASE.b(), colors::SKELETON_HIGHLIGHT.b(), t),
    )
}

pub fn skeleton_rect(ui: &mut Ui, size: Vec2, rounding: f32, phase: f32) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let color = shimmer_color(ui.ctx(), phase);
    ui.painter().rect_filled(rect, Rounding::same(rounding), color);
}

pub fn skeleton_circle(painter: &Painter, center: egui::Pos2, radius: f32, color: Color32) {
    painter.circle_filled(center, radius, color);
}

pub fn draw_feed_skeleton(ui: &mut Ui, count: usize) {
    let ctx = ui.ctx().clone();
    for i in 0..count {
        let phase = i as f32 * 0.7;
        egui::Frame::none()
            .fill(colors::CARD)
            .stroke(egui::Stroke::new(1.0_f32, colors::BORDER_SUBTLE))
            .rounding(Rounding::same(12.0))
            .inner_margin(egui::Margin::same(16.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (av_rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), egui::Sense::hover());
                    skeleton_circle(
                        ui.painter(),
                        av_rect.center(),
                        19.0,
                        shimmer_color(&ctx, phase),
                    );
                    ui.vertical(|ui| {
                        skeleton_rect(ui, Vec2::new(130.0, 13.0), 5.0, phase + 0.1);
                        skeleton_rect(ui, Vec2::new(86.0, 10.0), 4.0, phase + 0.25);
                    });
                });
                ui.add_space(10.0);
                let w = ui.available_width();
                skeleton_rect(ui, Vec2::new(w * 0.94, 12.0), 5.0, phase + 0.35);
                skeleton_rect(ui, Vec2::new(w * 0.72, 12.0), 5.0, phase + 0.45);
                if i % 2 == 0 {
                    ui.add_space(6.0);
                    skeleton_rect(ui, Vec2::new(w, 132.0), 10.0, phase + 0.6);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    skeleton_rect(ui, Vec2::new(48.0, 11.0), 4.0, phase + 0.7);
                    skeleton_rect(ui, Vec2::new(48.0, 11.0), 4.0, phase + 0.8);
                    skeleton_rect(ui, Vec2::new(48.0, 11.0), 4.0, phase + 0.9);
                });
            });
        ui.add_space(10.0);
    }
}

pub fn draw_list_skeleton(ui: &mut Ui, count: usize) {
    for i in 0..count {
        let phase = i as f32 * 0.45;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), egui::Sense::hover());
        let bg = colors::CARD;
        ui.painter().rect_filled(rect, Rounding::same(10.0), bg);
        let c = shimmer_color(ui.ctx(), phase);
        skeleton_circle(ui.painter(), egui::pos2(rect.left() + 26.0, rect.center().y), 16.0, c);
        ui.painter().rect_filled(
            Rect::from_min_size(egui::pos2(rect.left() + 52.0, rect.top() + 13.0), Vec2::new(140.0, 11.0)),
            Rounding::same(4.0),
            c,
        );
        ui.painter().rect_filled(
            Rect::from_min_size(egui::pos2(rect.left() + 52.0, rect.top() + 30.0), Vec2::new(200.0, 9.0)),
            Rounding::same(4.0),
            shimmer_color(ui.ctx(), phase + 0.2),
        );
        ui.add_space(6.0);
    }
}
