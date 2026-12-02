#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod conversion;
mod formats;
mod media_ffi;
mod notify;
mod platform;
mod tray;
mod ui;
mod video_edit;

use anyhow::Result;

fn main() -> Result<()> {
    ui::run()
}
