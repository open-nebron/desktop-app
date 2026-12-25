mod api;
mod app;
mod cache;
mod models;
mod theme;
mod widgets;
mod worker;

use app::NebronNativeApp;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Nebron Native")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([900.0, 600.0])
            .with_transparent(false),
        ..Default::default()
    };

    eframe::run_native(
        "Nebron Native",
        options,
        Box::new(|cc| Ok(Box::new(NebronNativeApp::new(cc)))),
    )
}
