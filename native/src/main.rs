mod api;
mod app;
mod cache;
mod ipc;
mod models;
mod theme;
mod widgets;
mod worker;

use app::NebronNativeApp;

fn main() -> eframe::Result<()> {
    let deep_link_arg = std::env::args()
        .skip(1)
        .find(|a| a.starts_with("nebron://"));

    if let Some(ref url) = deep_link_arg {
        if ipc::forward_deep_link_to_running_instance(url) {
            return Ok(());
        }
    }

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
        Box::new(move |cc| Ok(Box::new(NebronNativeApp::new(cc, deep_link_arg)))),
    )
}
