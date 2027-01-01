//! The windows. egui has no widget tree to keep in sync: `App::show` runs for every frame, draws
//! what the state says right now, and changes the state when something was clicked or pressed.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Button, Color32, Context, Key, Layout, Panel, ProgressBar, Rect, RichText, ScrollArea, Sense, Ui,
    UiBuilder, ViewportBuilder, ViewportId, vec2,
};

use crate::dialogs::{self, Dialog};
use crate::export::copy_ranked;
use crate::goal::{Goal, GoalKind};
use crate::images::{self, Images};
use crate::import::{self, Comparison, Outcome};
use crate::monitors::{Coverage, Monitors, Spread};
use crate::ranking::placement::QUESTIONS;
use crate::session::Session;
use crate::slideshow::{self, Settings};
use crate::store::{Folder, Store};
use crate::thumbnails;
use crate::view::View;

const GREEN: Color32 = Color32::from_rgb(74, 222, 128);
pub const AMBER: Color32 = Color32::from_rgb(251, 191, 36);
const BLUE: Color32 = Color32::from_rgb(37, 99, 235);

const EMERALD: Color32 = Color32::from_rgb(5, 150, 105);

/// Thumbnails get at least this wide. A wider ranking panel fits more of them side by side.
const THUMBNAIL_WIDTH: f32 = 120.0;
const THUMBNAIL_HEIGHT: f32 = 90.0;

const CELEBRATION: Duration = Duration::from_secs(5);

const FAVORITE_SPREAD: &str = "favorite_spread";
const GOAL_KIND: &str = "goal_kind";

pub struct App {
    store: Store,
    images: Images,
    thumbnails: Images,
    screen: Screen,
    message: Option<Message>,
    /// Sends the outcome of copying images, while that's going on in the background.
    copying: Option<Receiver<Message>>,
    monitors: Monitors,
    /// The ways to spread a pair over two monitors, the one in use first.
    spreads: Vec<Spread>,
    /// The way chosen last time, remembered between runs.
    favorite_spread: Option<Spread>,
    /// The kind of goal last chosen, in any folder.
    goal_kind: GoalKind,
    /// Shows only the images, on the whole monitor.
    is_full_screen: bool,
    /// The tray icon can stop it too, so this is read again when the window gets focus.
    is_slideshow_running: bool,
}

struct Message {
    text: String,
    is_error: bool,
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
    dialog: Option<Dialog>,
    goal: Option<Goal>,
    /// The goal being congratulated on, and until when.
    celebration: Option<(usize, Instant)>,
    /// Scrolls the ranking to this position in the next frame.
    scroll_to: Option<usize>,
    /// The image that was open in the ranking not shown now.
    open_in_other_ranking: Option<String>,
    /// Where the image being placed again was in the rating order when that began.
    placing_from: Option<usize>,
}

