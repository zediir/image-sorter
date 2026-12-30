//! Estimates every file's position from all votes at once, for the rating order, and picks the
//! questions that tell the most about files that may be far off.
//!
//! For each file it works out how likely every position is, given how likely the positions of its
//! opponents are. An answer that doesn't fit the others then counts for little, where the strict
//! order would have to take it at its word.

use std::collections::{HashMap, HashSet};

use rayon::prelude::*;

use crate::ranking::{Vote, placement};

/// The scale from best to worst, in steps.
pub(super) const STEPS: usize = 120;

/// How clear a difference has to be. Two files this far apart on the scale are a 73/27 choice. It's
/// what predicted held-out votes of a real folder best.
const BLUR: f32 = 0.05;

/// How often an answer is wrong however clear the difference. Set higher than it is in practice,
/// since a file with a wrong early answer otherwise never gets out of its place.
const SLIP: f32 = 0.03;

/// Fewer would leave some of the mistakes in the first guess.
const ROUNDS: usize = 60;

/// More than are asked before the next estimate replaces them.
const QUESTIONS: usize = 200;

/// How far from its opponent's position a file may be to still learn from the answer.
const NEARBY: usize = 80;

/// How far off counts as far, as a share of all files.
const FAR: f32 = 0.10;

/// How much each distance matters when choosing what to ask: the largest errors go first.
const WEIGHTS: [(f32, f32); 3] = [(FAR, 9.0), (0.05, 3.0), (0.03, 1.0)];

pub(super) type Likelihoods = [f32; STEPS];

#[derive(Clone, Debug, Default)]
pub struct Estimate {
    /// Every file, best first. Those without votes come last, by name.
    pub ranked: Vec<String>,
    /// What to ask next, most useful first. Only votes that no longer count can be on the same pair.
    pub questions: Vec<(String, String)>,
    /// About how many files are more than a tenth of the list away from where they belong.
    pub far_off: usize,
    /// How many votes this is based on.
    pub vote_count: usize,
}

/// `placed` is the strict order so far, best first: a good first guess, which the votes then correct.
/// The order of the votes makes no difference. Those naming a file that's gone are skipped.
pub fn estimate(files: &[String], votes: &[Vote], placed: &[String]) -> Estimate {
    let index: HashMap<&str, usize> = files.iter().enumerate().map(|(at, file)| (file.as_str(), at)).collect();
    let mut opponents: Vec<Vec<(usize, bool)>> = vec![Vec::new(); files.len()];

    for vote in placement::current(votes) {
        if let (Some(&a), Some(&b)) = (index.get(vote.filename1.as_str()), index.get(vote.filename2.as_str())) {
            opponents[a].push((b, vote.is_greater));
            opponents[b].push((a, !vote.is_greater));
        }
    }

    let mut guess = vec![[1.0 / STEPS as f32; STEPS]; files.len()];
    for (rank, file) in placed.iter().enumerate() {
        guess[index[file.as_str()]] = around((rank as f32 + 0.5) / placed.len() as f32);
    }
    let likelihoods = likelihoods(&opponents, guess);
    let score = |file: usize| -> f32 {
        if opponents[file].is_empty() {
            return f32::INFINITY;
        }
        likelihoods[file]
            .iter()
            .enumerate()
            .map(|(step, likelihood)| likelihood * position(step))
            .sum()
    };
    let mut ranked: Vec<(f32, usize)> = (0..files.len()).map(|file| (score(file), file)).collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| files[a.1].cmp(&files[b.1])));

    let voted: Vec<usize> = ranked
        .iter()
        .map(|&(_, file)| file)
        .filter(|&file| !opponents[file].is_empty())
        .collect();
    let is_off_by = |rank: usize, distance: f32| -> f32 {
        let expected = (rank as f32 + 0.5) / voted.len() as f32;

        likelihoods[voted[rank]]
            .iter()
            .enumerate()
            .filter(|&(step, _)| (position(step) - expected).abs() > distance)
            .map(|(_, likelihood)| likelihood)
            .sum()
    };
    let urgency: Vec<f32> = (0..voted.len())
        .map(|rank| {
            WEIGHTS
                .iter()
                .map(|&(distance, weight)| weight * is_off_by(rank, distance))
                .sum()
        })
        .collect();

    Estimate {
        questions: questions(&voted, &urgency, &opponents)
            .into_iter()
            .map(|(a, b)| (files[a].clone(), files[b].clone()))
            .collect(),
        far_off: (0..voted.len()).map(|rank| is_off_by(rank, FAR)).sum::<f32>().round() as usize,
        ranked: ranked.into_iter().map(|(_, file)| files[file].clone()).collect(),
        vote_count: votes.len(),
    }
}

