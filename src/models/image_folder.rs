use std::collections::HashSet;
use std::path::{Path, PathBuf};

use laravel::db::values;
use laravel::model::{create, model};
use laravel::time::Timestamp;

use crate::models::{ImageFolderFile, ImportedRank, SortOrder};
use crate::ranking::Vote;

#[model]
pub struct ImageFolder {
    pub id: i64,
    pub path: String,
    pub label: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl ImageFolder {
    pub const IMAGE_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "gif", "webp", "bmp"];

    /// Registers `path` (already canonicalized), or returns the folder already registered there.
    pub async fn register(path: String) -> laravel::Result<ImageFolder> {
        if let Some(folder) = Self::find_by_path(&path).await? {
            return Ok(folder);
        }

        let label = Path::new(&path)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(&path)
            .to_owned();

        create!(ImageFolder { path, label }).await
    }

    /// Windows paths are case-insensitive, so `C:\Pics` must find a folder stored as `c:\pics`...
    pub async fn find_by_path(path: &str) -> laravel::Result<Option<ImageFolder>> {
        let folders = ImageFolder::all().await?;

        Ok(folders.into_iter().find(|folder| same_path(&folder.path, path)))
    }

    /// Canonicalizes a user-typed path the way PHP's `realpath()` did, so `C:\foo`, `C:/foo`,
    /// and `C:\foo\` all name the same folder. `None` if it doesn't exist or isn't a directory.
    pub fn canonical_dir(path: &str) -> Option<String> {
        let canonical = dunce::canonicalize(path).ok()?;

        if !canonical.is_dir() {
            return None;
        }

        canonical.to_str().map(str::to_owned)
    }

    pub fn is_image(filename: &str) -> bool {
        Path::new(filename)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| Self::IMAGE_EXTENSIONS.contains(&extension.to_lowercase().as_str()))
    }

    /// The recognized image files directly inside this folder (flat, non-recursive), by name.
    pub async fn list_image_filenames(&self) -> laravel::Result<Vec<String>> {
        let mut entries = tokio::fs::read_dir(&self.path).await?;
        let mut filenames = Vec::new();

        while let Some(entry) = entries.next_entry().await? {
            let Ok(filename) = entry.file_name().into_string() else {
                continue;
            };

            if Self::is_image(&filename) && entry.file_type().await?.is_file() {
                filenames.push(filename);
            }
        }

        filenames.sort();

        Ok(filenames)
    }

    /// Re-orders `files` so every previously-seen file keeps its original relative position and
    /// brand-new files are appended at the end, alphabetized among themselves. This is what lets
    /// the strict sort binary-search a new image against the *entire* settled list in one pass.
    /// Change processing-order semantics here, never inside `ranking::strict`.
    pub async fn discovery_order(&self, files: &[String]) -> laravel::Result<Vec<String>> {
        let tracked: HashSet<String> = self.tracked_files().await?.into_iter().collect();

        let mut new_files: Vec<&String> = files.iter().filter(|file| !tracked.contains(*file)).collect();
        new_files.sort();

        if !new_files.is_empty() {
            let now = laravel::now();

            for chunk in new_files.chunks(1_000) {
                let rows: Vec<_> = chunk
                    .iter()
                    .map(|filename| {
                        values! {
                            image_folder_id: self.id,
                            filename: filename.as_str(),
                            created_at: &now,
                            updated_at: &now,
                        }
                    })
                    .collect();

                laravel::db::table("image_folder_files").insert_or_ignore(rows).await?;
            }
        }

        let present: HashSet<&str> = files.iter().map(String::as_str).collect();

        Ok(self
            .tracked_files()
            .await?
            .into_iter()
            .filter(|filename| present.contains(filename.as_str()))
            .collect())
    }

    /// Every vote recorded for this folder, in the order Elo replays them: imported votes first,
    /// so the ones cast here stay the most recent, then oldest first.
    pub async fn votes(&self) -> laravel::Result<Vec<Vote>> {
        let orders = SortOrder::query()
            .filter(SortOrder::image_folder_id.eq(self.id))
            .order_by(SortOrder::is_imported.desc())
            .order_by(SortOrder::id)
            .get()
            .await?;

        Ok(orders.into_iter().map(Vote::from).collect())
    }

    /// The orders imported from other folders, oldest import first, each best first.
    pub async fn imported_orders(&self) -> laravel::Result<Vec<Vec<String>>> {
        let ranks = ImportedRank::query()
            .filter(ImportedRank::image_folder_id.eq(self.id))
            .order_by(ImportedRank::import_number)
            .order_by(ImportedRank::rank)
            .get()
            .await?;

        Ok(ranks
            .chunk_by(|a, b| a.import_number == b.import_number)
            .map(|import| import.iter().map(|rank| rank.filename.clone()).collect())
            .collect())
    }

    pub async fn has_votes(&self) -> laravel::Result<bool> {
        SortOrder::query()
            .filter(SortOrder::image_folder_id.eq(self.id))
            .exists()
            .await
    }

    /// Delete-then-create (not an upsert) so a revised vote gets a fresh, highest id: the Elo
    /// replay runs in id order, and cancelling deletes the highest id, so the id must reflect
    /// when the decision was actually made...
    pub async fn record_vote(&self, file1: &str, file2: &str, is_greater: bool) -> laravel::Result<()> {
        SortOrder::query()
            .filter(SortOrder::image_folder_id.eq(self.id))
            .filter(SortOrder::filename1.eq(file1))
            .filter(SortOrder::filename2.eq(file2))
            .delete()
            .await?;

        create!(SortOrder {
            image_folder_id: self.id,
            filename1: file1,
            filename2: file2,
            is_greater,
        })
        .await?;

        Ok(())
    }

    /// Imported votes stay: undoing one would only make the app ask it again.
    pub async fn cancel_last_vote(&self) -> laravel::Result<()> {
        SortOrder::query()
            .filter(SortOrder::image_folder_id.eq(self.id))
            .filter(SortOrder::is_imported.eq(false))
            .order_by(SortOrder::id.desc())
            .limit(1)
            .delete()
            .await?;

        Ok(())
    }

    /// Resolves `filename` against this folder's real path, rejecting anything that isn't an
    /// existing image file *directly* inside it (guards against `..` traversal and symlinks).
    pub fn image_path(&self, filename: &str) -> Option<PathBuf> {
        let root = dunce::canonicalize(&self.path).ok()?;
        let target = dunce::canonicalize(root.join(filename)).ok()?;

        let is_inside_root = target.parent().is_some_and(|parent| same_path_buf(parent, &root));
        let is_image = target
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(Self::is_image);

        (is_inside_root && is_image && target.is_file()).then_some(target)
    }

    /// Every file ever seen here, in discovery order, including ones since deleted.
    pub async fn tracked_files(&self) -> laravel::Result<Vec<String>> {
        ImageFolderFile::query()
            .filter(ImageFolderFile::image_folder_id.eq(self.id))
            .order_by(ImageFolderFile::id)
            .pluck(ImageFolderFile::filename)
            .await
    }
}

fn same_path(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.to_lowercase() == b.to_lowercase()
    } else {
        a == b
    }
}

fn same_path_buf(a: &Path, b: &Path) -> bool {
    match (a.to_str(), b.to_str()) {
        (Some(a), Some(b)) => same_path(a, b),
        _ => a == b,
    }
}
