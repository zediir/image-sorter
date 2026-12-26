//! Carrying one folder's order over to another folder that shares some of its images.
//!
//! The target's own votes always win, including what they imply about pairs nobody was asked
//! about. Imported votes answer next, then the imported orders ("references"), oldest first.

use std::collections::{HashMap, HashSet};

use crate::ranking::strict::{self, StrictOrder};
use crate::ranking::{Vote, elo};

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

    strict::sort_by(folder.files, |candidate, settled, mid| {
        answers.is_better(candidate, settled, mid)
    })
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
    let kept_prefix = match current.placed_count() {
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

    strict::sort_by(files, |candidate, settled, mid| {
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

        for vote in folder.votes.iter().filter(|vote| !vote.is_imported) {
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
            own: strict::by_pair(folder.votes.iter().filter(|vote| !vote.is_imported)),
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
