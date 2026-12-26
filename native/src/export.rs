//! Copying a folder's best images somewhere else.

use std::path::{Path, PathBuf};

/// Copies the images into `destination`, best first, with their rank in front of the name so they
/// sort that way everywhere. Returns the ones that couldn't be copied.
pub fn copy_ranked(images: &[PathBuf], destination: &Path) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(destination)?;

    let width = images.len().to_string().len();
    let mut failed = Vec::new();

    for (index, image) in images.iter().enumerate() {
        let name = image.file_name().unwrap_or_default().to_string_lossy();
        let copy = destination.join(format!("{:0width$}_{name}", index + 1));

        if std::fs::copy(image, copy).is_err() {
            failed.push(image.clone());
        }
    }

    Ok(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_numbered_and_failures_are_reported() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("best");
        let mut images: Vec<PathBuf> = (0..10).map(|n| directory.path().join(format!("{n}.jpg"))).collect();
        for image in &images {
            std::fs::write(image, "pixels").unwrap();
        }
        images[4] = directory.path().join("missing.jpg");

        let failed = copy_ranked(&images, &destination).unwrap();

        assert_eq!(failed, [directory.path().join("missing.jpg")]);
        assert!(destination.join("01_0.jpg").exists());
        assert!(destination.join("10_9.jpg").exists());
    }
}
