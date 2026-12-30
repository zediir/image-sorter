//! Carrying one folder's order over to another folder that shares some of its images.
//!
//! The target's own votes always win, including what they imply about pairs nobody was asked
//! about. Imported votes answer next, then the imported orders ("references"), oldest first.

use std::collections::{HashMap, HashSet};

use crate::ranking::strict::{self, StrictOrder};
use crate::ranking::{Vote, elo, recheck};

/// What one folder knows about its files.
#[derive(Clone, Copy)]
pub struct Knowledge<'a> {
    /// The files present, in discovery order.
    pub files: &'a [String],
    pub votes: &'a [Vote],
    /// Previously imported orders, best first within each.
    pub references: &'a [Vec<String>],
}

/// What to write to the target.
#[derive(Clone, Debug, PartialEq)]
pub struct Transfer {
    /// The target's new processing order.
    pub files: Vec<String>,
    /// How many files at the front of `files` were already placed, and so mustn't move.
    pub kept_prefix: usize,
    pub votes: Vec<Vote>,
    /// The source's order over the shared files, best first.
    pub reference: Vec<String>,
    /// Source votes dropped because the target already says the opposite.
    pub conflicts: usize,
}

/// The strict order, with imported knowledge answering what the folder's own votes don't.
pub fn sort(folder: Knowledge) -> StrictOrder {
    if folder.references.is_empty() && !folder.votes.iter().any(|vote| vote.is_imported) {
        return strict::sort(folder.files, folder.votes);
    }

    let mut answers = Answers::new(folder);

    let insertions = strict::insert_all(folder.files, |candidate, settled, mid| {
        answers.is_better(candidate, settled, mid)
    });

    recheck::correct(folder.files, folder.votes, insertions)
}

/// The files a source's rating order says something about: those with at least one vote.
pub fn rated(files: &[String], votes: &[Vote]) -> Vec<String> {
    let voted: HashSet<&str> = votes
        .iter()
        .flat_map(|vote| [vote.filename1.as_str(), vote.filename2.as_str()])
        .collect();

    let mut ranked = elo::rank(&elo::ratings(files, votes));
    ranked.retain(|file| voted.contains(file.as_str()));

    ranked
}

/// Works out what `target` gains from `source`. `matches` maps source filenames to target
/// filenames, and `source_order` is the source's trusted order, best first.
pub fn plan(
    target: Knowledge,
    source: Knowledge,
    source_order: &[String],
    matches: &HashMap<String, String>,
) -> Transfer {
    let translate =
        |files: &[String]| -> Vec<String> { files.iter().filter_map(|f| matches.get(f)).cloned().collect() };

    let current = sort(target);

    // A lone first file is "placed" without anyone having voted, so it has no order to protect...
    let kept_prefix = match current.placed {
        1 => 0,
        count => count,
    };

    let mut files = target.files[..kept_prefix].to_vec();
    let mut seen: HashSet<String> = files.iter().cloned().collect();

    for file in translate(source.files).into_iter().chain(target.files.iter().cloned()) {
        if seen.insert(file.clone()) {
            files.push(file);
        }
    }

    let reference = translate(source_order);
    let (mut votes, conflicts) = copy_votes(target, source.votes, &current.sorted[..kept_prefix], matches);
    let gaps = gap_votes(target, &files, &votes, &reference);
    votes.extend(gaps);

    Transfer {
        files,
        kept_prefix,
        votes,
        reference,
        conflicts,
    }
}

/// The source's votes on shared pairs the target hasn't answered, directly or by implication.
fn copy_votes(
    target: Knowledge,
    source_votes: &[Vote],
    confirmed: &[String],
    matches: &HashMap<String, String>,
) -> (Vec<Vote>, usize) {
    let mut answers = Answers::new(target);
    let index: HashMap<&str, usize> = indexes(target.files);
    let settled: Vec<usize> = confirmed.iter().map(|file| index[file.as_str()]).collect();
    let position: HashMap<usize, usize> = settled.iter().enumerate().map(|(at, &file)| (file, at)).collect();
    let existing = strict::by_pair(target.votes);

    let mut copied = Vec::new();
    let mut conflicts = 0;

    for vote in source_votes {
        let (Some(file1), Some(file2)) = (matches.get(&vote.filename1), matches.get(&vote.filename2)) else {
            continue;
        };

        if let Some(answer) = strict::resolve(&existing, file1, file2) {
            conflicts += usize::from(answer != vote.is_greater);
            continue;
        }

        let (a, b) = (index[file1.as_str()], index[file2.as_str()]);
        let implied = match (position.get(&a), position.get(&b)) {
            (Some(at1), Some(at2)) => Some(at1 < at2),
            (None, Some(&at)) => answers.own_answer(a, &settled, at),
            (Some(&at), None) => answers.own_answer(b, &settled, at).map(|is_better| !is_better),
            (None, None) => None,
        };

        if implied.is_some_and(|answer| answer != vote.is_greater) {
            conflicts += 1;
            continue;
        }

        copied.push(Vote::new(file1, file2, vote.is_greater).imported());
    }

    (copied, conflicts)
}

