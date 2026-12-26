mod support;

use app::models::{ImageFolder, SortOrder};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;
use support::{TempDir, fully_sort, make_folder, page_state, pending_pair, store_vote, vote, vote_count};

fn names(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap().to_owned())
        .collect()
}

fn sorted_names(value: &Value) -> Vec<String> {
    let mut names = names(value);
    names.sort();
    names
}

#[laravel::test]
async fn every_file_is_placed_once_fully_sorted(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg", "c.jpg"]);
    let folder = make_folder(&dir).await;
    store_vote(&folder, "a.jpg", "b.jpg", true).await;
    store_vote(&folder, "b.jpg", "c.jpg", true).await;

    let state = page_state(&app, &folder).await;

    assert_eq!(state["exitSorting"], false);
    assert_eq!(sorted_names(&state["placedFilenames"]), ["a.jpg", "b.jpg", "c.jpg"]);
}

#[laravel::test]
async fn placed_files_stop_before_the_pending_candidate(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg", "c.jpg"]);
    let folder = make_folder(&dir).await;
    store_vote(&folder, "a.jpg", "b.jpg", true).await;

    let state = page_state(&app, &folder).await;

    assert_eq!(state["exitSorting"], true);
    assert_eq!(state["file1"], "c.jpg");
    assert_eq!(names(&state["placedFilenames"]), ["a.jpg", "b.jpg"]);
}

#[laravel::test]
async fn only_the_first_file_is_placed_before_any_comparison(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&dir).await;

    let state = page_state(&app, &folder).await;

    assert_eq!(state["file1"], "b.jpg");
    assert_eq!(names(&state["placedFilenames"]), ["a.jpg"]);
}

#[laravel::test]
async fn the_sort_page_embeds_the_current_state(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&dir).await;

    app.get(format!("/folders/{}", folder.id))
        .await
        .assert_ok()
        .assert_see("id=\"app\"")
        .assert_see("csrf-token");

    let state = page_state(&app, &folder).await;
    let (file1, file2) = pending_pair(&state);

    assert_eq!(state["exitSorting"], true);
    assert_eq!(sorted_names(&json!([file1, file2])), ["a.jpg", "b.jpg"]);
    assert_eq!(sorted_names(&state["eloRanked"]), ["a.jpg", "b.jpg"]);
    assert_eq!(state["file1Url"], format!("/folders/{}/image/b.jpg", folder.id));
}

#[laravel::test]
async fn an_unknown_folder_is_not_found(app: Application) {
    app.get("/folders/999999").await.assert_not_found();
}

#[laravel::test]
async fn the_first_state_has_no_previous_sort_to_compare_against(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&dir).await;

    assert_eq!(page_state(&app, &folder).await["totalSorted"], 0);
}

#[laravel::test]
async fn a_vote_is_stored_and_the_new_state_returned(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&dir).await;
    let (file1, file2) = pending_pair(&page_state(&app, &folder).await);

    vote(&app, &folder, &file1, &file2, true)
        .await
        .assert_ok()
        .assert_json(json!({ "exitSorting": false }));

    app.assert_database_has(
        "sort_orders",
        json!({ "image_folder_id": folder.id, "filename1": file1, "filename2": file2, "is_greater": true }),
    )
    .await;
}

#[laravel::test]
async fn a_vote_for_the_second_image_is_stored_as_not_greater(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&dir).await;
    let (file1, file2) = pending_pair(&page_state(&app, &folder).await);

    vote(&app, &folder, &file1, &file2, false).await.assert_ok();

    app.assert_database_has(
        "sort_orders",
        json!({ "image_folder_id": folder.id, "filename1": file1, "filename2": file2, "is_greater": false }),
    )
    .await;
}

#[laravel::test]
async fn a_vote_needs_both_filenames_and_a_decision(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    let folder = make_folder(&dir).await;

    app.post(format!("/folders/{}/sort-order", folder.id))
        .json(json!({ "file1": "a.jpg" }))
        .await
        .assert_status(422)
        .assert_invalid(&["file2", "isGreater"]);

    assert_eq!(vote_count(&folder).await, 0);
}

