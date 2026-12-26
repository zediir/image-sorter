//! The windows. egui has no widget tree to keep in sync: `App::show` runs for every frame, draws
//! what the state says right now, and changes the state when something was clicked or pressed.

use std::error::Error;
use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align, Button, Color32, Context, Key, Layout, Panel, ProgressBar, Rect, RichText, ScrollArea, Sense, Ui,
    UiBuilder, ViewportBuilder, ViewportCommand, ViewportId, vec2,
};

use crate::images::Images;
use crate::session::Session;
use crate::store::{Folder, Store};
use crate::view::View;

const GREEN: Color32 = Color32::from_rgb(74, 222, 128);
const AMBER: Color32 = Color32::from_rgb(251, 191, 36);
const BLUE: Color32 = Color32::from_rgb(37, 99, 235);

const SWAP_SCREENS: &str = "swap_screens";

pub struct App {
    store: Store,
    images: Images,
    screen: Screen,
    error: Option<String>,
    /// Which monitor gets which image in two-monitor mode.
    swap_screens: bool,
}

enum Screen {
    Folders(Vec<Folder>),
    Sorting(Box<Sorting>),
}

struct Sorting {
    session: Session,
    showing: Showing,
    ranking: Ranking,
    view: View,
}

/// What the image area shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Showing {
    SideBySide,
    /// One image of the pair (0 or 1), to flip between them in place.
    Flip(usize),
    /// Each image of the pair fills one monitor.
    TwoMonitors,
    /// An image from the ranking, by position.
    Browse(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Ranking {
    Strict,
    Rating,
}

#[derive(Clone, Debug)]
enum Action {
    OpenFolder(Folder),
    AddFolder(PathBuf),
    CloseFolder,
    Choose { is_first_better: bool },
    Undo,
    Refine(bool),
    Show(Showing),
    ToggleFlip,
    ToggleTwoMonitors,
    SwapScreens,
    Step(isize),
    Back,
}

impl Sorting {
    fn ranked(&self) -> &[String] {
        match self.ranking {
            Ranking::Strict => &self.session.strict.sorted,
            Ranking::Rating => &self.session.rated,
        }
    }

    /// The images needed now and, after them, the ones that could be needed next.
    fn wanted(&self) -> Vec<PathBuf> {
        let mut files: Vec<&String> = Vec::new();
        let next = self.session.possible_next_pairs();

        if let Showing::Browse(position) = self.showing {
            for position in [Some(position), Some(position + 1), position.checked_sub(1)] {
                files.extend(position.and_then(|position| self.ranked().get(position)));
            }
        }

        for (file1, file2) in self.session.pair().into_iter().chain(&next) {
            files.extend([file1, file2]);
        }

        let mut paths = Vec::new();
        for file in files {
            let path = self.session.path_of(file);
            if !paths.contains(&path) {
                paths.push(path);
            }
        }

        paths
    }
}

impl App {
    pub fn new(context: &Context, store: Store, storage: Option<&dyn eframe::Storage>) -> rusqlite::Result<App> {
        context.set_theme(egui::Theme::Dark);

        Ok(App {
            screen: Screen::Folders(store.folders()?),
            store,
            images: Images::new(context),
            error: None,
            swap_screens: storage.and_then(|storage| storage.get_string(SWAP_SCREENS)).as_deref() == Some("true"),
        })
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let mut actions = Vec::new();

        if let Some(error) = &self.error {
            let mut dismissed = false;
            Panel::top("error").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(AMBER, error);
                    dismissed = ui.button("Dismiss").clicked();
                });
            });
            if dismissed {
                self.error = None;
            }
        }

        match &mut self.screen {
            Screen::Folders(folders) => show_folders(ui, folders, &mut actions),
            Screen::Sorting(sorting) => {
                read_keys(ui, sorting.showing, &mut actions);

                if sorting.showing == Showing::TwoMonitors {
                    show_two_monitors(ui, sorting, &mut self.images, self.swap_screens, &mut actions);
                } else {
                    show_sorting(ui, sorting, &mut self.images, &mut actions);
                }
            }
        }

        for action in actions {
            if let Err(error) = self.act(ui.ctx(), action) {
                self.error = Some(error.to_string());
            }
        }
    }

    /// The monitor this window fills, by number, or `None` while it's an ordinary window.
    fn monitor(&self) -> Option<usize> {
        match &self.screen {
            Screen::Sorting(sorting) if sorting.showing == Showing::TwoMonitors => Some(self.swap_screens.into()),
            _ => None,
        }
    }

    fn act(&mut self, context: &Context, action: Action) -> Result<(), Box<dyn Error>> {
        let old_monitor = self.monitor();

        match (&mut self.screen, action) {
            (_, Action::OpenFolder(folder)) => {
                let session = Session::open(&mut self.store, folder)?;
                self.screen = Screen::Sorting(Box::new(Sorting {
                    session,
                    showing: Showing::SideBySide,
                    ranking: Ranking::Strict,
                    view: View::default(),
                }));
            }
            (_, Action::AddFolder(path)) => {
                let path = dunce::canonicalize(path)?;
                if !path.is_dir() {
                    return Err("That isn't a folder.".into());
                }
                let folder = self.store.register(&path.to_string_lossy())?;
                return self.act(context, Action::OpenFolder(folder));
            }
            (_, Action::CloseFolder) => self.screen = Screen::Folders(self.store.folders()?),
            (_, Action::SwapScreens) => self.swap_screens = !self.swap_screens,

            (Screen::Sorting(sorting), action) => {
                let old_pair = sorting.session.pair().cloned();

                match action {
                    Action::Choose { is_first_better } => {
                        // Voting on an image that isn't on screen yet would be a guess...
                        let Some((file1, file2)) = &old_pair else { return Ok(()) };
                        for file in [file1, file2] {
                            if self.images.get(&sorting.session.path_of(file)).is_none() {
                                return Ok(());
                            }
                        }
                        sorting.session.choose(&mut self.store, is_first_better)?;
                    }
                    Action::Undo => {
                        sorting.session.undo(&self.store)?;
                    }
                    Action::Refine(refining) => sorting.session.refining = refining,
                    Action::Show(showing) => sorting.showing = showing,
                    Action::ToggleFlip => {
                        sorting.showing = match sorting.showing {
                            Showing::Flip(shown) => Showing::Flip(1 - shown),
                            _ => Showing::Flip(0),
                        }
                    }
                    Action::ToggleTwoMonitors => {
                        sorting.showing = match sorting.showing {
                            Showing::TwoMonitors => Showing::SideBySide,
                            _ => Showing::TwoMonitors,
                        }
                    }
                    Action::Step(step) => {
                        if let Showing::Browse(position) = sorting.showing {
                            let last = sorting.ranked().len().saturating_sub(1);
                            sorting.showing = Showing::Browse(position.saturating_add_signed(step).min(last));
                        }
                    }
                    Action::Back => sorting.showing = Showing::SideBySide,
                    _ => {}
                }

                if sorting.session.pair().is_none() && !matches!(sorting.showing, Showing::Browse(_)) {
                    sorting.showing = Showing::SideBySide;
                }

                let is_new_pair = sorting.session.pair() != old_pair.as_ref();
                if is_new_pair {
                    sorting.view = View::default();
                    if let Showing::Flip(_) = sorting.showing {
                        sorting.showing = Showing::Flip(0);
                    }
                }
            }
            (Screen::Folders(_), _) => return Ok(()),
        }

        if let Screen::Sorting(sorting) = &self.screen {
            self.images.want(&sorting.wanted());
        }

        if self.monitor() != old_monitor {
            // Going straight from one monitor to the other would make Windows forget the size the
            // window had before...
            if old_monitor.is_some() {
                context.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            }
            if let Some(monitor) = self.monitor() {
                context.send_viewport_cmd(ViewportCommand::SetMonitor(monitor));
            }
        }

        context.request_repaint();

        Ok(())
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(SWAP_SCREENS, self.swap_screens.to_string());
    }
}

