use std::collections::HashMap;

use crate::ranking::{Vote, recheck};

/// The strict order of a folder's files, as far as the votes go.
#[derive(Clone, Debug, PartialEq)]
pub struct StrictOrder {
    /// The placed files in preference order, followed by every file not yet placed, in
    /// processing order.
    pub sorted: Vec<String>,
    /// The next comparison to ask, `(candidate, pivot)`, or `None` once everything is placed.
    pub pending: Option<(String, String)>,
    /// Whether `pending` double-checks a file that is already placed.
    pub is_recheck: bool,
    /// How many files at the front of `sorted` are placed.
    pub placed: usize,
    /// Resolved comparisons used so far.
    pub comparisons: usize,
    /// Comparisons attempted plus a worst-case estimate for every file not yet started.
    pub current_best_case: usize,
}

impl StrictOrder {
    pub fn placed(&self) -> &[String] {
        &self.sorted[..self.placed]
    }
}

/// The result of one insertion pass, before any corrections.
pub struct Insertions {
    /// Where each file went, in processing order, up to the first one that couldn't be placed.
    pub placements: Vec<Placement>,
    pub pending: Option<(String, String)>,
    pub comparisons: usize,
    pub current_best_case: usize,
}

pub struct Placement {
    /// The position in the settled list, as it was at that moment.
    pub at: usize,
    /// The pivots it was compared with, and whether it was better.
    pub steps: Vec<(usize, bool)>,
}

/// Binary-inserts each file, in the order given, into an already-settled list, resolving every
/// step from stored votes. The first step with no vote stops the whole pass and becomes the
/// pending pair: nothing is ever guessed, so the result is fully reproducible. Files that look
/// stuck are then double-checked (see `recheck`).
///
/// `files` must already be in processing order (see `Store::discovery_order`); this
/// function deliberately does no sorting of its own.
pub fn sort(files: &[String], votes: &[Vote]) -> StrictOrder {
    let by_pair = by_pair(votes.iter().filter(|vote| !vote.is_recheck));

    let insertions = insert_all(files, |candidate, settled, mid| {
        resolve(&by_pair, &files[candidate], &files[settled[mid]])
    });

    recheck::correct(files, votes, insertions)
}

