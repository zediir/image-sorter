use app::ranking::{Vote, elo};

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
