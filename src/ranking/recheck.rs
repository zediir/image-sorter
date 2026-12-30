//! Finds files that look stuck, and moves them once a few more comparisons agree.
//!
//! A binary insertion never questions an answer: one unlucky loss keeps a file below that pivot, even
//! if it then beats everything else it meets. A long run of the same answer right after the opposite
//! one is how that looks. Such a file is compared with others beyond that pivot.
//!
//! The insertion keeps using the uncorrected order for its pivots. Otherwise every move would change
//! the pivots of all later files, and the user would have to vote on those again.

use crate::ranking::Vote;
use crate::ranking::strict::{self, Insertions, Placement, StrictOrder};

/// How many equal answers in a row make a placement suspicious. By chance it's 1 in 64.
const SUSPICIOUS_RUN: usize = 6;

/// How far away the first comparison is, and how much further each next one is.
const REACH: usize = 4;

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    Up,
    Down,
}

/// How far a file moves, or the first file it has to be compared with to find out.
enum Outcome {
    Moves(usize),
    Needs(usize),
}

/// Turns the insertions into the final order. A check that isn't answered yet is asked before the
/// next insertion, and leaves its file where it was inserted.
pub fn correct(files: &[String], votes: &[Vote], insertions: Insertions) -> StrictOrder {
    let cast = strict::by_pair(votes.iter().filter(|vote| !vote.is_imported && !vote.is_recheck));
    let all = strict::by_pair(votes);

    let Insertions {
        placements,
        pending,
        mut comparisons,
        mut current_best_case,
    } = insertions;
    let placed = placements.len();
    let mut check = None;
    let mut inserted: Vec<usize> = Vec::new();
    let mut corrected: Vec<usize> = Vec::new();
    let mut has_moved = vec![false; placed];

    for (file, placement) in placements.iter().enumerate() {
        // Moved files are no guide to where this one goes.
        let next = inserted[placement.at..].iter().find(|&&other| !has_moved[other]);
        let mut at = next.map_or(corrected.len(), |next| {
            corrected.iter().position(|other| other == next).unwrap()
        });
        inserted.insert(placement.at, file);

        let was_asked = |pivot: usize| strict::resolve(&cast, &files[file], &files[pivot]).is_some();

        if let Some(direction) = suspicion(placement, was_asked) {
            let beyond: Vec<usize> = match direction {
                Direction::Up => corrected[..at].iter().rev().copied().collect(),
                Direction::Down => corrected[at..].to_vec(),
            };
            let outcome = search(&beyond, |other| {
                let is_better = strict::resolve(&all, &files[file], &files[other]);
                current_best_case += 1;
                comparisons += usize::from(is_better.is_some());

                is_better.map(|is_better| is_better == (direction == Direction::Up))
            });

            match outcome {
                Outcome::Moves(distance) => {
                    has_moved[file] = distance > 0;
                    at = match direction {
                        Direction::Up => at - distance,
                        Direction::Down => at + distance,
                    };
                }
                Outcome::Needs(other) => {
                    check.get_or_insert_with(|| (files[file].clone(), files[other].clone()));
                }
            }
        }

        corrected.insert(at, file);
    }

    StrictOrder {
        sorted: corrected
            .into_iter()
            .chain(placed..files.len())
            .map(|file| files[file].clone())
            .collect(),
        is_recheck: check.is_some(),
        pending: check.or(pending),
        placed,
        comparisons,
        current_best_case,
    }
}

/// Which way a file may have to move. Only answers given in this folder count: imported and
/// implied ones come from an order that is already settled.
fn suspicion(placement: &Placement, was_asked: impl Fn(usize) -> bool) -> Option<Direction> {
    let &(_, last) = placement.steps.last()?;
    let run = placement
        .steps
        .iter()
        .rev()
        .take_while(|&&(_, is_better)| is_better == last)
        .count();

    let is_suspicious = run >= SUSPICIOUS_RUN
        && run < placement.steps.len()
        && placement.steps[placement.steps.len() - run - 1..]
            .iter()
            .all(|&(pivot, _)| was_asked(pivot));

    is_suspicious.then_some(if last { Direction::Up } else { Direction::Down })
}

