use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::ranking::Vote;

const BASE_RATING: f64 = 1500.0;
const K_FACTOR: f64 = 32.0;

/// Every file starts at 1500 and every vote is replayed, oldest first, as a match. Tolerates
/// intransitive votes and always gives a complete ranking. Votes naming a file that's no longer
/// present are skipped.
pub fn ratings(files: &[String], votes: &[Vote]) -> HashMap<String, f64> {
    let mut ratings: HashMap<String, f64> = files.iter().map(|file| (file.clone(), BASE_RATING)).collect();

    for vote in votes {
        let (Some(&rating1), Some(&rating2)) = (ratings.get(&vote.filename1), ratings.get(&vote.filename2)) else {
            continue;
        };

        let (winner, loser, winner_rating, loser_rating) = if vote.is_greater {
            (&vote.filename1, &vote.filename2, rating1, rating2)
        } else {
            (&vote.filename2, &vote.filename1, rating2, rating1)
        };

        let expected_winner = 1.0 / (1.0 + 10f64.powf((loser_rating - winner_rating) / 400.0));
        let delta = K_FACTOR * (1.0 - expected_winner);

        *ratings.get_mut(winner).unwrap() += delta;
        *ratings.get_mut(loser).unwrap() -= delta;
    }

    ratings
}

/// Files by rating, highest first; ties (including untouched files) break on filename.
pub fn rank(ratings: &HashMap<String, f64>) -> Vec<String> {
    let mut ranked: Vec<String> = ratings.keys().cloned().collect();

    ranked.sort_by(|a, b| {
        ratings[b]
            .partial_cmp(&ratings[a])
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.cmp(b))
    });

    ranked
}

/// The two files adjacent in `rank()`'s order with the smallest rating gap that haven't been
/// voted on directly in either direction: the pair Elo is least confident about. The minimum gap
/// in a sorted list is always between neighbors, so scanning neighbors is enough. Skipping a voted
/// pair keeps searching for the smallest remaining gap rather than settling for the next pair.
pub fn next_refinement_pair(ratings: &HashMap<String, f64>, votes: &[Vote]) -> Option<(String, String)> {
    let ranked = rank(ratings);

    let directly_voted: HashSet<(&str, &str)> = votes
        .iter()
        .map(|vote| (vote.filename1.as_str(), vote.filename2.as_str()))
        .collect();

    let mut best: Option<(&String, &String, f64)> = None;

    for pair in ranked.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);

        if directly_voted.contains(&(a.as_str(), b.as_str())) || directly_voted.contains(&(b.as_str(), a.as_str())) {
            continue;
        }

        let gap = (ratings[a] - ratings[b]).abs();

        if best.is_none_or(|(_, _, best_gap)| gap < best_gap) {
            best = Some((a, b, gap));
        }
    }

    best.map(|(a, b, _)| (a.clone(), b.clone()))
}

#[cfg(test)]
mod tests {
    use crate::ranking::{Vote, elo};

    fn files(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    fn rank(names: &[&str], votes: &[Vote]) -> Vec<String> {
        elo::rank(&elo::ratings(&files(names), votes))
    }

    fn refinement_pair(names: &[&str], votes: &[Vote]) -> Option<(String, String)> {
        elo::next_refinement_pair(&elo::ratings(&files(names), votes), votes)
    }

    fn pair(a: &str, b: &str) -> Option<(String, String)> {
        Some((a.to_owned(), b.to_owned()))
    }

    #[test]
    fn unvoted_files_tie_at_the_base_rating_and_break_on_filename() {
        assert_eq!(
            rank(&["b.jpg", "a.jpg", "c.jpg"], &[]),
            files(&["a.jpg", "b.jpg", "c.jpg"])
        );
    }

    #[test]
    fn a_single_vote_ranks_the_winner_above_the_loser() {
        assert_eq!(
            rank(&["a.jpg", "b.jpg"], &[Vote::new("a.jpg", "b.jpg", true)]),
            files(&["a.jpg", "b.jpg"])
        );
    }

    #[test]
    fn a_vote_stored_in_reverse_ranks_correctly() {
        assert_eq!(
            rank(&["a.jpg", "b.jpg"], &[Vote::new("b.jpg", "a.jpg", true)]),
            files(&["b.jpg", "a.jpg"])
        );
    }

    #[test]
    fn an_intransitive_cycle_still_ranks_deterministically() {
        let votes = [
            Vote::new("a.jpg", "b.jpg", true),
            Vote::new("b.jpg", "c.jpg", true),
            Vote::new("c.jpg", "a.jpg", true),
        ];

        let first = rank(&["a.jpg", "b.jpg", "c.jpg"], &votes);

        let mut names = first.clone();
        names.sort();

        assert_eq!(names, files(&["a.jpg", "b.jpg", "c.jpg"]));
        assert_eq!(first, rank(&["a.jpg", "b.jpg", "c.jpg"], &votes));
    }

    #[test]
    fn votes_naming_a_missing_file_are_ignored() {
        assert_eq!(
            rank(&["a.jpg", "b.jpg"], &[Vote::new("a.jpg", "deleted.jpg", true)]),
            files(&["a.jpg", "b.jpg"])
        );
    }

    #[test]
    fn more_wins_beats_fewer_wins() {
        let votes = [Vote::new("a.jpg", "b.jpg", true), Vote::new("a.jpg", "c.jpg", true)];

        assert_eq!(rank(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"], &votes)[0], "a.jpg");
    }

    #[test]
    fn there_is_no_refinement_pair_with_fewer_than_two_files() {
        assert_eq!(refinement_pair(&["a.jpg"], &[]), None);
    }

    #[test]
    fn the_refinement_pair_starts_with_untouched_neighbors() {
        assert_eq!(
            refinement_pair(&["a.jpg", "b.jpg", "c.jpg"], &[]),
            pair("a.jpg", "b.jpg")
        );
    }

    #[test]
    fn the_refinement_pair_skips_voted_pairs_and_finds_the_smallest_remaining_gap() {
        // Ratings: a=1516, b=1500.74, d=1500, c=1483.26. a/b has the smallest gap but was voted on,
        // and d/c is unvoted but wider than b/d...
        let votes = [Vote::new("a.jpg", "b.jpg", true), Vote::new("b.jpg", "c.jpg", true)];

        assert_eq!(
            refinement_pair(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"], &votes),
            pair("b.jpg", "d.jpg")
        );
    }

    #[test]
    fn the_refinement_pair_skips_voted_pairs_in_either_direction() {
        let votes = [Vote::new("b.jpg", "a.jpg", false), Vote::new("b.jpg", "c.jpg", true)];

        assert_eq!(
            refinement_pair(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"], &votes),
            pair("b.jpg", "d.jpg")
        );
    }

    #[test]
    fn there_is_no_refinement_pair_once_every_neighbor_was_voted_on() {
        let votes = [Vote::new("a.jpg", "b.jpg", true), Vote::new("b.jpg", "c.jpg", true)];

        assert_eq!(refinement_pair(&["a.jpg", "b.jpg", "c.jpg"], &votes), None);
    }
}
