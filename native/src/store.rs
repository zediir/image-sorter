//! The SQLite side: the same tables and rules as the web app's `ImageFolder` model, plus `goals`,
//! which the web app keeps in the browser.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Result, params};

use crate::goal::Goal;
use crate::ranking::Vote;
use crate::ranking::transfer::Transfer;

const IMAGE_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "gif", "webp", "bmp"];

/// The timestamp format the web app writes.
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
        reached tinyint(1) not null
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

        Ok(Store { db })
    }

    /// Writes a complete copy of the database at `from`, which is only read, to a new file `to`.
    pub fn copy(from: &Path, to: &Path) -> Result<()> {
        let source = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY)?;

        source.execute("vacuum into ?1", [to.to_string_lossy()])?;

        Ok(())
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

    /// In the order Elo replays them: imported votes first, then oldest first.
    pub fn votes(&self, folder: &Folder) -> Result<Vec<Vote>> {
        self.db
            .prepare(
                "select filename1, filename2, is_greater, is_imported from sort_orders
                 where image_folder_id = ?1 order by is_imported desc, id",
            )?
            .query_map([folder.id], |row| {
                Ok(Vote {
                    filename1: row.get(0)?,
                    filename2: row.get(1)?,
                    is_greater: row.get(2)?,
                    is_imported: row.get(3)?,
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

    /// Deletes and re-creates rather than updating, so the newest decision has the highest id:
    /// both the Elo replay and undo go by id.
    pub fn record_vote(&mut self, folder: &Folder, file1: &str, file2: &str, is_greater: bool) -> Result<()> {
        let transaction = self.db.transaction()?;

        transaction.execute(
            "delete from sort_orders where image_folder_id = ?1 and filename1 = ?2 and filename2 = ?3",
            params![folder.id, file1, file2],
        )?;
        transaction.execute(
            &format!(
                "insert into sort_orders (image_folder_id, filename1, filename2, is_greater, created_at, updated_at)
                 values (?1, ?2, ?3, ?4, {NOW}, {NOW})"
            ),
            params![folder.id, file1, file2, is_greater],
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
                "select target, baseline, reached from goals where image_folder_id = ?1",
                [folder.id],
                |row| {
                    Ok(Goal {
                        target: row.get::<_, i64>(0)? as usize,
                        baseline: row.get::<_, i64>(1)? as usize,
                        reached: row.get(2)?,
                    })
                },
            )
            .optional()
    }

    pub fn save_goal(&self, folder: &Folder, goal: Option<Goal>) -> Result<()> {
        match goal {
            Some(goal) => self.db.execute(
                "insert or replace into goals (image_folder_id, target, baseline, reached) values (?1, ?2, ?3, ?4)",
                params![folder.id, goal.target as i64, goal.baseline as i64, goal.reached],
            )?,
            None => self
                .db
                .execute("delete from goals where image_folder_id = ?1", [folder.id])?,
        };

        Ok(())
    }
}

/// Discovery order lives in the ids, so changing it means writing the rows again. Rows of deleted
/// files among the already-placed ones hold their place, in case the file comes back.
fn rewrite_discovery_order(db: &Connection, folder: &Folder, transfer: &Transfer) -> Result<()> {
    type Row = (i64, String, Option<String>, Option<String>);

    let tracked: Vec<Row> = db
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

    let mut remaining: HashMap<&str, &Row> = tracked[kept..].iter().map(|row| (row.1.as_str(), row)).collect();
    let mut reordered: Vec<&Row> = transfer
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