/// The insertion itself, with the answers supplied by `is_better(candidate, settled, mid)`: is the
/// candidate better than `settled[mid]`? Files are identified by their index in `files`.
pub(super) fn insert_all(
    files: &[String],
    mut is_better: impl FnMut(usize, &[usize], usize) -> Option<bool>,
) -> Insertions {
    let mut settled: Vec<usize> = Vec::new();
    let mut placements = Vec::new();
    let mut pending = None;
    let mut comparisons = 0;
    let mut current_best_case = 0;

    for index in 0..files.len() {
        let (mut lo, mut hi) = (0, settled.len());
        let mut steps = Vec::new();

        while lo < hi {
            let mid = (lo + hi) / 2;
            current_best_case += 1;

            let Some(is_candidate_better) = is_better(index, &settled, mid) else {
                pending = Some((files[index].clone(), files[settled[mid]].clone()));
                break;
            };

            comparisons += 1;
            steps.push((settled[mid], is_candidate_better));

            if is_candidate_better {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }

        if pending.is_some() {
            break;
        }

        settled.insert(lo, index);
        placements.push(Placement { at: lo, steps });
    }

    // The blocked candidate's own remaining depth isn't projected: the next request recomputes
    // everything anyway, so this is an "at least this many more" estimate, not a promise...
    let started = settled.len() + usize::from(pending.is_some());
    let not_started = files.len() - started;

    for estimated_settled_size in settled.len()..settled.len() + not_started {
        current_best_case += worst_case_insertion_cost(estimated_settled_size);
    }

    Insertions {
        placements,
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

#[cfg(test)]
mod tests {
    use crate::ranking::Vote;
    use crate::ranking::strict::{self, StrictOrder};

    fn files(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    fn pending(order: &StrictOrder) -> (Option<&str>, Option<&str>) {
        match &order.pending {
            Some((file1, file2)) => (Some(file1.as_str()), Some(file2.as_str())),
            None => (None, None),
        }
    }

    #[test]
    fn no_files_need_no_comparison() {
        let order = strict::sort(&[], &[]);

        assert!(order.sorted.is_empty());
        assert_eq!(order.pending, None);
        assert_eq!(order.current_best_case, 0);
        assert_eq!(order.comparisons, 0);
    }

    #[test]
    fn a_single_file_needs_no_comparison() {
        let order = strict::sort(&files(&["a.jpg"]), &[]);

        assert_eq!(order.sorted, files(&["a.jpg"]));
        assert_eq!(order.pending, None);
        assert_eq!(order.current_best_case, 0);
        assert_eq!(order.comparisons, 0);
    }

    #[test]
    fn two_unranked_files_need_a_comparison() {
        let order = strict::sort(&files(&["a.jpg", "b.jpg"]), &[]);

        assert_eq!(pending(&order), (Some("b.jpg"), Some("a.jpg")));
        assert_eq!(order.current_best_case, 1);
        assert_eq!(order.comparisons, 0);
        assert_eq!(order.sorted, files(&["a.jpg", "b.jpg"]));
    }

    #[test]
    fn two_files_are_resolved_by_a_direct_vote() {
        let order = strict::sort(&files(&["a.jpg", "b.jpg"]), &[Vote::new("a.jpg", "b.jpg", true)]);

        assert_eq!(order.sorted, files(&["a.jpg", "b.jpg"]));
        assert_eq!(order.pending, None);
        assert_eq!(order.current_best_case, 1);
        assert_eq!(order.comparisons, 1);
    }

    #[test]
    fn two_files_are_resolved_by_a_vote_stored_in_reverse() {
        let order = strict::sort(&files(&["a.jpg", "b.jpg"]), &[Vote::new("b.jpg", "a.jpg", true)]);

        assert_eq!(order.sorted, files(&["b.jpg", "a.jpg"]));
        assert_eq!(order.pending, None);
    }

    #[test]
    fn three_fully_resolved_files_sort_deterministically() {
        let votes = [Vote::new("a.jpg", "b.jpg", true), Vote::new("b.jpg", "c.jpg", true)];
        let order = strict::sort(&files(&["a.jpg", "b.jpg", "c.jpg"]), &votes);

        assert_eq!(order.sorted, files(&["a.jpg", "b.jpg", "c.jpg"]));
        assert_eq!(order.pending, None);
        assert_eq!(order.current_best_case, 2);
        assert_eq!(order.comparisons, 2);
    }

    #[test]
    fn the_first_unresolved_pair_is_flagged() {
        let order = strict::sort(
            &files(&["a.jpg", "b.jpg", "c.jpg"]),
            &[Vote::new("a.jpg", "b.jpg", true)],
        );

        assert_eq!(pending(&order), (Some("c.jpg"), Some("b.jpg")));
        assert_eq!(order.comparisons, 1);
        assert_eq!(order.current_best_case, 2);
        assert_eq!(order.sorted, files(&["a.jpg", "b.jpg", "c.jpg"]));
        assert_eq!(order.placed(), files(&["a.jpg", "b.jpg"]));
    }

    #[test]
    fn repeated_calls_with_the_same_votes_agree() {
        let all = files(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
        let votes = [Vote::new("a.jpg", "b.jpg", true)];

        assert_eq!(strict::sort(&all, &votes), strict::sort(&all, &votes));
    }

    #[test]
    fn the_estimate_covers_files_not_yet_started() {
        let order = strict::sort(&files(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]), &[]);

        assert_eq!(pending(&order), (Some("b.jpg"), Some("a.jpg")));
        assert_eq!(order.comparisons, 0);
        assert_eq!(order.current_best_case, 4); // 1 (b) + 1 (c) + 2 (d)
    }

    #[test]
    fn a_new_file_is_placed_against_the_full_settled_list_in_one_pass() {
        let mut all = files(&["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg", "g.jpg", "h.jpg"]);
        let mut votes = Vec::new();

        // Answer whatever is asked, preferring plain string order ('a' best)...
        while let Some((file1, file2)) = strict::sort(&all, &votes).pending {
            let is_greater = file1 < file2;
            votes.push(Vote::new(file1, file2, is_greater));
        }

        // Appended last even though it alphabetizes first: the caller owns processing order...
        all.push("0.jpg".to_owned());

        let order = strict::sort(&all, &votes);

        assert_eq!(pending(&order), (Some("0.jpg"), Some("e.jpg")));
        assert_eq!(order.comparisons, 13);

        let mut questions_asked = 0;

        let final_order = loop {
            let order = strict::sort(&all, &votes);

            let Some((file1, file2)) = order.pending else {
                break order.sorted;
            };

            assert!(
                file1 == "0.jpg" || file2 == "0.jpg",
                "Only 0.jpg should ever need asking about."
            );

            let is_greater = file1 == "0.jpg";
            votes.push(Vote::new(file1, file2, is_greater));
            questions_asked += 1;
        };

        assert!(questions_asked <= 4);
        assert_eq!(
            final_order,
            files(&[
                "0.jpg", "a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg", "g.jpg", "h.jpg"
            ])
        );
    }
}