pub(super) fn position(step: usize) -> f32 {
    (step as f32 + 0.5) / STEPS as f32
}

/// How likely a file at `own` is chosen over one at `opponent`.
pub(super) fn chance(own: f32, opponent: f32) -> f32 {
    SLIP + (1.0 - 2.0 * SLIP) / (1.0 + ((own - opponent) / BLUR).exp())
}

/// Likely near `expected`, but possible anywhere.
fn around(expected: f32) -> Likelihoods {
    normalized(std::array::from_fn(|step| {
        (-(position(step) - expected).abs() / BLUR).exp() + 0.02
    }))
}

/// Per file, how likely each position on the scale is, improved step by step from a first guess.
fn likelihoods(opponents: &[Vec<(usize, bool)>], mut current: Vec<Likelihoods>) -> Vec<Likelihoods> {
    let voted: Vec<usize> = (0..opponents.len())
        .filter(|&file| !opponents[file].is_empty())
        .collect();
    // By the opponent's position, then by the file's own.
    let chances: Vec<Likelihoods> = (0..STEPS)
        .map(|opponent| std::array::from_fn(|own| chance(position(own), position(opponent))))
        .collect();

    for _ in 0..ROUNDS {
        let logarithms: Vec<(Likelihoods, Likelihoods)> = current
            .par_iter()
            .map(|likelihoods| {
                let mut chance = [0.0; STEPS];
                for (likelihood, chances) in likelihoods.iter().zip(&chances) {
                    if *likelihood > 1e-7 {
                        add(&mut chance, chances, *likelihood);
                    }
                }
                (chance.map(f32::ln), chance.map(|chance| (1.0 - chance).ln()))
            })
            .collect();

        let mut next: Vec<Likelihoods> = voted
            .par_iter()
            .map(|&file| {
                let mut sum = [0.0; STEPS];
                for &(opponent, is_better) in &opponents[file] {
                    let (won, lost) = &logarithms[opponent];
                    add(&mut sum, if is_better { won } else { lost }, 1.0);
                }
                let highest = sum.iter().copied().fold(f32::MIN, f32::max);
                normalized(sum.map(|sum| (sum - highest).exp()))
            })
            .collect();
        spread(&mut next);

        // Only half a step at a time, or opponents keep pushing each other back and forth.
        for (&file, next) in voted.iter().zip(&next) {
            for (current, next) in current[file].iter_mut().zip(next) {
                *current = (*current + next) / 2.0;
            }
        }
    }

    current
}

/// Positions are ranks, so every part of the scale has to hold equally many files.
fn spread(likelihoods: &mut [Likelihoods]) {
    let share = likelihoods.len() as f32 / STEPS as f32;

    for _ in 0..3 {
        let mut crowd = [0.0; STEPS];
        for likelihoods in likelihoods.iter() {
            add(&mut crowd, likelihoods, 1.0);
        }
        for likelihoods in likelihoods.iter_mut() {
            for (likelihood, crowd) in likelihoods.iter_mut().zip(&crowd) {
                *likelihood *= share / crowd.max(1e-9);
            }
            *likelihoods = normalized(*likelihoods);
        }
    }
}

fn normalized(likelihoods: Likelihoods) -> Likelihoods {
    let sum: f32 = likelihoods.iter().sum();

    likelihoods.map(|likelihood| likelihood / sum)
}

fn add(sum: &mut Likelihoods, values: &Likelihoods, factor: f32) {
    for (sum, value) in sum.iter_mut().zip(values) {
        *sum += value * factor;
    }
}

