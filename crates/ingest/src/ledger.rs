use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use crate::IngestError;
use crate::listing::SourceFile;

const BUSY_TIMEOUT: Duration = Duration::from_secs(10);

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS files (
        card TEXT NOT NULL,
        relative_path TEXT NOT NULL,
        size INTEGER NOT NULL,
        modified_nanos INTEGER NOT NULL,
        sequence_number INTEGER NOT NULL,
        destination_stem TEXT,
        hash TEXT,
        PRIMARY KEY (card, relative_path, size, modified_nanos)
    );
    CREATE INDEX IF NOT EXISTS files_by_destination_stem ON files (destination_stem);
";

pub fn default_ledger_path() -> Option<PathBuf> {
    dirs::data_dir().map(|data| data.join("culling-experiment").join("ingest-ledger.sqlite"))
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
}

impl Ledger {
    pub(crate) fn open(path: &Path) -> Result<Self, IngestError> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|source| IngestError::LedgerFolder {
                path: folder.to_owned(),
                source,
            })?;
        }
        let connection = Connection::open(path)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        // A commit lost to a power cut only means the copy is recognised again by its content,
        // so no card has to wait for another card's fsync.
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.execute_batch(SCHEMA)?;
        Ok(Self {
            connection: Mutex::new(connection),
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
    ) -> Result<Vec<Enlistment>, IngestError> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        let mut enlistments = Vec::with_capacity(shots.len());
        for shot in shots {
            let enlistment = enlist_shot(&transaction, shot, next_sequence_number)?;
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
                 WHERE card = ?1 AND relative_path = ?2 AND size = ?3 AND modified_nanos = ?4",
            )?;
            statement.execute(params![
                key.card,
                key.relative_path,
                key.size as i64,
                key.modified_nanos,
                destination_stem,
                format!("{hash:016x}"),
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
    shot: &ShotToEnlist,
    next_sequence_number: &mut u32,
) -> Result<Enlistment, IngestError> {
    let keys = &shot.keys;
    let mut rows = Vec::with_capacity(keys.len());
    for key in keys {
        rows.push(find_row(connection, key)?);
    }
    let already_ingested = rows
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
            insert_pending_row(connection, key, sequence_number)?;
        }
    }
    Ok(Enlistment {
        sequence_number,
        already_ingested,
    })
}

fn find_row(connection: &Connection, key: &FileKey) -> Result<Option<LedgerRow>, IngestError> {
    let mut statement = connection.prepare_cached(
        "SELECT sequence_number, destination_stem IS NOT NULL FROM files
         WHERE card = ?1 AND relative_path = ?2 AND size = ?3 AND modified_nanos = ?4",
    )?;
    let row = statement
        .query_row(
            params![
                key.card,
                key.relative_path,
                key.size as i64,
                key.modified_nanos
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

fn insert_pending_row(
    connection: &Connection,
    key: &FileKey,
    sequence_number: u32,
) -> Result<(), IngestError> {
    connection.execute(
        "INSERT INTO files (card, relative_path, size, modified_nanos, sequence_number)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            key.card,
            key.relative_path,
            key.size as i64,
            key.modified_nanos,
            sequence_number
        ],
    )?;
    Ok(())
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
        let ledger = Ledger::open(&path).unwrap();
        ledger
            .enlist_shots(&[numbered("a"), numbered("b")], &mut next)
            .unwrap();
        ledger.record_ingested(&[(key("a"), 5)], "stem-a").unwrap();
        drop(ledger);

        let reopened = Ledger::open(&path).unwrap();
        assert_eq!(reopened.highest_sequence_number().unwrap(), Some(2));
        let mut next = 3;
        let again = reopened
            .enlist_shots(&[numbered("a"), numbered("b"), numbered("c")], &mut next)
            .unwrap();

        let summary: Vec<(u32, bool)> = again
            .iter()
            .map(|enlisted| (enlisted.sequence_number, enlisted.already_ingested))
            .collect();
        assert_eq!(summary, [(1, true), (2, false), (3, false)]);
    }

    #[test]
    fn a_stem_belongs_to_the_files_recorded_under_it() {
        let folder = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(&folder.path().join("ledger.sqlite")).unwrap();
        ledger.enlist_shots(&[numbered("a")], &mut 1).unwrap();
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
}
