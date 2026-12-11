use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};

use crate::IngestError;
use crate::listing::SourceFile;

const BUSY_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const FIRST_SEQUENCE_NUMBER: u32 = 1;

const LEGACY_DESTINATION: &str = "";
const FILES_BEFORE_DESTINATIONS: &str = "files_before_destinations";

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS files (
        card TEXT NOT NULL,
        destination TEXT NOT NULL,
        relative_path TEXT NOT NULL,
        size INTEGER NOT NULL,
        modified_nanos INTEGER NOT NULL,
        sequence_number INTEGER NOT NULL,
        destination_stem TEXT,
        hash TEXT,
        PRIMARY KEY (card, destination, relative_path, size, modified_nanos)
    );
    CREATE INDEX IF NOT EXISTS files_by_destination_stem ON files (destination_stem);
";

pub fn default_ledger_path() -> Option<PathBuf> {
    dirs::data_dir().map(|data| data.join("photorig").join("ingest-ledger.sqlite"))
}

pub(crate) fn read_which_shots_are_ingested(
    path: &Path,
    destination: &Path,
    shots: &[Vec<FileKey>],
) -> Result<Vec<bool>, IngestError> {
    let Some(mut connection) = open_existing_ledger(path)? else {
        return Ok(vec![false; shots.len()]);
    };
    let destination = destination.to_string_lossy();
    let transaction = connection.transaction()?;
    shots
        .iter()
        .map(|keys| is_every_file_ingested(&transaction, &destination, keys))
        .collect()
}

pub(crate) fn read_next_sequence_number(path: &Path) -> Result<u32, IngestError> {
    let Some(connection) = open_existing_ledger(path)? else {
        return Ok(FIRST_SEQUENCE_NUMBER);
    };
    let highest: Option<u32> =
        connection.query_row("SELECT MAX(sequence_number) FROM files", [], |row| {
            row.get(0)
        })?;
    Ok(highest.map_or(FIRST_SEQUENCE_NUMBER, |highest| highest + 1))
}

