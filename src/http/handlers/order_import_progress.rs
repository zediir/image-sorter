use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::order_import;
use crate::models::ImageFolder;

/// How far comparing this folder with a possible source has come: `null` when nothing is running.
pub async fn show(image_folder: ImageFolder, request: Request) -> laravel::Result<Json<Value>> {
    let source_id: i64 = request
        .route("source")
        .and_then(|source| source.parse().ok())
        .or_abort(404)?;

    Ok(Json(
        json!({ "percent": order_import::percent_compared(image_folder.id, source_id) }),
    ))
}
