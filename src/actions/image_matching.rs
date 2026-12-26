use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::SystemTime;

use laravel::task;

use crate::models::ImageFolder;

/// Which files of one folder are the same images as files in another.
#[derive(Clone, Debug, Default)]
pub struct Matches {
    /// Source filename to target filename.
    pub files: HashMap<String, String>,
    /// Matches whose filename differs between the folders.
    pub renamed: usize,
    /// Target files that share a filename with a source file but are a different picture.
    pub different: usize,
    /// Target files left unmatched because either folder holds several copies of that image.
    pub ambiguous: usize,
}

/// How much of the reading a comparison needs is done, in bytes. The total is 0 until it's known.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress {
    /// `None` until the total is known, or if there is nothing to read.
    pub fn percent(&self) -> Option<u64> {
        let done = self.done.load(Ordering::Relaxed);

        (done * 100)
            .checked_div(self.total.load(Ordering::Relaxed))
            .map(|percent| percent.min(100))
    }
}

/// Matches by content alone: a shared filename proves nothing (every camera has an `IMG_0001.jpg`),
/// and `images:copy-top` renames what it copies. Names only decide between identical copies. Only
/// files whose size occurs on both sides are ever read.
pub async fn between(
    source: &ImageFolder,
    source_files: &[String],
    target: &ImageFolder,
    target_files: &[String],
    progress: Arc<Progress>,
) -> laravel::Result<Matches> {
    let (source_dir, target_dir) = (PathBuf::from(&source.path), PathBuf::from(&target.path));
    let (source_files, target_files) = (source_files.to_vec(), target_files.to_vec());

    Ok(
        task::spawn_blocking(move || match_contents(&source_dir, &source_files, &target_dir, &target_files, &progress))
            .await?,
    )
}

fn match_contents(
    source_dir: &Path,
    source_files: &[String],
    target_dir: &Path,
    target_files: &[String],
    progress: &Progress,
) -> Matches {
    let source_sizes = by_size(source_dir, source_files);
    let mut target_sizes = by_size(target_dir, target_files);
    target_sizes.retain(|size, _| source_sizes.contains_key(size));

    let total = target_sizes
        .iter()
        .map(|(size, files)| size * (files.len() + source_sizes[size].len()) as u64)
        .sum();
    progress.total.store(total, Ordering::Relaxed);

    let mut matches = Matches::default();
    let mut same_images: HashSet<&str> = HashSet::new();

    for (size, target_group) in target_sizes {
        let source_hashes = by_hash(source_dir, &source_sizes[&size], size, progress);

        for (hash, target_copies) in by_hash(target_dir, &target_group, size, progress) {
            if let Some(source_copies) = source_hashes.get(&hash) {
                same_images.extend(&target_copies);
                pair_copies(&mut matches, source_copies, &target_copies);
            }
        }
    }

    let source_names: HashSet<&str> = source_files.iter().map(String::as_str).collect();

    matches.different = target_files
        .iter()
        .filter(|file| source_names.contains(file.as_str()) && !same_images.contains(file.as_str()))
        .count();

    matches
}

/// Pairs identical files by name, then whatever single file is left on each side.
fn pair_copies(matches: &mut Matches, source: &[&str], target: &[&str]) {
    let (same_name, source_rest): (Vec<&str>, Vec<&str>) = source.iter().partition(|file| target.contains(file));
    let target_rest: Vec<&str> = target.iter().filter(|file| !source.contains(file)).copied().collect();

    for file in same_name {
        matches.files.insert(file.to_owned(), file.to_owned());
    }

    if let ([source_file], [target_file]) = (source_rest.as_slice(), target_rest.as_slice()) {
        matches
            .files
            .insert((*source_file).to_owned(), (*target_file).to_owned());
        matches.renamed += 1;
    } else {
        matches.ambiguous += target_rest.len();
    }
}

fn by_size<'a>(dir: &Path, files: &'a [String]) -> HashMap<u64, Vec<&'a str>> {
    let mut sizes: HashMap<u64, Vec<&str>> = HashMap::new();

    for file in files {
        if let Ok(metadata) = dir.join(file).metadata() {
            sizes.entry(metadata.len()).or_default().push(file);
        }
    }

    sizes
}

/// A file that can't be read simply doesn't match anything...
fn by_hash<'a>(dir: &Path, files: &[&'a str], size: u64, progress: &Progress) -> HashMap<blake3::Hash, Vec<&'a str>> {
    let mut hashes: HashMap<blake3::Hash, Vec<&str>> = HashMap::new();

    for file in files {
        if let Ok(hash) = content_hash(&dir.join(file)) {
            hashes.entry(hash).or_default().push(file);
        }

        progress.done.fetch_add(size, Ordering::Relaxed);
    }

    hashes
}

/// Remembers hashes until a file changes, so the import doesn't re-read what its preview just read.
fn content_hash(path: &Path) -> io::Result<blake3::Hash> {
    type Fingerprint = (u64, SystemTime);
    static HASHES: LazyLock<Mutex<HashMap<PathBuf, (Fingerprint, blake3::Hash)>>> = LazyLock::new(Mutex::default);

    let metadata = path.metadata()?;
    let fingerprint = (metadata.len(), metadata.modified()?);

    let known = HASHES.lock().unwrap_or_else(PoisonError::into_inner).get(path).copied();

    if let Some((_, hash)) = known.filter(|(known_fingerprint, _)| *known_fingerprint == fingerprint) {
        return Ok(hash);
    }

    let hash = blake3::Hasher::new().update_reader(File::open(path)?)?.finalize();

    HASHES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(path.to_owned(), (fingerprint, hash));

    Ok(hash)
}