#[laravel::test]
async fn a_vote_for_a_pair_that_is_not_pending_conflicts(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&dir).await;
    let (file1, file2) = pending_pair(&page_state(&app, &folder).await);

    vote(&app, &folder, &file2, &file1, true)
        .await
        .assert_status(409)
        .assert_json(json!({ "file1": file1, "file2": file2 }));

    assert_eq!(vote_count(&folder).await, 0);
}

#[laravel::test]
async fn a_revised_vote_replaces_the_old_one_with_a_newer_id(_app: Application) -> laravel::Result<()> {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&dir).await;
    let older = store_vote(&folder, "b.jpg", "a.jpg", true).await;

    folder.record_vote("b.jpg", "a.jpg", false).await?;

    let votes = SortOrder::query()
        .filter(SortOrder::image_folder_id.eq(folder.id))
        .get()
        .await?;

    assert_eq!(votes.len(), 1);
    assert!(!votes[0].is_greater);
    assert!(votes[0].id > older.id);

    Ok(())
}

#[laravel::test]
async fn refinement_waits_for_the_strict_order(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg", "c.jpg"]);
    let folder = make_folder(&dir).await;

    let state = page_state(&app, &folder).await;

    assert_eq!(state["exitSorting"], true);
    assert_eq!(state["refinementFile1"], Value::Null);
    assert_eq!(state["refinementFile2"], Value::Null);
}

#[laravel::test]
async fn refinement_is_offered_once_strict_sorting_is_complete(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]);
    let folder = make_folder(&dir).await;

    fully_sort(&app, &folder).await;
    let state = page_state(&app, &folder).await;

    assert_eq!(state["exitSorting"], false);
    assert!(state["refinementFile1"].is_string());
    assert!(state["refinementFile2"].is_string());
    assert!(state["refinementFile1Url"].is_string());
    assert!(state["refinementFile2Url"].is_string());
}

#[laravel::test]
async fn a_refinement_vote_is_stored(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]);
    let folder = make_folder(&dir).await;
    fully_sort(&app, &folder).await;
    let state = page_state(&app, &folder).await;
    let (file1, file2) = (state["refinementFile1"].clone(), state["refinementFile2"].clone());

    app.post(format!("/folders/{}/refine-order", folder.id))
        .json(json!({ "file1": file1, "file2": file2, "isGreater": true }))
        .await
        .assert_ok();

    app.assert_database_has(
        "sort_orders",
        json!({ "image_folder_id": folder.id, "filename1": file1, "filename2": file2, "is_greater": true }),
    )
    .await;
}

#[laravel::test]
async fn a_refinement_vote_for_another_pair_conflicts(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg", "c.jpg"]);
    let folder = make_folder(&dir).await;
    fully_sort(&app, &folder).await;

    app.post(format!("/folders/{}/refine-order", folder.id))
        .json(json!({ "file1": "a.jpg", "file2": "nonexistent.jpg", "isGreater": true }))
        .await
        .assert_status(409);

    assert_eq!(vote_count(&folder).await, 2);
}

#[laravel::test]
async fn a_refinement_vote_needs_both_filenames_and_a_decision(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    let folder = make_folder(&dir).await;

    app.post(format!("/folders/{}/refine-order", folder.id))
        .json(json!({ "file1": "a.jpg" }))
        .await
        .assert_status(422)
        .assert_invalid(&["file2", "isGreater"]);
}

#[laravel::test]
async fn refinement_eventually_runs_out_of_pairs(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg", "c.jpg"]);
    let folder = make_folder(&dir).await;
    fully_sort(&app, &folder).await;

    for _ in 0..10 {
        let state = page_state(&app, &folder).await;

        if state["refinementFile1"].is_null() {
            break;
        }

        app.post(format!("/folders/{}/refine-order", folder.id))
            .json(json!({ "file1": state["refinementFile1"], "file2": state["refinementFile2"], "isGreater": true }))
            .await
            .assert_ok();
    }

    assert!(page_state(&app, &folder).await["refinementFile1"].is_null());
}

