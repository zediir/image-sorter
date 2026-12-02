use laravel::model::model;
use laravel::time::Timestamp;

/// Bookkeeping only: the auto-increment `id` records the order in which each file was first seen...
#[model]
pub struct ImageFolderFile {
    pub id: i64,
    pub image_folder_id: i64,
    pub filename: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
