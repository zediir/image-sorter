mod support;

use app::models::{ImageFolder, SortOrder};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;
use support::{TempDir, fully_sort, make_folder, page_state, pending_pair, store_vote, vote, vote_count};

fn put_distinct(dir: &TempDir, names: &[&str]) {
    for name in names {
        std::fs::write(dir.join(name), format!("pixels of {name}")).unwrap();
    }
}

async fn import(app: &Application, target: &ImageFolder, source: &ImageFolder, merge: bool) -> TestResponse {
    app.post(format!("/folders/{}/order-imports", target.id))
        .json(json!({ "source_folder_id": source.id, "merge": merge }))
        .await
}

fn body(response: &TestResponse) -> Value {
    serde_json::from_str(&response.text()).unwrap()
}

async fn preview(app: &Application, target: &ImageFolder, source: &ImageFolder) -> Value {
    let response = app
        .get(format!("/folders/{}/order-imports/{}", target.id, source.id))
        .await;
    response.assert_ok();

    body(&response)
}

#[laravel::test]
async fn a_superset_takes_over_the_order_and_asks_only_about_new_images(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    put_distinct(&source_dir, &["b.jpg", "c.jpg", "d.jpg"]);
    put_distinct(&target_dir, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);
    fully_sort(&app, &source).await;

    // Viewing the target first records an alphabetical discovery order, which the import replaces...
    page_state(&app, &target).await;
    let response = import(&app, &target, &source, false).await;
    response.assert_ok();

    let state = body(&response);
    assert_eq!(state["placedFilenames"], json!(["b.jpg", "c.jpg", "d.jpg"]));
    assert_eq!(state["file1"], "a.jpg");
    assert_eq!(state["import"]["matched"], 3);
    assert_eq!(state["import"]["conflicts"], 0);
}

#[laravel::test]
async fn a_renamed_copy_top_subset_is_matched_by_content(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::missing("import-dst"));
    put_distinct(&source_dir, &["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]);
    let source = make_folder(&source_dir).await;
    fully_sort(&app, &source).await;
    app.command_args([
        "images:copy-top",
        "3",
        &source_dir.path_str(),
        &target_dir.path_str(),
        "--order=strict",
    ])
    .await
    .assert_successful();
    let target = make_folder(&target_dir).await;

    let found = preview(&app, &target, &source).await;
    assert_eq!(found["matched"], 3);
    assert_eq!(found["renamed"], 3);

    let response = import(&app, &target, &source, false).await;
    response.assert_ok();

    let state = body(&response);
    assert_eq!(state["exitSorting"], false);
    assert_eq!(state["sorted"], json!(["1_a.jpg", "2_b.jpg", "3_c.jpg"]));
}

#[laravel::test]
async fn a_folder_with_votes_is_left_alone_until_merging_is_agreed(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    put_distinct(&source_dir, &["a.jpg", "b.jpg", "c.jpg"]);
    put_distinct(&target_dir, &["a.jpg", "b.jpg", "c.jpg"]);
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);
    fully_sort(&app, &source).await;
    let own_vote = store_vote(&target, "b.jpg", "a.jpg", true).await;
    let before = page_state(&app, &target).await;

    let refused = import(&app, &target, &source, false).await;
    refused.assert_status(409);
    assert_eq!(body(&refused)["needsMerge"], true);
    assert_eq!(body(&refused)["preview"]["matched"], 3);
    assert_eq!(vote_count(&target).await, 1);
    let unchanged = page_state(&app, &target).await;
    assert_eq!(unchanged["sorted"], before["sorted"]);
    assert_eq!(unchanged["file1"], before["file1"]);

    let merged = import(&app, &target, &source, true).await;
    merged.assert_ok();

    // The source says a > b; the existing b > a wins, and c still lands last...
    let state = body(&merged);
    assert_eq!(state["sorted"], json!(["b.jpg", "a.jpg", "c.jpg"]));
    assert_eq!(state["exitSorting"], false);
    assert_eq!(state["import"]["conflicts"], 1);

    let kept = SortOrder::find(own_vote.id).await.unwrap().unwrap();
    assert!(kept.is_greater && !kept.is_imported);
    assert_eq!(kept.created_at, own_vote.created_at);
    assert_eq!(target.votes().await.unwrap().last().unwrap().filename1, "b.jpg");
}

