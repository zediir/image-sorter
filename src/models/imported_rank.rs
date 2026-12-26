use laravel::model::model;
use laravel::time::Timestamp;

/// One file's place in an order imported from another folder, best first. Each import is kept
/// under its own `import_number`; earlier imports win.
#[model]
pub struct ImportedRank {
    pub id: i64,
    pub image_folder_id: i64,
    pub import_number: i64,
    pub filename: String,
    pub rank: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
