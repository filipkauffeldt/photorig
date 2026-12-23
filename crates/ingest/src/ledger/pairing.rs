use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use rusqlite::{Connection, params};

use super::{FileKey, Ledger};
use crate::IngestError;

// Tables of their own, which a version of PhotoRig from before them never reads.
const PAIRING_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS shots (
        destination TEXT NOT NULL,
        card_stem TEXT NOT NULL,
        captured TEXT NOT NULL,
        folder TEXT NOT NULL,
        stem TEXT NOT NULL,
        PRIMARY KEY (destination, card_stem, captured, folder, stem)
    );
    CREATE TABLE IF NOT EXISTS joined_files (
        destination_stem TEXT NOT NULL,
        card TEXT NOT NULL,
        relative_path TEXT NOT NULL,
        size INTEGER NOT NULL,
        modified_nanos INTEGER NOT NULL,
        PRIMARY KEY (destination_stem, card, relative_path, size, modified_nanos)
    );
";

const CAPTURE_TIME_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.9f";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShotPlace {
    // Below the destination.
    pub(crate) folder: PathBuf,
    pub(crate) stem: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlacedShot {
    pub(crate) card_stem: String,
    pub(crate) captured: NaiveDateTime,
    pub(crate) place: ShotPlace,
}

impl Ledger {
    pub(crate) fn places_of_shots(
        &self,
        card_stem: &str,
        captured: NaiveDateTime,
    ) -> Result<Vec<ShotPlace>, IngestError> {
        let connection = self.connection();
        let mut statement = connection.prepare_cached(
            "SELECT folder, stem FROM shots
             WHERE destination = ?1 AND card_stem = ?2 AND captured = ?3
             ORDER BY folder, stem",
        )?;
        let captured = captured.format(CAPTURE_TIME_FORMAT).to_string();
        let places = statement
            .query_map(params![self.destination, card_stem, captured], |row| {
                let folder: String = row.get(0)?;
                Ok(ShotPlace {
                    folder: folder.split('/').collect(),
                    stem: row.get(1)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(places)
    }

    pub(crate) fn files_recorded_at(
        &self,
        destination_stem: &str,
    ) -> Result<Vec<FileKey>, IngestError> {
        files_recorded_at(&self.connection(), destination_stem)
    }
}

fn slash_joined(folder: &Path) -> String {
    let names: Vec<_> = folder.iter().map(|name| name.to_string_lossy()).collect();
    names.join("/")
}

pub(super) fn add_pairing_tables(connection: &Connection) -> Result<(), IngestError> {
    connection.execute_batch(PAIRING_SCHEMA)?;
    Ok(())
}

pub(super) fn record_placed_shot(
    connection: &Connection,
    destination: &str,
    shot: &PlacedShot,
) -> Result<(), IngestError> {
    connection.execute(
        "INSERT OR IGNORE INTO shots (destination, card_stem, captured, folder, stem)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            destination,
            shot.card_stem,
            shot.captured.format(CAPTURE_TIME_FORMAT).to_string(),
            slash_joined(&shot.place.folder),
            shot.place.stem,
        ],
    )?;
    Ok(())
}

pub(super) fn files_recorded_at(
    connection: &Connection,
    destination_stem: &str,
) -> Result<Vec<FileKey>, IngestError> {
    let mut statement = connection.prepare_cached(
        "SELECT card, relative_path, size, modified_nanos FROM files
         WHERE destination_stem = ?1 AND NOT displaced",
    )?;
    let files = statement
        .query_map([destination_stem], read_file_key)?
        .collect::<Result<_, _>>()?;
    Ok(files)
}

pub(super) fn joined_files_at(
    connection: &Connection,
    destination_stem: &str,
) -> Result<Vec<FileKey>, IngestError> {
    let mut statement = connection.prepare_cached(
        "SELECT card, relative_path, size, modified_nanos FROM joined_files
         WHERE destination_stem = ?1",
    )?;
    let files = statement
        .query_map([destination_stem], read_file_key)?
        .collect::<Result<_, _>>()?;
    Ok(files)
}

fn read_file_key(row: &rusqlite::Row) -> Result<FileKey, rusqlite::Error> {
    Ok(FileKey {
        card: row.get(0)?,
        relative_path: row.get(1)?,
        size: row.get::<_, i64>(2)? as u64,
        modified_nanos: row.get(3)?,
    })
}

// Every file under the name is now one picture's: what stood there, and what was just written.
pub(super) fn join_files_under(
    connection: &Connection,
    destination_stem: &str,
) -> Result<(), IngestError> {
    connection.execute(
        "INSERT OR IGNORE INTO joined_files
             (destination_stem, card, relative_path, size, modified_nanos)
         SELECT destination_stem, card, relative_path, size, modified_nanos FROM files
         WHERE destination_stem = ?1 AND NOT displaced",
        [destination_stem],
    )?;
    Ok(())
}

pub(super) fn forget_joined_files(
    connection: &Connection,
    destination_stem: &str,
) -> Result<(), IngestError> {
    connection.execute(
        "DELETE FROM joined_files WHERE destination_stem = ?1",
        [destination_stem],
    )?;
    Ok(())
}