/// The comparisons the target's insertion asks that nobody voted on but the reference answers.
fn gap_votes(target: Knowledge, files: &[String], copied: &[Vote], reference: &[String]) -> Vec<Vote> {
    let votes: Vec<Vote> = copied.iter().chain(target.votes).cloned().collect();
    let references: Vec<Vec<String>> = target.references.iter().cloned().chain([reference.to_vec()]).collect();
    let rank = indexes(reference);
    let voted = strict::by_pair(&votes);
    let mut gaps = Vec::new();

    let mut answers = Answers::new(Knowledge {
        files,
        votes: &votes,
        references: &references,
    });

    strict::insert_all(files, |candidate, settled, mid| {
        let answer = answers.is_better(candidate, settled, mid)?;
        let (file, pivot) = (&files[candidate], &files[settled[mid]]);

        // Only what the source itself says is worth recording as a vote. Anything inferred through
        // the target's own votes has to stay derived, so that cancelling one of them undoes it...
        if let (Some(a), Some(b)) = (rank.get(file.as_str()), rank.get(pivot.as_str()))
            && (a < b) == answer
            && strict::resolve(&voted, file, pivot).is_none()
        {
            gaps.push(Vote::new(file, pivot, answer).imported());
        }

        Some(answer)
    });

    gaps
}

/// Answers "is this candidate better than that settled file?" from everything a folder knows.
struct Answers<'a> {
    files: &'a [String],
    own: HashMap<(&'a str, &'a str), bool>,
    imported: HashMap<(&'a str, &'a str), bool>,
    /// Per file, the files it was compared with in this folder, and whether it beat them.
    opponents: Vec<Vec<(usize, bool)>>,
    /// Per reference, each file's rank in it.
    ranks: Vec<Vec<Option<usize>>>,
    /// The bounds of the candidate being inserted, which hold until the settled list grows.
    cached: Option<(usize, usize, CandidateBounds)>,
}

struct CandidateBounds {
    own: Bounds,
    references: Vec<Bounds>,
}

/// Where a candidate belongs in the settled list, judging by the files it's known to lose to
/// and to beat.
#[derive(Clone, Copy, Default)]
struct Bounds {
    last_better: Option<usize>,
    first_worse: Option<usize>,
}

impl Bounds {
    fn add(&mut self, at: usize, is_candidate_better: bool) {
        if is_candidate_better {
            self.first_worse.get_or_insert(at);
        } else {
            self.last_better = Some(at);
        }
    }

    /// `None` between the bounds, and wherever contradictory evidence makes them overlap.
    fn is_better_than(self, at: usize) -> Option<bool> {
        let is_worse = self.last_better.is_some_and(|last_better| at <= last_better);
        let is_better = self.first_worse.is_some_and(|first_worse| at >= first_worse);

        (is_better != is_worse).then_some(is_better)
    }
}

impl<'a> Answers<'a> {
    fn new(folder: Knowledge<'a>) -> Self {
        let index = indexes(folder.files);
        let mut opponents = vec![Vec::new(); folder.files.len()];

        for vote in folder.votes.iter().filter(|vote| !vote.is_imported && !vote.is_recheck) {
            if let (Some(&a), Some(&b)) = (index.get(vote.filename1.as_str()), index.get(vote.filename2.as_str())) {
                opponents[a].push((b, vote.is_greater));
                opponents[b].push((a, !vote.is_greater));
            }
        }

        let ranks = folder
            .references
            .iter()
            .map(|reference| {
                let rank = indexes(reference);

                folder
                    .files
                    .iter()
                    .map(|file| rank.get(file.as_str()).copied())
                    .collect()
            })
            .collect();

        Self {
            files: folder.files,
            own: strict::by_pair(folder.votes.iter().filter(|vote| !vote.is_imported && !vote.is_recheck)),
            imported: strict::by_pair(folder.votes.iter().filter(|vote| vote.is_imported)),
            opponents,
            ranks,
            cached: None,
        }
    }

