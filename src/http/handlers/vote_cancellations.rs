use laravel::prelude::*;

use crate::actions::folder_state::{self, FolderState};
use crate::models::ImageFolder;

/// Undoes the most recent vote.
pub async fn store(image_folder: ImageFolder) -> laravel::Result<Json<FolderState>> {
    image_folder.cancel_last_vote().await?;

    Ok(Json(folder_state::current(&image_folder).await?))
}