fn open_existing_ledger(path: &Path) -> Result<Option<Connection>, IngestError> {
    let mut connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    if file_columns(&connection)?.is_empty() {
        return Ok(None);
    }
    if has_files_before_destinations(&connection)? {
        keep_files_per_destination(&mut connection)?;
    }
    Ok(Some(connection))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileKey {
    card: String,
    relative_path: String,
    size: u64,
    modified_nanos: i64,
}

impl FileKey {
    pub(crate) fn new(card_identity: &str, file: &SourceFile) -> Self {
        let relative_path = file
            .relative_path
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        Self {
            card: card_identity.to_owned(),
            relative_path,
            size: file.size,
            modified_nanos: nanos_since_epoch(file.modified),
        }
    }

    pub(crate) fn fingerprint(&self) -> String {
        format!(
            "{}\0{}\0{}\0{}",
            self.card, self.relative_path, self.size, self.modified_nanos
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShotToEnlist {
    pub(crate) keys: Vec<FileKey>,
    pub(crate) takes_sequence_number: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Enlistment {
    pub(crate) sequence_number: u32,
    pub(crate) already_ingested: bool,
}

#[derive(Debug)]
pub(crate) struct Ledger {
    connection: Mutex<Connection>,
    destination: String,
}

impl Ledger {
    pub(crate) fn open(path: &Path, destination: &Path) -> Result<Self, IngestError> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|source| IngestError::LedgerFolder {
                path: folder.to_owned(),
                source,
            })?;
        }
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        // SQLite then skips the fsync per commit; a copy lost from the ledger is re-recognised.
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        keep_files_per_destination(&mut connection)?;
        connection.execute_batch(SCHEMA)?;
        Ok(Self {
            connection: Mutex::new(connection),
            destination: destination.to_string_lossy().into_owned(),
        })
    }

    pub(crate) fn highest_sequence_number(&self) -> Result<Option<u32>, IngestError> {
        let highest =
            self.connection()
                .query_row("SELECT MAX(sequence_number) FROM files", [], |row| {
                    row.get(0)
                })?;
        Ok(highest)
    }

    pub(crate) fn enlist_shots(
        &self,
        shots: &[ShotToEnlist],
        next_sequence_number: &mut u32,
        skip_ingested: bool,
    ) -> Result<Vec<Enlistment>, IngestError> {
        let mut connection = self.connection();
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut enlistments = Vec::with_capacity(shots.len());
        for shot in shots {
            let enlistment = enlist_shot(
                &transaction,
                &self.destination,
                shot,
                next_sequence_number,
                skip_ingested,
            )?;
            enlistments.push(enlistment);
        }
        transaction.commit()?;
        Ok(enlistments)
    }

    pub(crate) fn record_ingested(
        &self,
        files: &[(FileKey, u64)],
        destination_stem: &str,
    ) -> Result<(), IngestError> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        for (key, hash) in files {
            let mut statement = transaction.prepare_cached(
                "UPDATE files SET destination_stem = ?5, hash = ?6
                 WHERE card = ?1 AND relative_path = ?2 AND size = ?3 AND modified_nanos = ?4
                   AND destination = ?7",
            )?;
            statement.execute(params![
                key.card,
                key.relative_path,
                key.size as i64,
                key.modified_nanos,
                destination_stem,
                format!("{hash:016x}"),
                self.destination,
            ])?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub(crate) fn is_stem_owned_by_other_files(
        &self,
        destination_stem: &str,
        own_files: &[FileKey],
    ) -> Result<bool, IngestError> {
        let connection = self.connection();
        let mut statement = connection.prepare_cached(
            "SELECT card, relative_path, size, modified_nanos FROM files
             WHERE destination_stem = ?1",
        )?;
        let owners = statement.query_map([destination_stem], |row| {
            Ok(FileKey {
                card: row.get(0)?,
                relative_path: row.get(1)?,
                size: row.get::<_, i64>(2)? as u64,
                modified_nanos: row.get(3)?,
            })
        })?;
        for owner in owners {
            if !own_files.contains(&owner?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn connection(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .expect("no thread panics while holding the ledger")
    }
}

struct LedgerRow {
    sequence_number: u32,
    is_ingested: bool,
}

fn enlist_shot(
    connection: &Connection,
    destination: &str,
    shot: &ShotToEnlist,
    next_sequence_number: &mut u32,
    skip_ingested: bool,
) -> Result<Enlistment, IngestError> {
    let keys = &shot.keys;
    let mut rows = Vec::with_capacity(keys.len());
    for key in keys {
        rows.push(find_or_adopt_row(connection, destination, key)?);
    }
    let already_ingested = skip_ingested
        && rows
            .iter()
            .all(|row| row.as_ref().is_some_and(|row| row.is_ingested));
    let sequence_number = match rows.iter().flatten().next() {
        Some(row) => row.sequence_number,
        None if shot.takes_sequence_number => {
            let assigned = *next_sequence_number;
            *next_sequence_number += 1;
            assigned
        }
        None => 0,
    };
    for (key, row) in keys.iter().zip(&rows) {
        if row.is_none() {
            insert_pending_row(connection, destination, key, sequence_number)?;
        }
    }
    Ok(Enlistment {
        sequence_number,
        already_ingested,
    })
}

fn find_or_adopt_row(
    connection: &Connection,
    destination: &str,
    key: &FileKey,
) -> Result<Option<LedgerRow>, IngestError> {
    match find_row(connection, destination, key)? {
        Some(row) => Ok(Some(row)),
        None => adopt_row_from_before_destinations(connection, destination, key),
    }
}

fn find_row(
    connection: &Connection,
    destination: &str,
    key: &FileKey,
) -> Result<Option<LedgerRow>, IngestError> {
    let mut statement = connection.prepare_cached(
        "SELECT sequence_number, destination_stem IS NOT NULL FROM files
         WHERE card = ?1 AND relative_path = ?2 AND size = ?3 AND modified_nanos = ?4
           AND destination = ?5",
    )?;
    let row = statement
        .query_row(
            params![
                key.card,
                key.relative_path,
                key.size as i64,
                key.modified_nanos,
                destination
            ],
            |row| {
                Ok(LedgerRow {
                    sequence_number: row.get(0)?,
                    is_ingested: row.get(1)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

fn adopt_row_from_before_destinations(
    connection: &Connection,
    destination: &str,
    key: &FileKey,
) -> Result<Option<LedgerRow>, IngestError> {
    let Some(row) = find_row_from_before_destinations(connection, destination, key)? else {
        return Ok(None);
    };
    move_row_to_destination(connection, destination, key)?;
    Ok(Some(row))
}

fn find_row_from_before_destinations(
    connection: &Connection,
    destination: &str,
    key: &FileKey,
) -> Result<Option<LedgerRow>, IngestError> {
    let mut statement = connection.prepare_cached(
        "SELECT sequence_number, destination_stem FROM files
         WHERE card = ?1 AND relative_path = ?2 AND size = ?3 AND modified_nanos = ?4
           AND destination = ?5",
    )?;
    let legacy: Option<(u32, Option<String>)> = statement
        .query_row(
            params![
                key.card,
                key.relative_path,
                key.size as i64,
                key.modified_nanos,
                LEGACY_DESTINATION
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let belongs_here = |(_, stem): &(u32, Option<String>)| {
        stem.as_deref()
            .is_none_or(|stem| is_written_below(stem, destination))
    };
    Ok(legacy
        .filter(belongs_here)
        .map(|(sequence_number, stem)| LedgerRow {
            sequence_number,
            is_ingested: stem.is_some(),
        }))
}

fn move_row_to_destination(
    connection: &Connection,
    destination: &str,
    key: &FileKey,
) -> Result<(), IngestError> {
    connection.execute(
        "UPDATE files SET destination = ?5
         WHERE card = ?1 AND relative_path = ?2 AND size = ?3 AND modified_nanos = ?4
           AND destination = ?6",
        params![
            key.card,
            key.relative_path,
            key.size as i64,
            key.modified_nanos,
            destination,
            LEGACY_DESTINATION
        ],
    )?;
    Ok(())
}

fn is_every_file_ingested(
    connection: &Connection,
    destination: &str,
    keys: &[FileKey],
) -> Result<bool, IngestError> {
    for key in keys {
        if !is_file_ingested(connection, destination, key)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_file_ingested(
    connection: &Connection,
    destination: &str,
    key: &FileKey,
) -> Result<bool, IngestError> {
    let row = match find_row(connection, destination, key)? {
        Some(row) => Some(row),
        None => find_row_from_before_destinations(connection, destination, key)?,
    };
    Ok(row.is_some_and(|row| row.is_ingested))
}

fn is_written_below(destination_stem: &str, destination: &str) -> bool {
    Path::new(destination_stem).starts_with(destination.to_lowercase())
}

fn insert_pending_row(
    connection: &Connection,
    destination: &str,
    key: &FileKey,
    sequence_number: u32,
) -> Result<(), IngestError> {
    connection.execute(
        "INSERT INTO files (card, destination, relative_path, size, modified_nanos, sequence_number)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            key.card,
            destination,
            key.relative_path,
            key.size as i64,
            key.modified_nanos,
            sequence_number
        ],
    )?;
    Ok(())
}

fn keep_files_per_destination(connection: &mut Connection) -> Result<(), IngestError> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if has_files_before_destinations(&transaction)? {
        transaction.execute_batch(&format!(
            "ALTER TABLE files RENAME TO {FILES_BEFORE_DESTINATIONS};
             {SCHEMA}
             INSERT INTO files (card, destination, relative_path, size, modified_nanos,
                                sequence_number, destination_stem, hash)
             SELECT card, '{LEGACY_DESTINATION}', relative_path, size, modified_nanos,
                    sequence_number, destination_stem, hash
             FROM {FILES_BEFORE_DESTINATIONS};
             DROP TABLE {FILES_BEFORE_DESTINATIONS};"
        ))?;
    }
    transaction.commit()?;
    Ok(())
}

fn has_files_before_destinations(connection: &Connection) -> Result<bool, IngestError> {
    let columns = file_columns(connection)?;
    Ok(!columns.is_empty() && !columns.iter().any(|column| column == "destination"))
}

fn file_columns(connection: &Connection) -> Result<Vec<String>, IngestError> {
    let mut statement = connection.prepare("PRAGMA table_info(files)")?;
    let columns = statement
        .query_map([], |row| row.get(1))?
        .collect::<Result<_, _>>()?;
    Ok(columns)
}

fn nanos_since_epoch(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_nanos() as i64,
        Err(before) => -(before.duration().as_nanos() as i64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(name: &str) -> ShotToEnlist {
        ShotToEnlist {
            keys: vec![key(name)],
            takes_sequence_number: true,
        }
    }

    fn key(name: &str) -> FileKey {
        FileKey {
            card: "card".to_owned(),
            relative_path: name.to_owned(),
            size: 1,
            modified_nanos: 2,
        }
    }

    #[test]
    fn an_unfinished_file_keeps_its_sequence_number_across_runs() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite");
        let mut next = 1;
        let ledger = Ledger::open(&path, Path::new("/photos")).unwrap();
        ledger
            .enlist_shots(&[numbered("a"), numbered("b")], &mut next, true)
            .unwrap();
        ledger.record_ingested(&[(key("a"), 5)], "stem-a").unwrap();
        drop(ledger);

        let reopened = Ledger::open(&path, Path::new("/photos")).unwrap();
        assert_eq!(reopened.highest_sequence_number().unwrap(), Some(2));
        let mut next = 3;
        let again = reopened
            .enlist_shots(
                &[numbered("a"), numbered("b"), numbered("c")],
                &mut next,
                true,
            )
            .unwrap();

        let summary: Vec<(u32, bool)> = again
            .iter()
            .map(|enlisted| (enlisted.sequence_number, enlisted.already_ingested))
            .collect();
        assert_eq!(summary, [(1, true), (2, false), (3, false)]);
    }

    #[test]
    fn a_run_without_skip_ingested_treats_recorded_files_as_pending() {
        let folder = tempfile::tempdir().unwrap();
        let ledger =
            Ledger::open(&folder.path().join("ledger.sqlite"), Path::new("/photos")).unwrap();
        ledger.enlist_shots(&[numbered("a")], &mut 1, true).unwrap();
        ledger.record_ingested(&[(key("a"), 5)], "stem-a").unwrap();

        let again = ledger
            .enlist_shots(&[numbered("a")], &mut 2, false)
            .unwrap();

        assert_eq!(
            (again[0].sequence_number, again[0].already_ingested),
            (1, false)
        );
    }

    #[test]
    fn a_stem_belongs_to_the_files_recorded_under_it() {
        let folder = tempfile::tempdir().unwrap();
        let ledger =
            Ledger::open(&folder.path().join("ledger.sqlite"), Path::new("/photos")).unwrap();
        ledger.enlist_shots(&[numbered("a")], &mut 1, true).unwrap();
        ledger.record_ingested(&[(key("a"), 5)], "stem").unwrap();

        assert!(
            !ledger
                .is_stem_owned_by_other_files("stem", &[key("a")])
                .unwrap()
        );
        assert!(
            ledger
                .is_stem_owned_by_other_files("stem", &[key("b")])
                .unwrap()
        );
    }

    fn ledger_for(path: &Path, destination: &str) -> Ledger {
        Ledger::open(path, Path::new(destination)).unwrap()
    }

    fn already_ingested(ledger: &Ledger, name: &str) -> (u32, bool) {
        let enlisted = ledger
            .enlist_shots(&[numbered(name)], &mut 100, true)
            .unwrap();
        (enlisted[0].sequence_number, enlisted[0].already_ingested)
    }

    #[test]
    fn a_file_ingested_to_one_destination_is_new_to_another() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite");
        let first = ledger_for(&path, "/photos/monday");
        first.enlist_shots(&[numbered("a")], &mut 1, true).unwrap();
        first
            .record_ingested(&[(key("a"), 5)], "/photos/monday/a")
            .unwrap();

        let second = ledger_for(&path, "/photos/tuesday");

        assert_eq!(already_ingested(&first, "a"), (1, true));
        assert_eq!(already_ingested(&second, "a"), (100, false));
        second
            .record_ingested(&[(key("a"), 5)], "/photos/tuesday/a")
            .unwrap();
        assert_eq!(already_ingested(&second, "a"), (100, true));
        assert_eq!(already_ingested(&first, "a"), (1, true));
    }

    fn write_ledger_from_before_destinations(path: &Path) {
        let connection = Connection::open(path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE files (
                    card TEXT NOT NULL,
                    relative_path TEXT NOT NULL,
                    size INTEGER NOT NULL,
                    modified_nanos INTEGER NOT NULL,
                    sequence_number INTEGER NOT NULL,
                    destination_stem TEXT,
                    hash TEXT,
                    PRIMARY KEY (card, relative_path, size, modified_nanos)
                );
                CREATE INDEX files_by_destination_stem ON files (destination_stem);
                INSERT INTO files VALUES ('card', 'done', 1, 2, 7, '/photos/2026-12-01/a', 'ff');
                INSERT INTO files VALUES ('card', 'unfinished', 1, 2, 8, NULL, NULL);",
            )
            .unwrap();
    }

    #[test]
    fn a_ledger_from_before_destinations_keeps_what_was_written_below_its_destination() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite");
        write_ledger_from_before_destinations(&path);

        let same_destination = ledger_for(&path, "/photos");
        let elsewhere = ledger_for(&path, "/other");

        assert_eq!(same_destination.highest_sequence_number().unwrap(), Some(8));
        assert_eq!(already_ingested(&same_destination, "done"), (7, true));
        assert_eq!(already_ingested(&elsewhere, "done"), (100, false));
    }

    #[test]
    fn an_unfinished_file_from_before_destinations_keeps_its_sequence_number() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite");
        write_ledger_from_before_destinations(&path);

        let ledger = ledger_for(&path, "/photos");

        assert_eq!(already_ingested(&ledger, "unfinished"), (8, false));
    }

    #[test]
    fn migrating_twice_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite");
        write_ledger_from_before_destinations(&path);
        drop(ledger_for(&path, "/photos"));

        let reopened = ledger_for(&path, "/photos");

        assert_eq!(reopened.highest_sequence_number().unwrap(), Some(8));
    }

    #[test]
    fn reading_the_history_does_not_wait_for_an_ingest_that_is_writing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite");
        let ledger = Ledger::open(&path, Path::new("/photos")).unwrap();
        ledger
            .enlist_shots(&[numbered("a"), numbered("b")], &mut 1, true)
            .unwrap();
        ledger.record_ingested(&[(key("a"), 5)], "stem-a").unwrap();
        let mut writing = ledger.connection();
        let _held = writing
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        let started = std::time::Instant::now();

        let ingested = read_which_shots_are_ingested(
            &path,
            Path::new("/photos"),
            &[vec![key("a")], vec![key("b")]],
        );

        assert_eq!(ingested.unwrap(), [true, false]);
        assert!(started.elapsed() < BUSY_TIMEOUT);
    }
}
