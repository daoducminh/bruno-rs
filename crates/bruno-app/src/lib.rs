//! A desktop app for API collections, on top of the engine of the command line.

pub mod app;
pub mod icons;
pub mod model;
pub mod select;
pub mod syntax;
pub mod theme;
pub mod ui;
pub mod work;

use std::path::PathBuf;

use app::App;
use eframe::egui::ViewportBuilder;
use model::json::text;
use model::preferences::Store;

/// Opens the window and returns when it is closed.
pub fn run(store: Option<Store>, open: Vec<PathBuf>) -> eframe::Result {
    let session = store.as_ref().and_then(|store| store.read("session.json")).unwrap_or_default();
    let size = |name: &str, other: f32| {
        let value = bruno_lang::js::get(&session, name).and_then(serde_json::Value::as_f64);
        value.map_or(other, |value| (value as f32).clamp(420.0, 8000.0))
    };
    let _ = text;
    let viewport = ViewportBuilder::default()
        .with_title("bruno-rs")
        .with_app_id("bruno-rs")
        .with_icon(theme::icon())
        .with_inner_size([size("sizes.width", 1280.0), size("sizes.height", 800.0)])
        .with_min_inner_size([640.0, 420.0]);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("bruno-rs", options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx, store, open)))))
}
