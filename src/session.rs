//! One open folder: its votes, both rankings, and which pair to ask about.

use std::collections::HashSet;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use crate::ranking::Vote;
use crate::ranking::estimate::{Estimate, estimate};
use crate::ranking::strict::StrictOrder;
use crate::ranking::transfer::{self, Knowledge};
use crate::store::{Folder, Store, list_images};

pub type Pair = (String, String);

pub struct Session {
    pub folder: Folder,
    /// Every image present, in discovery order.
    pub files: Vec<String>,
    pub strict: StrictOrder,
    /// The rating order. It can be a few votes behind, since it's calculated in the background.
    pub estimate: Estimate,
    /// Files whose strict position is confirmed.
    pub placed: HashSet<String>,
    /// Once the strict order is complete, ask about the closest ratings instead.
    pub refining: bool,
    /// What to ask while refining, next one first.
    questions: Vec<Pair>,
    calculation: Option<Receiver<Estimate>>,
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
            estimate: Estimate::default(),
            folder,
            files,
            placed: HashSet::new(),
            refining: false,
            questions: Vec::new(),
            calculation: None,
            votes,
            imported_orders,
        };
        session.recalculate();
        session.adopt(estimate(&session.files, &session.votes, session.strict.placed()));

        Ok(session)
    }

    /// The two images to compare now, or `None` when there's nothing left to ask.
    pub fn pair(&self) -> Option<&Pair> {
        match &self.strict.pending {
            Some(pair) => Some(pair),
            None if self.refining => self.refinement_pair(),
            None => None,
        }
    }

    /// What refining would ask now, once every image is placed.
    pub fn refinement_pair(&self) -> Option<&Pair> {
        match self.strict.pending {
            Some(_) => None,
            None => self.questions.first(),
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
        let last = self.votes.iter().rfind(|vote| !vote.is_imported).cloned();
        let undone = store.undo_last_vote(&self.folder)?;

        if undone {
            self.reload_votes(store)?;
            if let Some(vote) = last {
                self.questions.insert(0, (vote.filename1, vote.filename2));
            }
        }

        Ok(undone)
    }

    /// The pairs that could come next: one for each answer to the current question. Loading these
    /// while the user is still deciding is what makes the next pair appear at once.
    pub fn possible_next_pairs(&self) -> Vec<Pair> {
        let Some((file1, file2)) = self.pair() else {
            return Vec::new();
        };
        if self.strict.pending.is_none() {
            // The questions are chosen well ahead, whatever the answers.
            return self.questions.get(1).cloned().into_iter().collect();
        }

        [true, false]
            .into_iter()
            .filter_map(|is_greater| {
                let mut votes = self.votes.clone();
                votes.push(Vote {
                    is_recheck: self.strict.is_recheck,
                    ..Vote::new(file1, file2, is_greater)
                });

                order(&self.files, &votes, &self.imported_orders).pending
            })
            .collect()
    }

    /// Keeps the estimate up to date without holding up the voting. Returns whether it's working on it.
    pub fn update_estimate(&mut self) -> bool {
        match self.calculation.as_ref().map(Receiver::try_recv) {
            Some(Ok(estimate)) => {
                self.calculation = None;
                self.adopt(estimate);
            }
            Some(Err(TryRecvError::Empty)) => return true,
            Some(Err(TryRecvError::Disconnected)) | None => self.calculation = None,
        }

        // It takes longer with more votes, but each of them also matters less.
        let enough = (1 + self.votes.len() / 300).min(50);
        if self.votes.len().abs_diff(self.estimate.vote_count) < enough {
            return false;
        }

        let (sender, receiver) = channel();
        let (files, votes) = (self.files.clone(), self.votes.clone());
        let placed = self.strict.placed().to_vec();
        std::thread::spawn(move || sender.send(estimate(&files, &votes, &placed)));
        self.calculation = Some(receiver);

        true
    }

    /// The pair being asked stays, since the user is looking at it.
    fn adopt(&mut self, estimate: Estimate) {
        let current = self.pair().filter(|_| self.strict.pending.is_none()).cloned();

        self.questions = current.into_iter().chain(estimate.questions.iter().cloned()).collect();
        self.estimate = estimate;
        self.drop_answered_questions();
    }

    fn drop_answered_questions(&mut self) {
        let mut known: HashSet<(&str, &str)> = self
            .votes
            .iter()
            .map(|vote| (vote.filename1.as_str(), vote.filename2.as_str()))
            .collect();

        let questions = std::mem::take(&mut self.questions);
        self.questions = questions
            .iter()
            .filter(|(a, b)| !known.contains(&(b.as_str(), a.as_str())) && known.insert((a, b)))
            .cloned()
            .collect();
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
        self.strict = order(&self.files, &self.votes, &self.imported_orders);
        self.placed = self.strict.placed().iter().cloned().collect();
        self.drop_answered_questions();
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

    fn finish_estimate(session: &mut Session) {
        while session.update_estimate() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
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
        finish_estimate(&mut session);
        assert!(session.refinement_pair().is_some());

        session.refining = true;

        assert_eq!(session.pair(), session.refinement_pair());
    }

    #[test]
    fn a_new_estimate_does_not_replace_the_question_on_screen() {
        let names: Vec<String> = (0..30).map(|index| format!("{index}.jpg")).collect();
        let (_directory, mut store, mut session) = open(&names.iter().map(String::as_str).collect::<Vec<_>>());
        while session.pair().is_some() {
            answer(&mut session, &mut store);
        }
        finish_estimate(&mut session);
        session.refining = true;

        let predicted = session.possible_next_pairs();
        answer(&mut session, &mut store);
        assert_eq!(session.pair(), predicted.first());

        assert!(session.update_estimate());
        finish_estimate(&mut session);
        assert_eq!(session.estimate.vote_count, session.votes.len());
        assert_eq!(session.pair(), predicted.first());

        answer(&mut session, &mut store);
        session.undo(&store).unwrap();
        assert_eq!(session.pair(), predicted.first());
    }
}
