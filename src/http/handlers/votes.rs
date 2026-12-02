use laravel::prelude::*;

use crate::actions::folder_state::{self, FolderState};
use crate::models::ImageFolder;

#[laravel::input]
#[validate(anyone)]
#[serde(rename_all = "camelCase")]
pub struct NewVote {
    #[validate(required)]
    pub file1: String,
    #[validate(required)]
    pub file2: String,
    #[validate(required)]
    pub is_greater: bool,
}

/// Only a vote for the pair that's still pending is accepted; a stale tab or a replayed request
/// gets the fresh state back with a `409`, which the frontend applies silently.
pub async fn store(
    image_folder: ImageFolder,
    Valid(vote): Valid<NewVote>,
) -> laravel::Result<(StatusCode, Json<FolderState>)> {
    let state = folder_state::current(&image_folder).await?;

    if state.file1.as_deref() != Some(&vote.file1) || state.file2.as_deref() != Some(&vote.file2) {
        return Ok((StatusCode::CONFLICT, Json(state)));
    }

    image_folder
        .record_vote(&vote.file1, &vote.file2, vote.is_greater)
        .await?;

    Ok((StatusCode::OK, Json(folder_state::current(&image_folder).await?)))
}
