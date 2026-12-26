use std::collections::HashMap;

use crate::ranking::Vote;

/// The result of one strict-order pass over a folder's files.
#[derive(Clone, Debug, PartialEq)]
pub struct StrictOrder {
    /// The settled files in preference order, followed by every file not yet placed, in
    /// processing order.
    pub sorted: Vec<String>,
    /// The next comparison to ask, `(candidate, pivot)`, or `None` once everything is placed.
    pub pending: Option<(String, String)>,
    /// Resolved comparisons used so far.
    pub comparisons: usize,
    /// Comparisons attempted plus a worst-case estimate for every file not yet started.
    pub current_best_case: usize,
}

impl StrictOrder {
    /// How many files at the front of `sorted` have a fully confirmed position.
    pub fn placed_count(&self) -> usize {
        match &self.pending {
            Some((candidate, _)) => self.sorted.iter().position(|file| file == candidate).unwrap_or(0),
            None => self.sorted.len(),
        }
    }

    pub fn placed(&self) -> &[String] {
        &self.sorted[..self.placed_count()]
    }
}

/// Binary-inserts each file, in the order given, into an already-settled list, resolving every
/// step from stored votes. The first step with no vote stops the whole pass and becomes the
/// pending pair: nothing is ever guessed, so the result is fully reproducible.
///
/// `files` must already be in processing order (see `ImageFolder::discovery_order`); this
/// function deliberately does no sorting of its own.
pub fn sort(files: &[String], votes: &[Vote]) -> StrictOrder {
    let votes = by_pair(votes);

    sort_by(files, |candidate, settled, mid| {
        resolve(&votes, &files[candidate], &files[settled[mid]])
    })
}

/// The insertion itself, with the answers supplied by `is_better(candidate, settled, mid)`: is the
/// candidate better than `settled[mid]`? Files are identified by their index in `files`.
pub(super) fn sort_by(
    files: &[String],
    mut is_better: impl FnMut(usize, &[usize], usize) -> Option<bool>,
) -> StrictOrder {
    let mut settled: Vec<usize> = Vec::new();
    let mut pending = None;
    let mut comparisons = 0;
    let mut current_best_case = 0;
    let mut stopped_at = files.len();

    for index in 0..files.len() {
        let (mut lo, mut hi) = (0, settled.len());

        while lo < hi {
            let mid = (lo + hi) / 2;
            current_best_case += 1;

            let Some(is_candidate_better) = is_better(index, &settled, mid) else {
                pending = Some((files[index].clone(), files[settled[mid]].clone()));
                break;
            };

            comparisons += 1;

            if is_candidate_better {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }

        if pending.is_some() {
            stopped_at = index;
            break;
        }

        settled.insert(lo, index);
    }

    // The blocked candidate's own remaining depth isn't projected: the next request recomputes
    // everything anyway, so this is an "at least this many more" estimate, not a promise...
    let estimate_from = if pending.is_some() { stopped_at + 1 } else { stopped_at };
    let not_started = files.len().saturating_sub(estimate_from);

    for estimated_settled_size in settled.len()..settled.len() + not_started {
        current_best_case += worst_case_insertion_cost(estimated_settled_size);
    }

    let sorted = settled
        .into_iter()
        .chain(stopped_at..files.len())
        .map(|index| files[index].clone())
        .collect();

    StrictOrder {
        sorted,
        pending,
        comparisons,
        current_best_case,
    }
}

pub(super) fn by_pair<'a>(votes: impl IntoIterator<Item = &'a Vote>) -> HashMap<(&'a str, &'a str), bool> {
    votes
        .into_iter()
        .map(|vote| ((vote.filename1.as_str(), vote.filename2.as_str()), vote.is_greater))
        .collect()
}

/// A vote about an undirected pair may have been stored in either direction.
pub(super) fn resolve(votes: &HashMap<(&str, &str), bool>, candidate: &str, pivot: &str) -> Option<bool> {
    votes
        .get(&(candidate, pivot))
        .copied()
        .or_else(|| votes.get(&(pivot, candidate)).map(|is_greater| !is_greater))
}

/// `ceil(log2(settled_size + 1))`, by integer doubling to dodge float edge cases at powers of two.
fn worst_case_insertion_cost(settled_size: usize) -> usize {
    let slots = settled_size + 1;
    let mut comparisons = 0;
    let mut count = 1;

    while count < slots {
        count *= 2;
        comparisons += 1;
    }

    comparisons
}
