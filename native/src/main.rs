// Without this, Windows opens a console next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod dialogs;
mod export;
mod goal;
#[path = "../../src/actions/image_matching.rs"]
mod image_matching;
mod images;
mod import;
mod monitors;
#[allow(dead_code)]
#[path = "../../src/ranking/mod.rs"]
mod ranking;
mod session;
mod store;
mod view;

use std::error::Error;
use std::path::{Path, PathBuf};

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
        Box::new(|creation| Ok(Box::new(App::new(&creation.egui_ctx, store, creation.storage)?))),
    )?;

    Ok(())
}

/// The web app's favicon. `build.rs` gives the same one to the `.exe` file.
fn icon() -> Result<IconData, image::ImageError> {
    let icon = image::load_from_memory(include_bytes!("../../public/favicon.ico"))?.into_rgba8();

    Ok(IconData {
        width: icon.width(),
        height: icon.height(),
        rgba: icon.into_raw(),
    })
}

/// The database given on the command line, or else this app's own, kept with its settings so that
/// updating or moving the program never touches it. That one starts as a copy of the web app's
/// database, if there is one, which is never written to.
fn database() -> Result<PathBuf, Box<dyn Error>> {
    if let Some(path) = std::env::args_os().nth(1) {
        return Ok(path.into());
    }

    let directory = eframe::storage_dir(NAME).ok_or("Couldn't find your user data folder.")?;
    let own = directory.join("votes.sqlite");
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../storage/app/database.sqlite");

    std::fs::create_dir_all(&directory)?;
    if !own.exists() && web.exists() {
        Store::copy(&web, &own)?;
    }

    Ok(own)
}
