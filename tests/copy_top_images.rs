mod support;

use app::ranking::strict;
use laravel::testing::prelude::*;
use support::{TempDir, make_folder, store_vote};

fn copy_top(count: &str, from: &TempDir, to: &TempDir, order: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "images:copy-top".to_owned(),
        count.to_owned(),
        from.path_str(),
        to.path_str(),
    ];

    if let Some(order) = order {
        args.push(format!("--order={order}"));
    }

    args
}

#[laravel::test]
async fn a_missing_source_directory_is_refused(app: Application) {
    let source = TempDir::missing("image-sorter-cmd-src");
    let destination = TempDir::missing("image-sorter-cmd-dst");

    app.command_args(copy_top("2", &source, &destination, None))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("does not exist");
}

#[laravel::test]
async fn an_unregistered_directory_is_refused(app: Application) {
    let source = TempDir::new("image-sorter-cmd-src");
    let destination = TempDir::missing("image-sorter-cmd-dst");
    source.put_images(&["a.jpg", "b.jpg"]);

    app.command_args(copy_top("2", &source, &destination, None))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("not been added");
}

#[laravel::test]
async fn a_folder_without_votes_is_refused(app: Application) {
    let source = TempDir::new("image-sorter-cmd-src");
    let destination = TempDir::missing("image-sorter-cmd-dst");
    source.put_images(&["a.jpg", "b.jpg"]);
    make_folder(&source).await;

    app.command_args(copy_top("2", &source, &destination, None))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("no comparisons recorded");

    assert!(!destination.path().exists());
}

#[laravel::test]
async fn a_non_positive_count_is_refused(app: Application) {
    let source = TempDir::new("image-sorter-cmd-src");
    let destination = TempDir::missing("image-sorter-cmd-dst");

    app.command_args(copy_top("0", &source, &destination, None))
        .await
        .assert_exit_code(1);
}

#[laravel::test]
async fn an_unknown_order_is_refused(app: Application) {
    let source = TempDir::new("image-sorter-cmd-src");
    let destination = TempDir::missing("image-sorter-cmd-dst");
    source.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&source).await;
    store_vote(&folder, "a.jpg", "b.jpg", true).await;

    app.command_args(copy_top("1", &source, &destination, Some("bogus")))
        .await
        .assert_exit_code(1);
}

#[laravel::test]
async fn the_top_images_by_rating_are_copied_into_a_new_directory(app: Application) {
    let source = TempDir::new("image-sorter-cmd-src");
    let destination = TempDir::missing("image-sorter-cmd-dst");
    source.put_images(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    let folder = make_folder(&source).await;

    // c > a > b > d
    store_vote(&folder, "a.jpg", "b.jpg", true).await;
    store_vote(&folder, "c.jpg", "b.jpg", true).await;
    store_vote(&folder, "c.jpg", "a.jpg", true).await;
    store_vote(&folder, "d.jpg", "b.jpg", false).await;

    app.command_args(copy_top("2", &source, &destination, None))
        .await
        .assert_successful();

    assert!(destination.join("1_c.jpg").exists());
    assert!(destination.join("2_a.jpg").exists());
    assert!(!destination.join("3_b.jpg").exists());
    assert_eq!(
        std::fs::read_to_string(destination.join("1_c.jpg")).unwrap(),
        "fake-image-bytes"
    );
}

#[laravel::test]
async fn the_top_images_by_strict_order_are_copied_on_request(app: Application) {
    let source = TempDir::new("image-sorter-cmd-src");
    let destination = TempDir::missing("image-sorter-cmd-dst");
    source.put_images(&["a.jpg", "b.jpg", "c.jpg"]);
    let folder = make_folder(&source).await;
    store_vote(&folder, "a.jpg", "b.jpg", true).await;
    store_vote(&folder, "c.jpg", "b.jpg", true).await;
    store_vote(&folder, "c.jpg", "a.jpg", true).await;

    app.command_args(copy_top("3", &source, &destination, Some("strict")))
        .await
        .assert_successful();

    assert!(destination.join("1_c.jpg").exists());
    assert!(destination.join("2_a.jpg").exists());
    assert!(destination.join("3_b.jpg").exists());
}

#[laravel::test]
async fn strict_order_past_the_confirmed_prefix_warns(app: Application) {
    let source = TempDir::new("image-sorter-cmd-src");
    let destination = TempDir::missing("image-sorter-cmd-dst");
    source.put_images(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    let folder = make_folder(&source).await;
    store_vote(&folder, "a.jpg", "b.jpg", true).await;

    app.command_args(copy_top("4", &source, &destination, Some("strict")))
        .await
        .assert_successful()
        .assert_error_output_contains("aren't reliably ordered yet");
}

#[laravel::test]
async fn a_count_larger_than_the_folder_copies_everything_and_warns(app: Application) {
    let source = TempDir::new("image-sorter-cmd-src");
    let destination = TempDir::missing("image-sorter-cmd-dst");
    source.put_images(&["a.jpg", "b.jpg"]);
    let folder = make_folder(&source).await;
    store_vote(&folder, "a.jpg", "b.jpg", true).await;

    app.command_args(copy_top("10", &source, &destination, None))
        .await
        .assert_successful()
        .assert_error_output_contains("Only 2 image(s) exist");

    assert!(destination.join("1_a.jpg").exists());
    assert!(destination.join("2_b.jpg").exists());
}

#[laravel::test]
async fn rank_prefixes_are_padded_to_a_consistent_width(app: Application) -> laravel::Result<()> {
    let source = TempDir::new("image-sorter-cmd-src");
    let destination = TempDir::missing("image-sorter-cmd-dst");
    let filenames: Vec<String> = (1..=11).map(|i| format!("img{i:02}.jpg")).collect();
    let names: Vec<&str> = filenames.iter().map(String::as_str).collect();
    source.put_images(&names);
    let folder = make_folder(&source).await;

    loop {
        let order = strict::sort(&folder.discovery_order(&filenames).await?, &folder.votes().await?);

        let Some((file1, file2)) = order.pending else {
            break;
        };

        store_vote(&folder, &file1, &file2, file1 < file2).await;
    }

    app.command_args(copy_top("11", &source, &destination, Some("strict")))
        .await
        .assert_successful();

    assert!(destination.join("01_img01.jpg").exists());
    assert!(destination.join("11_img11.jpg").exists());

    Ok(())
}