/// Pairs each file, most urgent first, with the nearest one it hasn't met. Every file gets one
/// question before any gets a second. `ranked` is best first, and `urgency` is by rank.
fn questions(ranked: &[usize], urgency: &[f32], opponents: &[Vec<(usize, bool)>]) -> Vec<(usize, usize)> {
    let mut by_urgency: Vec<usize> = (0..ranked.len()).collect();
    by_urgency.sort_by(|&a, &b| urgency[b].total_cmp(&urgency[a]));

    let mut met: Vec<HashSet<usize>> = opponents
        .iter()
        .map(|opponents| opponents.iter().map(|&(opponent, _)| opponent).collect())
        .collect();
    let mut questions = Vec::new();

    loop {
        let before = questions.len();
        let mut is_used = vec![false; ranked.len()];

        for &rank in &by_urgency {
            if questions.len() == QUESTIONS {
                return questions;
            }
            if is_used[rank] {
                continue;
            }

            let file = ranked[rank];
            let nearest = (1..=NEARBY)
                .flat_map(|distance| {
                    let (above, below) = (rank.checked_sub(distance), Some(rank + distance));
                    // Always looking up first would favor better opponents.
                    if (rank + distance) % 2 == 0 {
                        [above, below]
                    } else {
                        [below, above]
                    }
                })
                .flatten()
                .find(|&other| other < ranked.len() && !is_used[other] && !met[file].contains(&ranked[other]));

            if let Some(other) = nearest {
                is_used[rank] = true;
                is_used[other] = true;
                met[file].insert(ranked[other]);
                met[ranked[other]].insert(file);
                questions.push((file, ranked[other]));
            }
        }

        if questions.len() == before {
            return questions;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ranking::strict;

    fn files(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    fn ranked(names: &[&str], votes: &[Vote]) -> Vec<String> {
        estimate(&files(names), votes, &[]).ranked
    }

    /// 100 files sorted without a mistake. The number in the name is the true rank.
    fn sorted() -> (Vec<String>, Vec<Vote>) {
        let files: Vec<String> = (0..100).map(|index| format!("{:02}", index * 37 % 100)).collect();
        let mut votes = Vec::new();
        while let Some((file1, file2)) = strict::sort(&files, &votes).pending {
            let is_better = file1 < file2;
            votes.push(Vote::new(file1, file2, is_better));
        }

        (files, votes)
    }

    #[test]
    fn files_without_votes_come_last_by_name() {
        assert_eq!(ranked(&["b", "a", "c"], &[]), ["a", "b", "c"]);
        assert_eq!(
            ranked(&["b", "a", "winner", "loser"], &[Vote::new("loser", "winner", false)]),
            ["winner", "loser", "a", "b"]
        );
    }

    #[test]
    fn votes_naming_a_missing_file_are_ignored() {
        assert_eq!(ranked(&["a", "b"], &[Vote::new("b", "deleted", true)]), ["a", "b"]);
    }

    fn estimate_after_sorting(files: &[String], votes: &[Vote]) -> Estimate {
        estimate(files, votes, strict::sort(files, votes).placed())
    }

    #[test]
    fn consistent_votes_give_nearly_the_exact_order() {
        let (files, votes) = sorted();
        let ranked = estimate_after_sorting(&files, &votes).ranked;

        let off: usize = ranked
            .iter()
            .enumerate()
            .map(|(rank, file)| file.parse::<usize>().unwrap().abs_diff(rank))
            .sum();
        assert!(off <= 3 * files.len(), "{off}");
    }

    /// All of a file's votes say it belongs near the top, except the one that decided its place.
    #[test]
    fn a_file_stuck_by_one_odd_answer_is_near_its_place() {
        let (mut files, _) = sorted();
        files.retain(|file| file != "05");
        files.push("05".to_owned());
        let mut votes = Vec::new();
        while let Some((file1, file2)) = strict::sort(&files, &votes).pending {
            let is_first_of_stuck = file1 == "05" && !votes.iter().any(|vote: &Vote| vote.filename1 == "05");
            let is_better = (file1 < file2) != is_first_of_stuck;
            votes.push(Vote {
                is_recheck: strict::sort(&files, &votes).is_recheck,
                ..Vote::new(file1, file2, is_better)
            });
        }
        // Without the checks, which would have found it as well.
        votes.retain(|vote| !vote.is_recheck);
        let strict = strict::sort(&files, &votes);
        assert!(strict.placed().iter().position(|file| file == "05").unwrap() > 40);

        let estimate = estimate(&files, &votes, strict.placed());
        let rank = estimate.ranked.iter().position(|file| file == "05").unwrap();
        assert!(rank < 40, "{rank}");
        let first = &estimate.questions[..5];
        assert!(first.iter().any(|(a, b)| a == "05" || b == "05"));
    }

    #[test]
    fn every_pair_is_asked_about_only_once() {
        let names = files(&["a", "b", "c", "d", "e"]);
        let votes = [
            Vote::new("a", "b", true),
            Vote::new("c", "b", false),
            Vote::new("c", "d", true),
            Vote::new("e", "d", false),
        ];

        let mut pairs: Vec<[String; 2]> = estimate(&names, &votes, &[])
            .questions
            .into_iter()
            .map(|(a, b)| if a < b { [a, b] } else { [b, a] })
            .collect();
        pairs.sort();

        assert_eq!(
            pairs,
            [["a", "c"], ["a", "d"], ["a", "e"], ["b", "d"], ["b", "e"], ["c", "e"]]
        );
    }
}