/// What the image area shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Showing {
    SideBySide,
    /// One image of the pair (0 or 1), to flip between them in place.
    Flip(usize),
    /// Each image of the pair fills one monitor.
    TwoMonitors,
    /// An image from the ranking, by position.
    Browse(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ranking {
    Strict,
    Rating,
}

impl Ranking {
    /// The folder's images in this order, best first.
    pub fn of(self, session: &Session) -> &[String] {
        match self {
            Ranking::Strict => &session.strict.sorted,
            Ranking::Rating => &session.estimate.ranked,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    OpenFolder(Folder),
    AddFolder(PathBuf),
    CloseFolder,
    Choose {
        is_first_better: bool,
    },
    Undo,
    Refine(bool),
    SwitchRanking(Ranking),
    PlaceAgain(String),
    StopPlacing,
    Show(Showing),
    ToggleFlip,
    ToggleTwoMonitors,
    ToggleFullScreen,
    NextSpread,
    Step(isize),
    Back,
    Rescan,
    AskForGoal {
        is_change: bool,
    },
    SetGoal {
        kind: GoalKind,
        target: usize,
        is_change: bool,
    },
    ClearGoal,
    AskForImport,
    CompareWith(Folder),
    Import {
        merge: bool,
    },
    AskForCopies,
    ChooseCopyDestination {
        count: usize,
        ranking: Ranking,
    },
    AskForWallpaper,
    StartSlideshow(Settings),
    StopSlideshow,
    CloseDialog,
}

impl Sorting {
    fn ranked(&self) -> &[String] {
        self.ranking.of(&self.session)
    }

    fn rating_of(&self, file: &str) -> Option<usize> {
        self.session.estimate.ranked.iter().position(|ranked| ranked == file)
    }

    /// While browsing, goes back to the image that was open in that order before.
    fn switch_ranking(&mut self, ranking: Ranking) {
        if ranking == self.ranking {
            return;
        }

        let open = match self.showing {
            Showing::Browse(position) => self.ranked().get(position).cloned(),
            _ => None,
        };
        let before = std::mem::replace(&mut self.open_in_other_ranking, open);
        self.ranking = ranking;

        if let Showing::Browse(position) = self.showing {
            match before.and_then(|file| self.ranked().iter().position(|ranked| *ranked == file)) {
                Some(position) => self.showing = Showing::Browse(position),
                None => self.scroll_to = Some(position),
            }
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
    pub fn new(
        context: &Context,
        store: Store,
        storage: Option<&dyn eframe::Storage>,
        thumbnail_directory: Option<PathBuf>,
    ) -> rusqlite::Result<App> {
        context.set_theme(egui::Theme::Dark);

        Ok(App {
            screen: Screen::Folders(store.folders()?),
            is_slideshow_running: store.running_slideshow()?.is_some(),
            store,
            images: Images::new(context, 4, 6, images::load),
            thumbnails: Images::new(context, 2, 400, move |path| {
                thumbnails::load(path, thumbnail_directory.as_deref())
            }),
            message: None,
            copying: None,
            monitors: Monitors::default(),
            spreads: Vec::new(),
            favorite_spread: storage.and_then(|storage| eframe::get_value(storage, FAVORITE_SPREAD)),
            goal_kind: storage
                .and_then(|storage| eframe::get_value(storage, GOAL_KIND))
                .unwrap_or_default(),
            is_full_screen: false,
        })
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let mut actions = Vec::new();

        if let Some(message) = self.copying.as_ref().and_then(|copying| copying.try_recv().ok()) {
            self.message = Some(message);
            self.copying = None;
        }

        if let Some(message) = &self.message {
            let mut is_dismissed = false;
            Panel::top("message").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(if message.is_error { AMBER } else { GREEN }, &message.text);
                    is_dismissed = ui.button("Dismiss").clicked();
                });
            });
            if is_dismissed {
                self.message = None;
            }
        }

        match &mut self.screen {
            Screen::Folders(folders) => show_folders(ui, folders, &mut actions),
            Screen::Sorting(sorting) => {
                if sorting.session.update_estimate() {
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }

                match &mut sorting.dialog {
                    Some(dialog) => dialog.show(ui.ctx(), &sorting.session, &mut actions),
                    None => read_keys(ui, sorting.showing, &mut actions),
                }

                // Files are usually added or deleted in some other program...
                if ui.input(|input| input.events.contains(&egui::Event::WindowFocused(true))) {
                    actions.push(Action::Rescan);
                }

                match self.spreads.first() {
                    Some(spread) if sorting.showing == Showing::TwoMonitors => {
                        if !self.monitors.has(*spread) {
                            // One was unplugged...
                            actions.push(Action::Back);
                        }
                        let second_monitor = self.monitors.number(spread.second);
                        show_two_monitors(ui, sorting, &mut self.images, second_monitor, &mut actions);
                    }
                    _ if self.is_full_screen && sorting.session.pair().is_some() => {
                        show_full_screen(ui, sorting, &mut self.images);
                    }
                    _ => {
                        let has_two_monitors = self.monitors.has_two();
                        Panel::top("header").show(ui, |ui| {
                            show_header(ui, sorting, has_two_monitors, self.is_slideshow_running, &mut actions);
                        });
                        Panel::right("ranking")
                            .default_size(300.0)
                            .show(ui, |ui| show_ranking(ui, sorting, &mut self.thumbnails, &mut actions));
                        show_comparison(ui, sorting, &mut self.images, &mut actions);
                    }
                }
                show_celebration(ui.ctx(), sorting.celebration);
            }
        }

        for action in actions {
            if let Err(error) = self.act(ui.ctx(), action) {
                self.message = Some(Message {
                    text: error.to_string(),
                    is_error: true,
                });
            }
        }
    }

    fn coverage(&self) -> Coverage {
        match &self.screen {
            Screen::Sorting(sorting) if sorting.showing == Showing::TwoMonitors => Coverage::Monitor(
                self.monitors
                    .number(self.spreads.first().map_or(0, |spread| spread.first)),
            ),
            Screen::Sorting(_) if self.is_full_screen => Coverage::CurrentMonitor,
            _ => Coverage::Window,
        }
    }

    fn act(&mut self, context: &Context, action: Action) -> Result<(), Box<dyn Error>> {
        let old_coverage = self.coverage();

        match (&mut self.screen, action) {
            (_, Action::OpenFolder(folder)) => {
                let session = Session::open(&mut self.store, folder)?;
                let goal = self.store.goal(&session.folder)?;
                self.screen = Screen::Sorting(Box::new(Sorting {
                    session,
                    showing: Showing::SideBySide,
                    ranking: Ranking::Strict,
                    view: View::default(),
                    dialog: None,
                    goal,
                    celebration: None,
                    scroll_to: None,
                    open_in_other_ranking: None,
                    placing_from: None,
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
            (_, Action::ToggleFullScreen) => self.is_full_screen = !self.is_full_screen,
            (_, Action::NextSpread) => {
                if !self.spreads.is_empty() {
                    self.spreads.rotate_left(1);
                    self.favorite_spread = self.spreads.first().copied();
                }
            }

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
                        let placing = sorting.session.placing().map(|(file, _)| file.to_owned());
                        sorting.session.choose(&mut self.store, is_first_better)?;

                        if let Some(file) = placing.filter(|_| sorting.session.placing().is_none())
                            && let (Some(from), Some(to)) = (sorting.placing_from, sorting.rating_of(&file))
                        {
                            sorting.switch_ranking(Ranking::Rating);
                            sorting.showing = Showing::Browse(to);
                            sorting.scroll_to = Some(to);
                            self.is_full_screen = false;
                            self.message = Some(Message {
                                text: format!("Placed again in the rating order: from {} to {}.", from + 1, to + 1),
                                is_error: false,
                            });
                        }
                    }
                    Action::Undo => {
                        sorting.session.undo(&self.store)?;
                        if sorting.session.placing().is_some() && matches!(sorting.showing, Showing::Browse(_)) {
                            sorting.showing = Showing::SideBySide;
                        }
                    }
                    Action::Refine(refining) => sorting.session.refining = refining,
                    Action::SwitchRanking(ranking) => sorting.switch_ranking(ranking),
                    Action::PlaceAgain(file) => {
                        sorting.placing_from = sorting.rating_of(&file);
                        sorting.session.place_again(&file);
                        sorting.showing = Showing::SideBySide;
                    }
                    Action::StopPlacing => sorting.session.stop_placing(),
                    Action::Show(showing) => sorting.showing = showing,
                    Action::ToggleFlip => {
                        sorting.showing = match sorting.showing {
                            Showing::Flip(shown) => Showing::Flip(1 - shown),
                            _ => Showing::Flip(0),
                        }
                    }
                    Action::ToggleTwoMonitors => {
                        if sorting.showing == Showing::TwoMonitors {
                            sorting.showing = Showing::SideBySide;
                        } else if self.monitors.has_two() {
                            self.spreads = self.monitors.spreads(self.favorite_spread);
                            sorting.showing = Showing::TwoMonitors;
                        } else {
                            self.is_full_screen = !self.is_full_screen;
                        }
                    }
                    Action::Step(step) => {
                        if let Showing::Browse(position) = sorting.showing {
                            let last = sorting.ranked().len().saturating_sub(1);
                            let position = position.saturating_add_signed(step).min(last);
                            sorting.showing = Showing::Browse(position);
                            sorting.scroll_to = Some(position);
                        }
                    }
                    Action::Back if sorting.showing == Showing::SideBySide => self.is_full_screen = false,
                    Action::Back => sorting.showing = Showing::SideBySide,
                    Action::Rescan => {
                        self.is_slideshow_running = self.store.running_slideshow()?.is_some();
                        sorting.session.rescan(&mut self.store)?;
                    }

                    Action::AskForGoal { is_change } => {
                        let session = &sorting.session;
                        let is_possible = |kind| kind == GoalKind::ToDo || session.can_have_total();
                        let (kind, target) = match sorting.goal {
                            Some(goal) if is_possible(goal.kind) => (goal.kind, goal.target),
                            _ => {
                                let kind = Some(self.goal_kind).filter(|kind| is_possible(*kind));
                                let kind = kind.unwrap_or_default();
                                (kind, session.suggested_goals(kind)[0])
                            }
                        };
                        sorting.dialog = Some(Dialog::Goal {
                            kind,
                            target,
                            is_change,
                            wants_focus: true,
                        });
                    }
                    Action::SetGoal {
                        kind,
                        target,
                        is_change,
                    } => {
                        sorting.dialog = None;
                        // Without a choice, the one made before still counts.
                        if sorting.session.can_have_total() {
                            self.goal_kind = kind;
                        }
                        sorting.goal = Some(match sorting.goal {
                            Some(goal) if is_change && goal.kind == kind => Goal { target, ..goal },
                            _ => Goal::new(kind, target, sorting.session.count_for(kind)),
                        });
                        self.store.save_goal(&sorting.session.folder, sorting.goal)?;
                    }
                    Action::ClearGoal => {
                        sorting.goal = None;
                        self.store.save_goal(&sorting.session.folder, None)?;
                    }

                    Action::AskForImport => {
                        let mut folders = self.store.folders()?;
                        folders.retain(|folder| *folder != sorting.session.folder);
                        sorting.dialog = Some(Dialog::Import(dialogs::Import::new(folders)));
                    }
                    Action::CompareWith(source) => {
                        if let Some(Dialog::Import(import)) = &mut sorting.dialog {
                            import.comparison = Some(Comparison::start(&source, &sorting.session.folder));
                            import.source = Some(source);
                            import.is_asking_to_merge = false;
                        }
                    }
                    Action::Import { merge } => {
                        let Some(Dialog::Import(import)) = &mut sorting.dialog else {
                            return Ok(());
                        };
                        let (Some(source), Some(comparison)) = (&import.source, &mut import.comparison) else {
                            return Ok(());
                        };
                        let Some(Ok(compared)) = comparison.result() else {
                            return Ok(());
                        };
                        let folder = sorting.session.folder.clone();

                        match import::run(&mut self.store, &folder, source, import.order, &compared.matches, merge)? {
                            Outcome::NeedsMerge => import.is_asking_to_merge = true,
                            Outcome::NothingToImport => {
                                return Err("That folder has nothing to import: it hasn't been sorted yet.".into());
                            }
                            Outcome::Imported(summary) => {
                                sorting.dialog = None;
                                sorting.session = Session::open(&mut self.store, folder)?;
                                self.message = Some(Message {
                                    text: imported(&summary),
                                    is_error: false,
                                });
                            }
                        }
                    }

                    Action::AskForCopies => {
                        sorting.dialog = Some(Dialog::CopyTop {
                            count: sorting.session.files.len().min(50),
                            ranking: Ranking::Rating,
                        });
                    }
                    Action::ChooseCopyDestination { count, ranking } => {
                        let Some(destination) = rfd::FileDialog::new().pick_folder() else {
                            return Ok(());
                        };
                        if dunce::canonicalize(&destination)? == dunce::canonicalize(&sorting.session.folder.path)? {
                            return Err("Pick a different folder than the one being copied from.".into());
                        }
                        sorting.dialog = None;
                        let images = dialogs::best(&sorting.session, count, ranking);
                        self.copying = Some(start_copying(images, destination, context.clone()));
                    }

                    Action::AskForWallpaper => {
                        let mut settings = self.store.slideshow_settings()?.unwrap_or(Settings {
                            ranking: sorting.ranking,
                            ..Settings::default()
                        });
                        // They can come from a larger folder.
                        settings.count = settings.count.min(sorting.session.files.len());
                        sorting.dialog = Some(Dialog::Wallpaper(settings));
                    }
                    Action::StartSlideshow(settings) => {
                        sorting.dialog = None;
                        let mut images = dialogs::best(&sorting.session, settings.count, settings.ranking);
                        if settings.is_random {
                            fastrand::shuffle(&mut images);
                        }
                        self.store.start_slideshow(settings, &images)?;
                        if let Some(database) = self.store.file() {
                            slideshow::launch(&database)?;
                        }
                        self.is_slideshow_running = true;
                    }
                    Action::StopSlideshow => {
                        self.store.stop_slideshow()?;
                        self.is_slideshow_running = false;
                    }

                    Action::CloseDialog => sorting.dialog = None,

                    Action::OpenFolder(_)
                    | Action::AddFolder(_)
                    | Action::CloseFolder
                    | Action::ToggleFullScreen
                    | Action::NextSpread => {}
                }

                if let Some(goal) = &mut sorting.goal {
                    let before = *goal;
                    if goal.update(sorting.session.count_for(goal.kind)) {
                        sorting.celebration = Some((goal.target, Instant::now() + CELEBRATION));
                        sorting.goal = None;
                    }
                    if sorting.goal != Some(before) {
                        self.store.save_goal(&sorting.session.folder, sorting.goal)?;
                    }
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

        let is_maximized = context.input(|input| input.viewport().maximized == Some(true));
        for command in old_coverage.change_to(self.coverage(), is_maximized) {
            context.send_viewport_cmd(command);
        }

        context.request_repaint();

        Ok(())
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.monitors = Monitors::of_window(frame);
        self.show(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, FAVORITE_SPREAD, &self.favorite_spread);
        eframe::set_value(storage, GOAL_KIND, &self.goal_kind);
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
            actions.push(Action::NextSpread);
        }
        if pressed(Key::F11) && showing != Showing::TwoMonitors {
            actions.push(Action::ToggleFullScreen);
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

fn show_comparison(ui: &mut Ui, sorting: &mut Sorting, images: &mut Images, actions: &mut Vec<Action>) {
    egui::CentralPanel::default().show(ui, |ui| {
        let area = ui.available_rect_before_wrap();

        if let Showing::Browse(position) = sorting.showing {
            let Some(file) = sorting.ranked().get(position).cloned() else {
                return;
            };
            let caption = format!("{} / {}   {file}", position + 1, sorting.ranked().len());
            let can_place_again = sorting.session.can_place_again(&file);

            show_image(
                ui,
                area,
                &sorting.session.path_of(&file),
                &mut sorting.view,
                images,
                |ui| {
                    ui.label(caption);
                    ui.columns(2, |halves| {
                        halves[0].with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if ui.button("Back to comparing (Esc)").clicked() {
                                actions.push(Action::Back);
                            }
                        });
                        halves[1].with_layout(Layout::left_to_right(Align::Min), |ui| {
                            let place_again = ui.add_enabled(can_place_again, Button::new("Place this again"));
                            if place_again
                                .on_hover_text(format!(
                                    "For an image that's in the wrong place: {QUESTIONS} new questions replace its \
                                     old votes in the rating order."
                                ))
                                .clicked()
                            {
                                actions.push(Action::PlaceAgain(file.clone()));
                            }
                        });
                    });
                },
            );
            return;
        }

        let Some((file1, file2)) = sorting.session.pair().cloned() else {
            show_done(ui, sorting, actions);
            return;
        };

        let shown = pair_areas(area, sorting.showing);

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

fn show_header(
    ui: &mut Ui,
    sorting: &Sorting,
    has_two_monitors: bool,
    is_slideshow_running: bool,
    actions: &mut Vec<Action>,
) {
    let strict = &sorting.session.strict;

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button("All folders").clicked() {
            actions.push(Action::CloseFolder);
        }
        ui.scope(|ui| {
            ui.set_max_width(200.0);
            ui.add(egui::Label::new(RichText::new(&sorting.session.folder.label).heading()).truncate());
        });
        ui.label(format!(
            "Placed: {} / {}",
            sorting.session.placed.len(),
            sorting.session.files.len()
        ));
        if let Some((_, answered)) = sorting.session.placing() {
            let question = answered + 1;
            ui.colored_label(AMBER, format!("Placing again: question {question} of {QUESTIONS}"));
            if ui.button("Stop").clicked() {
                actions.push(Action::StopPlacing);
            }
        } else if strict.is_recheck {
            ui.colored_label(AMBER, "Double-checking a placed image");
        }
        if sorting.session.placing().is_none()
            && sorting.session.refining
            && sorting.session.refinement_pair().is_some()
        {
            show_accuracy(ui, &sorting.session);
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let has_pair = sorting.session.pair().is_some();

            if ui.button("Undo (Backspace)").clicked() {
                actions.push(Action::Undo);
            }
            if has_two_monitors && ui.add_enabled(has_pair, Button::new("Two monitors (F)")).clicked() {
                actions.push(Action::ToggleTwoMonitors);
            }
            if ui.add_enabled(has_pair, Button::new("Full screen (F11)")).clicked() {
                actions.push(Action::ToggleFullScreen);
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
    ui.horizontal(|ui| {
        show_goal(ui, sorting, actions);

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Copy the best…").clicked() {
                actions.push(Action::AskForCopies);
            }
            if cfg!(windows) && ui.button("Set as wallpaper…").clicked() {
                actions.push(Action::AskForWallpaper);
            }
            if is_slideshow_running && ui.button("Stop slideshow").clicked() {
                actions.push(Action::StopSlideshow);
            }
            if ui.button("Import an order…").clicked() {
                actions.push(Action::AskForImport);
            }
        });
    });
    ui.add_space(4.0);
}

fn show_ranking(ui: &mut Ui, sorting: &mut Sorting, thumbnails: &mut Images, actions: &mut Vec<Action>) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        for (ranking, label) in [(Ranking::Strict, "Strict order"), (Ranking::Rating, "Rating order")] {
            if ui.selectable_label(sorting.ranking == ranking, label).clicked() {
                actions.push(Action::SwitchRanking(ranking));
            }
        }
    });
    ui.horizontal(|ui| {
        ui.colored_label(GREEN, "Placed");
        ui.colored_label(AMBER, "Not yet placed");
    });
    ui.separator();

    let scroll_to = sorting.scroll_to.take();
    let files = sorting.ranked();
    let gap = ui.spacing().item_spacing.y;
    let scroll_bar = ui.spacing().scroll.allocated_width();
    let width = ui.available_width() - scroll_bar;
    let columns = ((width / THUMBNAIL_WIDTH) as usize).max(1);
    let cell = vec2((width - gap * (columns - 1) as f32) / columns as f32, THUMBNAIL_HEIGHT);

    // Each order keeps its own scroll position.
    let mut scroll_area = ScrollArea::vertical().id_salt(sorting.ranking).auto_shrink(false);
    if let Some(position) = scroll_to {
        let above = (position / columns) as f32 * (cell.y + gap);
        scroll_area = scroll_area.vertical_scroll_offset((above - (ui.available_height() - cell.y) / 2.0).max(0.0));
    }

    scroll_area.show_rows(ui, cell.y, files.len().div_ceil(columns), |ui, rows| {
        let shown = rows.start * columns..(rows.end * columns).min(files.len());
        // A little further than what's visible, for scrolling.
        let soon = shown.end..(shown.end + 4 * columns).min(files.len());
        let wanted: Vec<PathBuf> = shown
            .chain(soon)
            .map(|position| sorting.session.path_of(&files[position]))
            .collect();
        thumbnails.want(&wanted);

        for row in rows {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;

                for position in (row * columns..(row + 1) * columns).take_while(|&position| position < files.len()) {
                    if show_thumbnail(ui, cell, sorting, position, &files[position], thumbnails).clicked() {
                        actions.push(Action::Show(Showing::Browse(position)));
                    }
                }
            });
        }
    });
}

/// One image of the ranking, with its position in the corner.
fn show_thumbnail(
    ui: &mut Ui,
    size: egui::Vec2,
    sorting: &Sorting,
    position: usize,
    file: &str,
    thumbnails: &mut Images,
) -> egui::Response {
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    let label = format!("{}. {file}", position + 1);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));

    let painter = ui.painter_at(area);
    let color = if sorting.session.placed.contains(file) {
        GREEN
    } else {
        AMBER
    };
    let is_open = sorting.showing == Showing::Browse(position);

    painter.rect_filled(area, 4.0, ui.visuals().extreme_bg_color);

    match thumbnails.get(&sorting.session.path_of(file)) {
        Some(Ok(picture)) => View::default().draw(ui, area, picture),
        Some(Err(_)) => {
            painter.text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                "Couldn't open",
                egui::FontId::proportional(12.0),
                ui.visuals().weak_text_color(),
            );
        }
        None => {}
    }

    let number = painter.layout_no_wrap((position + 1).to_string(), egui::FontId::proportional(13.0), color);
    let badge = Rect::from_min_size(area.min, number.size() + vec2(10.0, 4.0));
    painter.rect_filled(badge, 4.0, Color32::from_black_alpha(190));
    painter.galley(badge.min + vec2(5.0, 2.0), number, color);

    if is_open || response.hovered() {
        let stroke = egui::Stroke::new(2.0, if is_open { BLUE } else { Color32::GRAY });
        painter.rect_stroke(area, 4.0, stroke, egui::StrokeKind::Inside);
    }

    response.on_hover_text(label)
}