#[laravel::test]
async fn cancelling_never_removes_an_imported_vote(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    put_distinct(&source_dir, &["a.jpg", "b.jpg"]);
    put_distinct(&target_dir, &["a.jpg", "b.jpg", "z.jpg"]);
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);
    fully_sort(&app, &source).await;
    import(&app, &target, &source, false).await.assert_ok();
    let imported = vote_count(&target).await;

    let state = page_state(&app, &target).await;
    let (file1, file2) = pending_pair(&state);
    vote(&app, &target, &file1, &file2, false).await.assert_ok();
    assert_eq!(vote_count(&target).await, imported + 1);

    for _ in 0..2 {
        app.post(format!("/folders/{}/cancel", target.id)).await.assert_ok();
        assert_eq!(vote_count(&target).await, imported);
    }
}

#[laravel::test]
async fn a_shared_filename_with_different_content_is_a_different_image(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    put_distinct(&source_dir, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    put_distinct(&target_dir, &["a.jpg", "b.jpg"]);
    // c differs at the same size; d is really the source's c under another name...
    std::fs::write(target_dir.join("c.jpg"), "PIXELS OF c.jpg").unwrap();
    std::fs::write(target_dir.join("d.jpg"), "pixels of c.jpg").unwrap();
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);
    fully_sort(&app, &source).await;

    let found = preview(&app, &target, &source).await;
    assert_eq!(found["matched"], 3);
    assert_eq!(found["renamed"], 1);
    assert_eq!(found["different"], 1);

    let state = body(&import(&app, &target, &source, false).await);
    assert_eq!(state["placedFilenames"], json!(["a.jpg", "b.jpg", "d.jpg"]));
    assert_eq!(state["file1"], "c.jpg");
}

#[laravel::test]
async fn progress_is_null_when_nothing_is_being_compared(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    put_distinct(&source_dir, &["a.jpg", "b.jpg"]);
    put_distinct(&target_dir, &["a.jpg", "b.jpg"]);
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);
    preview(&app, &target, &source).await;

    let response = app
        .get(format!("/folders/{}/order-imports/{}/progress", target.id, source.id))
        .await;

    response.assert_ok();
    assert_eq!(body(&response), json!({ "percent": null }));
}

#[laravel::test]
async fn an_image_edited_after_the_preview_no_longer_matches(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    put_distinct(&source_dir, &["a.jpg", "b.jpg"]);
    put_distinct(&target_dir, &["a.jpg", "b.jpg"]);
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);
    assert_eq!(preview(&app, &target, &source).await["matched"], 2);

    // Same length on purpose, so only the modification time gives it away...
    let edited = target_dir.join("b.jpg");
    std::fs::write(&edited, "PIXELS OF b.jpg").unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(&edited)
        .unwrap()
        .set_modified(later)
        .unwrap();

    let found = preview(&app, &target, &source).await;
    assert_eq!(found["matched"], 1);
    assert_eq!(found["different"], 1);
}

#[laravel::test]
async fn copies_of_the_same_image_are_reported_rather_than_guessed(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    source_dir.put_images(&["a.jpg", "b.jpg"]);
    target_dir.put_images(&["renamed.jpg"]);
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);

    let found = preview(&app, &target, &source).await;

    assert_eq!(found["matched"], 0);
    assert_eq!(found["ambiguous"], 1);
}

