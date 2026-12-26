// Without this, Windows opens a console next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod dialogs;
mod export;
mod goal;
mod image_matching;
mod images;
mod import;
mod monitors;
mod ranking;
mod session;
mod store;
mod thumbnails;
mod view;

use std::error::Error;
use std::path::PathBuf;

use eframe::egui::{IconData, ViewportBuilder};

use crate::app::App;
use crate::store::Store;

const NAME: &str = "Image Sorter";

fn main() {
    if let Err(error) = run() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(NAME)
            .set_description(error.to_string())
            .show();
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let store = Store::open(&database()?)?;
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(NAME)
            .with_icon(icon()?)
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 560.0]),
        // It would remember the size of two-monitor mode when closed there.
        persist_window: false,
        ..Default::default()
    };

    eframe::run_native(
        NAME,
        options,
        Box::new(|creation| {
            Ok(Box::new(App::new(
                &creation.egui_ctx,
                store,
                creation.storage,
                thumbnails::directory(),
            )?))
        }),
    )?;

    Ok(())
}

/// `build.rs` gives the same one to the `.exe` file.
fn icon() -> Result<IconData, image::ImageError> {
    let icon = image::load_from_memory(include_bytes!("../assets/icon.ico"))?.into_rgba8();

    Ok(IconData {
        width: icon.width(),
        height: icon.height(),
        rgba: icon.into_raw(),
    })
}

/// The database given on the command line, or else the user's own, kept with the settings so that
/// updating or moving the program never touches it.
fn database() -> Result<PathBuf, Box<dyn Error>> {
    if let Some(path) = std::env::args_os().nth(1) {
        return Ok(path.into());
    }

    let directory = eframe::storage_dir(NAME).ok_or("Couldn't find your user data folder.")?;
    std::fs::create_dir_all(&directory)?;

    Ok(directory.join("votes.sqlite"))
}
