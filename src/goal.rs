//! A folder's goal for how many ratings to do.

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum GoalKind {
    /// A number of ratings to do from now on.
    #[default]
    ToDo,
    /// A number of ratings for the folder to have, with the ones already done.
    Total,
}

impl GoalKind {
    /// Goals to pick from, for a folder with this many votes. The first is the default.
    pub fn suggestions(self, votes: usize) -> Vec<usize> {
        match self {
            GoalKind::ToDo => vec![100, 50, 250, 500],
            GoalKind::Total => {
                let mut totals: Vec<usize> = [100, 500, 1000, 5000]
                    .iter()
                    .map(|step| (votes / step + 1) * step)
                    .collect();
                totals.dedup();
                totals
            }
        }
    }
}

/// Counted from the votes themselves, so undoing one takes it off again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    pub kind: GoalKind,
    pub target: usize,
    /// How many votes the folder had when the goal was set.
    pub baseline: usize,
}

impl Goal {
    pub fn new(kind: GoalKind, target: usize, votes: usize) -> Goal {
        Goal {
            kind,
            target,
            baseline: votes,
        }
    }

    /// The number to show next to the target.
    pub fn done(&self, votes: usize) -> usize {
        match self.kind {
            GoalKind::ToDo => votes.saturating_sub(self.baseline),
            GoalKind::Total => votes,
        }
    }

    /// How much of the way from where the goal was set is behind, from 0 to 1.
    pub fn progress(&self, votes: usize) -> f32 {
        let to_do = match self.kind {
            GoalKind::ToDo => self.target,
            GoalKind::Total => self.target.saturating_sub(self.baseline),
        };

        votes.saturating_sub(self.baseline) as f32 / to_do.max(1) as f32
    }

    /// Call whenever the votes or the target have changed. `true` if the goal is reached.
    pub fn update(&mut self, votes: usize) -> bool {
        // Undoing votes older than the goal must not leave it in debt.
        self.baseline = self.baseline.min(votes);

        self.done(votes) >= self.target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_counts_the_votes_since_it_was_set() {
        let mut goal = Goal::new(GoalKind::ToDo, 2, 100);

        assert!(!goal.update(101));
        assert_eq!(goal.done(101), 1);
        assert!(goal.update(102));
    }

    #[test]
    fn a_total_counts_the_votes_from_before_but_its_progress_starts_empty() {
        let mut goal = Goal::new(GoalKind::Total, 102, 100);

        assert_eq!(goal.done(100), 100);
        assert_eq!(goal.progress(100), 0.0);
        assert_eq!(goal.progress(101), 0.5);
        assert!(!goal.update(101));
        assert!(goal.update(102));
    }

    #[test]
    fn suggested_totals_are_still_ahead() {
        assert_eq!(GoalKind::Total.suggestions(12_340), [12_400, 12_500, 13_000, 15_000]);
        assert_eq!(GoalKind::Total.suggestions(4_950), [5_000]);
    }

    #[test]
    fn undoing_older_votes_does_not_leave_the_goal_in_debt() {
        let mut goal = Goal::new(GoalKind::ToDo, 2, 100);

        goal.update(97);

        assert_eq!(goal.done(97), 0);
        assert!(goal.update(99));
    }
}
