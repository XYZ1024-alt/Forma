#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod conversion;
mod embedded;
mod formats;
mod notify;
mod platform;
mod ui;
mod video_edit;

use anyhow::Result;

fn main() -> Result<()> {
    ui::run()
}
