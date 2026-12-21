#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use caviar::{model::Store, ui::App};
use eframe::egui;

fn main() -> eframe::Result {
    caviar::lang::set("");
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/caviar.png")).expect("icône valide");
    let viewport = egui::ViewportBuilder::default()
        .with_title("Caviar")
        .with_inner_size([1360.0, 820.0])
        .with_min_inner_size([860.0, 480.0])
        .with_icon(icon);
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    eframe::run_native("caviar", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx, Store::load())))))
}
