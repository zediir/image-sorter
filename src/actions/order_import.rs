use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use laravel::db::{self, values};
use laravel::task;
use serde::Serialize;

use crate::actions::image_matching::{self, Matches, Progress};
use crate::models::{ImageFolder, ImageFolderFile, ImportedRank};
use crate::ranking::transfer::{self, Knowledge, Transfer};

const CHUNK: usize = 1_000;

type Comparisons = HashMap<(String, i64), Arc<Progress>>;

/// Comparisons under way, by target path (ids repeat across the databases of parallel tests) and
/// source folder id...
static COMPARISONS: LazyLock<Mutex<Comparisons>> = LazyLock::new(Mutex::default);

/// Which of the source's rankings fills in the pairs it never voted on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SourceOrder {
    /// Exact, but covers only the files the source has placed.
    Strict,
    /// Covers every file with a vote, as a best guess.
    Rating,
}

/// What an import would work with, for the user to look over first.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub matched: usize,
    pub renamed: usize,
    pub different: usize,
    pub ambiguous: usize,
    pub source_files: usize,
    pub target_files: usize,
    pub source_has_votes: bool,
    pub target_has_votes: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub matched: usize,
    pub different: usize,
    pub ambiguous: usize,
    pub votes_added: usize,
    /// Source votes that lost to what this folder already said.
    pub conflicts: usize,
}

pub enum Outcome {
    Imported(Summary),
    /// The target has votes and nobody agreed to merge: nothing was changed.
    NeedsMerge(Preview),
    /// The folders share too few images, or the source knows nothing about them.
    NothingToImport,
}

/// How far the comparison of these two folders has come, if one is under way.
pub fn percent_compared(target: &ImageFolder, source_id: i64) -> Option<u64> {
    COMPARISONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&(target.path.clone(), source_id))?
        .percent()
}

pub async fn preview(target: &ImageFolder, source: &ImageFolder) -> laravel::Result<Preview> {
    let (preview, _) = match_folders(target, source).await?;

    Ok(preview)
}

/// Applies what `source` knows about the images it shares with `target`. The target's existing
/// votes win every conflict; if it has any, `merge` must be set.
pub async fn run(
    target: &ImageFolder,
    source: &ImageFolder,
    order: SourceOrder,
    merge: bool,
) -> laravel::Result<Outcome> {
    let (preview, matches) = match_folders(target, source).await?;

    // One transaction for the reads too, so a vote cast meanwhile can't slip in between...
    db::transaction(async |_| {
        let transfer = plan(target, source, order, &matches).await?;

        if transfer.votes.is_empty() && transfer.reference.len() < 2 {
            return Ok(Outcome::NothingToImport);
        }

        if !merge && target.has_votes().await? {
            return Ok(Outcome::NeedsMerge(Preview {
                target_has_votes: true,
                ..preview.clone()
            }));
        }

        let summary = Summary {
            matched: preview.matched,
            different: preview.different,
            ambiguous: preview.ambiguous,
            votes_added: transfer.votes.len(),
            conflicts: transfer.conflicts,
        };

        write(target, transfer).await?;

        Ok(Outcome::Imported(summary))
    })
    .await
}

async fn match_folders(target: &ImageFolder, source: &ImageFolder) -> laravel::Result<(Preview, Matches)> {
    let source_files = source.list_image_filenames().await?;
    let target_files = target.list_image_filenames().await?;
    let comparison = Comparison::start(target, source);
    let progress = comparison.progress.clone();
    let (source_count, target_count) = (source_files.len(), target_files.len());
    let (source_dir, target_dir) = (PathBuf::from(&source.path), PathBuf::from(&target.path));

    let matches = task::spawn_blocking(move || {
        image_matching::between(&source_dir, &source_files, &target_dir, &target_files, &progress)
    })
    .await?;
    drop(comparison);

    let preview = Preview {
        matched: matches.files.len(),
        renamed: matches.renamed,
        different: matches.different,
        ambiguous: matches.ambiguous,
        source_files: source_count,
        target_files: target_count,
        source_has_votes: source.has_votes().await?,
        target_has_votes: target.has_votes().await?,
    };

    Ok((preview, matches))
}

/// Lists a comparison in `COMPARISONS` for as long as it runs, even if the request is dropped.
struct Comparison {
    key: (String, i64),
    progress: Arc<Progress>,
}

impl Comparison {
    fn start(target: &ImageFolder, source: &ImageFolder) -> Self {
        let key = (target.path.clone(), source.id);
        let progress = Arc::new(Progress::default());

        COMPARISONS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.clone(), progress.clone());

        Self { key, progress }
    }
}

impl Drop for Comparison {
    fn drop(&mut self) {
        let mut comparisons = COMPARISONS.lock().unwrap_or_else(PoisonError::into_inner);

        // A second comparison of the same folders may have taken over the entry...
        if comparisons
            .get(&self.key)
            .is_some_and(|current| Arc::ptr_eq(current, &self.progress))
        {
            comparisons.remove(&self.key);
        }
    }
}

