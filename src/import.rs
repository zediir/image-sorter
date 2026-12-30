//! Taking over another folder's order for the images both folders have.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use crate::image_matching::{self, Matches, Progress};
use crate::ranking::transfer;
use crate::session::Session;
use crate::store::{Folder, Store, list_images};

/// Which of the source's rankings fills in the pairs it never voted on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SourceOrder {
    /// Exact, but covers only the images the source has placed.
    Strict,
    /// Covers every image with a vote, as a best guess.
    Rating,
}

/// What two folders have in common.
pub struct Compared {
    pub matches: Matches,
    pub target_files: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub matched: usize,
    pub votes_added: usize,
    /// Source votes that lost to what this folder already said.
    pub conflicts: usize,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Imported(Summary),
    /// The target has votes and nobody agreed to merge: nothing was changed.
    NeedsMerge,
    /// The folders share too few images, or the source knows nothing about them.
    NothingToImport,
}

/// Compares the images of two folders on a thread of its own, since it may have to read them all.
pub struct Comparison {
    progress: Arc<Progress>,
    finished: Receiver<Result<Compared, String>>,
    result: Option<Result<Compared, String>>,
}

impl Comparison {
    pub fn start(source: &Folder, target: &Folder) -> Comparison {
        let progress = Arc::new(Progress::default());
        let (sender, finished) = channel();
        let (source, target) = (source.path.clone(), target.path.clone());

        std::thread::spawn({
            let progress = progress.clone();
            move || {
                let compared = compare(Path::new(&source), Path::new(&target), &progress);
                // Nobody is listening any more if the dialog was closed...
                let _ = sender.send(compared.map_err(|error| error.to_string()));
            }
        });

        Comparison {
            progress,
            finished,
            result: None,
        }
    }

    /// `None` while the comparison is still running.
    pub fn result(&mut self) -> Option<&Result<Compared, String>> {
        if self.result.is_none() {
            self.result = self.finished.try_recv().ok();
        }

        self.result.as_ref()
    }

    /// How much has been read, from 0 to 1, or `None` if that isn't known yet.
    pub fn progress(&self) -> Option<f32> {
        self.progress.percent().map(|percent| percent as f32 / 100.0)
    }
}

fn compare(source: &Path, target: &Path, progress: &Progress) -> std::io::Result<Compared> {
    let (source_files, target_files) = (list_images(source)?, list_images(target)?);

    Ok(Compared {
        matches: image_matching::between(source, &source_files, target, &target_files, progress),
        target_files: target_files.len(),
    })
}