/// Keyboard shortcuts. Called for each window, since only the focused one hears a key press.
fn read_keys(ui: &Ui, showing: Showing, actions: &mut Vec<Action>) {
    let is_browsing = matches!(showing, Showing::Browse(_));

    ui.input(|input| {
        let pressed = |key| input.key_pressed(key);

        if !is_browsing {
            if pressed(Key::Num1) {
                actions.push(Action::Choose { is_first_better: true });
            } else if pressed(Key::Num2) {
                actions.push(Action::Choose { is_first_better: false });
            }
        }

        if pressed(Key::Backspace) || (input.modifiers.command && pressed(Key::Z)) {
            actions.push(Action::Undo);
        }
        if pressed(Key::Space) && !is_browsing && showing != Showing::TwoMonitors {
            actions.push(Action::ToggleFlip);
        }
        if pressed(Key::F) {
            actions.push(Action::ToggleTwoMonitors);
        }
        if pressed(Key::S) && showing == Showing::TwoMonitors {
            actions.push(Action::SwapScreens);
        }
        if pressed(Key::ArrowLeft) {
            actions.push(Action::Step(-1));
        }
        if pressed(Key::ArrowRight) {
            actions.push(Action::Step(1));
        }
        if pressed(Key::Escape) {
            actions.push(Action::Back);
        }
    });
}

