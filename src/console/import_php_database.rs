use laravel::console::{Console, command};
use laravel::db::{self, values};
use laravel::time::Timestamp;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};

use crate::models::ImageFolder;

const CHUNK: usize = 500;

type FolderRow = (i64, String, String, Option<String>, Option<String>);
type FileRow = (i64, i64, String, Option<String>, Option<String>);
type VoteRow = (i64, i64, String, String, bool, Option<String>, Option<String>);

/// Import folders, discovery order, and votes from the PHP version's SQLite database.
#[command("images:import-php")]
pub async fn import_php_database(
    /// Path to the PHP app's database/database.sqlite.
    database: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    if ImageFolder::query().exists().await? {
        console.error(
            "This database already has folders — run `laravel migrate:fresh` first to import into an empty one.",
        );

        return Ok(1);
    }

    let options = SqliteConnectOptions::new().filename(&database).read_only(true);

    let Ok(legacy) = SqlitePool::connect_with(options).await else {
        console.error(format!("Could not open {database} as a SQLite database."));

        return Ok(1);
    };

    // Ids are kept as-is: discovery order and the Elo replay both depend on them...
    let folders: Vec<FolderRow> =
        sqlx::query_as("SELECT id, path, label, created_at, updated_at FROM image_folders ORDER BY id")
            .fetch_all(&legacy)
            .await?;

    for chunk in folders.chunks(CHUNK) {
        let rows: Vec<_> = chunk
            .iter()
            .map(|(id, path, label, created_at, updated_at)| {
                values! {
                    id: *id,
                    path: path.as_str(),
                    label: label.as_str(),
                    created_at: timestamp(created_at),
                    updated_at: timestamp(updated_at),
                }
            })
            .collect();

        db::table("image_folders").insert(rows).await?;
    }

    let files: Vec<FileRow> = sqlx::query_as(
        "SELECT id, image_folder_id, filename, created_at, updated_at FROM image_folder_files ORDER BY id",
    )
    .fetch_all(&legacy)
    .await?;

    for chunk in files.chunks(CHUNK) {
        let rows: Vec<_> = chunk
            .iter()
            .map(|(id, folder_id, filename, created_at, updated_at)| {
                values! {
                    id: *id,
                    image_folder_id: *folder_id,
                    filename: filename.as_str(),
                    created_at: timestamp(created_at),
                    updated_at: timestamp(updated_at),
                }
            })
            .collect();

        db::table("image_folder_files").insert(rows).await?;
    }

    let votes: Vec<VoteRow> = sqlx::query_as(
        "SELECT id, image_folder_id, filename1, filename2, is_greater, created_at, updated_at FROM sort_orders ORDER BY id",
    )
    .fetch_all(&legacy)
    .await?;

    for chunk in votes.chunks(CHUNK) {
        let rows: Vec<_> = chunk
            .iter()
            .map(
                |(id, folder_id, filename1, filename2, is_greater, created_at, updated_at)| {
                    values! {
                        id: *id,
                        image_folder_id: *folder_id,
                        filename1: filename1.as_str(),
                        filename2: filename2.as_str(),
                        is_greater: *is_greater,
                        created_at: timestamp(created_at),
                        updated_at: timestamp(updated_at),
                    }
                },
            )
            .collect();

        db::table("sort_orders").insert(rows).await?;
    }

    legacy.close().await;

    console.success(format!(
        "Imported {} folder(s), {} tracked file(s), and {} vote(s).",
        folders.len(),
        files.len(),
        votes.len()
    ));

    Ok(0)
}

/// PHP stored UTC timestamps as `Y-m-d H:i:s`...
fn timestamp(value: &Option<String>) -> Timestamp {
    value
        .as_deref()
        .and_then(|value| format!("{}Z", value.replacen(' ', "T", 1)).parse().ok())
        .unwrap_or_else(|| laravel::now().timestamp())
}
