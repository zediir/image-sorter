//! Small versions of the images for the ranking, saved on disk because making them takes a while.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use image::{DynamicImage, ImageFormat};

use crate::images::{self, Picture};

const SIZE: u32 = 320;

/// Where thumbnails are saved. Deleting it is harmless.
pub fn directory() -> Option<PathBuf> {
    dirs::cache_dir().map(|cache| cache.join("Image Sorter").join("thumbnails"))
}

/// The saved thumbnail of the image at `path`, or a new one, which is then saved.
pub fn load(path: &Path, directory: Option<&Path>) -> Result<Picture, Box<dyn Error>> {
    let saved = match directory {
        Some(directory) => Some(directory.join(name(path)?)),
        None => None,
    };

    // One that can't be read, because the app was closed halfway through saving it, is made again.
    if let Some(image) = saved.as_deref().and_then(|saved| images::open(saved).ok()) {
        return Ok(Picture::new(vec![images::pixels(image)]));
    }

    let image = images::open(path)?;
    let image = images::shrink(&image, (SIZE, SIZE))?.unwrap_or(image);

    if let Some(saved) = saved {
        save(&image, &saved);
    }

    Ok(Picture::new(vec![images::pixels(image)]))
}

/// Changes whenever the image does, so an edited image gets a new thumbnail.
fn name(path: &Path) -> std::io::Result<String> {
    let metadata = path.metadata()?;
    let modified = metadata.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
    let identity = format!("{}|{}|{}", path.display(), metadata.len(), modified.as_nanos());

    Ok(blake3::hash(identity.as_bytes()).to_hex().to_string())
}

/// Failing to save only means making it again next time.
fn save(image: &DynamicImage, saved: &Path) {
    if let Some(directory) = saved.parent() {
        let _ = std::fs::create_dir_all(directory);
    }
    // JPEG is far smaller, but has no transparency.
    let format = if image.color().has_alpha() {
        ImageFormat::Png
    } else {
        ImageFormat::Jpeg
    };
    let _ = image.save_with_format(saved, format);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumbnail_is_saved_once_and_remade_when_the_image_changes() {
        let directory = tempfile::tempdir().unwrap();
        let (path, saved) = (directory.path().join("a.png"), directory.path().join("saved"));
        let count = || std::fs::read_dir(&saved).unwrap().count();
        image::RgbImage::new(1600, 800).save(&path).unwrap();

        assert_eq!(
            load(&path, Some(&saved)).unwrap().size,
            eframe::egui::vec2(320.0, 160.0)
        );
        assert_eq!(
            load(&path, Some(&saved)).unwrap().size,
            eframe::egui::vec2(320.0, 160.0)
        );
        assert_eq!(count(), 1);

        image::RgbImage::new(800, 1600).save(&path).unwrap();
        assert_eq!(
            load(&path, Some(&saved)).unwrap().size,
            eframe::egui::vec2(160.0, 320.0)
        );
        assert_eq!(count(), 2);
    }

    #[test]
    fn a_damaged_thumbnail_is_made_again() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("a.png");
        image::RgbaImage::new(640, 640).save(&path).unwrap();
        std::fs::write(directory.path().join(name(&path).unwrap()), "half").unwrap();

        assert_eq!(load(&path, Some(directory.path())).unwrap().size.x, 320.0);
        assert!(images::open(&directory.path().join(name(&path).unwrap())).is_ok());
    }
}
