use std::pin::pin;
use std::time::Duration;

use laravel::console::{Console, command};

use crate::actions::order_import::{self, Outcome, SourceOrder};
use crate::models::ImageFolder;

/// Apply a sorted (or partly sorted) folder's order to another folder that shares some of its images.
#[command("images:apply-order")]
pub async fn apply_order(
    /// The folder to take the order from (its registered path).
    from: String,
    /// The folder to apply it to (registered if it isn't already).
    to: String,
    /// Source ranking that fills in pairs it never voted on: "strict" (exact, placed images only)
    /// or "rating" (Elo, every image with a vote).
    #[arg(long, default_value = "strict")]
    order: String,
    /// Merge into a folder that already has votes, without asking. Its own votes win conflicts.
    #[arg(long)]
    merge: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let order = match order.as_str() {
        "strict" => SourceOrder::Strict,
        "rating" => SourceOrder::Rating,
        _ => {
            console.error("--order must be \"strict\" or \"rating\".");

            return Ok(1);
        }
    };

    let Some(source_path) = ImageFolder::canonical_dir(&from) else {
        console.error(format!("Source directory does not exist: {from}"));

        return Ok(1);
    };

    let Some(target_path) = ImageFolder::canonical_dir(&to) else {
        console.error(format!("Target directory does not exist: {to}"));

        return Ok(1);
    };

    let Some(source) = ImageFolder::find_by_path(&source_path).await? else {
        console.error("The source directory has not been added to image-sorter — it has no order to apply.");

        return Ok(1);
    };

    let target = ImageFolder::register(target_path).await?;

    if source.id == target.id {
        console.error("The source and target are the same folder.");

        return Ok(1);
    }

    let mut outcome = run_with_progress(&target, &source, order, merge, console).await?;

    if let Outcome::NeedsMerge(preview) = &outcome {
        console.warn(format!(
            "{} already has votes. {} of its {} image(s) match the source.",
            target.path, preview.matched, preview.target_files
        ));

        let is_confirmed = console
            .confirm("Merge the orders? Existing votes win any conflict.")
            .default(false)
            .await?;

        if !is_confirmed {
            console.error("Nothing was changed. Pass --merge to merge without being asked.");

            return Ok(1);
        }

        outcome = order_import::run(&target, &source, order, true).await?;
    }

    let Outcome::Imported(summary) = outcome else {
        console.error("The source has no sorted images in common with the target.");

        return Ok(1);
    };

    if summary.different > 0 {
        console.warn(format!(
            "Skipped {} image(s) whose filename is in both folders but whose content differs.",
            summary.different
        ));
    }

    if summary.ambiguous > 0 {
        console.warn(format!(
            "Skipped {} renamed image(s) that exist more than once.",
            summary.ambiguous
        ));
    }

    console.success(format!(
        "Matched {} image(s) and imported {} vote(s); {} conflicting vote(s) were dropped in favor of existing ones.",
        summary.matched, summary.votes_added, summary.conflicts
    ));

    Ok(0)
}

async fn run_with_progress(
    target: &ImageFolder,
    source: &ImageFolder,
    order: SourceOrder,
    merge: bool,
    console: &mut Console,
) -> laravel::Result<Outcome> {
    let mut progress = console.progress(100, "Comparing images...")?;
    let mut import = pin!(order_import::run(target, source, order, merge));
    let mut shown = 0;

    let outcome = loop {
        tokio::select! {
            outcome = &mut import => break outcome?,
            () = tokio::time::sleep(Duration::from_millis(100)) => {
                let percent = order_import::percent_compared(target.id, source.id).unwrap_or(shown).max(shown);
                progress.advance(percent - shown);
                shown = percent;
            }
        }
    };

    progress.advance(100 - shown);
    progress.finish("Images compared.")?;

    Ok(outcome)
}
