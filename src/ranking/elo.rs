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
