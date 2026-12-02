use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laravel::prelude::*;
use laravel::validation::invalid;
use laravel::view::View;
use serde::Serialize;
use serde_json::json;

use crate::actions::folder_state;
use crate::models::ImageFolder;

#[laravel::input]
#[validate(anyone)]
pub struct NewFolder {
    #[validate(required)]
    pub path: String,
}

pub async fn index() -> laravel::Result<View> {
    let folders: Vec<_> = ImageFolder::query()
        .order_by(ImageFolder::label)
        .get()
        .await?
        .into_iter()
        .map(|folder| json!({ "id": folder.id, "path": folder.path, "label": folder.label }))
        .collect();

    Ok(view("folders.index", data! { folders => embed(&folders)? }))
}

pub async fn store(Valid(input): Valid<NewFolder>) -> laravel::Result<Json<ImageFolder>> {
    let Some(path) = ImageFolder::canonical_dir(&input.path) else {
        invalid!(path => "That path does not exist or is not a readable directory.");
    };

    Ok(Json(ImageFolder::register(path).await?))
}

pub async fn show(image_folder: ImageFolder) -> laravel::Result<View> {
    let state = folder_state::current(&image_folder).await?;
    let folder = json!({ "id": image_folder.id, "label": image_folder.label });

    Ok(view(
        "sort",
        data! {
            label => image_folder.label.clone(),
            initial_state => embed(&state)?,
            folder => embed(&folder)?,
        },
    ))
}

/// Page data rides in a base64 `data-*` attribute so first paint needs no extra request...
fn embed(value: &impl Serialize) -> laravel::Result<String> {
    Ok(STANDARD.encode(serde_json::to_vec(value)?))
}