fn show_folders(ui: &mut Ui, folders: &[Folder], actions: &mut Vec<Action>) {
    for file in ui.input(|input| input.raw.dropped_files.clone()) {
        actions.push(Action::AddFolder(file.path().to_owned()));
    }

    egui::CentralPanel::default().show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.set_max_width(640.0);
            ui.add_space(40.0);
            ui.heading("Image folders");
            ui.add_space(16.0);

            for folder in folders {
                let button = Button::new(RichText::new(&folder.label).strong());
                if ui.add_sized([ui.available_width(), 40.0], button).clicked() {
                    actions.push(Action::OpenFolder(folder.clone()));
                }
                ui.weak(&folder.path);
                ui.add_space(12.0);
            }

            ui.add_space(16.0);
            if primary_button(ui, "Add folder…").clicked() {
                actions.extend(rfd::FileDialog::new().pick_folder().map(Action::AddFolder));
            }
            ui.weak("or drop a folder here");
        });
    });
}

fn show_sorting(ui: &mut Ui, sorting: &mut Sorting, images: &mut Images, actions: &mut Vec<Action>) {
    Panel::top("header").show(ui, |ui| show_header(ui, sorting, actions));
    Panel::right("ranking")
        .default_size(280.0)
        .show(ui, |ui| show_ranking(ui, sorting, actions));

    egui::CentralPanel::default().show(ui, |ui| {
        let area = ui.available_rect_before_wrap();

        if let Showing::Browse(position) = sorting.showing {
            let Some(file) = sorting.ranked().get(position).cloned() else {
                return;
            };
            let caption = format!("{} / {}   {file}", position + 1, sorting.ranked().len());

            show_image(
                ui,
                area,
                &sorting.session.path_of(&file),
                &mut sorting.view,
                images,
                |ui| {
                    ui.label(caption);
                    if ui.button("Back to comparing (Esc)").clicked() {
                        actions.push(Action::Back);
                    }
                },
            );
            return;
        }

        let Some((file1, file2)) = sorting.session.pair().cloned() else {
            show_done(ui, &sorting.session, actions);
            return;
        };

        let (left, right) = area.split_left_right_at_fraction(0.5);
        let shown = match sorting.showing {
            Showing::Flip(0) => vec![(0, area)],
            Showing::Flip(_) => vec![(1, area)],
            _ => vec![
                (0, left.with_max_x(left.max.x - 4.0)),
                (1, right.with_min_x(right.min.x + 4.0)),
            ],
        };

        for (index, area) in shown {
            let file = [&file1, &file2][index];

            show_image(
                ui,
                area,
                &sorting.session.path_of(file),
                &mut sorting.view,
                images,
                |ui| {
                    if primary_button(ui, &format!("This one is better ({})", index + 1)).clicked() {
                        actions.push(Action::Choose {
                            is_first_better: index == 0,
                        });
                    }
                    ui.weak(file);
                },
            );
        }
    });
}

