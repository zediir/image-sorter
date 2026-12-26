use laravel::config::database::{ConnectionConfig, SqliteOptions};
use laravel::console::{Console, command};
use laravel::container::Inject;
use laravel::db::{self, DatabaseManager, values};
use laravel::time::Timestamp;

use crate::models::ImageFolder;

const CHUNK: usize = 500;

#[derive(db::FromRow)]
struct FolderRow {
    id: i64,
    path: String,
    label: String,
    created_at: Option<String>,
    updated_at: Option<String>,
}

#[derive(db::FromRow)]
struct FileRow {
    id: i64,
    image_folder_id: i64,
    filename: String,
    created_at: Option<String>,
    updated_at: Option<String>,
}

#[derive(db::FromRow)]
struct VoteRow {
    id: i64,
    image_folder_id: i64,
    filename1: String,
    filename2: String,
    is_greater: bool,
    created_at: Option<String>,
    updated_at: Option<String>,
}

/// Import folders, discovery order, and votes from the PHP version's SQLite database.
#[command("images:import-php")]
pub async fn import_php_database(
    /// Path to the PHP app's database/database.sqlite.
    database: String,
    console: &mut Console,
    manager: Inject<DatabaseManager>,
) -> laravel::Result<u8> {
    if ImageFolder::query().exists().await? {
        console.error(
            "This database already has folders — run `laravel migrate:fresh` first to import into an empty one.",
        );

        return Ok(1);
    }

    let options = SqliteOptions::new().filename(&database).read_only(true);
    let legacy = manager.connect(ConnectionConfig::sqlite(options))?;

    // Ids are kept as-is: discovery order and the Elo replay both depend on them...
    let Ok(folders) = db::query!(
        legacy,
        "SELECT id, path, label, created_at, updated_at FROM image_folders ORDER BY id"
    )
    .select_as::<FolderRow>()
    .await
    else {
        console.error(format!("Could not read image folders from {database}."));

        return Ok(1);
    };

    for chunk in folders.chunks(CHUNK) {
        let rows: Vec<_> = chunk
            .iter()
            .map(|folder| {
                values! {
                    id: folder.id,
                    path: folder.path.as_str(),
                    label: folder.label.as_str(),
                    created_at: timestamp(&folder.created_at),
                    updated_at: timestamp(&folder.updated_at),
                }
            })
            .collect();

        db::table("image_folders").insert(rows).await?;
    }

    let files = db::query!(
        legacy,
        "SELECT id, image_folder_id, filename, created_at, updated_at FROM image_folder_files ORDER BY id"
    )
    .select_as::<FileRow>()
    .await?;

    for chunk in files.chunks(CHUNK) {
        let rows: Vec<_> = chunk
            .iter()
            .map(|file| {
                values! {
                    id: file.id,
                    image_folder_id: file.image_folder_id,
                    filename: file.filename.as_str(),
                    created_at: timestamp(&file.created_at),
                    updated_at: timestamp(&file.updated_at),
                }
            })
            .collect();

        db::table("image_folder_files").insert(rows).await?;
    }

    let votes = db::query!(
        legacy,
        "SELECT id, image_folder_id, filename1, filename2, is_greater, created_at, updated_at FROM sort_orders ORDER BY id"
    )
    .select_as::<VoteRow>()
    .await?;

    for chunk in votes.chunks(CHUNK) {
        let rows: Vec<_> = chunk
            .iter()
            .map(|vote| {
                values! {
                    id: vote.id,
                    image_folder_id: vote.image_folder_id,
                    filename1: vote.filename1.as_str(),
                    filename2: vote.filename2.as_str(),
                    is_greater: vote.is_greater,
                    created_at: timestamp(&vote.created_at),
                    updated_at: timestamp(&vote.updated_at),
                }
            })
            .collect();

        db::table("sort_orders").insert(rows).await?;
    }

    drop(legacy);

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