fn show_done(ui: &mut Ui, sorting: &Sorting, actions: &mut Vec<Action>) {
    let session = &sorting.session;

    ui.vertical_centered(|ui| {
        ui.add_space(80.0);
        ui.heading(if session.files.is_empty() {
            "No images in this folder"
        } else {
            "Sorting done"
        });
        ui.add_space(12.0);

        if session.refinement_pair().is_none() {
            ui.weak("There is nothing useful left to compare.");
        } else {
            show_accuracy(ui, session);
            ui.add_space(12.0);
            if primary_button(ui, "Keep refining ratings").clicked() {
                actions.push(Action::Refine(true));
            }
        }

        if let Some(goal) = sorting.goal {
            ui.weak(match session.refinement_pair() {
                Some(_) if goal.kind == GoalKind::ToDo => "Keep refining to reach your goal.",
                _ => "Your goal is kept for when this folder gets more images.",
            });
        }
    });
}

/// How good the rating order is by now, so that the user knows when it's enough.
fn show_accuracy(ui: &mut Ui, session: &Session) {
    let far_off = session.estimate.far_off;
    let text = format!("About {far_off} images may be far from their place");

    let label = if far_off * 100 <= session.files.len() {
        ui.colored_label(GREEN, format!("{text}: good enough to stop"))
    } else {
        ui.colored_label(AMBER, text)
    };
    label.on_hover_text("Images that are probably off by more than a tenth of the rating order.");
}