fn show_header(ui: &mut Ui, sorting: &Sorting, actions: &mut Vec<Action>) {
    let strict = &sorting.session.strict;

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button("All folders").clicked() {
            actions.push(Action::CloseFolder);
        }
        ui.heading(&sorting.session.folder.label);
        ui.label(format!(
            "Placed: {} / {}",
            sorting.session.placed.len(),
            sorting.session.files.len()
        ));

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let has_pair = sorting.session.pair().is_some();

            if ui.button("Undo (Backspace)").clicked() {
                actions.push(Action::Undo);
            }
            if ui.add_enabled(has_pair, Button::new("Two monitors (F)")).clicked() {
                actions.push(Action::ToggleTwoMonitors);
            }
            if ui.add_enabled(has_pair, Button::new("Flip (Space)")).clicked() {
                actions.push(Action::ToggleFlip);
            }
            if ui.add_enabled(has_pair, Button::new("Side by side (Esc)")).clicked() {
                actions.push(Action::Back);
            }
        });
    });

    let total = strict.current_best_case;
    let progress = if total == 0 {
        1.0
    } else {
        strict.comparisons as f32 / total as f32
    };
    ui.add(
        ProgressBar::new(progress)
            .fill(BLUE)
            .text(format!("{} of about {total} comparisons", strict.comparisons)),
    );
    ui.add_space(4.0);
}

fn show_ranking(ui: &mut Ui, sorting: &mut Sorting, actions: &mut Vec<Action>) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.selectable_value(&mut sorting.ranking, Ranking::Strict, "Strict order");
        ui.selectable_value(&mut sorting.ranking, Ranking::Rating, "Rating order");
    });
    ui.horizontal(|ui| {
        ui.colored_label(GREEN, "Placed");
        ui.colored_label(AMBER, "Not yet placed");
    });
    ui.separator();

    let files = sorting.ranked();
    let row_height = ui.spacing().interact_size.y;

    ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, row_height, files.len(), |ui, rows| {
            for position in rows {
                let file = &files[position];
                let color = if sorting.session.placed.contains(file) {
                    GREEN
                } else {
                    AMBER
                };
                let text = RichText::new(format!("{}. {file}", position + 1)).color(color);
                let is_open = sorting.showing == Showing::Browse(position);

                if ui.add(Button::selectable(is_open, text).truncate()).clicked() {
                    actions.push(Action::Show(Showing::Browse(position)));
                }
            }
        });
}

fn show_done(ui: &mut Ui, session: &Session, actions: &mut Vec<Action>) {
    ui.vertical_centered(|ui| {
        ui.add_space(80.0);
        ui.heading(if session.files.is_empty() {
            "No images in this folder"
        } else {
            "Sorting done"
        });
        ui.add_space(12.0);

        if session.refinement_pair.is_none() {
            ui.weak("There are no close ratings left to compare.");
        } else if primary_button(ui, "Keep refining ratings").clicked() {
            actions.push(Action::Refine(true));
        }
    });
}

/// Fills both monitors. This window takes one, and a second window the other.
fn show_two_monitors(
    ui: &mut Ui,
    sorting: &mut Sorting,
    images: &mut Images,
    swap_screens: bool,
    actions: &mut Vec<Action>,
) {
    let Some((file1, file2)) = sorting.session.pair().cloned() else {
        return;
    };
    let (path1, path2) = (sorting.session.path_of(&file1), sorting.session.path_of(&file2));
    let view = &mut sorting.view;

    show_filled(ui, &path1, view, images);

    let second_window = ViewportBuilder::default()
        .with_title("Image Sorter: second monitor")
        .with_monitor((!swap_screens).into());

    ui.ctx()
        .show_viewport_immediate(ViewportId::from_hash_of("second monitor"), second_window, |ui, _| {
            read_keys(ui, Showing::TwoMonitors, actions);
            show_filled(ui, &path2, view, images);

            if ui.input(|input| input.viewport().close_requested()) {
                actions.push(Action::Back);
            }
        });
}

/// Nothing but the image, on black.
fn show_filled(ui: &mut Ui, path: &Path, view: &mut View, images: &mut Images) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(Color32::BLACK))
        .show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            show_picture(ui, area, path, view, images);
        });
}

/// An image with a row of controls below it.
fn show_image(
    ui: &mut Ui,
    area: Rect,
    path: &Path,
    view: &mut View,
    images: &mut Images,
    controls: impl FnOnce(&mut Ui),
) {
    let (picture_area, below) = area.split_top_bottom_at_y(area.max.y - 64.0);

    show_picture(ui, picture_area, path, view, images);

    ui.scope_builder(UiBuilder::new().max_rect(below), |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(6.0);
            controls(ui);
        });
    });
}

