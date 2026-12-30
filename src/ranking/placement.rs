//! Placing one image of the rating order again, when the user sees that it's in the wrong place.
//!
//! The old votes on such an image usually agree with each other, so more of them wouldn't help. It
//! gets a fixed number of new questions instead, and once those are answered, its older votes no longer
//! count for the rating order. The strict order still needs them, and ignores the new ones.

use std::collections::{HashMap, HashSet};

use crate::ranking::Vote;
use crate::ranking::estimate::{self, Likelihoods, STEPS};

/// Usually enough to end up within 4% of the right place, even from far away.
pub const QUESTIONS: usize = 10;

/// How far from its place the image probably is, as a share of the list.
const DOUBT: f32 = 0.15;

/// The votes that count for the rating order, in the same order.
pub fn current(votes: &[Vote]) -> Vec<&Vote> {
    let mut replacements: HashMap<&str, Vec<usize>> = HashMap::new();
    for (at, vote) in votes.iter().enumerate().filter(|(_, vote)| vote.is_replacement) {
        replacements.entry(&vote.filename1).or_default().push(at);
    }

    // Per image, where the last finished round of questions starts.
    let starts: HashMap<&str, usize> = replacements
        .into_iter()
        .filter_map(|(file, votes)| {
            let finished = votes.len() / QUESTIONS;
            (finished > 0).then(|| (file, votes[(finished - 1) * QUESTIONS]))
        })
        .collect();
    let is_replaced = |file: &str, at: usize| starts.get(file).is_some_and(|&start| at < start);

    votes
        .iter()
        .enumerate()
        .filter(|&(at, vote)| !is_replaced(&vote.filename1, at) && !is_replaced(&vote.filename2, at))
        .map(|(_, vote)| vote)
        .collect()
}

/// The answers so far in a round of questions that isn't finished.
pub fn answers<'a>(file: &str, votes: &'a [Vote]) -> Vec<&'a Vote> {
    let mut answers: Vec<&Vote> = votes
        .iter()
        .filter(|vote| vote.is_replacement && vote.filename1 == file)
        .collect();

    answers.split_off(answers.len() / QUESTIONS * QUESTIONS)
}

/// Whether there are enough images that this one was never compared with.
pub fn is_possible(file: &str, ranked: &[String], votes: &[Vote]) -> bool {
    let needed = QUESTIONS - answers(file, votes).len();

    ranked.iter().any(|ranked| ranked == file) && opponents(file, ranked, votes).count() >= needed
}

/// The image to compare `file` with next: the one nearest to the middle of where it can still be.
/// `ranked` is the rating order without the images that have no votes.
pub fn next_opponent(file: &str, ranked: &[String], votes: &[Vote]) -> Option<String> {
    let share = |rank: usize| (rank as f32 + 0.5) / ranked.len() as f32;
    let ranks: HashMap<&str, usize> = ranked
        .iter()
        .enumerate()
        .map(|(rank, file)| (file.as_str(), rank))
        .collect();
    let now = share(*ranks.get(file)?);

    let mut likelihoods: Likelihoods =
        std::array::from_fn(|step| (-(estimate::position(step) - now).abs() / DOUBT).exp() + 0.1);
    for vote in answers(file, votes) {
        // It can have been deleted since.
        let Some(&rank) = ranks.get(vote.filename2.as_str()) else {
            continue;
        };
        for (step, likelihood) in likelihoods.iter_mut().enumerate() {
            let chance = estimate::chance(estimate::position(step), share(rank));
            *likelihood *= if vote.is_greater { chance } else { 1.0 - chance };
        }
    }

    let half = likelihoods.iter().sum::<f32>() / 2.0;
    let mut sum = 0.0;
    let middle = likelihoods
        .iter()
        .position(|likelihood| {
            sum += likelihood;
            sum >= half
        })
        .unwrap_or(STEPS / 2);
    let middle = estimate::position(middle);

    opponents(file, ranked, votes)
        .min_by(|&a, &b| (share(a) - middle).abs().total_cmp(&(share(b) - middle).abs()))
        .map(|rank| ranked[rank].clone())
}

/// The ranks of the images that this one was never compared with.
fn opponents<'a>(file: &'a str, ranked: &'a [String], votes: &'a [Vote]) -> impl Iterator<Item = usize> + 'a {
    let met: HashSet<&str> = votes
        .iter()
        .filter_map(|vote| match (vote.filename1.as_str(), vote.filename2.as_str()) {
            (a, b) if a == file => Some(b),
            (a, b) if b == file => Some(a),
            _ => None,
        })
        .collect();

    (0..ranked.len()).filter(move |&rank| ranked[rank] != file && !met.contains(ranked[rank].as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replacement(file: &str, opponent: &str, is_better: bool) -> Vote {
        Vote {
            is_recheck: true,
            is_replacement: true,
            ..Vote::new(file, opponent, is_better)
        }
    }

    fn ranked() -> Vec<String> {
        (0..200).map(|rank| format!("{rank:03}")).collect()
    }

    /// Answers a whole round as if `file` belonged at `rank`.
    fn place(file: &str, rank: usize, votes: &mut Vec<Vote>) {
        for _ in 0..QUESTIONS {
            let opponent = next_opponent(file, &ranked(), votes).unwrap();
            let is_better = rank < opponent.parse().unwrap();
            votes.push(replacement(file, &opponent, is_better));
        }
    }

    #[test]
    fn old_votes_count_until_every_question_is_answered() {
        let old = [
            Vote::new("190", "020", false),
            Vote::new("030", "190", true),
            Vote::new("001", "002", true),
        ];
        let mut votes = old.to_vec();
        place("190", 100, &mut votes);

        assert_eq!(current(&votes[..votes.len() - 1]).len(), votes.len() - 1);

        let current = current(&votes);
        assert_eq!(current.len(), QUESTIONS + 1);
        assert_eq!(current[0], &old[2]);
    }

    #[test]
    fn placing_again_replaces_the_previous_time() {
        let mut votes = Vec::new();
        place("190", 100, &mut votes);
        place("190", 50, &mut votes);

        assert_eq!(current(&votes), votes[QUESTIONS..].iter().collect::<Vec<_>>());
    }

    #[test]
    fn the_questions_close_in_on_the_right_place() {
        for rank in [3, 60, 150] {
            let mut votes = Vec::new();
            place("190", rank, &mut votes);

            let last: usize = votes.last().unwrap().filename2.parse().unwrap();
            assert!(last.abs_diff(rank) < 25, "{last} for {rank}");
        }
    }

    #[test]
    fn no_question_is_asked_twice() {
        let ranked = ranked();
        let mut votes = vec![Vote::new("100", "190", true)];
        place("190", 100, &mut votes);

        let opponents: HashSet<&str> = votes[1..].iter().map(|vote| vote.filename2.as_str()).collect();
        assert_eq!(opponents.len(), QUESTIONS);
        assert!(!opponents.contains("100"));
        assert!(is_possible("190", &ranked, &votes));
        assert!(!is_possible("003", &ranked[..5], &[]));
    }
}
