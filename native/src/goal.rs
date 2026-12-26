//! A folder's goal for how many ratings to do.

/// Counted from the votes themselves, so undoing one takes it off again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    pub target: usize,
    /// How many votes the folder had when the goal was set.
    pub baseline: usize,
    /// Never unset, so undoing and voting again doesn't congratulate twice.
    pub reached: bool,
}

impl Goal {
    pub fn new(target: usize, votes: usize) -> Goal {
        Goal {
            target,
            baseline: votes,
            reached: false,
        }
    }

    pub fn done(&self, votes: usize) -> usize {
        votes.saturating_sub(self.baseline)
    }

    /// Call whenever the votes or the target have changed. `true` if that just reached the goal.
    pub fn update(&mut self, votes: usize) -> bool {
        // Undoing votes older than the goal must not leave it in debt.
        self.baseline = self.baseline.min(votes);

        let is_newly_reached = !self.reached && self.done(votes) >= self.target;
        self.reached |= is_newly_reached;

        is_newly_reached
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_is_reached_once() {
        let mut goal = Goal::new(2, 100);

        assert!(!goal.update(101));
        assert!(goal.update(102));
        assert!(!goal.update(101));
        assert!(!goal.update(102));
        assert_eq!(goal.done(102), 2);
    }

    #[test]
    fn undoing_older_votes_does_not_leave_the_goal_in_debt() {
        let mut goal = Goal::new(2, 100);

        goal.update(97);

        assert_eq!(goal.done(97), 0);
        assert!(goal.update(99));
    }
}
