//! One open folder: its votes, both rankings, and which pair to ask about.

use std::collections::HashSet;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use crate::goal::{self, GoalKind};
use crate::ranking::estimate::{Estimate, estimate};
use crate::ranking::strict::StrictOrder;
use crate::ranking::transfer::{self, Knowledge};
use crate::ranking::{Vote, placement};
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
    /// While an image is being placed again: that image, and what to compare it with now.
    placing: Option<Pair>,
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
            placing: None,
            votes,
            imported_orders,
        };
        session.recalculate();
        session.adopt(estimate(&session.files, &session.votes, session.strict.placed()));

        Ok(session)
    }

    /// The two images to compare now, or `None` when there's nothing left to ask.
    pub fn pair(&self) -> Option<&Pair> {
        if self.placing.is_some() {
            return self.placing.as_ref();
        }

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
            let vote = self.vote(&file1, &file2, is_first_better);
            store.record_vote(&self.folder, &vote)?;
            self.reload_votes(store)?;
            if vote.is_replacement {
                self.continue_placing(&file1);
            }
        }

        Ok(())
    }

    /// A vote on the current pair, marked with why it was asked.
    fn vote(&self, file1: &str, file2: &str, is_greater: bool) -> Vote {
        let is_replacement = self.placing.is_some();

        Vote {
            is_recheck: is_replacement || self.strict.is_recheck,
            is_replacement,
            ..Vote::new(file1, file2, is_greater)
        }
    }

    /// The image being placed again, and how many of its questions are answered.
    pub fn placing(&self) -> Option<(&str, usize)> {
        let (file, _) = self.placing.as_ref()?;

        Some((file, placement::answers(file, &self.votes).len()))
    }

    pub fn can_place_again(&self, file: &str) -> bool {
        placement::is_possible(file, &self.ranked_with_votes(), &self.votes)
    }

    /// Asks about this image until its new place is known. Carries on if that was stopped before.
    pub fn place_again(&mut self, file: &str) {
        self.placing = placement::next_opponent(file, &self.ranked_with_votes(), &self.votes)
            .map(|opponent| (file.to_owned(), opponent));
    }

    /// The answers so far are kept, as ordinary votes.
    pub fn stop_placing(&mut self) {
        self.placing = None;
    }

    fn continue_placing(&mut self, file: &str) {
        if placement::answers(file, &self.votes).is_empty() {
            self.placing = None;
            // Done right away, since the user wants to see where it went.
            self.calculation = None;
            self.adopt(estimate(&self.files, &self.votes, self.strict.placed()));
        } else {
            self.place_again(file);
        }
    }

    fn ranked_with_votes(&self) -> Vec<String> {
        transfer::rated(&self.estimate.ranked, &self.votes)
    }

    pub fn undo(&mut self, store: &Store) -> rusqlite::Result<bool> {
        let last = self.votes.iter().rfind(|vote| !vote.is_imported).cloned();
        let undone = store.undo_last_vote(&self.folder)?;

        if undone {
            self.reload_votes(store)?;
            match last {
                Some(vote) if vote.is_replacement => {
                    self.placing = Some((vote.filename1, vote.filename2));
                    // One vote can bring back all the old ones, so don't wait for more.
                    self.estimate.vote_count = 0;
                }
                Some(vote) => {
                    self.placing = None;
                    self.questions.insert(0, (vote.filename1, vote.filename2));
                }
                None => {}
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
        if self.placing.is_some() {
            let ranked = self.ranked_with_votes();
            let mut votes = self.votes.clone();
            votes.push(self.vote(file1, file2, true));

            return [true, false]
                .into_iter()
                .filter_map(|is_greater| {
                    votes.last_mut()?.is_greater = is_greater;
                    let opponent = placement::next_opponent(file1, &ranked, &votes)?;

                    Some((file1.clone(), opponent))
                })
                .collect();
        }
        if self.strict.pending.is_none() {
            // The questions are chosen well ahead, whatever the answers.
            return self.questions.get(1).cloned().into_iter().collect();
        }

        [true, false]
            .into_iter()
            .filter_map(|is_greater| {
                let mut votes = self.votes.clone();
                votes.push(self.vote(file1, file2, is_greater));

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
        let current = self.refinement_pair().filter(|_| self.refining).cloned();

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

    /// What a goal of this kind counts. A total is the number in the comparisons bar, so that the two match.
    pub fn count_for(&self, kind: GoalKind) -> usize {
        match kind {
            GoalKind::ToDo => self.vote_count(),
            GoalKind::Total => self.strict.comparisons,
        }
    }

    /// Once every image is placed, the comparisons bar stands still.
    pub fn can_have_total(&self) -> bool {
        self.strict.pending.is_some()
    }

    /// Goals to pick from. The first is the default.
    pub fn suggested_goals(&self, kind: GoalKind) -> Vec<usize> {
        match kind {
            GoalKind::ToDo => vec![100, 50, 250, 500],
            GoalKind::Total => goal::suggested_totals(self.strict.comparisons, self.strict.current_best_case),
        }
    }

    /// The votes cast in this folder itself.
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
    fn an_image_placed_again_moves_and_the_strict_order_stays() {
        let names: Vec<String> = (10..70).map(|index| format!("{index}.jpg")).collect();
        let (_directory, mut store, mut session) = open(&names.iter().map(String::as_str).collect::<Vec<_>>());
        while session.pair().is_some() {
            answer(&mut session, &mut store);
        }
        finish_estimate(&mut session);
        let strict = session.strict.sorted.clone();
        let rank = |session: &Session| {
            session
                .estimate
                .ranked
                .iter()
                .position(|file| file == "12.jpg")
                .unwrap()
        };
        assert!(rank(&session) > 45);

        // The best image is 69.jpg, and the user now thinks 12.jpg is nearly as good.
        assert!(session.can_place_again("12.jpg"));
        session.place_again("12.jpg");
        for answered in 0..placement::QUESTIONS {
            assert_eq!(session.placing(), Some(("12.jpg", answered)));
            let predicted = session.possible_next_pairs();
            let (_, opponent) = session.pair().cloned().unwrap();
            session.choose(&mut store, *opponent < *"65.jpg").unwrap();
            assert!(session.placing.as_ref().is_none_or(|pair| predicted.contains(pair)));
        }

        assert_eq!(session.placing(), None);
        assert!(rank(&session) < 15, "{}", rank(&session));
        assert_eq!(session.strict.sorted, strict);
        assert_eq!(session.strict.pending, None);

        session.undo(&store).unwrap();
        assert_eq!(session.placing(), Some(("12.jpg", placement::QUESTIONS - 1)));
        finish_estimate(&mut session);
        assert_eq!(session.estimate.vote_count, session.votes.len());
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