/// How many of the files `beyond`, nearest first, a file should pass. It has to pass the first two
/// it's compared with to move at all, so that a single answer can't undo another.
fn search(beyond: &[usize], mut passes: impl FnMut(usize) -> Option<bool>) -> Outcome {
    let mut passed = 0;
    let mut wins = 0;
    let mut reach = REACH;
    let mut end = beyond.len();

    while passed < end {
        let distance = reach.min(end);

        match passes(beyond[distance - 1]) {
            None => return Outcome::Needs(beyond[distance - 1]),
            Some(true) => {
                passed = distance;
                wins += 1;
                reach *= REACH;
            }
            Some(false) => {
                end = distance - 1;
                break;
            }
        }
    }

    if wins < 2 {
        return Outcome::Moves(0);
    }

    while passed < end {
        let distance = (passed + end).div_ceil(2);

        match passes(beyond[distance - 1]) {
            None => return Outcome::Needs(beyond[distance - 1]),
            Some(true) => passed = distance,
            Some(false) => end = distance - 1,
        }
    }

    Outcome::Moves(passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 200 files in a scrambled but fixed order. The number in the name is the true rank.
    fn files() -> Vec<String> {
        (0..200).map(|index| format!("{:03}", index * 77 % 200)).collect()
    }

    /// Votes on whatever is asked until nothing is left, with `is_better` as the user's taste.
    fn vote(files: &[String], votes: &mut Vec<Vote>, is_better: impl Fn(&str, &str) -> bool) -> StrictOrder {
        loop {
            let order = strict::sort(files, votes);
            let Some((file1, file2)) = order.pending.clone() else {
                return order;
            };
            let mut vote = Vote::new(&file1, &file2, is_better(&file1, &file2));
            vote.is_recheck = order.is_recheck;
            votes.push(vote);
        }
    }

    /// The last file loses (or wins) its first comparison by mistake.
    fn with_a_mistake_about(last: &str) -> (Vec<String>, Vec<Vote>) {
        let mut files = files();
        files.retain(|file| file != last);
        let mut votes = Vec::new();
        vote(&files, &mut votes, |a, b| a < b);
        files.push(last.to_owned());

        let (file, pivot) = strict::sort(&files, &votes).pending.unwrap();
        assert_eq!(file, last);
        let mistake = file > pivot;
        votes.push(Vote::new(file, pivot, mistake));

        (files, votes)
    }

    #[test]
    fn consistent_votes_give_the_exact_order() {
        let files = files();
        let order = vote(&files, &mut Vec::new(), |a, b| a < b);

        assert!(order.sorted.is_sorted());
        assert_eq!(order.placed(), order.sorted);
    }

    #[test]
    fn a_file_held_down_by_one_mistake_moves_up() {
        let (files, mut votes) = with_a_mistake_about("007");

        assert!(vote(&files, &mut votes, |a, b| a < b).sorted.is_sorted());
        assert!(votes.iter().any(|vote| vote.is_recheck));
    }

    #[test]
    fn a_file_held_up_by_one_mistake_moves_down() {
        let (files, mut votes) = with_a_mistake_about("190");

        assert!(vote(&files, &mut votes, |a, b| a < b).sorted.is_sorted());
    }

    #[test]
    fn a_check_leaves_everything_placed_and_asks_nothing_again() {
        let (mut files, mut votes) = with_a_mistake_about("007");
        while !strict::sort(&files, &votes).is_recheck {
            let (file1, file2) = strict::sort(&files, &votes).pending.unwrap();
            let is_better = file1 < file2;
            votes.push(Vote::new(file1, file2, is_better));
        }
        assert_eq!(strict::sort(&files, &votes).placed().len(), files.len());
        vote(&files, &mut votes, |a, b| a < b);

        files.push("0075".to_owned());
        let before = votes.len();
        let order = vote(&files, &mut votes, |a, b| a < b);

        assert!(votes[before..].iter().all(|vote| vote.filename1 == "0075"));
        assert!(order.sorted.is_sorted());
    }

    #[test]
    fn one_win_is_not_enough_to_move() {
        let beyond: Vec<usize> = (0..50).collect();

        assert!(matches!(search(&beyond, |other| Some(other < 10)), Outcome::Moves(0)));
        assert!(matches!(search(&beyond, |other| Some(other < 20)), Outcome::Moves(20)));
        assert!(matches!(search(&beyond, |_| Some(true)), Outcome::Moves(50)));
        assert!(matches!(search(&[], |_| Some(true)), Outcome::Moves(0)));
    }

    #[test]
    fn imported_votes_are_not_checked() {
        let (files, mut votes) = with_a_mistake_about("007");
        while let StrictOrder {
            pending: Some((file1, file2)),
            is_recheck: false,
            ..
        } = strict::sort(&files, &votes)
        {
            let is_better = file1 < file2;
            votes.push(Vote::new(file1, file2, is_better));
        }
        let votes: Vec<Vote> = votes.into_iter().map(Vote::imported).collect();

        assert_eq!(strict::sort(&files, &votes).pending, None);
    }
}
