#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use app::models::{ImageFolder, SortOrder};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

/// A real directory under the system temp dir, removed on drop. Folder listings read the real
/// filesystem, so tests need real files rather than a storage fake...
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Self {
        let dir = Self::unique_path(prefix);
        std::fs::create_dir_all(&dir).unwrap();

        Self {
            path: dunce::canonicalize(dir).unwrap(),
        }
    }

    /// A unique path that doesn't exist yet, still cleaned up on drop.
    pub fn missing(prefix: &str) -> Self {
        Self {
            path: Self::unique_path(prefix),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn path_str(&self) -> String {
        self.path.to_str().unwrap().to_owned()
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    pub fn put_images(&self, names: &[&str]) {
        for name in names {
            std::fs::write(self.join(name), "fake-image-bytes").unwrap();
        }
    }

    fn unique_path(prefix: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);

        let unique = format!(
            "{prefix}-{}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed),
            laravel::now().timestamp().as_nanosecond()
        );

        std::env::temp_dir().join(unique)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub async fn make_folder(dir: &TempDir) -> ImageFolder {
    create!(ImageFolder {
        path: dir.path_str(),
        label: "test"
    })
    .await
    .unwrap()
}

pub async fn store_vote(folder: &ImageFolder, filename1: &str, filename2: &str, is_greater: bool) -> SortOrder {
    create!(SortOrder {
        image_folder_id: folder.id,
        filename1,
        filename2,
        is_greater,
    })
    .await
    .unwrap()
}

/// The state embedded in the sort page, exactly as the frontend decodes it.
pub async fn page_state(app: &Application, folder: &ImageFolder) -> Value {
    let response = app.get(format!("/folders/{}", folder.id)).await;
    response.assert_ok();

    let html = response.text();
    let start = html.find("data-initial-state=\"").expect("no embedded state") + "data-initial-state=\"".len();
    let end = start + html[start..].find('"').unwrap();

    let encoded = html[start..end]
        .replace("&#x2f;", "/")
        .replace("&#x2F;", "/")
        .replace("&#47;", "/")
        .replace("&#x2b;", "+")
        .replace("&#43;", "+")
        .replace("&#x3d;", "=")
        .replace("&#61;", "=");

    serde_json::from_slice(&STANDARD.decode(encoded).unwrap()).unwrap()
}

pub fn pending_pair(state: &Value) -> (String, String) {
    (
        state["file1"].as_str().unwrap().to_owned(),
        state["file2"].as_str().unwrap().to_owned(),
    )
}

pub async fn vote(app: &Application, folder: &ImageFolder, file1: &str, file2: &str, is_greater: bool) -> TestResponse {
    app.post(format!("/folders/{}/sort-order", folder.id))
        .json(json!({ "file1": file1, "file2": file2, "isGreater": is_greater }))
        .await
}

/// Answers every strict-order question through the real HTTP flow, preferring string order.
pub async fn fully_sort(app: &Application, folder: &ImageFolder) {
    loop {
        let state = page_state(app, folder).await;

        if state["exitSorting"] == false {
            break;
        }

        let (file1, file2) = pending_pair(&state);
        vote(app, folder, &file1, &file2, file1 < file2).await.assert_ok();
    }
}

pub async fn vote_count(folder: &ImageFolder) -> u64 {
    SortOrder::query()
        .filter(SortOrder::image_folder_id.eq(folder.id))
        .count()
        .await
        .unwrap()
}
