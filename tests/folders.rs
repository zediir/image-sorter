mod support;

use app::models::ImageFolder;
use laravel::model::create;
use laravel::testing::prelude::*;
use support::TempDir;

#[laravel::test]
async fn the_index_lists_registered_folders(app: Application) -> laravel::Result<()> {
    let dir = TempDir::new("image-sorter-test");
    create!(ImageFolder {
        path: dir.path_str(),
        label: "wallpapers"
    })
    .await?;

    app.get("/").await.assert_ok().assert_see("folder-picker");

    Ok(())
}

#[laravel::test]
async fn a_valid_directory_can_be_registered(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    let label = dir.path().file_name().unwrap().to_str().unwrap().to_owned();

    app.post("/folders")
        .json(json!({ "path": dir.path_str() }))
        .await
        .assert_ok()
        .assert_json(json!({ "path": dir.path_str(), "label": label }));

    app.assert_database_has("image_folders", json!({ "path": dir.path_str(), "label": label }))
        .await;
}

#[laravel::test]
async fn equivalent_spellings_of_a_path_register_the_same_folder(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    let messy = format!("{}{}", dir.path_str().replace('\\', "/"), "/");

    app.post("/folders")
        .json(json!({ "path": messy }))
        .await
        .assert_ok()
        .assert_json(json!({ "path": dir.path_str() }));
}

#[laravel::test]
async fn a_path_that_does_not_exist_is_rejected(app: Application) {
    let dir = TempDir::missing("image-sorter-test");

    app.post("/folders")
        .json(json!({ "path": dir.path_str() }))
        .await
        .assert_status(422)
        .assert_invalid(&["path"]);

    app.assert_database_count("image_folders", 0).await;
}

#[laravel::test]
async fn a_path_to_a_file_is_rejected(app: Application) {
    let dir = TempDir::new("image-sorter-test");
    std::fs::write(dir.join("not-a-folder.txt"), "hello").unwrap();

    app.post("/folders")
        .json(json!({ "path": dir.join("not-a-folder.txt") }))
        .await
        .assert_status(422);

    app.assert_database_count("image_folders", 0).await;
}

#[laravel::test]
async fn a_path_is_required(app: Application) {
    app.post("/folders")
        .json(json!({}))
        .await
        .assert_status(422)
        .assert_invalid(&["path"]);
}

#[laravel::test]
async fn registering_a_folder_twice_reuses_it(app: Application) {
    let dir = TempDir::new("image-sorter-test");

    let first = app
        .post("/folders")
        .json(json!({ "path": dir.path_str() }))
        .await
        .json();
    let second = app
        .post("/folders")
        .json(json!({ "path": dir.path_str() }))
        .await
        .json();

    assert_eq!(first["id"], second["id"]);
    app.assert_database_count("image_folders", 1).await;
}
