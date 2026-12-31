//! The dialogs that open on top of a folder. While one is open, the voting keys do nothing.

use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{ComboBox, Context, DragValue, Id, Key, Modal, ProgressBar, Ui};

use crate::app::{AMBER, Action, Ranking, primary_button};
use crate::goal::GoalKind;
use crate::import::{Compared, Comparison, SourceOrder};
use crate::session::Session;
use crate::slideshow::{MAX_SECONDS, MIN_SECONDS, Settings};
use crate::store::Folder;

pub enum Dialog {
    Goal {
        kind: GoalKind,
        target: usize,
        /// Changing a goal keeps what's been done so far; a new one starts from zero.
        is_change: bool,
        /// Puts the cursor in the field in the next frame.
        wants_focus: bool,
    },
    Import(Import),
    CopyTop {
        count: usize,
        ranking: Ranking,
    },
    Wallpaper(Settings),
}

pub struct Import {
    /// The folders that could be imported from.
    pub folders: Vec<Folder>,
    pub source: Option<Folder>,
    pub comparison: Option<Comparison>,
    pub order: SourceOrder,
    pub is_asking_to_merge: bool,
}

impl Import {
    pub fn new(folders: Vec<Folder>) -> Import {
        Import {
            folders,
            source: None,
            comparison: None,
            order: SourceOrder::Strict,
            is_asking_to_merge: false,
        }
    }
}

impl Dialog {
    pub fn show(&mut self, context: &Context, session: &Session, actions: &mut Vec<Action>) {
        let response = Modal::new(Id::unique("dialog")).show(context, |ui| {
            ui.set_width(440.0);
            ui.spacing_mut().item_spacing.y = 10.0;

            match self {
                Dialog::Goal {
                    kind,
                    target,
                    is_change,
                    wants_focus,
                } => show_goal(ui, session, kind, target, *is_change, wants_focus, actions),
                Dialog::Import(import) => import.show(ui, session, actions),
                Dialog::CopyTop { count, ranking } => show_copy_top(ui, session, count, ranking, actions),
                Dialog::Wallpaper(settings) => show_wallpaper(ui, session, settings, actions),
            }
        });

        if response.should_close() {
            actions.push(Action::CloseDialog);
        }
    }
}

fn show_goal(
    ui: &mut Ui,
    session: &Session,
    kind: &mut GoalKind,
    target: &mut usize,
    is_change: bool,
    wants_focus: &mut bool,
    actions: &mut Vec<Action>,
) {
    let count = session.count_for(*kind);

    ui.heading(if is_change { "Change goal" } else { "Set a goal" });
    let old_kind = *kind;
    ui.horizontal(|ui| {
        ui.radio_value(kind, GoalKind::ToDo, "Ratings to do");
        ui.add_enabled_ui(session.can_have_total(), |ui| {
            ui.radio_value(kind, GoalKind::Total, "Total ratings")
                .on_disabled_hover_text("Every image is placed, so there is no total to reach.");
        });
    });
    ui.horizontal(|ui| {
        ui.label("Goal:");
        // A dialog's first frame only measures it, and is disabled.
        if ui.is_enabled() && std::mem::take(wants_focus) {
            // Before the field is drawn, or egui doesn't select the number for typing over it.
            let field = ui.next_auto_id();
            ui.memory_mut(|memory| memory.request_focus(field));
        }
        ui.add(DragValue::new(target).range(1..=1_000_000));
        let mut suggestions = session.suggested_goals(*kind);
        suggestions.sort();
        for suggestion in suggestions {
            if ui.button(suggestion.to_string()).clicked() {
                *target = suggestion;
            }
        }
    });

    if *kind != old_kind {
        *target = session.suggested_goals(*kind)[0];
        // Only for the next frame: in this one, the click takes the focus away from the field.
        *wants_focus = true;
        ui.ctx().request_repaint();
    }

    if *kind == GoalKind::Total {
        let total = session.strict.current_best_case;
        ui.weak(format!("{count} of about {total} comparisons so far."));
    }

    let is_ahead = *kind == GoalKind::ToDo || *target > count;
    let label = if is_change { "Save" } else { "Start" };
    let is_confirmed = ui.input(|input| input.key_pressed(Key::Enter));

    show_buttons(ui, label, is_ahead, is_confirmed, actions, || Action::SetGoal {
        kind: *kind,
        target: *target,
        is_change,
    });
}

