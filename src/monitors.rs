//! Which monitors there are, and which two of them can show a pair.

use eframe::egui::ViewportCommand;
use serde::{Deserialize, Serialize};

/// The two monitors showing a pair, counted from the left.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Spread {
    pub first: usize,
    pub second: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitors {
    /// The system's numbers for the monitors, from left to right.
    numbers: Vec<usize>,
    /// The one the window is on, counted from the left.
    current: usize,
}

impl Monitors {
    /// `positions` are the monitors' top left corners, in the system's order.
    pub fn new(positions: &[(i32, i32)], current: Option<(i32, i32)>) -> Monitors {
        let mut numbers: Vec<usize> = (0..positions.len()).collect();
        numbers.sort_by_key(|&number| positions[number]);

        Monitors {
            current: numbers
                .iter()
                .position(|&number| Some(positions[number]) == current)
                .unwrap_or(0),
            numbers,
        }
    }

    pub fn of_window(frame: &eframe::Frame) -> Monitors {
        let Some(window) = frame.winit_window() else {
            return Monitors::default();
        };
        let positions: Vec<_> = window
            .available_monitors()
            .map(|monitor| monitor.position().into())
            .collect();

        Monitors::new(
            &positions,
            window.current_monitor().map(|monitor| monitor.position().into()),
        )
    }

    pub fn has_two(&self) -> bool {
        self.numbers.len() >= 2
    }

    pub fn has(&self, spread: Spread) -> bool {
        spread.first.max(spread.second) < self.numbers.len()
    }

    /// The system's number for the monitor at this place from the left.
    pub fn number(&self, place: usize) -> usize {
        self.numbers.get(place).copied().unwrap_or(0)
    }

    /// Every way to spread a pair, most sensible first: on the window's own monitor and a neighbor,
    /// image 1 to the left. `favorite` goes before all others if it's possible here.
    pub fn spreads(&self, favorite: Option<Spread>) -> Vec<Spread> {
        let places = 0..self.numbers.len();
        let mut spreads: Vec<Spread> = places
            .clone()
            .flat_map(|first| places.clone().map(move |second| Spread { first, second }))
            .filter(|spread| spread.first != spread.second)
            .collect();

        spreads.sort_by_key(|&spread| {
            let Spread { first, second } = spread;

            (
                Some(spread) != favorite,
                first != self.current && second != self.current,
                first.abs_diff(second),
                first.min(second) != self.current,
                first > second,
            )
        });

        spreads
    }
}

/// How much of the desktop the main window covers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Coverage {
    Window,
    CurrentMonitor,
    /// By the system's number.
    Monitor(usize),
}

impl Coverage {
    pub fn change_to(self, new: Coverage, is_maximized: bool) -> Vec<ViewportCommand> {
        let mut commands = Vec::new();

        if self == new {
            return commands;
        }

        // Going straight from one monitor to another would make Windows forget the size the window
        // had before...
        if self != Coverage::Window {
            commands.push(ViewportCommand::Fullscreen(false));
        }

        match new {
            // Windows leaves a maximized window on the monitor it covered. Maximizing it again puts it
            // back on the one it came from.
            Coverage::Window if is_maximized && matches!(self, Coverage::Monitor(_)) => {
                commands.push(ViewportCommand::Maximized(false));
                commands.push(ViewportCommand::Maximized(true));
            }
            Coverage::Window => {}
            Coverage::CurrentMonitor => commands.push(ViewportCommand::Fullscreen(true)),
            Coverage::Monitor(number) => commands.push(ViewportCommand::SetMonitor(number)),
        }

        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spreads(monitors: &Monitors, favorite: Option<(usize, usize)>) -> Vec<(usize, usize)> {
        let favorite = favorite.map(|(first, second)| Spread { first, second });

        monitors
            .spreads(favorite)
            .into_iter()
            .map(|spread| (spread.first, spread.second))
            .collect()
    }

    #[test]
    fn one_monitor_cannot_spread_a_pair() {
        let monitors = Monitors::new(&[(0, 0)], Some((0, 0)));

        assert!(!monitors.has_two());
        assert!(spreads(&monitors, Some((0, 1))).is_empty());
    }

    #[test]
    fn the_first_image_goes_on_the_left_whatever_the_system_calls_that_monitor() {
        let monitors = Monitors::new(&[(0, 0), (-3840, 0)], Some((0, 0)));

        assert_eq!(spreads(&monitors, None), [(0, 1), (1, 0)]);
        assert_eq!((monitors.number(0), monitors.number(1)), (1, 0));
    }

    #[test]
    fn with_three_monitors_the_current_one_and_its_neighbor_come_first() {
        let positions = [(0, 0), (1920, 0), (4480, -200)];

        let on_the_left = Monitors::new(&positions, Some((0, 0)));
        assert_eq!(
            spreads(&on_the_left, None),
            [(0, 1), (1, 0), (0, 2), (2, 0), (1, 2), (2, 1)]
        );

        let on_the_right = Monitors::new(&positions, Some((4480, -200)));
        assert_eq!(spreads(&on_the_right, None)[..2], [(1, 2), (2, 1)]);
    }

    #[test]
    fn a_favorite_comes_first_only_where_it_is_possible() {
        let three = Monitors::new(&[(0, 0), (1920, 0), (3840, 0)], Some((0, 0)));
        let two = Monitors::new(&[(0, 0), (1920, 0)], Some((0, 0)));

        assert_eq!(spreads(&three, Some((2, 0)))[0], (2, 0));
        assert_eq!(spreads(&two, Some((2, 0)))[0], (0, 1));
        assert!(!two.has(Spread { first: 2, second: 0 }));
    }

    #[test]
    fn moving_to_another_monitor_leaves_full_screen_in_between() {
        let commands = Coverage::Monitor(0).change_to(Coverage::Monitor(1), true);

        assert_eq!(
            commands,
            [ViewportCommand::Fullscreen(false), ViewportCommand::SetMonitor(1)]
        );
        assert!(Coverage::Window.change_to(Coverage::Window, true).is_empty());
    }

    #[test]
    fn a_maximized_window_is_maximized_again_after_covering_another_monitor() {
        assert_eq!(
            Coverage::Monitor(0).change_to(Coverage::Window, true),
            [
                ViewportCommand::Fullscreen(false),
                ViewportCommand::Maximized(false),
                ViewportCommand::Maximized(true)
            ]
        );
        assert_eq!(
            Coverage::Monitor(0).change_to(Coverage::Window, false),
            [ViewportCommand::Fullscreen(false)]
        );
        assert_eq!(
            Coverage::CurrentMonitor.change_to(Coverage::Window, true),
            [ViewportCommand::Fullscreen(false)]
        );
    }
}