fn show_goal(ui: &mut Ui, sorting: &Sorting, actions: &mut Vec<Action>) {
    let Some(goal) = sorting.goal else {
        if ui.button("Set a goal…").clicked() {
            actions.push(Action::AskForGoal { is_change: false });
        }
        return;
    };

    let count = sorting.session.count_for(goal.kind);
    ui.label(format!("Goal: {} / {}", goal.done(count), goal.target));
    ui.add(
        ProgressBar::new(goal.progress(count))
            .desired_width(140.0)
            .desired_height(8.0)
            .fill(EMERALD),
    );

    if ui.button("Change…").clicked() {
        actions.push(Action::AskForGoal { is_change: true });
    }
    if ui.button("Clear").clicked() {
        actions.push(Action::ClearGoal);
    }
}

/// Drawn over everything, and never in the way of a click.
fn show_celebration(context: &Context, celebration: Option<(usize, Instant)>) {
    let Some((target, until)) = celebration else { return };
    let Some(left) = until.checked_duration_since(Instant::now()) else {
        return;
    };
    let ratings = if target == 1 { "rating" } else { "ratings" };

    egui::Area::new(egui::Id::unique("celebration"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 80.0))
        .interactable(false)
        .show(context, |ui| {
            egui::Frame::new()
                .fill(EMERALD)
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(32, 16))
                .show(ui, |ui| {
                    let text = format!("Goal reached: {target} {ratings}!");
                    ui.label(RichText::new(text).size(24.0).strong().color(Color32::WHITE));
                });
        });

    context.request_repaint_after(left);
}