async fn plan(
    target: &ImageFolder,
    source: &ImageFolder,
    order: SourceOrder,
    matches: &Matches,
) -> laravel::Result<Transfer> {
    let source_files = source.discovery_order(&source.list_image_filenames().await?).await?;
    let source_votes = source.votes().await?;
    let source_references = source.imported_orders().await?;
    let target_files = target.discovery_order(&target.list_image_filenames().await?).await?;
    let target_votes = target.votes().await?;
    let target_references = target.imported_orders().await?;

    let source = Knowledge {
        files: &source_files,
        votes: &source_votes,
        references: &source_references,
    };

    let source_order = match order {
        SourceOrder::Strict => transfer::sort(source).placed().to_vec(),
        SourceOrder::Rating => transfer::rated(&source_files, &source_votes),
    };

    // A file can vanish between matching and listing again...
    let present: HashSet<&String> = target_files.iter().collect();
    let matches: HashMap<String, String> = matches
        .files
        .iter()
        .filter(|(_, target_file)| present.contains(target_file))
        .map(|(source_file, target_file)| (source_file.clone(), target_file.clone()))
        .collect();

    Ok(transfer::plan(
        Knowledge {
            files: &target_files,
            votes: &target_votes,
            references: &target_references,
        },
        source,
        &source_order,
        &matches,
    ))
}

async fn write(target: &ImageFolder, transfer: Transfer) -> laravel::Result<()> {
    rewrite_discovery_order(target, &transfer).await?;

    let now = laravel::now();

    for chunk in transfer.votes.chunks(CHUNK) {
        let rows: Vec<_> = chunk
            .iter()
            .map(|vote| {
                values! {
                    image_folder_id: target.id,
                    filename1: vote.filename1.as_str(),
                    filename2: vote.filename2.as_str(),
                    is_greater: vote.is_greater,
                    is_imported: true,
                    created_at: &now,
                    updated_at: &now,
                }
            })
            .collect();

        db::table("sort_orders").insert(rows).await?;
    }

    // Kept alongside the votes because later insertions can ask pairs nobody could foresee now...
    if transfer.reference.len() < 2 || target.imported_orders().await?.contains(&transfer.reference) {
        return Ok(());
    }

    let import_number = ImportedRank::query()
        .filter(ImportedRank::image_folder_id.eq(target.id))
        .order_by(ImportedRank::import_number.desc())
        .first()
        .await?
        .map_or(1, |last| last.import_number + 1);

    let ranked: Vec<(usize, &String)> = transfer.reference.iter().enumerate().collect();

    for chunk in ranked.chunks(CHUNK) {
        let rows: Vec<_> = chunk
            .iter()
            .map(|(rank, filename)| {
                values! {
                    image_folder_id: target.id,
                    import_number: import_number,
                    filename: filename.as_str(),
                    rank: *rank as i64,
                    created_at: &now,
                    updated_at: &now,
                }
            })
            .collect();

        db::table("imported_ranks").insert(rows).await?;
    }

    Ok(())
}

/// Discovery order lives in the ids, so changing it means writing the rows again. Rows of deleted
/// files among the already-placed ones hold their place, in case the file comes back.
async fn rewrite_discovery_order(target: &ImageFolder, transfer: &Transfer) -> laravel::Result<()> {
    let tracked = ImageFolderFile::query()
        .filter(ImageFolderFile::image_folder_id.eq(target.id))
        .order_by(ImageFolderFile::id)
        .get()
        .await?;

    let kept = transfer.files[..transfer.kept_prefix]
        .last()
        .and_then(|last| tracked.iter().position(|row| row.filename == *last))
        .map_or(0, |at| at + 1);

    let mut remaining: HashMap<&str, &ImageFolderFile> =
        tracked[kept..].iter().map(|row| (row.filename.as_str(), row)).collect();

    let mut reordered: Vec<&ImageFolderFile> = transfer
        .files
        .iter()
        .filter_map(|filename| remaining.remove(filename.as_str()))
        .collect();

    reordered.extend(
        tracked[kept..]
            .iter()
            .filter(|row| remaining.contains_key(row.filename.as_str())),
    );

    let Some(first) = tracked.get(kept) else {
        return Ok(());
    };

    ImageFolderFile::query()
        .filter(ImageFolderFile::image_folder_id.eq(target.id))
        .filter(ImageFolderFile::id.ge(first.id))
        .delete()
        .await?;

    for chunk in reordered.chunks(CHUNK) {
        let rows: Vec<_> = chunk
            .iter()
            .map(|row| {
                values! {
                    image_folder_id: target.id,
                    filename: row.filename.as_str(),
                    created_at: &row.created_at,
                    updated_at: &row.updated_at,
                }
            })
            .collect();

        db::table("image_folder_files").insert(rows).await?;
    }

    Ok(())
}
