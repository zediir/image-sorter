//! A slideshow of wallpapers: which images go on the monitors next. The tray application shows it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::app::Ranking;

/// What `main` starts the tray application for, followed by the path of the database.
pub const ARGUMENT: &str = "--slideshow";

pub const MIN_SECONDS: u32 = 5;
pub const MAX_SECONDS: u32 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub count: usize,
    pub ranking: Ranking,
    pub seconds: u32,
    pub is_random: bool,
    /// The monitors change one after the other, instead of all at once.
    pub takes_turns: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            count: 50,
            ranking: Ranking::Rating,
            seconds: 60,
            is_random: false,
            takes_turns: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slideshow {
    /// Differs for every slideshow started, which is how the tray application notices a new one.
    pub id: i64,
    pub settings: Settings,
    pub is_paused: bool,
    pub starts_with_windows: bool,
    /// All images, in the order they're shown in. Every one has its turn before any comes back.
    pub deck: Vec<PathBuf>,
    /// The position in the deck to continue from.
    pub next: usize,
}

/// What the monitors show, from left to right.
#[derive(Default)]
pub struct Shown {
    images: Vec<PathBuf>,
    /// The monitor to change next, when they take turns.
    turn: usize,
}

pub struct Change {
    /// The monitors that get another image, counted from the left.
    pub images: Vec<(usize, PathBuf)>,
    pub is_reshuffled: bool,
}

struct Hand {
    images: Vec<PathBuf>,
    is_reshuffled: bool,
}

impl Slideshow {
    /// Moves on to the next images: on one monitor if they take turns, or else on all of them.
    pub fn advance(&mut self, shown: &mut Shown, monitors: usize, is_there: impl Fn(&Path) -> bool) -> Change {
        // At the start, or when a monitor was plugged in or out, all of them need an image.
        let is_everywhere = shown.images.is_empty() || shown.images.len() != monitors;

        if is_everywhere || !self.settings.takes_turns {
            let hand = self.deal(monitors, &[], is_there);
            // With fewer images than monitors, some show the same one.
            shown.images = hand.images.iter().cycle().take(monitors).cloned().collect();
            shown.turn = 0;

            return Change {
                images: shown.images.iter().cloned().enumerate().collect(),
                is_reshuffled: hand.is_reshuffled,
            };
        }

        let monitor = shown.turn % monitors;
        shown.turn = monitor + 1;
        let mut others = shown.images.clone();
        others.remove(monitor);

        let hand = self.deal(1, &others, is_there);
        for image in &hand.images {
            shown.images[monitor] = image.clone();
        }

        Change {
            images: hand.images.into_iter().map(|image| (monitor, image)).collect(),
            is_reshuffled: hand.is_reshuffled,
        }
    }

    /// How long after one change the next one is due. Every image stays for the time that was set.
    pub fn interval(&self, shown: &Shown) -> Duration {
        let duration = Duration::from_secs(self.settings.seconds.into());

        if self.settings.takes_turns {
            duration / shown.images.len().max(1) as u32
        } else {
            duration
        }
    }

    /// Takes the next images off the deck, all different from each other and from the `others` that
    /// stay on screen, passing over missing ones. There are fewer than `count` only if the deck
    /// doesn't have that many.
    fn deal(&mut self, count: usize, others: &[PathBuf], is_there: impl Fn(&Path) -> bool) -> Hand {
        let mut hand = Hand {
            images: Vec::new(),
            is_reshuffled: false,
        };

        // A reshuffle halfway can move an image out of reach of a single pass...
        for _ in 0..2 * self.deck.len() {
            if hand.images.len() == count {
                break;
            }
            if self.next >= self.deck.len() {
                self.next = 0;
                if self.settings.is_random {
                    let on_screen = [&hand.images, others].concat();
                    self.reshuffle(count + others.len(), &on_screen, &is_there);
                    hand.is_reshuffled = true;
                }
            }

            let image = &self.deck[self.next];
            if !hand.images.contains(image) && !others.contains(image) && is_there(image) {
                hand.images.push(image.clone());
            }
            self.next += 1;
        }

        hand
    }

    /// Keeps the images shown last out of the start of the new round, so none comes back right away.
    fn reshuffle(&mut self, monitors: usize, on_screen: &[PathBuf], is_there: impl Fn(&Path) -> bool) {
        let recent: Vec<PathBuf> = self
            .deck
            .iter()
            .rev()
            .filter(|image| is_there(image))
            .take(monitors)
            .cloned()
            .collect();

        fastrand::shuffle(&mut self.deck);
        let (mut deck, recent): (Vec<_>, Vec<_>) = self.deck.drain(..).partition(|image| !recent.contains(image));

        let start = (deck.len() / 2).max(monitors).min(deck.len());
        let mut rest = deck.split_off(start);
        rest.extend(recent);
        fastrand::shuffle(&mut rest);
        // With hardly more images than monitors, the ones on screen could still be too close.
        rest.sort_by_key(|image| on_screen.contains(image));
        if rest.len() > 2 * monitors {
            fastrand::shuffle(&mut rest);
        }

        deck.extend(rest);
        self.deck = deck;
    }
}

