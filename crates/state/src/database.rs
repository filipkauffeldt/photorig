use std::path::{Path, PathBuf};
use std::time::Duration;

use photorig_core::file_replacement::set_aside_as_bad;
use photorig_core::path::display_path;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, ErrorCode, TransactionBehavior};

const FILE_NAME: &str = "state.sqlite";
const BUSY_TIMEOUT: Duration = Duration::from_secs(10);
const SIDE_FILES: [&str; 2] = ["-wal", "-shm"];

// `user_version` counts the steps applied: a change to the tables is a new step at the end.
const SCHEMA_STEPS: [&str; 5] = [
    "
    CREATE TABLE imported_sources (source TEXT PRIMARY KEY);
    CREATE TABLE recent_folders (entry PRIMARY KEY, position INTEGER NOT NULL);
    CREATE TABLE folders_by_recency (entry PRIMARY KEY, position INTEGER NOT NULL);
    CREATE TABLE views_by_recency (entry PRIMARY KEY, position INTEGER NOT NULL);
    CREATE TABLE views_hidden_from_the_switcher (entry PRIMARY KEY, position INTEGER NOT NULL);
    CREATE TABLE recent_templates (entry PRIMARY KEY, position INTEGER NOT NULL);
    CREATE TABLE forgotten_templates (entry PRIMARY KEY, position INTEGER NOT NULL);
    CREATE TABLE folder_views (
        folders TEXT PRIMARY KEY,
        used INTEGER NOT NULL,
        view TEXT NOT NULL
    );
    CREATE TABLE dialog_folders (place TEXT PRIMARY KEY, folder NOT NULL);
    CREATE TABLE last_destination (only INTEGER PRIMARY KEY CHECK (only = 0), name TEXT NOT NULL);
    CREATE TABLE panels (only INTEGER PRIMARY KEY CHECK (only = 0), panels TEXT NOT NULL);
    CREATE TABLE sidebar_layout (only INTEGER PRIMARY KEY CHECK (only = 0), layout TEXT NOT NULL);
",
    "
    CREATE TABLE ingest_options (only INTEGER PRIMARY KEY CHECK (only = 0), options TEXT NOT NULL);
    CREATE TABLE active_template (only INTEGER PRIMARY KEY CHECK (only = 0), template NOT NULL);
    CREATE TABLE thumbnails_per_row (only INTEGER PRIMARY KEY CHECK (only = 0), per_row REAL NOT NULL);
",
    "
    CREATE TABLE upload_queue (
        run INTEGER NOT NULL,
        listed_as INTEGER NOT NULL,
        job INTEGER NOT NULL,
        upload TEXT NOT NULL,
        PRIMARY KEY (run, listed_as, job)
    );
    CREATE TABLE upload_marks (
        send INTEGER PRIMARY KEY,
        photo NOT NULL,
        was_sent INTEGER NOT NULL,
        finished_at INTEGER,
        destination TEXT
    );
    CREATE INDEX upload_marks_of_photo ON upload_marks (photo);
",
    "
    CREATE TABLE destinations (
        id TEXT NOT NULL,
        name TEXT NOT NULL,
        preset TEXT NOT NULL,
        options TEXT,
        imported_as TEXT
    );
    CREATE TABLE known_hosts (line TEXT NOT NULL);
",
    "
    CREATE TABLE last_crop_shape (only INTEGER PRIMARY KEY CHECK (only = 0), shape TEXT NOT NULL);
",
];

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("cannot create {}: {source}", display_path(path))]
    NoFolder {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{} was written by a newer PhotoRig", display_path(path))]
    FromANewerVersion { path: PathBuf },
    #[error("{} is damaged", display_path(path))]
    Damaged { path: PathBuf },
    #[error("cannot move the damaged {} aside: {source}", display_path(path))]
    NotSetAside {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot use the state database: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("the trusted host keys have not been read into the database yet")]
    HostKeysNotImported,
    #[error(transparent)]
    Transfer(#[from] photorig_transfer::TransferError),
}

impl StateError {
    fn is_damage(&self) -> bool {
        match self {
            StateError::Damaged { .. } => true,
            StateError::Database(rusqlite::Error::SqliteFailure(failure, _)) => matches!(
                failure.code,
                ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase
            ),
            _ => false,
        }
    }
}

pub struct StateDatabase {
    pub(crate) connection: Connection,
}

pub struct OpenedStateDatabase {
    pub database: StateDatabase,
    pub damaged_one_kept_as: Option<PathBuf>,
}

/// Beside the ingest ledger, in the data folder: it is not something to sync between machines.
pub fn default_path() -> Option<PathBuf> {
    dirs::data_dir().map(|data| data.join("photorig").join(FILE_NAME))
}

/// Opens the database, creating it first if need be. A damaged one is kept under another name and
/// an empty one takes its place; one from a newer PhotoRig is refused and left as it is.
pub fn open_or_start_over(path: &Path) -> Result<OpenedStateDatabase, StateError> {
    let (database, damaged_one_kept_as) = match open(path) {
        Err(error) if error.is_damage() => {
            let kept =
                set_aside_with_its_side_files(path).map_err(|source| StateError::NotSetAside {
                    path: path.to_owned(),
                    source,
                })?;
            (open(path)?, Some(kept))
        }
        opened => (opened?, None),
    };
    Ok(OpenedStateDatabase {
        database,
        damaged_one_kept_as,
    })
}

pub(crate) fn open(path: &Path) -> Result<StateDatabase, StateError> {
    create_the_folder_of(path)?;
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    // A file refused below stays as it was, its log beside it: closing must not fold one into
    // the other, nor delete the log.
    keep_the_log_on_close(&connection, true)?;
    refuse_a_newer_schema(&connection, path)?;
    check_the_pages(&connection, path)?;
    connection.pragma_update(None, "journal_mode", "WAL")?;
    apply_the_missing_schema_steps(&mut connection, path)?;
    keep_the_log_on_close(&connection, false)?;
    Ok(StateDatabase { connection })
}

fn keep_the_log_on_close(connection: &Connection, keep: bool) -> Result<(), StateError> {
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, keep)?;
    Ok(())
}