#[laravel::test]
async fn duplicate_vote_pairs_are_rejected_by_the_database(_app: Application) {
    let dir = TempDir::new("image-sorter-test");
    let folder = make_folder(&dir).await;
    store_vote(&folder, "a.jpg", "b.jpg", true).await;

    let duplicate = create!(SortOrder {
        image_folder_id: folder.id,
        filename1: "a.jpg",
        filename2: "b.jpg",
        is_greater: false,
    })
    .await;

    assert!(duplicate.is_err());
}

#[laravel::test]
async fn the_same_pair_can_be_voted_on_in_different_folders(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    let other = TempDir::new("image-sorter-test");
    let folder = make_folder(&dir).await;
    let other_folder = make_folder(&other).await;

    store_vote(&folder, "a.jpg", "b.jpg", true).await;
    store_vote(&other_folder, "a.jpg", "b.jpg", false).await;

    app.assert_database_count("sort_orders", 2).await;
}

#[laravel::test]
async fn votes_from_another_folder_do_not_leak_in(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    let other = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&dir).await;
    let other_folder = make_folder(&other).await;
    store_vote(&other_folder, "a.jpg", "b.jpg", false).await;

    let state = page_state(&app, &folder).await;

    assert_eq!(pending_pair(&state), ("b.jpg".to_owned(), "a.jpg".to_owned()));
    assert_eq!(names(&state["eloRanked"]), ["a.jpg", "b.jpg"]);
}

#[laravel::test]
async fn cancelling_deletes_the_most_recent_vote(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    let folder = make_folder(&dir).await;
    let older = store_vote(&folder, "a.jpg", "b.jpg", true).await;
    let newest = store_vote(&folder, "b.jpg", "c.jpg", false).await;

    app.post(format!("/folders/{}/cancel", folder.id))
        .json(json!({}))
        .await
        .assert_ok();

    app.assert_database_missing("sort_orders", json!({ "id": newest.id }))
        .await;
    app.assert_database_has("sort_orders", json!({ "id": older.id })).await;
}

#[laravel::test]
async fn cancelling_only_touches_its_own_folder(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    let other = TempDir::new("image-sorter-test");
    let folder = make_folder(&dir).await;
    let other_folder = make_folder(&other).await;
    let untouched = store_vote(&other_folder, "a.jpg", "b.jpg", true).await;

    app.post(format!("/folders/{}/cancel", folder.id))
        .json(json!({}))
        .await
        .assert_ok();

    app.assert_database_has("sort_orders", json!({ "id": untouched.id }))
        .await;
}

#[laravel::test]
async fn cancelling_with_no_votes_does_nothing(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&dir).await;

    app.post(format!("/folders/{}/cancel", folder.id))
        .json(json!({}))
        .await
        .assert_ok();

    assert_eq!(vote_count(&folder).await, 0);
}

#[laravel::test]
async fn an_image_is_served_from_the_folders_real_path(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg"]);
    let folder = make_folder(&dir).await;

    app.get(format!("/folders/{}/image/a.jpg", folder.id))
        .await
        .assert_ok()
        .assert_see("fake-image-bytes");
}

#[laravel::test]
async fn an_image_with_spaces_and_unicode_in_its_name_is_served(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["my photo #1 ä.jpg", "b.jpg"]);
    let folder = make_folder(&dir).await;

    let state = page_state(&app, &folder).await;
    let url = names(&state["sortedUrls"])
        .into_iter()
        .find(|url| !url.ends_with("/b.jpg"))
        .unwrap();

    assert!(!url.contains(' ') && !url.contains('#'));
    app.get(&url).await.assert_ok();
}