fn imported(summary: &import::Summary) -> String {
    let mut text = format!(
        "Matched {} images and imported {} votes.",
        summary.matched, summary.votes_added
    );
    if summary.conflicts > 0 {
        text += &format!(
            " Kept your existing choice over {} conflicting votes.",
            summary.conflicts
        );
    }

    text
}

fn start_copying(images: Vec<PathBuf>, destination: PathBuf, context: Context) -> Receiver<Message> {
    let (sender, receiver) = channel();

    std::thread::spawn(move || {
        let message = match copy_ranked(&images, &destination) {
            Ok(failed) if failed.is_empty() => Message {
                text: format!("Copied {} images to {}.", images.len(), destination.display()),
                is_error: false,
            },
            Ok(failed) => Message {
                text: format!("{} of {} images couldn't be copied.", failed.len(), images.len()),
                is_error: true,
            },
            Err(error) => Message {
                text: format!("Couldn't copy the images: {error}"),
                is_error: true,
            },
        };
        // Nobody is listening any more if the app was closed...
        let _ = sender.send(message);
        context.request_repaint();
    });

    receiver
}

/// Where to draw which image of the pair (0 or 1).
fn pair_areas(area: Rect, showing: Showing) -> Vec<(usize, Rect)> {
    if let Showing::Flip(index) = showing {
        return vec![(index, area)];
    }

    let (left, right) = area.split_left_right_at_fraction(0.5);

    vec![
        (0, left.with_max_x(left.max.x - 4.0)),
        (1, right.with_min_x(right.min.x + 4.0)),
    ]
}