/// Gives `target` what `source` knows about the images they share. The target's existing votes win
/// every conflict; if it has any, `merge` must be set.
pub fn run(
    store: &mut Store,
    target: &Folder,
    source: &Folder,
    order: SourceOrder,
    matches: &Matches,
    merge: bool,
) -> Result<Outcome, Box<dyn Error>> {
    let source = Session::open(store, source.clone())?;
    let target = Session::open(store, target.clone())?;

    let source_order = match order {
        SourceOrder::Strict => source.strict.placed().to_vec(),
        SourceOrder::Rating => transfer::rated(&source.estimate.ranked, source.votes()),
    };

    // A file can vanish between comparing and importing...
    let present: HashSet<&String> = target.files.iter().collect();
    let matches: HashMap<String, String> = matches
        .files
        .iter()
        .filter(|(_, target_file)| present.contains(target_file))
        .map(|(source_file, target_file)| (source_file.clone(), target_file.clone()))
        .collect();

    let transfer = transfer::plan(target.knowledge(), source.knowledge(), &source_order, &matches);

    if transfer.votes.is_empty() && transfer.reference.len() < 2 {
        return Ok(Outcome::NothingToImport);
    }

    if !merge && !target.votes().is_empty() {
        return Ok(Outcome::NeedsMerge);
    }

    store.import(&target.folder, &transfer)?;

    Ok(Outcome::Imported(Summary {
        matched: matches.len(),
        votes_added: transfer.votes.len(),
        conflicts: transfer.conflicts,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(store: &Store, names: &[&str]) -> (tempfile::TempDir, Folder) {
        let directory = tempfile::tempdir().unwrap();
        for name in names {
            std::fs::write(directory.path().join(name), format!("pixels of {name}")).unwrap();
        }
        let folder = store.register(directory.path().to_str().unwrap()).unwrap();

        (directory, folder)
    }

    /// Answers every question so that the alphabetically later file is better.
    fn sort(store: &mut Store, folder: &Folder) {
        let mut session = Session::open(store, folder.clone()).unwrap();
        while let Some((file1, file2)) = session.pair().cloned() {
            session.choose(store, file1 > file2).unwrap();
        }
    }

    fn import(store: &mut Store, target: &Folder, source: &Folder, merge: bool) -> Outcome {
        let progress = Progress::default();
        let compared = compare(Path::new(&source.path), Path::new(&target.path), &progress).unwrap();

        run(store, target, source, SourceOrder::Strict, &compared.matches, merge).unwrap()
    }

    #[test]
    fn a_larger_folder_only_asks_about_its_new_images() {
        let mut store = Store::in_memory();
        let (_source_directory, source) = folder(&store, &["b.jpg", "c.jpg", "d.jpg"]);
        let (_target_directory, target) = folder(&store, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
        sort(&mut store, &source);
        Session::open(&mut store, target.clone()).unwrap();

        let outcome = import(&mut store, &target, &source, false);

        assert!(matches!(
            outcome,
            Outcome::Imported(Summary {
                matched: 3,
                conflicts: 0,
                ..
            })
        ));
        let session = Session::open(&mut store, target).unwrap();
        assert_eq!(session.strict.placed(), ["d.jpg", "c.jpg", "b.jpg"]);
        assert_eq!(session.pair().unwrap().0, "a.jpg");
        assert_eq!(session.vote_count(), 0);
    }

    #[test]
    fn existing_votes_are_kept_and_merging_has_to_be_agreed_to() {
        let mut store = Store::in_memory();
        let (_source_directory, source) = folder(&store, &["a.jpg", "b.jpg", "c.jpg"]);
        let (_target_directory, target) = folder(&store, &["a.jpg", "b.jpg", "c.jpg"]);
        sort(&mut store, &source);
        let mut session = Session::open(&mut store, target.clone()).unwrap();
        let (file1, file2) = session.pair().cloned().unwrap();
        session.choose(&mut store, file1 < file2).unwrap();

        assert_eq!(import(&mut store, &target, &source, false), Outcome::NeedsMerge);
        assert_eq!(store.votes(&target).unwrap().len(), 1);

        let outcome = import(&mut store, &target, &source, true);
        assert!(matches!(outcome, Outcome::Imported(Summary { conflicts: 1, .. })));
        let own: Vec<_> = store
            .votes(&target)
            .unwrap()
            .into_iter()
            .filter(|vote| !vote.is_imported)
            .collect();
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].is_greater, file1 < file2);
    }

    #[test]
    fn an_unsorted_folder_has_nothing_to_import() {
        let mut store = Store::in_memory();
        let (_source_directory, source) = folder(&store, &["a.jpg", "b.jpg"]);
        let (_target_directory, target) = folder(&store, &["a.jpg", "b.jpg"]);

        assert_eq!(import(&mut store, &target, &source, false), Outcome::NothingToImport);
    }

    #[test]
    fn undo_never_removes_an_imported_vote() {
        let mut store = Store::in_memory();
        let (_source_directory, source) = folder(&store, &["a.jpg", "b.jpg", "c.jpg"]);
        let (_target_directory, target) = folder(&store, &["a.jpg", "b.jpg", "c.jpg"]);
        sort(&mut store, &source);
        import(&mut store, &target, &source, false);

        assert!(!Session::open(&mut store, target).unwrap().undo(&store).unwrap());
    }
}
