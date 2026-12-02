use laravel::prelude::*;

use crate::actions::folder_state::{self, FolderState};
use crate::http::handlers::votes::NewVote;
use crate::models::ImageFolder;

/// An optional vote that keeps sharpening the Elo ranking once the strict order is complete,
/// guarded like a normal vote: the pair must match the currently suggested one.
pub async fn store(
    image_folder: ImageFolder,
    Valid(vote): Valid<NewVote>,
) -> laravel::Result<(StatusCode, Json<FolderState>)> {
    let state = folder_state::current(&image_folder).await?;

    if state.refinement_file1.as_deref() != Some(&vote.file1) || state.refinement_file2.as_deref() != Some(&vote.file2)
    {
        return Ok((StatusCode::CONFLICT, Json(state)));
    }

    image_folder
        .record_vote(&vote.file1, &vote.file2, vote.is_greater)
        .await?;

    Ok((StatusCode::OK, Json(folder_state::current(&image_folder).await?)))
}
