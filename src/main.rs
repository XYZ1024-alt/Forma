#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod conversion;
mod embedded;
mod formats;
mod video_edit;

use anyhow::{Context as _, Result};
use app::FormaApp;
use eframe::egui::{self, ViewportBuilder, WindowLevel};
use tray_icon::Icon;

fn main() -> Result<()> {
    let icon_data = eframe::icon_data::from_png_bytes(include_bytes!("../assets/forma.png"))
        .context("failed to decode the Forma icon")?;
    let tray_icon = Icon::from_rgba(icon_data.rgba.clone(), icon_data.width, icon_data.height)
        .context("failed to create the tray icon")?;

    let size = egui::vec2(440.0, 568.0);
    let native_options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size(size)
            .with_min_inner_size(size)
            .with_max_inner_size(size)
            .with_resizable(false)
            .with_decorations(false)
            .with_taskbar(false)
            .with_visible(false)
            .with_drag_and_drop(true)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_icon(icon_data),
        persist_window: false,
        ..Default::default()
    };

    eframe::run_native(
        "Forma",
        native_options,
        Box::new(move |creation_context| {
            Ok(Box::new(FormaApp::new(creation_context, tray_icon)?) as Box<dyn eframe::App>)
        }),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))
    .context("failed to start Forma")?;

    Ok(())
}
