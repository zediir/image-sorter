//! The database. Its tables are those of the web version this app began as, so that its votes could
//! be taken over.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Result, Row, params};

use crate::app::Ranking;
use crate::goal::{Goal, GoalKind};
use crate::ranking::Vote;
use crate::ranking::transfer::Transfer;
use crate::slideshow::{Settings, Slideshow};

const IMAGE_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "gif", "webp", "bmp"];

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%f000+00:00', 'now')";

const SCHEMA: &str = "
    create table if not exists image_folders (
        id integer primary key autoincrement not null,
        path varchar not null unique,
        label varchar not null,
        created_at datetime null,
        updated_at datetime null
    );
    create table if not exists image_folder_files (
        id integer primary key autoincrement not null,
        image_folder_id integer not null references image_folders (id) on delete cascade,
        filename varchar not null,
        created_at datetime null,
        updated_at datetime null,
        unique (image_folder_id, filename)
    );
    create table if not exists sort_orders (
        id integer primary key autoincrement not null,
        image_folder_id integer not null references image_folders (id) on delete cascade,
        filename1 varchar not null,
        filename2 varchar not null,
        is_greater tinyint(1) not null,
        is_imported tinyint(1) not null default 0,
        is_recheck tinyint(1) not null default 0,
        is_replacement tinyint(1) not null default 0,
        created_at datetime null,
        updated_at datetime null,
        unique (image_folder_id, filename1, filename2)
    );
    create table if not exists imported_ranks (
        id integer primary key autoincrement not null,
        image_folder_id integer not null references image_folders (id) on delete cascade,
        import_number integer not null,
        filename varchar not null,
        rank integer not null,
        created_at datetime null,
        updated_at datetime null,
        unique (image_folder_id, import_number, filename)
    );
    create table if not exists goals (
        image_folder_id integer primary key not null references image_folders (id) on delete cascade,
        target integer not null,
        baseline integer not null,
        is_total tinyint(1) not null default 0
    );
    create table if not exists slideshow (
        only_row integer primary key not null check (only_row = 1),
        id integer not null,
        is_running tinyint(1) not null,
        image_count integer not null,
        is_strict tinyint(1) not null,
        seconds integer not null,
        is_random tinyint(1) not null,
        takes_turns tinyint(1) not null default 0,
        is_paused tinyint(1) not null default 0,
        starts_with_windows tinyint(1) not null default 1,
        next integer not null default 0
    );
    create table if not exists slideshow_images (
        position integer primary key not null,
        path varchar not null
    );
";

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub id: i64,
    pub path: String,
    pub label: String,
}

pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        Self::prepare(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> Store {
        Self::prepare(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn prepare(db: Connection) -> Result<Store> {
        db.pragma_update(None, "foreign_keys", true)?;
        db.execute_batch(SCHEMA)?;
        add_slideshow_choices(&db)?;
        add_vote_kinds(&db)?;
        drop_reached_goals(&db)?;
        add_goal_kinds(&db)?;

        Ok(Store { db })
    }

    pub fn folders(&self) -> Result<Vec<Folder>> {
        self.db
            .prepare("select id, path, label from image_folders order by label")?
            .query_map([], |row| {
                Ok(Folder {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    label: row.get(2)?,
                })
            })?
            .collect()
    }

    /// Registers a folder, or returns the one already registered at that path. Windows paths are
    /// case-insensitive, hence the comparison in lowercase.
    pub fn register(&self, path: &str) -> Result<Folder> {
        let same = |a: &str, b: &str| {
            if cfg!(windows) {
                a.to_lowercase() == b.to_lowercase()
            } else {
                a == b
            }
        };

        if let Some(folder) = self.folders()?.into_iter().find(|folder| same(&folder.path, path)) {
            return Ok(folder);
        }

        let label = Path::new(path)
            .file_name()
            .map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned());

        self.db.execute(
            &format!("insert into image_folders (path, label, created_at, updated_at) values (?1, ?2, {NOW}, {NOW})"),
            [path, &label],
        )?;

        Ok(Folder {
            id: self.db.last_insert_rowid(),
            path: path.to_owned(),
            label,
        })
    }

    /// Orders `files` by when they were first seen here, recording new ones at the end. Keeping
    /// old files in place is what lets a new image be binary-searched against the settled order.
    pub fn discovery_order(&mut self, folder: &Folder, files: &[String]) -> Result<Vec<String>> {
        let transaction = self.db.transaction()?;
        {
            let mut insert = transaction.prepare(&format!(
                "insert or ignore into image_folder_files (image_folder_id, filename, created_at, updated_at)
                 values (?1, ?2, {NOW}, {NOW})"
            ))?;
            let mut known: HashSet<String> = tracked_files(&transaction, folder)?.into_iter().collect();
            let mut new: Vec<&String> = files.iter().filter(|file| known.insert((*file).clone())).collect();
            new.sort();

            for filename in new {
                insert.execute(params![folder.id, filename])?;
            }
        }
        transaction.commit()?;

        let present: HashSet<&String> = files.iter().collect();
        let mut ordered = tracked_files(&self.db, folder)?;
        ordered.retain(|file| present.contains(file));

        Ok(ordered)
    }

    /// Imported votes first, then oldest first: the last one is what undo removes.
    pub fn votes(&self, folder: &Folder) -> Result<Vec<Vote>> {
        self.db
            .prepare(
                "select filename1, filename2, is_greater, is_imported, is_recheck, is_replacement from sort_orders
                 where image_folder_id = ?1 order by is_imported desc, id",
            )?
            .query_map([folder.id], |row| {
                Ok(Vote {
                    filename1: row.get(0)?,
                    filename2: row.get(1)?,
                    is_greater: row.get(2)?,
                    is_imported: row.get(3)?,
                    is_recheck: row.get(4)?,
                    is_replacement: row.get(5)?,
                })
            })?
            .collect()
    }

    /// The orders imported from other folders, oldest import first, each best first.
    pub fn imported_orders(&self, folder: &Folder) -> Result<Vec<Vec<String>>> {
        let ranks: Vec<(i64, String)> = self
            .db
            .prepare(
                "select import_number, filename from imported_ranks
                 where image_folder_id = ?1 order by import_number, rank",
            )?
            .query_map([folder.id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_>>()?;

        Ok(ranks
            .chunk_by(|a, b| a.0 == b.0)
            .map(|import| import.iter().map(|(_, filename)| filename.clone()).collect())
            .collect())
    }

    /// Deletes and re-creates rather than updating, so the newest decision has the highest id,
    /// which undo goes by.
    pub fn record_vote(&mut self, folder: &Folder, vote: &Vote) -> Result<()> {
        let transaction = self.db.transaction()?;

        transaction.execute(
            "delete from sort_orders where image_folder_id = ?1 and filename1 = ?2 and filename2 = ?3",
            params![folder.id, vote.filename1, vote.filename2],
        )?;
        transaction.execute(
            &format!(
                "insert into sort_orders (image_folder_id, filename1, filename2, is_greater, is_recheck, is_replacement,
                  created_at, updated_at)
                 values (?1, ?2, ?3, ?4, ?5, ?6, {NOW}, {NOW})"
            ),
            params![
                folder.id,
                vote.filename1,
                vote.filename2,
                vote.is_greater,
                vote.is_recheck,
                vote.is_replacement
            ],
        )?;

        transaction.commit()
    }

    /// Removes the newest vote cast here, never an imported one. `false` if there was none.
    pub fn undo_last_vote(&self, folder: &Folder) -> Result<bool> {
        let last: Option<i64> = self
            .db
            .query_row(
                "select id from sort_orders where image_folder_id = ?1 and is_imported = 0 order by id desc limit 1",
                [folder.id],
                |row| row.get(0),
            )
            .optional()?;

        match last {
            Some(id) => Ok(self.db.execute("delete from sort_orders where id = ?1", [id])? > 0),
            None => Ok(false),
        }
    }

    /// Writes an import down: the new discovery order, the votes, and the order they came from.
    pub fn import(&mut self, folder: &Folder, transfer: &Transfer) -> Result<()> {
        let is_new_order =
            transfer.reference.len() >= 2 && !self.imported_orders(folder)?.contains(&transfer.reference);
        let transaction = self.db.transaction()?;

        rewrite_discovery_order(&transaction, folder, transfer)?;

        {
            let mut insert = transaction.prepare(&format!(
                "insert into sort_orders
                 (image_folder_id, filename1, filename2, is_greater, is_imported, created_at, updated_at)
                 values (?1, ?2, ?3, ?4, 1, {NOW}, {NOW})"
            ))?;
            for vote in &transfer.votes {
                insert.execute(params![folder.id, vote.filename1, vote.filename2, vote.is_greater])?;
            }
        }

        // Kept alongside the votes because later insertions can ask pairs nobody could foresee now...
        if is_new_order {
            let number: i64 = transaction.query_row(
                "select coalesce(max(import_number), 0) + 1 from imported_ranks where image_folder_id = ?1",
                [folder.id],
                |row| row.get(0),
            )?;
            let mut insert = transaction.prepare(&format!(
                "insert into imported_ranks (image_folder_id, import_number, filename, rank, created_at, updated_at)
                 values (?1, ?2, ?3, ?4, {NOW}, {NOW})"
            ))?;
            for (rank, filename) in transfer.reference.iter().enumerate() {
                insert.execute(params![folder.id, number, filename, rank as i64])?;
            }
        }

        transaction.commit()
    }

    pub fn goal(&self, folder: &Folder) -> Result<Option<Goal>> {
        self.db
            .query_row(
                "select target, baseline, is_total from goals where image_folder_id = ?1",
                [folder.id],
                |row| {
                    Ok(Goal {
                        target: row.get::<_, i64>(0)? as usize,
                        baseline: row.get::<_, i64>(1)? as usize,
                        kind: if row.get(2)? { GoalKind::Total } else { GoalKind::ToDo },
                    })
                },
            )
            .optional()
    }

    pub fn save_goal(&self, folder: &Folder, goal: Option<Goal>) -> Result<()> {
        match goal {
            Some(goal) => self.db.execute(
                "insert or replace into goals (image_folder_id, target, baseline, is_total) values (?1, ?2, ?3, ?4)",
                params![
                    folder.id,
                    goal.target as i64,
                    goal.baseline as i64,
                    goal.kind == GoalKind::Total
                ],
            )?,
            None => self
                .db
                .execute("delete from goals where image_folder_id = ?1", [folder.id])?,
        };

        Ok(())
    }

    /// The file this database is in. `None` for the ones in memory that tests use.
    pub fn file(&self) -> Option<PathBuf> {
        self.db.path().filter(|path| !path.is_empty()).map(PathBuf::from)
    }

    /// What the last slideshow was started with, whether or not it's still running.
    pub fn slideshow_settings(&self) -> Result<Option<Settings>> {
        self.db
            .query_row(
                "select image_count, is_strict, seconds, is_random, takes_turns from slideshow",
                [],
                read_settings,
            )
            .optional()
    }

    /// Replaces the slideshow there was, but keeps whether it starts with Windows.
    pub fn start_slideshow(&mut self, settings: Settings, deck: &[PathBuf]) -> Result<()> {
        let transaction = self.db.transaction()?;

        transaction.execute(
            "insert into slideshow (only_row, id, is_running, image_count, is_strict, seconds, is_random, takes_turns)
             values (1, 1, 1, ?1, ?2, ?3, ?4, ?5)
             on conflict do update set id = id + 1, is_running = 1, image_count = ?1, is_strict = ?2, seconds = ?3,
             is_random = ?4, takes_turns = ?5, is_paused = 0, next = 0",
            params![
                settings.count as i64,
                settings.ranking == Ranking::Strict,
                settings.seconds,
                settings.is_random,
                settings.takes_turns
            ],
        )?;
        write_deck(&transaction, deck)?;

        transaction.commit()
    }

    pub fn stop_slideshow(&self) -> Result<()> {
        self.db.execute("update slideshow set is_running = 0", [])?;

        Ok(())
    }

    /// The id of the running slideshow, if there is one.
    pub fn running_slideshow(&self) -> Result<Option<i64>> {
        self.db
            .query_row("select id from slideshow where is_running", [], |row| row.get(0))
            .optional()
    }

    /// The running slideshow, if there is one.
    pub fn slideshow(&self) -> Result<Option<Slideshow>> {
        // One transaction, so that a slideshow started right now can't mix with the one before.
        let transaction = self.db.unchecked_transaction()?;
        let deck = transaction
            .prepare("select path from slideshow_images order by position")?
            .query_map([], |row| row.get::<_, String>(0).map(PathBuf::from))?
            .collect::<Result<_>>()?;

        transaction
            .query_row(
                "select image_count, is_strict, seconds, is_random, takes_turns, id, is_paused, starts_with_windows, next
                 from slideshow where is_running",
                [],
                |row| {
                    Ok(Slideshow {
                        id: row.get(5)?,
                        settings: read_settings(row)?,
                        is_paused: row.get(6)?,
                        starts_with_windows: row.get(7)?,
                        deck,
                        next: row.get::<_, i64>(8)? as usize,
                    })
                },
            )
            .optional()
    }

    /// Writes down where a slideshow is, unless another one was started in the meantime.
    pub fn save_slideshow_progress(&mut self, slideshow: &Slideshow, is_reshuffled: bool) -> Result<()> {
        let transaction = self.db.transaction()?;
        let updated = transaction.execute(
            "update slideshow set next = ?2 where id = ?1",
            params![slideshow.id, slideshow.next as i64],
        )?;
        if updated > 0 && is_reshuffled {
            write_deck(&transaction, &slideshow.deck)?;
        }

        transaction.commit()
    }

    /// Saves what the tray icon's menu can change.
    pub fn save_slideshow_options(&self, slideshow: &Slideshow) -> Result<()> {
        self.db.execute(
            "update slideshow set starts_with_windows = ?2, is_paused = iif(id = ?1, ?3, is_paused)",
            params![slideshow.id, slideshow.starts_with_windows, slideshow.is_paused],
        )?;

        Ok(())
    }
}

/// Discovery order lives in the ids, so changing it means writing the rows again. Rows of deleted
/// files among the already-placed ones hold their place, in case the file comes back.
fn rewrite_discovery_order(db: &Connection, folder: &Folder, transfer: &Transfer) -> Result<()> {
    type Tracked = (i64, String, Option<String>, Option<String>);

    let tracked: Vec<Tracked> = db
        .prepare(
            "select id, filename, created_at, updated_at from image_folder_files
             where image_folder_id = ?1 order by id",
        )?
        .query_map([folder.id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<_>>()?;

    let kept = transfer.files[..transfer.kept_prefix]
        .last()
        .and_then(|last| tracked.iter().position(|row| row.1 == *last))
        .map_or(0, |at| at + 1);

    let Some(first) = tracked.get(kept) else {
        return Ok(());
    };

    let mut remaining: HashMap<&str, &Tracked> = tracked[kept..].iter().map(|row| (row.1.as_str(), row)).collect();
    let mut reordered: Vec<&Tracked> = transfer
        .files
        .iter()
        .filter_map(|filename| remaining.remove(filename.as_str()))
        .collect();
    reordered.extend(
        tracked[kept..]
            .iter()
            .filter(|row| remaining.contains_key(row.1.as_str())),
    );

    db.execute(
        "delete from image_folder_files where image_folder_id = ?1 and id >= ?2",
        [folder.id, first.0],
    )?;

    let mut insert = db.prepare(
        "insert into image_folder_files (image_folder_id, filename, created_at, updated_at) values (?1, ?2, ?3, ?4)",
    )?;
    for (_, filename, created_at, updated_at) in reordered {
        insert.execute(params![folder.id, filename, created_at, updated_at])?;
    }

    Ok(())
}

/// Adds what the first slideshows didn't write down. How many images were chosen shows in the deck.
fn add_slideshow_choices(db: &Connection) -> Result<()> {
    if is_missing(db, "slideshow", "image_count")? {
        db.execute_batch(
            "begin;
             alter table slideshow add column image_count integer not null default 50;
             alter table slideshow add column is_strict tinyint(1) not null default 0;
             update slideshow set image_count = (select count(*) from slideshow_images);
             commit;",
        )?;
    }
    if is_missing(db, "slideshow", "takes_turns")? {
        db.execute_batch("alter table slideshow add column takes_turns tinyint(1) not null default 0;")?;
    }

    Ok(())
}

/// Marks the votes that double-check a placement, or place an image again. There were none before.
fn add_vote_kinds(db: &Connection) -> Result<()> {
    for column in ["is_recheck", "is_replacement"] {
        if is_missing(db, "sort_orders", column)? {
            db.execute_batch(&format!(
                "alter table sort_orders add column {column} tinyint(1) not null default 0;"
            ))?;
        }
    }

    Ok(())
}

/// Goals used to stay after they were reached.
fn drop_reached_goals(db: &Connection) -> Result<()> {
    if !is_missing(db, "goals", "reached")? {
        db.execute_batch("delete from goals where reached; alter table goals drop column reached;")?;
    }

    Ok(())
}

fn add_goal_kinds(db: &Connection) -> Result<()> {
    if is_missing(db, "goals", "is_total")? {
        db.execute_batch("alter table goals add column is_total tinyint(1) not null default 0;")?;
    }

    Ok(())
}

fn is_missing(db: &Connection, table: &str, column: &str) -> Result<bool> {
    let is_there = db
        .prepare("select 1 from pragma_table_info(?1) where name = ?2")?
        .exists([table, column])?;

    Ok(!is_there)
}

/// From a row that starts with `image_count, is_strict, seconds, is_random, takes_turns`.
fn read_settings(row: &Row) -> Result<Settings> {
    Ok(Settings {
        count: row.get::<_, i64>(0)? as usize,
        ranking: if row.get(1)? { Ranking::Strict } else { Ranking::Rating },
        seconds: row.get(2)?,
        is_random: row.get(3)?,
        takes_turns: row.get(4)?,
    })
}

fn write_deck(db: &Connection, deck: &[PathBuf]) -> Result<()> {
    db.execute("delete from slideshow_images", [])?;

    let mut insert = db.prepare("insert into slideshow_images (position, path) values (?1, ?2)")?;
    for (position, image) in deck.iter().enumerate() {
        insert.execute(params![position as i64, image.to_string_lossy()])?;
    }

    Ok(())
}

/// Every file ever seen in the folder, including ones since deleted.
fn tracked_files(db: &Connection, folder: &Folder) -> Result<Vec<String>> {
    db.prepare("select filename from image_folder_files where image_folder_id = ?1 order by id")?
        .query_map([folder.id], |row| row.get(0))?
        .collect()
}

/// The image files directly inside `path`, by name.
pub fn list_images(path: &Path) -> std::io::Result<Vec<String>> {
    let mut filenames = Vec::new();

    for entry in std::fs::read_dir(path)? {
        let entry = entry?;

        if let Ok(filename) = entry.file_name().into_string()
            && is_image(&filename)
            && entry.file_type()?.is_file()
        {
            filenames.push(filename);
        }
    }

    filenames.sort();

    Ok(filenames)
}

fn is_image(filename: &str) -> bool {
    Path::new(filename)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| IMAGE_EXTENSIONS.contains(&extension.to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slideshow::Shown;

    const RANDOM: Settings = Settings {
        count: 3,
        ranking: Ranking::Strict,
        seconds: 30,
        is_random: true,
        takes_turns: true,
    };

    fn deck(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_database_from_before_the_kinds_of_votes_keeps_its_votes() {
        let db = Connection::open_in_memory().unwrap();
        let old_schema = SCHEMA
            .replace("is_recheck tinyint(1) not null default 0,", "")
            .replace("is_replacement tinyint(1) not null default 0,", "");
        db.execute_batch(&old_schema).unwrap();
        db.execute_batch(
            "insert into image_folders (id, path, label) values (1, 'a folder', 'a folder');
             insert into sort_orders (image_folder_id, filename1, filename2, is_greater) values (1, 'a', 'b', 1);",
        )
        .unwrap();

        let mut store = Store::prepare(db).unwrap();
        let folder = store.folders().unwrap().remove(0);
        let recheck = Vote {
            is_recheck: true,
            is_replacement: true,
            ..Vote::new("c", "a", false)
        };
        store.record_vote(&folder, &recheck).unwrap();

        assert_eq!(store.votes(&folder).unwrap(), [Vote::new("a", "b", true), recheck]);
    }

    #[test]
    fn goals_reached_before_they_were_cleared_are_dropped() {
        let db = Connection::open_in_memory().unwrap();
        let old_schema = SCHEMA.replace("is_total tinyint(1) not null default 0", "reached tinyint(1) not null");
        db.execute_batch(&old_schema).unwrap();
        db.execute_batch(
            "insert into image_folders (id, path, label) values (1, 'a', 'a'), (2, 'b', 'b');
             insert into goals (image_folder_id, target, baseline, reached) values (1, 50, 0, 1), (2, 50, 7, 0);",
        )
        .unwrap();

        let store = Store::prepare(db).unwrap();
        let folders = store.folders().unwrap();

        assert_eq!(store.goal(&folders[0]).unwrap(), None);
        assert_eq!(store.goal(&folders[1]).unwrap(), Some(Goal::new(GoalKind::ToDo, 50, 7)));

        let total = Goal::new(GoalKind::Total, 10, 3);
        store.save_goal(&folders[0], Some(total)).unwrap();
        assert_eq!(store.goal(&folders[0]).unwrap(), Some(total));
    }

    #[test]
    fn a_slideshow_continues_where_it_was() {
        let mut store = Store::in_memory();
        store.start_slideshow(RANDOM, &deck(&["a", "b", "c"])).unwrap();

        let mut slideshow = store.slideshow().unwrap().unwrap();
        for _ in 0..2 {
            let change = slideshow.advance(&mut Shown::default(), 2, |_| true);
            store.save_slideshow_progress(&slideshow, change.is_reshuffled).unwrap();
        }
        slideshow.is_paused = true;
        slideshow.starts_with_windows = false;
        store.save_slideshow_options(&slideshow).unwrap();

        assert_eq!(store.slideshow().unwrap(), Some(slideshow));
    }

    #[test]
    fn a_new_slideshow_replaces_the_old_one_but_not_how_it_starts() {
        let mut store = Store::in_memory();
        store.start_slideshow(RANDOM, &deck(&["a", "b"])).unwrap();
        let mut old = store.slideshow().unwrap().unwrap();
        old.starts_with_windows = false;
        store.save_slideshow_options(&old).unwrap();

        store.start_slideshow(Settings::default(), &deck(&["c"])).unwrap();
        // The tray application hasn't noticed yet, and saves the old one once more.
        old.advance(&mut Shown::default(), 1, |_| true);
        store.save_slideshow_progress(&old, true).unwrap();

        let new = store.slideshow().unwrap().unwrap();
        assert_ne!(new.id, old.id);
        assert_eq!((new.deck, new.next), (deck(&["c"]), 0));
        assert!(!new.starts_with_windows);
    }

    #[test]
    fn a_stopped_slideshow_leaves_its_settings_for_the_next() {
        let mut store = Store::in_memory();
        assert_eq!(store.slideshow_settings().unwrap(), None);

        store.start_slideshow(RANDOM, &deck(&["a"])).unwrap();
        store.stop_slideshow().unwrap();

        assert_eq!(store.running_slideshow().unwrap(), None);
        assert_eq!(store.slideshow().unwrap(), None);
        assert_eq!(store.slideshow_settings().unwrap(), Some(RANDOM));
    }

    #[test]
    fn a_slideshow_from_before_the_choices_were_saved_is_kept() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "create table slideshow (
                 only_row integer primary key not null check (only_row = 1),
                 id integer not null,
                 is_running tinyint(1) not null,
                 seconds integer not null,
                 is_random tinyint(1) not null,
                 is_paused tinyint(1) not null default 0,
                 starts_with_windows tinyint(1) not null default 1,
                 next integer not null default 0
             );
             create table slideshow_images (position integer primary key not null, path varchar not null);
             insert into slideshow (only_row, id, is_running, seconds, is_random, next) values (1, 7, 1, 30, 1, 1);
             insert into slideshow_images values (0, 'a'), (1, 'b');",
        )
        .unwrap();

        let store = Store::prepare(db).unwrap();

        let slideshow = store.slideshow().unwrap().unwrap();
        assert_eq!((slideshow.id, slideshow.next), (7, 1));
        assert_eq!((slideshow.settings.count, slideshow.settings.seconds), (2, 30));
        assert!(!slideshow.settings.takes_turns);
    }
}
