//! One open folder: its votes, both rankings, and which pair to ask about.

use std::collections::HashSet;
use std::error::Error;
use std::path::{Path, PathBuf};

use crate::ranking::strict::StrictOrder;
use crate::ranking::transfer::{self, Knowledge};
use crate::ranking::{Vote, elo};
use crate::store::{Folder, Store, list_images};

pub type Pair = (String, String);

pub struct Session {
    pub folder: Folder,
    /// Every image present, in discovery order.
    pub files: Vec<String>,
    pub strict: StrictOrder,
    /// Files by rating, best first.
    pub rated: Vec<String>,
    /// Files whose strict position is confirmed.
    pub placed: HashSet<String>,
    /// Once the strict order is complete, ask about the closest ratings instead.
    pub refining: bool,
    pub refinement_pair: Option<Pair>,
    votes: Vec<Vote>,
    imported_orders: Vec<Vec<String>>,
}

impl Session {
    pub fn open(store: &mut Store, folder: Folder) -> Result<Session, Box<dyn Error>> {
        let files = store.discovery_order(&folder, &list_images(Path::new(&folder.path))?)?;
        let imported_orders = store.imported_orders(&folder)?;
        let votes = store.votes(&folder)?;

        let mut session = Session {
            strict: order(&files, &votes, &imported_orders),
            folder,
            files,
            rated: Vec::new(),
            placed: HashSet::new(),
            refining: false,
            refinement_pair: None,
            votes,
            imported_orders,
        };
        session.recalculate();

        Ok(session)
    }

    /// The two images to compare now, or `None` when there's nothing left to ask.
    pub fn pair(&self) -> Option<&Pair> {
        match &self.strict.pending {
            Some(pair) => Some(pair),
            None if self.refining => self.refinement_pair.as_ref(),
            None => None,
        }
    }

    /// Records which image of the current pair is better, and moves on to the next pair.
    pub fn choose(&mut self, store: &mut Store, is_first_better: bool) -> rusqlite::Result<()> {
        if let Some((file1, file2)) = self.pair().cloned() {
            let vote = Vote {
                is_recheck: self.strict.is_recheck,
                ..Vote::new(file1, file2, is_first_better)
            };
            store.record_vote(&self.folder, &vote)?;
            self.reload_votes(store)?;
        }

        Ok(())
    }

    pub fn undo(&mut self, store: &Store) -> rusqlite::Result<bool> {
        let undone = store.undo_last_vote(&self.folder)?;

        if undone {
            self.reload_votes(store)?;
        }

        Ok(undone)
    }

    /// The pairs that could come next: one for each answer to the current question. Loading these
    /// while the user is still deciding is what makes the next pair appear at once.
    pub fn possible_next_pairs(&self) -> Vec<Pair> {
        let Some((file1, file2)) = self.pair() else {
            return Vec::new();
        };

        [true, false]
            .into_iter()
            .filter_map(|is_greater| {
                let mut votes = self.votes.clone();
                votes.push(Vote {
                    is_recheck: self.strict.is_recheck,
                    ..Vote::new(file1, file2, is_greater)
                });

                match &self.strict.pending {
                    Some(_) => order(&self.files, &votes, &self.imported_orders).pending,
                    None => elo::next_refinement_pair(&elo::ratings(&self.files, &votes), &votes),
                }
            })
            .collect()
    }

    /// Picks up images added to or deleted from the folder since it was opened.
    pub fn rescan(&mut self, store: &mut Store) -> Result<(), Box<dyn Error>> {
        let present = list_images(Path::new(&self.folder.path))?;
        let known: HashSet<&String> = self.files.iter().collect();

        if present.len() != known.len() || !present.iter().all(|file| known.contains(file)) {
            let refining = self.refining;
            *self = Session::open(store, self.folder.clone())?;
            self.refining = refining;
        }

        Ok(())
    }

    /// Every vote, imported ones included.
    pub fn votes(&self) -> &[Vote] {
        &self.votes
    }

    /// The votes cast in this folder itself: what a goal counts.
    pub fn vote_count(&self) -> usize {
        self.votes.iter().filter(|vote| !vote.is_imported).count()
    }

