use laravel::prelude::*;
use laravel::validation::invalid;
use serde::Serialize;
use serde_json::{Value, json};

use crate::actions::folder_state::{self, FolderState};
use crate::actions::order_import::{self, Outcome, Preview, SourceOrder, Summary};
use crate::models::ImageFolder;

#[laravel::input]
#[validate(anyone)]
pub struct NewOrderImport {
    #[validate(required)]
    pub source_folder_id: i64,
    /// The user agreed to merge into the votes this folder already has.
    pub merge: Option<bool>,
}

#[derive(Serialize)]
pub struct OrderImported {
    #[serde(flatten)]
    state: FolderState,
    import: Summary,
}

/// The folders whose order could be imported into this one.
pub async fn index(image_folder: ImageFolder) -> laravel::Result<Json<Vec<Value>>> {
    let folders = ImageFolder::query()
        .filter(ImageFolder::id.ne(image_folder.id))
        .order_by(ImageFolder::label)
        .get()
        .await?;

    Ok(Json(
        folders
            .into_iter()
            .map(|folder| json!({ "id": folder.id, "path": folder.path, "label": folder.label }))
            .collect(),
    ))
}

/// How many images this folder shares with a possible source.
pub async fn show(image_folder: ImageFolder, request: Request) -> laravel::Result<Json<Preview>> {
    let source_id: i64 = request
        .route("source")
        .and_then(|source| source.parse().ok())
        .or_abort(404)?;
    let source = ImageFolder::find(source_id).await?.or_abort(404)?;

    Ok(Json(order_import::preview(&image_folder, &source).await?))
}

/// A folder that already has votes answers `409` until the request agrees to `merge`.
pub async fn store(image_folder: ImageFolder, Valid(input): Valid<NewOrderImport>) -> laravel::Result<Response> {
    if input.source_folder_id == image_folder.id {
        invalid!(source_folder_id => "Pick a different folder to import from.");
    }

    let Some(source) = ImageFolder::find(input.source_folder_id).await? else {
        invalid!(source_folder_id => "That folder doesn't exist.");
    };

    let merge = input.merge.unwrap_or(false);

    match order_import::run(&image_folder, &source, SourceOrder::Strict, merge).await? {
        Outcome::Imported(import) => {
            let state = folder_state::current(&image_folder).await?;

            Ok(Json(OrderImported { state, import }).into_response())
        }
        Outcome::NeedsMerge(preview) => Ok((
            StatusCode::CONFLICT,
            Json(json!({ "needsMerge": true, "preview": preview })),
        )
            .into_response()),
        Outcome::NothingToImport => {
            invalid!(source_folder_id => "That folder has no sorted images in common with this one.");
        }
    }
}