/// Starts the tray application. It exits by itself if it's already running.
pub fn launch(database: &Path) -> std::io::Result<()> {
    Command::new(std::env::current_exe()?)
        .arg(ARGUMENT)
        .arg(database)
        .spawn()?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn slideshow(images: usize, is_random: bool) -> Slideshow {
        Slideshow {
            id: 1,
            settings: Settings {
                is_random,
                ..Settings::default()
            },
            is_paused: false,
            starts_with_windows: true,
            deck: (0..images).map(|n| PathBuf::from(n.to_string())).collect(),
            next: 0,
        }
    }

    fn deal(slideshow: &mut Slideshow, monitors: usize) -> Vec<String> {
        let hand = slideshow.deal(monitors, &[], |_| true);

        hand.images.iter().map(|image| image.display().to_string()).collect()
    }

    #[test]
    fn in_order_the_monitors_show_consecutive_images() {
        let mut slideshow = slideshow(5, false);

        assert_eq!(deal(&mut slideshow, 3), ["0", "1", "2"]);
        assert_eq!(deal(&mut slideshow, 3), ["3", "4", "0"]);
        assert_eq!(deal(&mut slideshow, 3), ["1", "2", "3"]);
    }

    #[test]
    fn every_one_of_many_random_images_is_shown_once_per_round() {
        let mut slideshow = slideshow(5000, true);
        let shown: Vec<String> = (0..3 * 2500).flat_map(|_| deal(&mut slideshow, 2)).collect();

        for round in shown.chunks(5000) {
            assert_eq!(round.iter().collect::<HashSet<_>>().len(), 5000);
        }
        assert_ne!(shown[..5000], shown[5000..10000]);
    }

    #[test]
    fn a_round_ending_halfway_never_puts_the_same_image_on_two_monitors() {
        for images in 3..12 {
            let mut slideshow = slideshow(images, true);
            for _ in 0..200 {
                let hand: HashSet<String> = deal(&mut slideshow, 3).into_iter().collect();
                assert_eq!(hand.len(), 3);
            }
        }
    }

    #[test]
    fn a_new_round_does_not_start_with_what_was_just_shown() {
        let mut slideshow = slideshow(8, true);
        let mut last = deal(&mut slideshow, 2);

        for _ in 0..200 {
            let hand = deal(&mut slideshow, 2);
            assert!(hand.iter().all(|image| !last.contains(image)));
            last = hand;
        }
    }

    #[test]
    fn missing_images_are_passed_over() {
        let mut slideshow = slideshow(4, false);
        let hand = slideshow.deal(2, &[], |image| image != Path::new("1"));

        assert_eq!(hand.images, [Path::new("0"), Path::new("2")]);
        assert!(slideshow.deal(2, &[], |_| false).images.is_empty());
    }

    #[test]
    fn there_can_be_fewer_images_than_monitors() {
        assert_eq!(deal(&mut slideshow(1, true), 3), ["0"]);
        assert!(deal(&mut slideshow(0, true), 3).is_empty());
    }

    fn taking_turns(images: usize, is_random: bool) -> Slideshow {
        let mut slideshow = slideshow(images, is_random);
        slideshow.settings.takes_turns = true;

        slideshow
    }

    /// The monitors that change, with the image each one gets.
    fn advance(slideshow: &mut Slideshow, shown: &mut Shown, monitors: usize) -> Vec<(usize, String)> {
        let change = slideshow.advance(shown, monitors, |_| true);

        change
            .images
            .into_iter()
            .map(|(monitor, image)| (monitor, image.display().to_string()))
            .collect()
    }

    #[test]
    fn monitors_taking_turns_all_start_with_an_image_and_then_change_one_by_one() {
        let (mut slideshow, mut shown) = (taking_turns(9, false), Shown::default());
        let mut next = |monitors| advance(&mut slideshow, &mut shown, monitors);
        let changes = |changes: &[(usize, &str)]| -> Vec<(usize, String)> {
            changes
                .iter()
                .map(|&(monitor, image)| (monitor, image.to_owned()))
                .collect()
        };

        assert_eq!(next(3), changes(&[(0, "0"), (1, "1"), (2, "2")]));
        assert_eq!(next(3), changes(&[(0, "3")]));
        assert_eq!(next(3), changes(&[(1, "4")]));
        assert_eq!(next(3), changes(&[(2, "5")]));
        assert_eq!(next(3), changes(&[(0, "6")]));
        // One was unplugged.
        assert_eq!(next(2), changes(&[(0, "7"), (1, "8")]));
        assert!(next(0).is_empty());
    }

    #[test]
    fn an_image_stays_equally_long_when_monitors_take_turns() {
        let mut shown = Shown::default();
        advance(&mut taking_turns(9, false), &mut shown, 3);

        assert_eq!(taking_turns(9, false).interval(&shown), Duration::from_secs(20));
        assert_eq!(slideshow(9, false).interval(&shown), Duration::from_secs(60));
    }

    #[test]
    fn monitors_taking_turns_never_show_the_same_image() {
        for images in 3..12 {
            let (mut slideshow, mut shown) = (taking_turns(images, true), Shown::default());
            for _ in 0..300 {
                advance(&mut slideshow, &mut shown, 3);
                assert_eq!(shown.images.iter().collect::<HashSet<_>>().len(), 3);
            }
        }
    }

    #[test]
    fn every_random_image_has_its_turn_when_monitors_take_turns() {
        let (mut slideshow, mut shown) = (taking_turns(100, true), Shown::default());
        let mut order = Vec::new();
        while order.len() < 1000 {
            order.extend(
                advance(&mut slideshow, &mut shown, 3)
                    .into_iter()
                    .map(|(_, image)| image),
            );
        }

        for round in order.chunks(100) {
            assert_eq!(round.iter().collect::<HashSet<_>>().len(), 100);
        }
    }
}