    pub fn knowledge(&self) -> Knowledge<'_> {
        Knowledge {
            files: &self.files,
            votes: &self.votes,
            references: &self.imported_orders,
        }
    }

    pub fn path_of(&self, filename: &str) -> PathBuf {
        Path::new(&self.folder.path).join(filename)
    }

    fn reload_votes(&mut self, store: &Store) -> rusqlite::Result<()> {
        self.votes = store.votes(&self.folder)?;
        self.recalculate();

        Ok(())
    }

    fn recalculate(&mut self) {
        let ratings = elo::ratings(&self.files, &self.votes);

        self.strict = order(&self.files, &self.votes, &self.imported_orders);
        self.placed = self.strict.placed().iter().cloned().collect();
        self.rated = elo::rank(&ratings);
        self.refinement_pair = match self.strict.pending {
            Some(_) => None,
            None => elo::next_refinement_pair(&ratings, &self.votes),
        };
    }
}

fn order(files: &[String], votes: &[Vote], references: &[Vec<String>]) -> StrictOrder {
    transfer::sort(Knowledge {
        files,
        votes,
        references,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens a folder of empty files with these names.
    fn open(names: &[&str]) -> (tempfile::TempDir, Store, Session) {
        let directory = tempfile::tempdir().unwrap();
        for name in names {
            std::fs::write(directory.path().join(name), "").unwrap();
        }
        let mut store = Store::in_memory();
        let folder = store.register(directory.path().to_str().unwrap()).unwrap();
        let session = Session::open(&mut store, folder).unwrap();

        (directory, store, session)
    }

    /// Answers every question so that the alphabetically later file is better.
    fn answer(session: &mut Session, store: &mut Store) {
        let (file1, file2) = session.pair().unwrap();
        let is_first_better = file1 > file2;
        session.choose(store, is_first_better).unwrap();
    }

    #[test]
    fn answering_every_question_sorts_the_folder() {
        let (_directory, mut store, mut session) = open(&["c.jpg", "a.png", "d.webp", "b.gif", "notes.txt"]);

        while session.pair().is_some() {
            answer(&mut session, &mut store);
        }

        assert_eq!(session.strict.sorted, ["d.webp", "c.jpg", "b.gif", "a.png"]);
        assert_eq!(session.placed.len(), 4);
    }

    #[test]
    fn the_next_pair_is_always_one_of_the_predicted_ones() {
        let (_directory, mut store, mut session) = open(&["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg", "f.jpg"]);

        while session.pair().is_some() {
            let predicted = session.possible_next_pairs();
            answer(&mut session, &mut store);

            assert!(session.pair().is_none_or(|pair| predicted.contains(pair)));
        }
    }

    #[test]
    fn undo_asks_the_last_question_again() {
        let (_directory, mut store, mut session) = open(&["a.jpg", "b.jpg", "c.jpg"]);
        answer(&mut session, &mut store);
        let pair = session.pair().cloned();
        answer(&mut session, &mut store);

        assert!(session.undo(&store).unwrap());

        assert_eq!(session.pair().cloned(), pair);
        assert!(session.undo(&store).unwrap());
        assert!(!session.undo(&store).unwrap());
    }

    #[test]
    fn a_new_image_is_placed_after_the_ones_already_sorted() {
        let (directory, mut store, mut session) = open(&["m.jpg", "n.jpg"]);
        answer(&mut session, &mut store);
        std::fs::write(directory.path().join("a.jpg"), "").unwrap();

        let session = Session::open(&mut store, session.folder).unwrap();

        assert_eq!(session.files, ["m.jpg", "n.jpg", "a.jpg"]);
        assert_eq!(session.pair().unwrap().0, "a.jpg");
        assert_eq!(session.placed.len(), 2);
    }

    #[test]
    fn a_rescan_notices_new_and_deleted_images() {
        let (directory, mut store, mut session) = open(&["m.jpg", "n.jpg"]);
        answer(&mut session, &mut store);
        std::fs::write(directory.path().join("a.jpg"), "").unwrap();
        std::fs::remove_file(directory.path().join("m.jpg")).unwrap();

        session.rescan(&mut store).unwrap();

        assert_eq!(session.files, ["n.jpg", "a.jpg"]);
    }

    #[test]
    fn refining_only_starts_when_asked_for() {
        let (_directory, mut store, mut session) = open(&[
            "g.jpg", "c.jpg", "a.jpg", "h.jpg", "e.jpg", "b.jpg", "j.jpg", "d.jpg", "f.jpg", "i.jpg",
        ]);
        while session.pair().is_some() {
            answer(&mut session, &mut store);
        }
        assert!(session.refinement_pair.is_some());

        session.refining = true;

        assert_eq!(session.pair(), session.refinement_pair.as_ref());
    }
}