impl Import {
    fn show(&mut self, ui: &mut Ui, session: &Session, actions: &mut Vec<Action>) {
        ui.heading("Import an order");

        if self.folders.is_empty() {
            ui.label("Add another folder first, one that shares images with this one.");
            show_buttons(ui, "Import", false, false, actions, || Action::CloseDialog);
            return;
        }

        ui.label("Use the order another folder already has for the images both folders share:");

        let selected = self.source.as_ref().map_or("Choose a folder", |folder| &folder.label);
        ComboBox::from_id_salt("source")
            .width(ui.available_width())
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for folder in &self.folders {
                    let is_selected = self.source.as_ref() == Some(folder);
                    if ui
                        .selectable_label(is_selected, &folder.label)
                        .on_hover_text(&folder.path)
                        .clicked()
                    {
                        actions.push(Action::CompareWith(folder.clone()));
                    }
                }
            });

        ui.horizontal(|ui| {
            let strict = ui.radio_value(&mut self.order, SourceOrder::Strict, "Strict order");
            strict.on_hover_text("Exact, but only covers the images that folder has placed.");
            let rating = ui.radio_value(&mut self.order, SourceOrder::Rating, "Rating order");
            rating.on_hover_text("A best guess that covers every image that folder has votes for.");
        });

        let mut can_import = false;

        if let Some(comparison) = &mut self.comparison {
            let progress = comparison.progress();

            match comparison.result() {
                None => {
                    ui.add(ProgressBar::new(progress.unwrap_or(0.0)).text("Comparing images…"));
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
                Some(Err(error)) => {
                    ui.colored_label(AMBER, format!("Couldn't compare the folders: {error}"));
                }
                Some(Ok(compared)) => {
                    show_matches(ui, compared);
                    can_import = compared.matches.files.len() >= 2;
                }
            }
        }

        if self.is_asking_to_merge {
            ui.colored_label(
                AMBER,
                format!(
                    "{} already has votes. Merge the imported order into them? Where they disagree, \
                     your existing votes win.",
                    session.folder.label
                ),
            );
        }

        let merge = self.is_asking_to_merge;
        let label = if merge { "Merge" } else { "Import" };
        show_buttons(ui, label, can_import, false, actions, || Action::Import { merge });
    }
}

fn show_matches(ui: &mut Ui, compared: &Compared) {
    let matches = &compared.matches;
    let renamed = match matches.renamed {
        0 => String::new(),
        count => format!(" ({count} under a different filename)"),
    };

    ui.label(format!(
        "{} of this folder's {} images match{renamed}.",
        matches.files.len(),
        compared.target_files
    ));

    if matches.different > 0 {
        ui.weak(format!(
            "{} skipped, because the filename is the same but the picture isn't.",
            matches.different
        ));
    }
    if matches.ambiguous > 0 {
        ui.weak(format!(
            "{} skipped, because the same image exists more than once.",
            matches.ambiguous
        ));
    }
}

fn show_copy_top(ui: &mut Ui, session: &Session, count: &mut usize, ranking: &mut Ranking, actions: &mut Vec<Action>) {
    ui.heading("Copy the best images");
    ui.label("Copies them to another folder, with their rank in front of the filename.");
    show_best(ui, session, count, ranking);

    let (count, ranking) = (*count, *ranking);
    show_buttons(ui, "Choose where…", !session.files.is_empty(), false, actions, || {
        Action::ChooseCopyDestination { count, ranking }
    });
}

fn show_wallpaper(ui: &mut Ui, session: &Session, settings: &mut Settings, actions: &mut Vec<Action>) {
    ui.heading("Set the best images as wallpaper");
    ui.label("Shows them as a slideshow, with a different image on each monitor.");
    show_best(ui, session, &mut settings.count, &mut settings.ranking);
    ui.horizontal(|ui| {
        ui.label("Seconds per image:");
        ui.add(DragValue::new(&mut settings.seconds).range(MIN_SECONDS..=MAX_SECONDS));
        ui.radio_value(&mut settings.is_random, false, "In order");
        ui.radio_value(&mut settings.is_random, true, "Random");
    });
    ui.horizontal(|ui| {
        ui.label("Monitors change:");
        ui.radio_value(&mut settings.takes_turns, false, "All at once");
        let one_at_a_time = ui.radio_value(&mut settings.takes_turns, true, "One at a time");
        one_at_a_time.on_hover_text("From left to right. Every image still stays for the full time.");
    });
    ui.weak("It keeps going when you close this window. Its icon next to the clock can pause or stop it.");

    let settings = *settings;
    show_buttons(ui, "Start", !session.files.is_empty(), false, actions, || {
        Action::StartSlideshow(settings)
    });
}

/// Asks which images are the best ones.
fn show_best(ui: &mut Ui, session: &Session, count: &mut usize, ranking: &mut Ranking) {
    ui.horizontal(|ui| {
        ui.label("How many:");
        ui.add(DragValue::new(count).range(1..=session.files.len().max(1)));
        ui.radio_value(ranking, Ranking::Rating, "Rating order");
        ui.radio_value(ranking, Ranking::Strict, "Strict order");
    });

    // Past the placed images, the strict order is only the order they were found in...
    if *ranking == Ranking::Strict && *count > session.placed.len() {
        ui.colored_label(
            AMBER,
            format!(
                "Only the first {} have a confirmed place so far. The rest aren't in order yet.",
                session.placed.len()
            ),
        );
    }
}

fn show_buttons(
    ui: &mut Ui,
    label: &str,
    is_enabled: bool,
    is_confirmed: bool,
    actions: &mut Vec<Action>,
    action: impl FnOnce() -> Action,
) {
    ui.horizontal(|ui| {
        let is_clicked = ui
            .add_enabled_ui(is_enabled, |ui| primary_button(ui, label).clicked())
            .inner;

        if is_clicked || (is_enabled && is_confirmed) {
            actions.push(action());
        }
        if ui.button("Cancel").clicked() {
            actions.push(Action::CloseDialog);
        }
    });
}

/// The best images, best first.
pub fn best(session: &Session, count: usize, ranking: Ranking) -> Vec<PathBuf> {
    ranking
        .of(session)
        .iter()
        .take(count)
        .map(|file| session.path_of(file))
        .collect()
}
