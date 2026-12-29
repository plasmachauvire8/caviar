#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use caviar::{model::Store, ui::App};
use eframe::egui;

fn main() -> eframe::Result {
    // Appelé par un hook de Claude Code : répondre et sortir, sans fenêtre.
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("hook") {
        caviar::lang::set("");
        caviar::proxy::hook::cli(args.collect());
        return Ok(());
    }
    caviar::lang::set("");
    // Un seul Caviar : relancé, il montre celui qui tourne déjà, en arrière-plan ou non.
    if caviar::tray::already_running() && caviar::tray::activate_other_instance() {
        return Ok(());
    }
    let hidden = std::env::args().any(|a| a == caviar::tray::BACKGROUND_ARG);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/caviar.png")).expect("icône valide");
    let viewport = egui::ViewportBuilder::default()
        .with_title(caviar::tray::TITLE)
        .with_inner_size([1360.0, 820.0])
        .with_min_inner_size([860.0, 480.0])
        .with_icon(icon);
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    eframe::run_native(
        "caviar",
        options,
        Box::new(move |cc| {
            let mut app = App::new(&cc.egui_ctx, Store::load());
            app.run_in_background(&cc.egui_ctx, hidden);
            Ok(Box::new(app))
        }),
    )
}