/// Only the pair, on one whole monitor.
fn show_full_screen(ui: &mut Ui, sorting: &mut Sorting, images: &mut Images) {
    let Some((file1, file2)) = sorting.session.pair().cloned() else {
        return;
    };
    let paths = [sorting.session.path_of(&file1), sorting.session.path_of(&file2)];
    let goal = goal_count(sorting);

    show_filled(ui, goal.as_deref(), |ui, area| {
        for (index, area) in pair_areas(area, sorting.showing) {
            show_picture(ui, area, &paths[index], &mut sorting.view, images);
        }
    });
}

fn goal_count(sorting: &Sorting) -> Option<String> {
    let goal = sorting.goal?;
    let done = goal.done(sorting.session.count_for(goal.kind));

    Some(format!("{done} / {}", goal.target))
}

/// Fills both monitors. This window takes one, and a second window the other.
fn show_two_monitors(
    ui: &mut Ui,
    sorting: &mut Sorting,
    images: &mut Images,
    second_monitor: usize,
    actions: &mut Vec<Action>,
) {
    let Some((file1, file2)) = sorting.session.pair().cloned() else {
        return;
    };
    let (path1, path2) = (sorting.session.path_of(&file1), sorting.session.path_of(&file2));
    let celebration = sorting.celebration;
    let goal = goal_count(sorting);
    let view = &mut sorting.view;

    show_filled(ui, goal.as_deref(), |ui, area| {
        show_picture(ui, area, &path1, view, images)
    });

    let second_window = ViewportBuilder::default()
        .with_title("Image Sorter: second monitor")
        .with_monitor(second_monitor);

    ui.ctx()
        .show_viewport_immediate(ViewportId::from_hash_of("second monitor"), second_window, |ui, _| {
            read_keys(ui, Showing::TwoMonitors, actions);
            show_filled(ui, goal.as_deref(), |ui, area| {
                show_picture(ui, area, &path2, view, images)
            });
            show_celebration(ui.ctx(), celebration);

            if ui.input(|input| input.viewport().close_requested()) {
                actions.push(Action::Back);
            }
        });
}

/// Images on black and nothing else, except a dim count of the goal in the corner.
fn show_filled(ui: &mut Ui, goal: Option<&str>, show_images: impl FnOnce(&mut Ui, Rect)) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(Color32::BLACK))
        .show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            show_images(ui, area);

            if let Some(goal) = goal {
                let corner = area.min + vec2(16.0, 16.0);
                ui.painter().text(
                    corner,
                    egui::Align2::LEFT_TOP,
                    goal,
                    egui::FontId::proportional(13.0),
                    Color32::from_white_alpha(110),
                );
            }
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

