use std::path::{Path, PathBuf};
use std::time::Duration;

use photorig_core::channel;
use photorig_core::file_replacement::set_aside_as_bad;
use photorig_core::path::display_path;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};

use crate::destinations::DestinationRow;

const FILE_NAME: &str = "state.sqlite";
const BUSY_TIMEOUT: Duration = Duration::from_secs(10);
const SIDE_FILES: [&str; 2] = ["-wal", "-shm"];

// `user_version` counts the steps applied: a change to the tables is a new step at the end.
const SCHEMA_STEPS: [&str; 6] = [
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
    "
    CREATE TABLE watched_folders (folder PRIMARY KEY NOT NULL, watch TEXT NOT NULL);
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
    #[error("cannot move {} aside: {source}", display_path(path))]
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
    pub newer_one_kept_as: Option<PathBuf>,
    /// How many upload destinations of the newer one are in this database.
    pub destinations_carried_over: usize,
}

/// Beside the ingest ledger, in the data folder: it is not something to sync between machines.
pub fn default_path() -> Option<PathBuf> {
    dirs::data_dir().map(|data| data.join(channel::current_data_folder()).join(FILE_NAME))
}

/// Opens the database, creating it first if need be. A damaged one is kept under another name and
/// an empty one takes its place; one from a newer PhotoRig is refused and left as it is.
pub fn open_or_start_over(path: &Path) -> Result<OpenedStateDatabase, StateError> {
    let (database, damaged_one_kept_as) = match open(path) {
        Err(error) if error.is_damage() => {
            let kept = keep_under_another_name(path)?;
            (open(path)?, Some(kept))
        }
        opened => (opened?, None),
    };
    Ok(OpenedStateDatabase {
        database,
        damaged_one_kept_as,
        newer_one_kept_as: None,
        destinations_carried_over: 0,
    })
}

/// As `open_or_start_over`, but one from a newer PhotoRig is kept under another name as well, and
/// its upload destinations are carried over where they can be read. For data that another branch
/// of the app may have written.
pub fn open_or_start_over_even_if_newer(path: &Path) -> Result<OpenedStateDatabase, StateError> {
    if !is_from_a_newer_version(path) {
        return open_or_start_over(path);
    }
    let destinations = open_without_changing(path)
        .and_then(|database| database.destinations().ok())
        .unwrap_or_default();
    let kept = keep_under_another_name(path)?;
    let mut opened = open_or_start_over(path)?;
    let count = destinations.len();
    if opened.database.save_without_auto_send(destinations).is_ok() {
        opened.destinations_carried_over = count;
    }
    opened.newer_one_kept_as = Some(kept);
    Ok(opened)
}

/// The destinations another build saved, read without changing its database. None of them when the
/// database is missing, newer than this build, or unreadable.
pub fn destinations_saved_in(path: &Path) -> Vec<DestinationRow> {
    open_without_changing(path)
        .filter(is_not_newer)
        .and_then(|database| database.destinations().ok())
        .unwrap_or_default()
}

fn open_without_changing(path: &Path) -> Option<StateDatabase> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    connection.busy_timeout(BUSY_TIMEOUT).ok()?;
    Some(StateDatabase { connection })
}

fn is_not_newer(database: &StateDatabase) -> bool {
    schema_version(&database.connection).is_ok_and(|version| version <= SCHEMA_STEPS.len())
}

fn is_from_a_newer_version(path: &Path) -> bool {
    open_without_changing(path).is_some_and(|database| {
        schema_version(&database.connection).is_ok_and(|version| version > SCHEMA_STEPS.len())
    })
}

fn keep_under_another_name(path: &Path) -> Result<PathBuf, StateError> {
    set_aside_with_its_side_files(path).map_err(|source| StateError::NotSetAside {
        path: path.to_owned(),
        source,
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

#[cfg(test)]
mod tests {
    use photorig_transfer::{DestinationPreset, Protocol};

    use super::*;

    fn destination(name: &str) -> DestinationPreset {
        DestinationPreset {
            id: name.into(),
            name: name.into(),
            protocol: Protocol::Sftp,
            host: "shoot.example".into(),
            port: None,
            user: "photographer".into(),
            remote_directory: String::new(),
            passive_mode: true,
            auth: Default::default(),
            pinned_certificate: None,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
        }
    }

    fn database_with_a_destination(path: &Path) {
        let mut database = open_or_start_over(path).unwrap().database;
        let sending = DestinationPreset {
            auto_send_tagged: true,
            ..destination("agency")
        };
        database
            .write(|writing| writing.save_destination(&sending, None))
            .map_err(|failure: StateError| failure)
            .unwrap();
    }

    fn make_it_from_a_newer_version(path: &Path) {
        let connection = Connection::open(path).unwrap();
        connection
            .pragma_update(None, "user_version", SCHEMA_STEPS.len() as u32 + 1)
            .unwrap();
    }

    fn names_saved_in(path: &Path) -> Vec<String> {
        (destinations_saved_in(path).into_iter())
            .map(|row| row.preset.name)
            .collect()
    }

    #[test]
    fn a_newer_database_is_left_alone_unless_it_may_be_started_over() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(FILE_NAME);
        database_with_a_destination(&path);
        make_it_from_a_newer_version(&path);
        let as_written = std::fs::read(&path).unwrap();

        let refused = open_or_start_over(&path).err();

        assert!(matches!(
            refused,
            Some(StateError::FromANewerVersion { .. })
        ));
        assert_eq!(std::fs::read(&path).unwrap(), as_written);

        let opened = open_or_start_over_even_if_newer(&path).unwrap();

        assert_eq!(opened.destinations_carried_over, 1);
        let carried = opened.database.destinations().unwrap();
        assert_eq!(carried[0].preset.name, "agency");
        assert!(!carried[0].preset.auto_send_tagged);
        let kept = opened.newer_one_kept_as.expect("the newer one is kept");
        assert_eq!(std::fs::read(kept).unwrap(), as_written);
    }

    #[test]
    fn another_builds_destinations_are_read_only_from_a_database_this_build_understands() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join(FILE_NAME);
        assert!(names_saved_in(&path).is_empty());
        assert!(!path.exists());

        database_with_a_destination(&path);

        assert_eq!(names_saved_in(&path), ["agency"]);

        make_it_from_a_newer_version(&path);

        assert!(names_saved_in(&path).is_empty());

        std::fs::write(&path, b"not a database at all").unwrap();

        assert!(names_saved_in(&path).is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), b"not a database at all");
    }
}