#[laravel::test]
async fn unusable_sources_are_refused(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    put_distinct(&source_dir, &["a.jpg", "b.jpg"]);
    put_distinct(&target_dir, &["a.jpg", "b.jpg"]);
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);

    // Itself, a folder without votes, and one that doesn't exist...
    import(&app, &target, &target, false).await.assert_status(422);
    import(&app, &target, &source, false).await.assert_status(422);
    app.post(format!("/folders/{}/order-imports", target.id))
        .json(json!({ "source_folder_id": 999_999 }))
        .await
        .assert_status(422);
    app.get(format!("/folders/{}/order-imports/999999", target.id))
        .await
        .assert_status(404);
}

#[laravel::test]
async fn the_source_list_leaves_out_the_folder_itself(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);

    let response = app.get(format!("/folders/{}/order-imports", target.id)).await;
    response.assert_ok();

    let ids: Vec<i64> = body(&response)
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [source.id]);
}

#[laravel::test]
async fn the_command_asks_before_merging(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    put_distinct(&source_dir, &["a.jpg", "b.jpg", "c.jpg"]);
    put_distinct(&target_dir, &["a.jpg", "b.jpg", "c.jpg"]);
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);
    fully_sort(&app, &source).await;
    store_vote(&target, "b.jpg", "a.jpg", true).await;
    let question = "Merge the orders? Existing votes win any conflict.";
    let args = [
        "images:apply-order".to_owned(),
        source_dir.path_str(),
        target_dir.path_str(),
    ];

    app.command_args(args.clone())
        .expects_confirmation(question, false)
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Nothing was changed");
    assert_eq!(vote_count(&target).await, 1);

    app.command_args(args)
        .expects_confirmation(question, true)
        .await
        .assert_successful()
        .assert_error_output_contains("1 conflicting vote(s)");
    assert_eq!(page_state(&app, &target).await["exitSorting"], false);
}

#[laravel::test]
async fn the_command_registers_the_target_and_can_use_the_rating_order(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    put_distinct(&source_dir, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    put_distinct(&target_dir, &["a.jpg", "d.jpg"]);
    let source = make_folder(&source_dir).await;
    // Only a and b are placed, but the ratings already put d above a...
    store_vote(&source, "b.jpg", "a.jpg", true).await;
    store_vote(&source, "d.jpg", "b.jpg", true).await;

    app.command_args([
        "images:apply-order",
        &source_dir.path_str(),
        &target_dir.path_str(),
        "--order=rating",
    ])
    .await
    .assert_successful();

    let target = ImageFolder::find_by_path(&target_dir.path_str())
        .await
        .unwrap()
        .unwrap();
    let state = page_state(&app, &target).await;
    assert_eq!(state["exitSorting"], false);
    assert_eq!(state["sorted"], json!(["d.jpg", "a.jpg"]));
}

#[laravel::test]
async fn the_command_refuses_bad_arguments(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    let args = |from: &TempDir, to: &TempDir, order: &str| {
        [
            "images:apply-order".to_owned(),
            from.path_str(),
            to.path_str(),
            format!("--order={order}"),
        ]
    };

    app.command_args(args(&source_dir, &target_dir, "bogus"))
        .await
        .assert_exit_code(1);
    app.command_args(args(&source_dir, &target_dir, "strict"))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("not been added");

    make_folder(&source_dir).await;
    app.command_args(args(&source_dir, &source_dir, "strict"))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("same folder");
}

#[laravel::test]
async fn imported_votes_are_left_out_of_the_vote_count(app: Application) {
    let (source_dir, target_dir) = (TempDir::new("import-src"), TempDir::new("import-dst"));
    put_distinct(&source_dir, &["a.jpg", "b.jpg", "c.jpg"]);
    put_distinct(&target_dir, &["a.jpg", "b.jpg", "c.jpg"]);
    let (source, target) = (make_folder(&source_dir).await, make_folder(&target_dir).await);
    fully_sort(&app, &source).await;
    store_vote(&target, "b.jpg", "a.jpg", true).await;

    let merged = import(&app, &target, &source, true).await;
    merged.assert_ok();

    assert!(vote_count(&target).await > 1);
    assert_eq!(body(&merged)["voteCount"], 1);
}
