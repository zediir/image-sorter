use laravel::http::File;
use laravel::prelude::*;

use crate::models::ImageFolder;

/// Streams an image from the folder's real path, which may live anywhere on disk.
pub async fn show(image_folder: ImageFolder, request: Request) -> laravel::Result<File> {
    let filename = request.route("filename").or_abort(404)?;
    let path = image_folder.image_path(filename).or_abort(404)?;

    Ok(File::new(path))
}