fn create_the_folder_of(path: &Path) -> Result<(), StateError> {
    let Some(folder) = path.parent() else {
        return Ok(());
    };
    std::fs::create_dir_all(folder).map_err(|source| StateError::NoFolder {
        path: folder.to_owned(),
        source,
    })
}

fn schema_version(connection: &Connection) -> Result<usize, StateError> {
    let version: u32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(version as usize)
}

fn refuse_a_newer_schema(connection: &Connection, path: &Path) -> Result<(), StateError> {
    match schema_version(connection)? <= SCHEMA_STEPS.len() {
        true => Ok(()),
        false => Err(StateError::FromANewerVersion {
            path: path.to_owned(),
        }),
    }
}

fn check_the_pages(connection: &Connection, path: &Path) -> Result<(), StateError> {
    let verdict: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    match verdict == "ok" {
        true => Ok(()),
        false => Err(StateError::Damaged {
            path: path.to_owned(),
        }),
    }
}

fn apply_the_missing_schema_steps(
    connection: &mut Connection,
    path: &Path,
) -> Result<(), StateError> {
    if schema_version(connection)? == SCHEMA_STEPS.len() {
        return Ok(());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Read again under the write lock: another process may have just done this.
    refuse_a_newer_schema(&transaction, path)?;
    for step in &SCHEMA_STEPS[schema_version(&transaction)?..] {
        transaction.execute_batch(step)?;
    }
    transaction.pragma_update(None, "user_version", SCHEMA_STEPS.len() as u32)?;
    transaction.commit()?;
    Ok(())
}

fn set_aside_with_its_side_files(path: &Path) -> std::io::Result<PathBuf> {
    let kept = set_aside_as_bad(path)?;
    for suffix in SIDE_FILES {
        match std::fs::rename(with_suffix(path, suffix), with_suffix(&kept, suffix)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(kept)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}