    fn is_better(&mut self, candidate: usize, settled: &[usize], mid: usize) -> Option<bool> {
        if let Some(answer) = self.own_answer(candidate, settled, mid) {
            return Some(answer);
        }

        let (file, pivot) = (&self.files[candidate], &self.files[settled[mid]]);

        if let Some(answer) = strict::resolve(&self.imported, file, pivot) {
            return Some(answer);
        }

        for layer in 0..self.ranks.len() {
            let bounds = self.bounds(candidate, settled).references[layer];
            let ranks = &self.ranks[layer];

            let answer = bounds.is_better_than(mid).or_else(|| {
                let (rank, pivot_rank) = (ranks[candidate]?, ranks[settled[mid]]?);
                Some(rank < pivot_rank)
            });

            if answer.is_some() {
                return answer;
            }
        }

        None
    }

    /// What the folder's own votes say, directly or through the settled order.
    fn own_answer(&mut self, candidate: usize, settled: &[usize], mid: usize) -> Option<bool> {
        let (file, pivot) = (&self.files[candidate], &self.files[settled[mid]]);

        strict::resolve(&self.own, file, pivot).or_else(|| self.bounds(candidate, settled).own.is_better_than(mid))
    }

    fn bounds(&mut self, candidate: usize, settled: &[usize]) -> &CandidateBounds {
        let is_fresh = matches!(&self.cached, Some((file, len, _)) if (*file, *len) == (candidate, settled.len()));

        if !is_fresh {
            self.cached = Some((candidate, settled.len(), self.measure(candidate, settled)));
        }

        &self.cached.as_ref().unwrap().2
    }

    fn measure(&self, candidate: usize, settled: &[usize]) -> CandidateBounds {
        let beaten: HashMap<usize, bool> = self.opponents[candidate].iter().copied().collect();
        let mut own = Bounds::default();
        let mut references = vec![Bounds::default(); self.ranks.len()];

        for (at, file) in settled.iter().enumerate() {
            if let Some(&is_candidate_better) = beaten.get(file) {
                own.add(at, is_candidate_better);
            }

            for (bounds, ranks) in references.iter_mut().zip(&self.ranks) {
                if let (Some(rank), Some(settled_rank)) = (ranks[candidate], ranks[*file]) {
                    bounds.add(at, rank < settled_rank);
                }
            }
        }

        CandidateBounds { own, references }
    }
}

