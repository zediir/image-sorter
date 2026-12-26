use laravel::cache;
use laravel::prelude::*;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;

use crate::models::ImageFolder;
use crate::ranking::elo;
use crate::ranking::transfer::{self, Knowledge};

/// Everything the sort page needs, and the body of every vote/cancel response.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderState {
    pub file1: Option<String>,
    pub file2: Option<String>,
    pub file1_url: Option<String>,
    pub file2_url: Option<String>,
    /// `true` while a strict-order comparison is pending.
    pub exit_sorting: bool,
    /// Common-prefix length against the previous call: an internal diagnostic, not shown in the UI.
    pub total_sorted: usize,
    pub comparisons: usize,
    pub current_best_case: usize,
    pub remaining: usize,
    pub sorted: Vec<String>,
    pub sorted_urls: Vec<String>,
    pub elo_ranked: Vec<String>,
    pub elo_ranked_urls: Vec<String>,
    /// Files whose strict position is confirmed, by name so the UI can mark them in either ranking.
    pub placed_filenames: Vec<String>,
    pub refinement_file1: Option<String>,
    pub refinement_file2: Option<String>,
    pub refinement_file1_url: Option<String>,
    pub refinement_file2_url: Option<String>,
    /// Votes cast in this folder itself, not imported ones: what a rating goal counts.
    pub vote_count: usize,
}

/// Lists the folder, runs both rankings over one shared vote fetch, and assembles the state.
pub async fn current(folder: &ImageFolder) -> laravel::Result<FolderState> {
    let files = folder.list_image_filenames().await?;
    let ordered_files = folder.discovery_order(&files).await?;
    let votes = folder.votes().await?;

    let imported_orders = folder.imported_orders().await?;

    let strict = transfer::sort(Knowledge {
        files: &ordered_files,
        votes: &votes,
        references: &imported_orders,
    });
    let ratings = elo::ratings(&files, &votes);
    let elo_ranked = elo::rank(&ratings);

    // A pending strict-order comparison always takes priority over optional Elo refinement...
    let (refinement_file1, refinement_file2) = match strict.pending {
        Some(_) => (None, None),
        None => elo::next_refinement_pair(&ratings, &votes).unzip(),
    };

    let total_sorted = remember_sort(folder, &strict.sorted).await?;
    let placed_filenames = strict.placed().to_vec();
    let (file1, file2) = strict.pending.clone().unzip();
    let url = |file: &String| image_url(folder, file);

    Ok(FolderState {
        file1_url: file1.as_ref().map(url),
        file2_url: file2.as_ref().map(url),
        exit_sorting: file1.is_some(),
        total_sorted,
        comparisons: strict.comparisons,
        current_best_case: strict.current_best_case,
        remaining: strict.current_best_case - strict.comparisons,
        sorted_urls: strict.sorted.iter().map(url).collect(),
        elo_ranked_urls: elo_ranked.iter().map(url).collect(),
        refinement_file1_url: refinement_file1.as_ref().map(url),
        refinement_file2_url: refinement_file2.as_ref().map(url),
        file1,
        file2,
        sorted: strict.sorted,
        elo_ranked,
        placed_filenames,
        refinement_file1,
        refinement_file2,
        vote_count: votes.iter().filter(|vote| !vote.is_imported).count(),
    })
}

pub fn image_url(folder: &ImageFolder, filename: &str) -> String {
    const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

    format!(
        "/folders/{}/image/{}",
        folder.id,
        utf8_percent_encode(filename, SEGMENT)
    )
}

/// Caches this strict order and returns how long a prefix it shares with the previous one.
async fn remember_sort(folder: &ImageFolder, sorted: &[String]) -> laravel::Result<usize> {
    let key = format!("lastSort:{}", folder.id);
    let last: Vec<String> = cache::get(&key).await?.unwrap_or_default();

    cache::put(&key, sorted, 30.days()).await?;

    Ok(last.iter().zip(sorted).take_while(|(a, b)| a == b).count())
}