pub fn primary_button(ui: &mut Ui, text: &str) -> egui::Response {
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
            .build_eframe(|creation| App::new(&creation.egui_ctx, store, None, None).unwrap());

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
    fn refining_shows_how_accurate_the_rating_order_is() {
        let (_directory, mut harness) = open_app();
        // b over a, then a over c: nobody compared b and c.
        press(&mut harness, Key::Num1);
        wait_for_images(&mut harness);
        press(&mut harness, Key::Num2);
        while sorting_mut(harness.state_mut()).session.update_estimate() {
            std::thread::sleep(Duration::from_millis(1));
        }
        harness.step();

        click(&mut harness, "Keep refining ratings");

        harness.get_by_label_contains("images may be far from their place");
        let (file1, file2) = sorting(harness.state()).session.pair().cloned().unwrap();
        assert!([&file1, &file2].contains(&&"b.png".to_owned()) && [&file1, &file2].contains(&&"c.png".to_owned()));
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

    #[test]
    fn an_image_can_be_placed_again_while_browsing() {
        let (directory, mut harness) = open_app();
        for index in 0..12 {
            std::fs::copy(
                directory.path().join("a.png"),
                directory.path().join(format!("d{index:02}.png")),
            )
            .unwrap();
        }
        let app = harness.state_mut();
        let Screen::Sorting(open) = &mut app.screen else {
            unreachable!()
        };
        open.session.rescan(&mut app.store).unwrap();
        while let Some((file1, file2)) = open.session.pair().cloned() {
            open.session.choose(&mut app.store, file1 < file2).unwrap();
        }
        while open.session.update_estimate() {
            std::thread::sleep(Duration::from_millis(1));
        }
        // The one with the fewest opponents so far.
        let file = open
            .session
            .files
            .iter()
            .find(|file| open.session.can_place_again(file))
            .cloned()
            .expect("some image has met few enough others");
        let from = open.rating_of(&file).unwrap();
        open.ranking = Ranking::Rating;
        open.showing = Showing::Browse(from);
        harness.step();

        click(&mut harness, "Place this again");
        for question in 1..=QUESTIONS {
            harness.get_by_label(&format!("Placing again: question {question} of {QUESTIONS}"));
            wait_for_images(&mut harness);
            press(&mut harness, Key::Num1);
        }

        harness.get_by_label_contains(&format!("Placed again in the rating order: from {} to", from + 1));
        let sorting = sorting(harness.state());
        assert_eq!(sorting.showing, Showing::Browse(sorting.rating_of(&file).unwrap()));
    }

    #[test]
    fn each_order_remembers_its_open_image() {
        let (_directory, mut harness) = open_app();
        click(&mut harness, "3. c.png");
        assert_eq!(sorting(harness.state()).showing, Showing::Browse(2));

        click(&mut harness, "Rating order");
        assert_eq!(sorting(harness.state()).showing, Showing::Browse(2));
        click(&mut harness, "1. a.png");

        click(&mut harness, "Strict order");
        assert_eq!(sorting(harness.state()).showing, Showing::Browse(2));
        click(&mut harness, "Rating order");
        assert_eq!(sorting(harness.state()).showing, Showing::Browse(0));
    }

    #[test]
    fn clicking_a_thumbnail_browses_from_there() {
        let (_directory, mut harness) = open_app();
        for _ in 0..500 {
            harness.step();
            let app = harness.state_mut();
            let session = &sorting(app).session;
            let paths: Vec<PathBuf> = session.files.iter().map(|file| session.path_of(file)).collect();
            if paths.iter().all(|path| matches!(app.thumbnails.get(path), Some(Ok(_)))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        click(&mut harness, "2. b.png");
        assert!(sorting(harness.state()).showing == Showing::Browse(1));

        press(&mut harness, Key::ArrowRight);
        assert!(sorting(harness.state()).showing == Showing::Browse(2));
    }

    #[test]
    fn reaching_a_goal_is_celebrated_and_clears_it() {
        let (_directory, mut harness) = open_app();
        click(&mut harness, "Set a goal…");
        harness.step();

        // The field has the keyboard, so this replaces the suggested goal and must not vote...
        harness.event(egui::Event::Text("1".to_owned()));
        press(&mut harness, Key::Num1);
        assert_eq!(sorting(harness.state()).session.strict.comparisons, 0);

        press(&mut harness, Key::Enter);
        harness.get_by_label("Goal: 0 / 1");
        press(&mut harness, Key::Num1);

        harness.get_by_label("Goal reached: 1 rating!");
        harness.get_by_label("Set a goal…");
        let app = harness.state();
        assert_eq!(app.store.goal(&sorting(app).session.folder).unwrap(), None);
    }

    #[test]
    fn a_goal_can_be_a_total_and_the_kind_is_remembered() {
        let (_directory, mut harness) = open_app();
        press(&mut harness, Key::Num1);
        wait_for_images(&mut harness);
        click(&mut harness, "Set a goal…");
        harness.step();
        click(&mut harness, "Total ratings");
        harness.step();

        // Already done, so it can't be a goal...
        harness.event(egui::Event::Text("1".to_owned()));
        press(&mut harness, Key::Enter);
        assert!(sorting(harness.state()).goal.is_none());

        let Some(Dialog::Goal { target, .. }) = &mut sorting_mut(harness.state_mut()).dialog else {
            panic!("the goal dialog closed");
        };
        assert_eq!(*target, 1);
        *target = 2;
        harness.step();
        click(&mut harness, "Start");
        harness.get_by_label("Goal: 1 / 2");
        press(&mut harness, Key::Num1);
        harness.get_by_label("Goal reached: 2 ratings!");

        click(&mut harness, "Set a goal…");
        // Suggests what the comparisons bar will end at.
        harness.get_by_label("2 of about 3 comparisons so far.");
        let Some(Dialog::Goal { kind, target, .. }) = &sorting(harness.state()).dialog else {
            panic!("the goal dialog didn't open");
        };
        assert_eq!((*kind, *target), (GoalKind::Total, 3));
    }

    #[test]
    fn a_total_is_not_offered_once_every_image_is_placed() {
        let (_directory, mut harness) = open_app();
        harness.state_mut().goal_kind = GoalKind::Total;
        while sorting(harness.state()).session.can_have_total() {
            press(&mut harness, Key::Num1);
            wait_for_images(&mut harness);
        }

        click(&mut harness, "Set a goal…");
        harness.step();
        click(&mut harness, "Total ratings");
        press(&mut harness, Key::Enter);

        assert_eq!(sorting(harness.state()).goal.unwrap().kind, GoalKind::ToDo);
        assert_eq!(harness.state().goal_kind, GoalKind::Total);
    }

    #[test]
    fn escape_closes_the_goal_dialog_while_its_field_is_active() {
        let (_directory, mut harness) = open_app();
        click(&mut harness, "Set a goal…");

        press(&mut harness, Key::Escape);

        assert!(sorting(harness.state()).dialog.is_none());
    }

    #[test]
    fn an_order_can_be_imported_from_another_folder() {
        let (directory, mut harness) = open_app();
        let copies = tempfile::tempdir().unwrap();
        for name in ["a.png", "b.png", "c.png"] {
            std::fs::copy(directory.path().join(name), copies.path().join(name)).unwrap();
        }
        let app = harness.state_mut();
        let source = app.store.register(copies.path().to_str().unwrap()).unwrap();
        let mut session = Session::open(&mut app.store, source.clone()).unwrap();
        while let Some((file1, file2)) = session.pair().cloned() {
            session.choose(&mut app.store, file1 > file2).unwrap();
        }

        click(&mut harness, "Import an order…");
        harness
            .state_mut()
            .act(&Context::default(), Action::CompareWith(source))
            .unwrap();
        for _ in 0..500 {
            harness.step();
            if harness.query_by_label("3 of this folder's 3 images match.").is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        click(&mut harness, "Import");

        let sorting = sorting(harness.state());
        assert!(sorting.dialog.is_none());
        assert_eq!(sorting.session.strict.placed(), ["c.png", "b.png", "a.png"]);
        harness.get_by_label_contains("Matched 3 images");
    }

    #[test]
    fn the_best_images_become_a_slideshow() {
        let (directory, mut harness) = open_app();
        press(&mut harness, Key::Num2);
        while sorting_mut(harness.state_mut()).session.update_estimate() {
            std::thread::sleep(Duration::from_millis(1));
        }

        click(&mut harness, "Set as wallpaper…");
        let Some(Dialog::Wallpaper(settings)) = &mut sorting_mut(harness.state_mut()).dialog else {
            panic!("the dialog isn't open");
        };
        let chosen = Settings {
            count: 2,
            ranking: Ranking::Rating,
            seconds: 30,
            is_random: false,
            takes_turns: true,
        };
        *settings = chosen;
        let best = sorting(harness.state()).session.estimate.ranked[..2].to_vec();
        harness.step();
        click(&mut harness, "Start");

        let folder = dunce::canonicalize(directory.path()).unwrap();
        let slideshow = harness.state().store.slideshow().unwrap().unwrap();
        let shown: Vec<PathBuf> = slideshow
            .deck
            .iter()
            .map(|image| dunce::canonicalize(image).unwrap())
            .collect();
        assert_eq!(shown, [folder.join(&best[0]), folder.join(&best[1])]);

        assert_eq!(offered_settings(&mut harness), chosen);

        click(&mut harness, "Stop slideshow");
        assert_eq!(harness.state().store.running_slideshow().unwrap(), None);
        assert!(harness.query_by_label("Stop slideshow").is_none());
        assert_eq!(offered_settings(&mut harness), chosen);
    }

    /// What the wallpaper dialog starts out with.
    fn offered_settings(harness: &mut Harness<App>) -> Settings {
        click(harness, "Set as wallpaper…");
        let Some(Dialog::Wallpaper(settings)) = sorting_mut(harness.state_mut()).dialog.take() else {
            panic!("the dialog isn't open");
        };
        harness.step();

        settings
    }

    fn click(harness: &mut Harness<App>, label: &str) {
        harness.get_by_label(label).click();
        harness.step();
        harness.step();
    }

    fn sorting_mut(app: &mut App) -> &mut Sorting {
        match &mut app.screen {
            Screen::Sorting(sorting) => sorting,
            Screen::Folders(_) => panic!("no folder is open"),
        }
    }

    #[test]
    fn f_uses_two_monitors_only_where_there_are_two() {
        let (_directory, mut harness) = open_app();

        // The test has no window, so it has no monitors either...
        press(&mut harness, Key::F);
        assert!(harness.state().is_full_screen);
        assert_eq!(harness.state().coverage(), Coverage::CurrentMonitor);
        press(&mut harness, Key::Num1);
        assert_eq!(sorting(harness.state()).session.strict.comparisons, 1);
        press(&mut harness, Key::Escape);
        assert_eq!(harness.state().coverage(), Coverage::Window);

        let app = harness.state_mut();
        app.monitors = Monitors::new(&[(0, 0), (-1920, 0), (1920, 0)], Some((0, 0)));
        app.act(&Context::default(), Action::ToggleTwoMonitors).unwrap();
        assert_eq!(app.coverage(), Coverage::Monitor(0));
        app.act(&Context::default(), Action::NextSpread).unwrap();
        assert_eq!(app.coverage(), Coverage::Monitor(2));
        assert_eq!(app.favorite_spread, Some(Spread { first: 2, second: 1 }));
    }

    #[test]
    fn unplugging_a_monitor_goes_back_to_the_window() {
        let (_directory, mut harness) = open_app();
        let app = harness.state_mut();
        app.monitors = Monitors::new(&[(0, 0), (1920, 0)], Some((0, 0)));
        app.act(&Context::default(), Action::ToggleTwoMonitors).unwrap();

        // The next frame finds no second monitor.
        harness.step();

        assert_eq!(harness.state().coverage(), Coverage::Window);
    }
}
