use laravel::model::model;
use laravel::time::Timestamp;

use crate::ranking::Vote;

/// One recorded answer to "is `filename1` better than `filename2`?"...
#[model]
pub struct SortOrder {
    pub id: i64,
    pub image_folder_id: i64,
    pub filename1: String,
    pub filename2: String,
    pub is_greater: bool,
    /// Copied or derived from another folder: replayed first and never cancelled.
    #[default]
    pub is_imported: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl From<SortOrder> for Vote {
    fn from(order: SortOrder) -> Self {
        Vote {
            filename1: order.filename1,
            filename2: order.filename2,
            is_greater: order.is_greater,
            is_imported: order.is_imported,
        }
    }
}