fn show_picture(ui: &mut Ui, area: Rect, path: &Path, view: &mut View, images: &mut Images) {
    match images.get(path) {
        Some(Ok(picture)) => view.show(ui, area, picture),
        Some(Err(error)) => {
            let message = format!("Couldn't open this image: {error}");
            ui.put(area, egui::Label::new(message).sense(Sense::hover()));
        }
        None => {
            ui.put(area, egui::Spinner::new().size(32.0));
        }
    }
}

fn primary_button(ui: &mut Ui, text: &str) -> egui::Response {
    let text = RichText::new(text).color(Color32::WHITE).strong();

    ui.add(Button::new(text).fill(BLUE).min_size(vec2(160.0, 30.0)))
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    /// The app with a folder of three plain images open.
    fn open_app() -> (tempfile::TempDir, Harness<'static, App>) {
        let directory = tempfile::tempdir().unwrap();
        for (name, color) in [
            ("a.png", [200, 40, 40]),
            ("b.png", [40, 160, 60]),
            ("c.png", [40, 80, 200]),
        ] {
            image::RgbImage::from_pixel(320, 200, image::Rgb(color))
                .save(directory.path().join(name))
                .unwrap();
        }

        let store = Store::in_memory();
        store.register(directory.path().to_str().unwrap()).unwrap();
        let mut harness = Harness::builder()
            .with_size(vec2(1200.0, 800.0))
            .build_eframe(|creation| App::new(&creation.egui_ctx, store, None).unwrap());

        let folder = directory.path().file_name().unwrap().to_str().unwrap().to_owned();
        harness.get_by_label(&folder).click();
        harness.step();
        wait_for_images(&mut harness);

        (directory, harness)
    }

    fn wait_for_images(harness: &mut Harness<App>) {
        for _ in 0..500 {
            let app = harness.state_mut();
            let wanted = sorting(app).wanted();

            if wanted.iter().all(|path| app.images.get(path).is_some()) {
                harness.step();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the images never loaded");
    }

    fn sorting(app: &App) -> &Sorting {
        match &app.screen {
            Screen::Sorting(sorting) => sorting,
            Screen::Folders(_) => panic!("no folder is open"),
        }
    }

    fn press(harness: &mut Harness<App>, key: Key) {
        harness.key_press(key);
        harness.step();
        harness.step();
    }

    #[test]
    fn number_keys_vote_and_backspace_takes_it_back() {
        let (_directory, mut harness) = open_app();
        let first_pair = sorting(harness.state()).session.pair().cloned();

        press(&mut harness, Key::Num1);
        assert_eq!(sorting(harness.state()).session.strict.comparisons, 1);
        assert_ne!(sorting(harness.state()).session.pair().cloned(), first_pair);

        press(&mut harness, Key::Backspace);
        assert_eq!(sorting(harness.state()).session.pair().cloned(), first_pair);
    }

    #[test]
    fn the_button_votes_for_the_image_above_it() {
        let (_directory, mut harness) = open_app();
        let (_, file2) = sorting(harness.state()).session.pair().cloned().unwrap();

        harness.get_by_label("This one is better (2)").click();
        harness.step();
        harness.step();

        assert_eq!(sorting(harness.state()).session.strict.sorted[0], file2);
    }

    #[test]
    fn space_flips_between_the_two_images() {
        let (_directory, mut harness) = open_app();

        for expected in [Showing::Flip(0), Showing::Flip(1), Showing::Flip(0)] {
            press(&mut harness, Key::Space);
            assert_eq!(sorting(harness.state()).showing, expected);
        }

        press(&mut harness, Key::Escape);
        assert_eq!(sorting(harness.state()).showing, Showing::SideBySide);
    }

    #[test]
    fn votes_are_ignored_while_browsing_the_ranking() {
        let (_directory, mut harness) = open_app();
        harness.get_by_label("1. a.png").click();
        harness.step();
        harness.step();

        press(&mut harness, Key::Num1);
        press(&mut harness, Key::ArrowRight);

        let sorting = sorting(harness.state());
        assert_eq!(sorting.showing, Showing::Browse(1));
        assert_eq!(sorting.session.strict.comparisons, 0);
    }
}