#[laravel::test]
async fn a_missing_image_is_not_found(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    let folder = make_folder(&dir).await;

    app.get(format!("/folders/{}/image/missing.jpg", folder.id))
        .await
        .assert_not_found();
}

#[laravel::test]
async fn a_non_image_file_is_not_found(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    std::fs::write(dir.join("notes.txt"), "not an image").unwrap();
    let folder = make_folder(&dir).await;

    app.get(format!("/folders/{}/image/notes.txt", folder.id))
        .await
        .assert_not_found();
}

#[laravel::test]
async fn path_traversal_is_not_found(app: Application) {
    let parent = TempDir::new("image-sorter-test");
    std::fs::create_dir(parent.join("folder")).unwrap();
    std::fs::write(parent.join("secret.jpg"), "top secret bytes").unwrap();
    let folder = create!(ImageFolder {
        path: parent.join("folder").to_str().unwrap(),
        label: "folder",
    })
    .await
    .unwrap();

    for traversal in ["..%2Fsecret.jpg", "..%5Csecret.jpg", "%2E%2E%5Csecret.jpg"] {
        app.get(format!("/folders/{}/image/{traversal}", folder.id))
            .await
            .assert_not_found();
    }
}

#[laravel::test]
async fn a_new_file_does_not_disturb_an_already_sorted_folder(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg", "g.jpg", "h.jpg"]);
    let folder = make_folder(&dir).await;
    fully_sort(&app, &folder).await;

    dir.put_images(&["0.jpg"]);
    let state = page_state(&app, &folder).await;

    assert_eq!(pending_pair(&state), ("0.jpg".to_owned(), "e.jpg".to_owned()));
    assert_eq!(
        names(&state["sorted"]),
        [
            "a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg", "g.jpg", "h.jpg", "0.jpg"
        ]
    );

    let mut questions = 0;

    let state = loop {
        let state = page_state(&app, &folder).await;

        if state["exitSorting"] == false {
            break state;
        }

        let (file1, file2) = pending_pair(&state);
        assert!(file1 == "0.jpg" || file2 == "0.jpg");

        vote(&app, &folder, &file1, &file2, file1 == "0.jpg").await.assert_ok();
        questions += 1;
    };

    assert!(questions <= 4);
    assert_eq!(
        names(&state["sorted"]),
        [
            "0.jpg", "a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg", "g.jpg", "h.jpg"
        ]
    );
}

#[laravel::test]
async fn the_vote_count_follows_votes_and_cancels_but_not_conflicts(app: Application) {
    let (dir, other) = (TempDir::new("image-sorter-test"), TempDir::new("image-sorter-test"));
    dir.put_images(&["a.jpg", "b.jpg", "c.jpg"]);
    let (folder, other_folder) = (make_folder(&dir).await, make_folder(&other).await);
    store_vote(&other_folder, "a.jpg", "b.jpg", true).await;
    assert_eq!(page_state(&app, &folder).await["voteCount"], 0);

    vote(&app, &folder, "b.jpg", "a.jpg", false).await.assert_ok();
    vote(&app, &folder, "b.jpg", "a.jpg", false).await.assert_status(409);
    assert_eq!(page_state(&app, &folder).await["voteCount"], 1);

    app.post(format!("/folders/{}/cancel", folder.id)).await.assert_ok();
    assert_eq!(page_state(&app, &folder).await["voteCount"], 0);
}

#[laravel::test]
async fn a_refinement_vote_raises_the_vote_count(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    dir.put_images(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    let folder = make_folder(&dir).await;
    fully_sort(&app, &folder).await;

    let state = page_state(&app, &folder).await;
    let before = state["voteCount"].as_u64().unwrap();
    app.post(format!("/folders/{}/refine-order", folder.id))
        .json(json!({ "file1": state["refinementFile1"], "file2": state["refinementFile2"], "isGreater": true }))
        .await
        .assert_ok();

    assert_eq!(page_state(&app, &folder).await["voteCount"], before + 1);
}
