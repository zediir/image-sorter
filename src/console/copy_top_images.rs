use std::path::Path;

use laravel::console::{Console, command};

use crate::models::ImageFolder;
use crate::ranking::elo;
use crate::ranking::transfer::{self, Knowledge};

/// Copy a sorted folder's top N images (by rating or strict order) into another directory.
#[command("images:copy-top")]
pub async fn copy_top_images(
    /// How many top-ranked images to copy.
    count: i64,
    /// The sorted folder to copy from (its registered path).
    from: String,
    /// The directory to copy into (created if it does not already exist).
    to: String,
    /// Ranking to use: "rating" (Elo, default; always a full ranking) or "strict" (deterministic order).
    #[arg(long, default_value = "rating")]
    order: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    if count <= 0 {
        console.error("count must be a positive integer.");

        return Ok(1);
    }

    let count = count as usize;

    if order != "rating" && order != "strict" {
        console.error("--order must be \"rating\" or \"strict\".");

        return Ok(1);
    }

    let Ok(real_from) = dunce::canonicalize(&from) else {
        console.error(format!("Source directory does not exist: {from}"));

        return Ok(1);
    };

    let Some(folder) = ImageFolder::find_by_path(&real_from.to_string_lossy()).await? else {
        console.error("This directory has not been added to image-sorter — nothing to copy by.");

        return Ok(1);
    };

    if !folder.has_votes().await? {
        console.error("This folder has no comparisons recorded yet — sort at least one pair in the app first.");

        return Ok(1);
    }

    let files = folder.list_image_filenames().await?;
    let votes = folder.votes().await?;

    let ranked = if order == "rating" {
        elo::rank(&elo::ratings(&files, &votes))
    } else {
        let strict = transfer::sort(Knowledge {
            files: &folder.discovery_order(&files).await?,
            votes: &votes,
            references: &folder.imported_orders().await?,
        });

        // Past the confirmed prefix, the strict order is only discovery order, not preference...
        if strict.pending.is_some() && count > strict.placed_count() {
            console.warn(format!(
                "Only the top {} image(s) have a fully confirmed strict order so far; \
                 the rest of the requested {count} aren't reliably ordered yet. \
                 Finish sorting in the app, or use --order=rating instead.",
                strict.placed_count(),
            ));
        }

        strict.sorted
    };

    let to_copy: Vec<&String> = ranked.iter().take(count).collect();

    if to_copy.is_empty() {
        console.error("No images found in the source folder.");

        return Ok(1);
    }

    if to_copy.len() < count {
        console.warn(format!(
            "Only {} image(s) exist in this folder — copying all of them.",
            to_copy.len()
        ));
    }

    tokio::fs::create_dir_all(&to).await?;

    let width = to_copy.len().to_string().len();
    let destination_dir = Path::new(to.trim_end_matches(['/', '\\']));
    let mut failures = Vec::new();

    for (index, filename) in to_copy.iter().enumerate() {
        let source = Path::new(&folder.path).join(filename);
        let destination = destination_dir.join(format!("{:0width$}_{filename}", index + 1));

        if tokio::fs::copy(&source, &destination).await.is_err() {
            failures.push(*filename);
        }
    }

    console.info(format!(
        "Copied {} of {} image(s) to {to}.",
        to_copy.len() - failures.len(),
        to_copy.len()
    ));

    for filename in &failures {
        console.error(format!("Failed to copy: {filename}"));
    }

    Ok(if failures.is_empty() { 0 } else { 1 })
}
