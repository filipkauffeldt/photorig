use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use photorig_core::channel;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params};

mod pairing;

pub(crate) use pairing::{PlacedShot, ShotPlace};

use pairing::{
    add_pairing_tables, files_recorded_at, forget_joined_files, join_files_under, joined_files_at,
    record_placed_shot,
};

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
        backup_size INTEGER,
        displaced INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (card, destination, relative_path, size, modified_nanos)
    );
    CREATE INDEX IF NOT EXISTS files_by_destination_stem ON files (destination_stem);
";

pub fn default_ledger_path() -> Option<PathBuf> {
    dirs::data_dir().map(|data| {
        data.join(channel::current_data_folder())
            .join("ingest-ledger.sqlite")
    })
}

pub(crate) fn read_next_sequence_number(path: &Path) -> Result<u32, IngestError> {
    let Some(connection) = open_existing_ledger(path)? else {
        return Ok(FIRST_SEQUENCE_NUMBER);
    };
    next_after_the_highest_recorded(&connection)
}

fn next_after_the_highest_recorded(connection: &Connection) -> Result<u32, IngestError> {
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
    add_presence_columns(&mut connection)?;
    add_pairing_tables(&connection)?;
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

    pub(crate) fn relative_path(&self) -> &Path {
        Path::new(&self.relative_path)
    }

    // FAT keeps modification times in steps of two seconds.
    pub(crate) fn describes(&self, size: u64, modified: SystemTime) -> bool {
        const COARSEST_TIMESTAMP_STEP_NANOS: u64 = 2_000_000_000;
        let apart = nanos_since_epoch(modified).abs_diff(self.modified_nanos);
        size == self.size && apart <= COARSEST_TIMESTAMP_STEP_NANOS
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IngestedFile {
    pub(crate) destination_stem: String,
    pub(crate) backup_size: Option<u64>,
    // Another file has since been written under its name.
    pub(crate) is_displaced: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WrittenFile {
    pub(crate) key: FileKey,
    pub(crate) hash: u64,
    pub(crate) to_destination: bool,
    pub(crate) backup_size: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NameUse<'a> {
    // With the shot whose other half may come to stand beside it.
    TakesItOver(Option<&'a PlacedShot>),
    JoinsAPartner,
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
        add_presence_columns(&mut connection)?;
        add_pairing_tables(&connection)?;
        Ok(Self {
            connection: Mutex::new(connection),
            destination: destination.to_string_lossy().into_owned(),
        })
    }

    pub(crate) fn open_existing(
        path: &Path,
        destination: &Path,
    ) -> Result<Option<Self>, IngestError> {
        if !path.exists() {
            return Ok(None);
        }
        let connection = open_existing_ledger(path)?;
        Ok(connection.map(|connection| Self {
            connection: Mutex::new(connection),
            destination: destination.to_string_lossy().into_owned(),
        }))
    }

    // With no number asked for, it is read inside the transaction: another session may be
    // numbering shots too.
    pub(crate) fn enlist_shots(
        &self,
        shots: &[ShotToEnlist],
        requested_next_number: &mut Option<u32>,
    ) -> Result<Vec<u32>, IngestError> {
        let mut connection = self.connection();
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut next_number = match *requested_next_number {
            Some(requested) => requested,
            None => next_after_the_highest_recorded(&transaction)?,
        };
        let mut sequence_numbers = Vec::with_capacity(shots.len());
        for shot in shots {
            let sequence_number =
                enlist_shot(&transaction, &self.destination, shot, &mut next_number)?;
            sequence_numbers.push(sequence_number);
        }
        transaction.commit()?;
        if let Some(requested) = requested_next_number {
            *requested = next_number;
        }
        Ok(sequence_numbers)
    }

    pub(crate) fn find_ingested(&self, key: &FileKey) -> Result<Option<IngestedFile>, IngestError> {
        let connection = self.connection();
        let row = match find_row(&connection, &self.destination, key)? {
            Some(row) => Some(row),
            None => find_row_from_before_destinations(&connection, &self.destination, key)?,
        };
        Ok(row.and_then(|row| {
            Some(IngestedFile {
                destination_stem: row.destination_stem?,
                backup_size: row.backup_size,
                is_displaced: row.is_displaced,
            })
        }))
    }

    pub(crate) fn record_written(
        &self,
        shot_keys: &[FileKey],
        destination_stem: &str,
        files: &[WrittenFile],
    ) -> Result<(), IngestError> {
        self.record_under(
            NameUse::TakesItOver(None),
            shot_keys,
            destination_stem,
            files,
        )
    }

    pub(crate) fn record_under(
        &self,
        name_use: NameUse,
        shot_keys: &[FileKey],
        destination_stem: &str,
        files: &[WrittenFile],
    ) -> Result<(), IngestError> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        let reaches_destination = files.iter().any(|file| file.to_destination);
        if reaches_destination && matches!(name_use, NameUse::TakesItOver(_)) {
            transaction.execute(
                "UPDATE files SET displaced = 1 WHERE destination_stem = ?1",
                [destination_stem],
            )?;
            forget_joined_files(&transaction, destination_stem)?;
        }
        for file in files {
            let mut statement = transaction.prepare_cached(
                "UPDATE files SET backup_size = COALESCE(?6, backup_size),
                     hash = CASE WHEN ?7 THEN ?8 ELSE hash END,
                     destination_stem = CASE WHEN ?7 THEN ?9 ELSE destination_stem END
                 WHERE card = ?1 AND relative_path = ?2 AND size = ?3 AND modified_nanos = ?4
                   AND destination = ?5",
            )?;
            statement.execute(params![
                file.key.card,
                file.key.relative_path,
                file.key.size as i64,
                file.key.modified_nanos,
                self.destination,
                file.backup_size.map(|size| size as i64),
                file.to_destination,
                format!("{:016x}", file.hash),
                destination_stem,
            ])?;
        }
        for key in shot_keys.iter().filter(|_| reaches_destination) {
            transaction.execute(
                "UPDATE files SET displaced = 0
                 WHERE card = ?1 AND relative_path = ?2 AND size = ?3 AND modified_nanos = ?4
                   AND destination = ?5 AND destination_stem = ?6",
                params![
                    key.card,
                    key.relative_path,
                    key.size as i64,
                    key.modified_nanos,
                    self.destination,
                    destination_stem
                ],
            )?;
        }
        match name_use {
            NameUse::TakesItOver(Some(shot)) => {
                record_placed_shot(&transaction, &self.destination, shot)?;
            }
            NameUse::TakesItOver(None) => {}
            NameUse::JoinsAPartner => join_files_under(&transaction, destination_stem)?,
        }
        transaction.commit()?;
        Ok(())
    }

    // The two halves of a picture share a name: neither is another file's to the other.
    pub(crate) fn is_stem_owned_by_other_files(
        &self,
        destination_stem: &str,
        own_files: &[FileKey],
    ) -> Result<bool, IngestError> {
        let connection = self.connection();
        let joined = joined_files_at(&connection, destination_stem)?;
        let is_one_of_the_joined = own_files.iter().any(|file| joined.contains(file));
        let owners = files_recorded_at(&connection, destination_stem)?;
        Ok(owners.iter().any(|owner| {
            let is_partner = is_one_of_the_joined && joined.contains(owner);
            !own_files.contains(owner) && !is_partner
        }))
    }

    fn connection(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

struct LedgerRow {
    sequence_number: u32,
    destination_stem: Option<String>,
    backup_size: Option<u64>,
    is_displaced: bool,
}

fn read_row(row: &Row) -> Result<LedgerRow, rusqlite::Error> {
    Ok(LedgerRow {
        sequence_number: row.get(0)?,
        destination_stem: row.get(1)?,
        backup_size: row.get::<_, Option<i64>>(2)?.map(|size| size as u64),
        is_displaced: row.get(3)?,
    })
}

fn enlist_shot(
    connection: &Connection,
    destination: &str,
    shot: &ShotToEnlist,
    next_sequence_number: &mut u32,
) -> Result<u32, IngestError> {
    let keys = &shot.keys;
    let mut rows = Vec::with_capacity(keys.len());
    for key in keys {
        rows.push(find_or_adopt_row(connection, destination, key)?);
    }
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
    Ok(sequence_number)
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
        "SELECT sequence_number, destination_stem, backup_size, displaced FROM files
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
            read_row,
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
    let legacy = find_row(connection, LEGACY_DESTINATION, key)?;
    let belongs_here = |row: &LedgerRow| {
        row.destination_stem
            .as_deref()
            .is_none_or(|stem| is_written_below(stem, destination))
    };
    Ok(legacy.filter(belongs_here))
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

fn add_presence_columns(connection: &mut Connection) -> Result<(), IngestError> {
    if !lacks_presence_columns(connection)? {
        return Ok(());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if lacks_presence_columns(&transaction)? {
        transaction.execute_batch(
            "ALTER TABLE files ADD COLUMN backup_size INTEGER;
             ALTER TABLE files ADD COLUMN displaced INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    transaction.commit()?;
    Ok(())
}

fn lacks_presence_columns(connection: &Connection) -> Result<bool, IngestError> {
    let columns = file_columns(connection)?;
    Ok(!columns.is_empty() && !columns.iter().any(|column| column == "displaced"))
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

    fn record(ledger: &Ledger, name: &str, destination_stem: &str) {
        let file = WrittenFile {
            key: key(name),
            hash: 5,
            to_destination: true,
            backup_size: None,
        };
        ledger
            .record_written(&[key(name)], destination_stem, &[file])
            .unwrap();
    }

    fn is_ingested(ledger: &Ledger, name: &str) -> bool {
        ledger.find_ingested(&key(name)).unwrap().is_some()
    }

    fn ledger_with(files: &[&str], folder: &Path) -> Ledger {
        let ledger = Ledger::open(&folder.join("ledger.sqlite"), Path::new("/photos")).unwrap();
        let shots: Vec<ShotToEnlist> = files.iter().map(|name| numbered(name)).collect();
        ledger.enlist_shots(&shots, &mut None).unwrap();
        ledger
    }

    fn record_joining(ledger: &Ledger, name: &str, destination_stem: &str) {
        let file = WrittenFile {
            key: key(name),
            hash: 5,
            to_destination: true,
            backup_size: None,
        };
        ledger
            .record_under(
                NameUse::JoinsAPartner,
                &[key(name)],
                destination_stem,
                &[file],
            )
            .unwrap();
    }

    fn standing_of(ledger: &Ledger, name: &str) -> (bool, bool) {
        let ingested = ledger.find_ingested(&key(name)).unwrap().unwrap();
        let has_strangers = ledger
            .is_stem_owned_by_other_files(&ingested.destination_stem, &[key(name)])
            .unwrap();
        (ingested.is_displaced, has_strangers)
    }

    #[test]
    fn a_file_that_joins_its_partner_displaces_neither_and_neither_is_a_stranger() {
        let folder = tempfile::tempdir().unwrap();
        let ledger = ledger_with(&["a.cr3", "a.jpg"], folder.path());
        record(&ledger, "a.cr3", "stem");

        record_joining(&ledger, "a.jpg", "stem");

        assert_eq!(standing_of(&ledger, "a.cr3"), (false, false));
        assert_eq!(standing_of(&ledger, "a.jpg"), (false, false));
        assert!(
            ledger
                .is_stem_owned_by_other_files("stem", &[key("b.cr3")])
                .unwrap()
        );
    }

    #[test]
    fn a_later_file_under_a_joined_name_displaces_both_halves() {
        let folder = tempfile::tempdir().unwrap();
        let ledger = ledger_with(&["a.cr3", "a.jpg", "b.cr3"], folder.path());
        record(&ledger, "a.cr3", "stem");
        record_joining(&ledger, "a.jpg", "stem");

        record(&ledger, "b.cr3", "stem");

        assert_eq!(standing_of(&ledger, "a.cr3"), (true, true));
        assert_eq!(standing_of(&ledger, "a.jpg"), (true, true));
        assert_eq!(standing_of(&ledger, "b.cr3"), (false, false));
    }

    #[test]
    fn a_shot_is_looked_up_by_its_card_name_and_time_in_its_destination_only() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite");
        let ledger = Ledger::open(&path, Path::new("/photos")).unwrap();
        let captured = chrono::NaiveDateTime::default();
        let place = ShotPlace {
            folder: ["2026", "09"].iter().collect(),
            stem: "Final_0001".to_owned(),
        };
        let shot = PlacedShot {
            card_stem: "_95a0528".to_owned(),
            captured,
            place: place.clone(),
        };
        ledger
            .record_under(NameUse::TakesItOver(Some(&shot)), &[], "stem", &[])
            .unwrap();
        let elsewhere = Ledger::open(&path, Path::new("/other")).unwrap();

        assert_eq!(
            ledger.places_of_shots("_95a0528", captured).unwrap(),
            [place]
        );
        assert_eq!(ledger.places_of_shots("_95a0529", captured).unwrap(), []);
        assert_eq!(elsewhere.places_of_shots("_95a0528", captured).unwrap(), []);
    }

    #[test]
    fn an_unfinished_file_keeps_its_sequence_number_across_runs() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite");
        let mut next = Some(1);
        let ledger = Ledger::open(&path, Path::new("/photos")).unwrap();
        ledger
            .enlist_shots(&[numbered("a"), numbered("b")], &mut next)
            .unwrap();
        record(&ledger, "a", "stem-a");
        drop(ledger);

        let reopened = Ledger::open(&path, Path::new("/photos")).unwrap();
        assert_eq!(
            reopened
                .enlist_shots(&[numbered("next")], &mut None)
                .unwrap(),
            [3]
        );
        let mut next = Some(3);
        let again = reopened
            .enlist_shots(&[numbered("a"), numbered("b"), numbered("c")], &mut next)
            .unwrap();

        assert_eq!(again, [1, 2, 3]);
        assert!(is_ingested(&reopened, "a"));
        assert!(!is_ingested(&reopened, "b"));
    }

    #[test]
    fn a_stem_belongs_to_the_files_recorded_under_it() {
        let folder = tempfile::tempdir().unwrap();
        let ledger =
            Ledger::open(&folder.path().join("ledger.sqlite"), Path::new("/photos")).unwrap();
        ledger.enlist_shots(&[numbered("a")], &mut Some(1)).unwrap();
        record(&ledger, "a", "stem");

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
        let sequence_numbers = ledger
            .enlist_shots(&[numbered(name)], &mut Some(100))
            .unwrap();
        (sequence_numbers[0], is_ingested(ledger, name))
    }

    #[test]
    fn a_file_ingested_to_one_destination_is_new_to_another() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite");
        let first = ledger_for(&path, "/photos/monday");
        first.enlist_shots(&[numbered("a")], &mut Some(1)).unwrap();
        record(&first, "a", "/photos/monday/a");

        let second = ledger_for(&path, "/photos/tuesday");

        assert_eq!(already_ingested(&first, "a"), (1, true));
        assert_eq!(already_ingested(&second, "a"), (100, false));
        record(&second, "a", "/photos/tuesday/a");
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

        assert_eq!(
            same_destination
                .enlist_shots(&[numbered("next")], &mut None)
                .unwrap(),
            [9]
        );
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

        assert_eq!(
            reopened
                .enlist_shots(&[numbered("next")], &mut None)
                .unwrap(),
            [9]
        );
    }

    #[test]
    fn reading_the_history_does_not_wait_for_an_ingest_that_is_writing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ledger.sqlite");
        let ledger = Ledger::open(&path, Path::new("/photos")).unwrap();
        ledger
            .enlist_shots(&[numbered("a"), numbered("b")], &mut Some(1))
            .unwrap();
        record(&ledger, "a", "stem-a");
        let mut writing = ledger.connection();
        let _held = writing
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        let started = std::time::Instant::now();

        let reading = Ledger::open_existing(&path, Path::new("/photos"))
            .unwrap()
            .unwrap();

        assert!(is_ingested(&reading, "a"));
        assert!(!is_ingested(&reading, "b"));
        assert!(started.elapsed() < BUSY_TIMEOUT);
    }
}
