//! What Windows is asked for: setting the wallpapers, and starting along with it.

use std::error::Error;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::{images, slideshow};

const STARTUP_PROGRAMS: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// `install.ps1` removes it by this name.
const STARTUP_NAME: PCWSTR = w!("Image Sorter Slideshow");

/// Windows refuses images somewhere above 19 MB, without an error: it goes back to the wallpaper it
/// had before.
const MAX_BYTES: u64 = 16_000_000;
/// The longest side of the smaller copy it gets instead.
const COPY_SIZE: u32 = 3840;

pub struct Desktop {
    wallpaper: IDesktopWallpaper,
    /// The ids of the monitors, from left to right.
    pub monitors: Vec<HSTRING>,
}

impl Desktop {
    /// The desktop as it is now. COM must have been initialized on this thread.
    pub fn now() -> Result<Desktop> {
        let wallpaper: IDesktopWallpaper = unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)? };
        let mut monitors = Vec::new();

        for index in 0..unsafe { wallpaper.GetMonitorDevicePathCount()? } {
            let id = unsafe {
                let text = wallpaper.GetMonitorDevicePathAt(index)?;
                let id = HSTRING::from_wide(text.as_wide());
                CoTaskMemFree(Some(text.0 as _));
                id
            };

            // Windows also lists monitors that were unplugged, but those have no area.
            if let Ok(area) = unsafe { wallpaper.GetMonitorRECT(&id) }
                && area.right > area.left
            {
                monitors.push(((area.left, area.top), id));
            }
        }
        monitors.sort_by_key(|(corner, _)| *corner);

        Ok(Desktop {
            wallpaper,
            monitors: monitors.into_iter().map(|(_, id)| id).collect(),
        })
    }

    /// Puts images on monitors, counted from the left. A monitor whose image can't be shown keeps the one
    /// it has; the first error is returned after trying them all.
    pub fn show(&self, images: &[(usize, PathBuf)]) -> Result<()> {
        let mut outcome = Ok(());

        for (index, image) in images {
            let copy =
                copies().and_then(|directory| smaller_copy(image, &directory.join(format!("{index}.jpg"))).ok()?);
            let image = copy.as_ref().unwrap_or(image);
            let result = unsafe {
                self.wallpaper
                    .SetWallpaper(&self.monitors[*index], &HSTRING::from(image.as_path()))
            };
            outcome = outcome.and(result);
        }

        outcome
    }
}

/// Where the smaller copies go: one file per monitor, overwritten every time.
fn copies() -> Option<PathBuf> {
    dirs::cache_dir().map(|cache| cache.join("Image Sorter").join("wallpapers"))
}

/// Saves a copy that Windows accepts, if it wouldn't accept the image itself.
fn smaller_copy(image: &Path, copy: &Path) -> std::result::Result<Option<PathBuf>, Box<dyn Error>> {
    if image.metadata()?.len() <= MAX_BYTES {
        return Ok(None);
    }

    let image = images::open(image)?;
    let image = images::shrink(&image, (COPY_SIZE, COPY_SIZE))?.unwrap_or(image);
    if let Some(directory) = copy.parent() {
        std::fs::create_dir_all(directory)?;
    }
    JpegEncoder::new_with_quality(BufWriter::new(File::create(copy)?), 95).encode_image(&image.into_rgb8())?;

    Ok(Some(copy.to_owned()))
}

/// Makes the slideshow start when the user signs in, or no longer.
pub fn set_starts_with_windows(starts: bool, database: &Path) -> std::result::Result<(), Box<dyn Error>> {
    if !starts {
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, STARTUP_PROGRAMS, STARTUP_NAME) };
        if result != ERROR_FILE_NOT_FOUND {
            result.ok()?;
        }
        return Ok(());
    }

    let program = std::env::current_exe()?;
    let command = format!(
        "\"{}\" {} \"{}\"\0",
        program.display(),
        slideshow::ARGUMENT,
        database.display()
    );
    let command: Vec<u16> = command.encode_utf16().collect();

    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            STARTUP_PROGRAMS,
            STARTUP_NAME,
            REG_SZ.0,
            Some(command.as_ptr().cast()),
            size_of_val(command.as_slice()) as u32,
        )
        .ok()?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_image_too_large_for_windows_is_copied() {
        let directory = tempfile::tempdir().unwrap();
        let (small, large) = (directory.path().join("small.bmp"), directory.path().join("large.bmp"));
        image::RgbImage::new(100, 50).save(&small).unwrap();
        image::RgbImage::new(4000, 20).save(&large).unwrap();
        File::options()
            .write(true)
            .open(&large)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        let copy = directory.path().join("wallpapers").join("0.jpg");

        assert_eq!(smaller_copy(&small, &copy).unwrap(), None);
        assert!(!copy.exists());

        assert_eq!(smaller_copy(&large, &copy).unwrap(), Some(copy.clone()));
        assert_eq!(image::image_dimensions(&copy).unwrap(), (3840, 19));
    }
}
