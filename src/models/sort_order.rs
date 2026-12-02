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
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl From<SortOrder> for Vote {
    fn from(order: SortOrder) -> Self {
        Vote::new(order.filename1, order.filename2, order.is_greater)
    }
}
