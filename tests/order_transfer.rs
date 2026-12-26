use std::collections::HashMap;

use app::ranking::Vote;
use app::ranking::strict;
use app::ranking::transfer::{self, Knowledge, Transfer};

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
    while strict::sort(&target, &existing).placed_count() < 30 {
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