fn indexes(files: &[String]) -> HashMap<&str, usize> {
    files
        .iter()
        .enumerate()
        .map(|(index, file)| (file.as_str(), index))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use crate::ranking::Vote;
    use crate::ranking::strict;
    use crate::ranking::transfer::{self, Knowledge, Transfer};

    fn files(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    fn numbered(numbers: impl IntoIterator<Item = usize>) -> Vec<String> {
        numbers.into_iter().map(|number| format!("{number:03}.jpg")).collect()
    }

    /// Same names on both sides.
    fn shared(source: &[String], target: &[String]) -> HashMap<String, String> {
        source
            .iter()
            .filter(|file| target.contains(file))
            .map(|file| (file.clone(), file.clone()))
            .collect()
    }

    fn known<'a>(files: &'a [String], votes: &'a [Vote]) -> Knowledge<'a> {
        Knowledge {
            files,
            votes,
            references: &[],
        }
    }

    /// A scrambled but reproducible "true" preference; higher is better.
    fn taste(file: &str) -> usize {
        file.trim_end_matches(".jpg").parse::<usize>().unwrap() * 7_919 % 1_009
    }

    /// Answers up to `limit` questions by taste, returning how many were asked.
    fn answer(files: &[String], votes: &mut Vec<Vote>, references: &[Vec<String>], limit: usize) -> usize {
        for asked in 0..limit {
            let order = transfer::sort(Knowledge {
                files,
                votes,
                references,
            });

            let Some((a, b)) = order.pending else {
                return asked;
            };

            let is_better = taste(&a) > taste(&b);
            votes.push(Vote::new(a, b, is_better));
        }

        limit
    }

    fn by_taste(files: &[String]) -> Vec<String> {
        let mut sorted = files.to_vec();
        sorted.sort_by_key(|file| std::cmp::Reverse(taste(file)));
        sorted
    }

    fn import(target: Knowledge, source: Knowledge) -> (Transfer, Vec<Vote>) {
        let order = transfer::sort(source).placed().to_vec();
        let transfer = transfer::plan(target, source, &order, &shared(source.files, target.files));
        let votes = transfer.votes.iter().chain(target.votes).cloned().collect();

        (transfer, votes)
    }

    #[test]
    fn a_subset_is_fully_placed_without_asking_anything() {
        let source = numbered(0..60);
        let mut source_votes = Vec::new();
        answer(&source, &mut source_votes, &[], usize::MAX);
        let target = numbered((0..60).step_by(3));

        let (transfer, votes) = import(known(&target, &[]), known(&source, &source_votes));

        // The written votes alone settle it, without the reference...
        let order = strict::sort(&transfer.files, &votes);
        assert_eq!(order.pending, None);
        assert_eq!(order.sorted, by_taste(&target));
        assert!(votes.iter().all(|vote| vote.is_imported));
    }

    #[test]
    fn a_superset_keeps_the_source_order_and_asks_only_about_new_files() {
        let source = numbered(10..42);
        let mut source_votes = Vec::new();
        answer(&source, &mut source_votes, &[], usize::MAX);
        let target = numbered(0..44);

        let (transfer, mut votes) = import(known(&target, &[]), known(&source, &source_votes));

        assert_eq!(transfer.files[..32], source);
        assert_eq!(votes.len(), source_votes.len());

        let asked = answer(&transfer.files, &mut votes, &[transfer.reference], usize::MAX);
        assert!(asked <= 12 * 6, "asked {asked}");
        assert_eq!(strict::sort(&transfer.files, &votes).sorted, by_taste(&target));
    }

    #[test]
    fn a_partly_sorted_source_stops_at_the_same_pending_pair() {
        let source = numbered(0..30);
        let mut source_votes = Vec::new();
        answer(&source, &mut source_votes, &[], 50);
        let source_order = strict::sort(&source, &source_votes);
        assert!(source_order.pending.is_some());

        let (transfer, votes) = import(known(&source, &[]), known(&source, &source_votes));

        assert_eq!(strict::sort(&transfer.files, &votes), source_order);
    }

    #[test]
    fn renamed_files_are_translated() {
        let source = files(&["a.jpg", "b.jpg"]);
        let source_votes = [Vote::new("b.jpg", "a.jpg", true)];
        let target = files(&["1_b.jpg", "2_a.jpg"]);
        let matches = HashMap::from([
            ("a.jpg".to_owned(), "2_a.jpg".to_owned()),
            ("b.jpg".to_owned(), "1_b.jpg".to_owned()),
        ]);

        let transfer = transfer::plan(
            known(&target, &[]),
            known(&source, &source_votes),
            &files(&["b.jpg", "a.jpg"]),
            &matches,
        );

        assert_eq!(transfer.votes, [Vote::new("1_b.jpg", "2_a.jpg", true).imported()]);
        assert_eq!(transfer.reference, files(&["1_b.jpg", "2_a.jpg"]));
    }

    #[test]
    fn an_existing_vote_beats_the_opposite_imported_one_in_either_direction() {
        let names = files(&["a.jpg", "b.jpg"]);

        for existing in [Vote::new("a.jpg", "b.jpg", true), Vote::new("b.jpg", "a.jpg", false)] {
            let existing = [existing];
            let (transfer, votes) = import(
                known(&names, &existing),
                known(&names, &[Vote::new("b.jpg", "a.jpg", true)]),
            );

            assert_eq!(transfer.votes, []);
            assert_eq!(transfer.conflicts, 1);
            assert_eq!(strict::sort(&transfer.files, &votes).sorted, names);
        }
    }

    #[test]
    fn an_imported_vote_cannot_contradict_the_existing_order_indirectly() {
        // Existing: a > b > c, with a and c never compared...
        let names = files(&["b.jpg", "a.jpg", "c.jpg"]);
        let existing = [Vote::new("a.jpg", "b.jpg", true), Vote::new("c.jpg", "b.jpg", false)];

        let (transfer, _) = import(
            known(&names, &existing),
            known(&names, &[Vote::new("c.jpg", "a.jpg", true)]),
        );

        assert_eq!(transfer.votes, []);
        assert_eq!(transfer.conflicts, 1);
    }

    #[test]
    fn an_imported_vote_cannot_contradict_a_half_placed_file() {
        // c > b is existing and b > d is confirmed, so c > d is implied while c still awaits a...
        let names = files(&["b.jpg", "a.jpg", "d.jpg", "c.jpg"]);
        let existing = [
            Vote::new("a.jpg", "b.jpg", true),
            Vote::new("d.jpg", "b.jpg", false),
            Vote::new("c.jpg", "b.jpg", true),
        ];

        let (transfer, _) = import(
            known(&names, &existing),
            known(&names, &[Vote::new("d.jpg", "c.jpg", true)]),
        );

        assert_eq!(transfer.votes, []);
        assert_eq!(transfer.conflicts, 1);
    }

    #[test]
    fn merging_a_disagreeing_source_leaves_the_confirmed_order_unchanged() {
        let names = numbered(0..40);
        let mut existing = Vec::new();
        answer(&names, &mut existing, &[], 60);
        let before = strict::sort(&names, &existing);

        // The source has exactly the opposite taste, in another discovery order...
        let source: Vec<String> = names.iter().rev().cloned().collect();
        let mut source_votes = Vec::new();
        answer(&source, &mut source_votes, &[], usize::MAX);
        for vote in &mut source_votes {
            vote.is_greater = !vote.is_greater;
        }

        let (transfer, votes) = import(known(&names, &existing), known(&source, &source_votes));
        let after = transfer::sort(Knowledge {
            files: &transfer.files,
            votes: &votes,
            references: std::slice::from_ref(&transfer.reference),
        });

        let kept: Vec<String> = after
            .sorted
            .iter()
            .filter(|file| before.placed().contains(file))
            .cloned()
            .collect();
        assert!(transfer.conflicts > 0);
        assert_eq!(kept, before.placed());
    }

    #[test]
    fn merging_around_private_files_asks_only_what_nobody_knows() {
        // 20 of the target's 30 placed files are its own; the source knows the other 110...
        let target = numbered(0..130);
        let source = numbered(20..130);
        let mut existing = Vec::new();
        while strict::sort(&target, &existing).placed < 30 {
            answer(&target, &mut existing, &[], 1);
        }
        let mut source_votes = Vec::new();
        answer(&source, &mut source_votes, &[], usize::MAX);

        let (transfer, mut votes) = import(known(&target, &existing), known(&source, &source_votes));
        let references = [transfer.reference.clone()];
        let asked = answer(&transfer.files, &mut votes, &references, usize::MAX);

        let order = transfer::sort(Knowledge {
            files: &transfer.files,
            votes: &votes,
            references: &references,
        });
        assert_eq!(order.sorted, by_taste(&target));
        assert!(asked < 150, "asked {asked}");
    }

    #[test]
    fn a_contradictory_refinement_vote_does_not_break_the_import() {
        let names = files(&["a.jpg", "b.jpg", "c.jpg"]);
        // Strictly b > a > c, then a refinement vote says c > b...
        let source_votes = [
            Vote::new("b.jpg", "a.jpg", true),
            Vote::new("c.jpg", "a.jpg", false),
            Vote::new("c.jpg", "b.jpg", true),
        ];

        let (transfer, votes) = import(known(&names, &[]), known(&names, &source_votes));

        assert_eq!(votes.len(), 3);
        assert_eq!(
            strict::sort(&transfer.files, &votes),
            strict::sort(&names, &source_votes)
        );
    }

    #[test]
    fn an_earlier_import_wins_over_a_later_one() {
        let names = files(&["a.jpg", "b.jpg", "c.jpg"]);
        let references = [files(&["a.jpg", "b.jpg", "c.jpg"]), files(&["c.jpg", "b.jpg", "a.jpg"])];

        let order = transfer::sort(Knowledge {
            files: &names,
            votes: &[],
            references: &references,
        });

        assert_eq!(order.sorted, names);
        assert_eq!(order.pending, None);
    }

    #[test]
    fn only_files_with_votes_count_as_rated() {
        let names = files(&["a.jpg", "b.jpg", "c.jpg"]);

        assert_eq!(
            transfer::rated(&names, &[Vote::new("c.jpg", "a.jpg", true)]),
            files(&["c.jpg", "a.jpg"])
        );
    }

    #[test]
    fn large_folders_stay_fast_enough_to_sort_on_every_request() {
        let names = numbered(0..3_000);
        let started = std::time::Instant::now();

        let order = transfer::sort(Knowledge {
            files: &names,
            votes: &[],
            references: std::slice::from_ref(&names),
        });

        assert_eq!(order.sorted, names);
        assert!(started.elapsed().as_secs() < 5, "took {:?}", started.elapsed());
    }
}
