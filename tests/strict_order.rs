use app::ranking::Vote;
use app::ranking::strict::{self, StrictOrder};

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
