use std::path::{Path, PathBuf};

use photorig_core::path::display_path;
use photorig_transfer::{TransferError, TrustedHostKeys, known_hosts};
use rusqlite::Connection;

use crate::database::{StateDatabase, StateError, open};
use crate::rows::{Writing, is_imported};

const OLD_FILE_IMPORT: &str = "known_hosts";
// What versions that kept the keys in a file took while writing it.
const OLD_LOCK_EXTENSION: &str = "lock";

/// The host keys a connection trusts, read from the database at every connection. A database that
/// cannot be read fails the connection. It is never started over here, which would make every
/// server look new.
pub fn trusted_host_keys(database: PathBuf, old_file: Option<PathBuf>) -> TrustedHostKeys {
    TrustedHostKeys::read_with(move || {
        read_trusted_host_keys(&database, old_file.as_deref())
            .map_err(|failure| failure.to_string())
    })
}

fn read_trusted_host_keys(database: &Path, old_file: Option<&Path>) -> Result<String, StateError> {
    let mut database = open(database)?;
    database.import_known_hosts(old_file)?;
    database.known_hosts()
}

impl StateDatabase {
    /// The trusted host keys as known_hosts lines, an error until the old file has been taken in.
    pub fn known_hosts(&self) -> Result<String, StateError> {
        known_hosts_in(&self.connection)
    }

    /// Takes in the old known_hosts file, then deletes it. Whichever program is first does this
    /// once. A file that cannot be read is left, to be tried again.
    pub fn import_known_hosts(&mut self, old_file: Option<&Path>) -> Result<(), StateError> {
        if self.is_imported(OLD_FILE_IMPORT)? {
            return Ok(());
        }
        let mut has_taken_the_file = false;
        self.write(|writing| {
            if !writing.is_imported(OLD_FILE_IMPORT)? {
                for line in read_the_old_file(old_file)?.lines() {
                    writing.add_known_hosts_line(line)?;
                }
                writing.record_import(OLD_FILE_IMPORT)?;
                has_taken_the_file = true;
            }
            Ok::<_, StateError>(())
        })?;
        if let Some(old_file) = old_file.filter(|_| has_taken_the_file) {
            std::fs::remove_file(old_file).ok();
            std::fs::remove_file(old_file.with_added_extension(OLD_LOCK_EXTENSION)).ok();
        }
        Ok(())
    }
}

impl Writing<'_> {
    /// Stores the key a server presented, in one step with the look at what is stored, so two
    /// programs cannot both store a key for the same server. See `known_hosts::line_to_remember`.
    pub fn trust_host_key(
        &self,
        host: &str,
        port: u16,
        presented_key_in_openssh_form: &str,
        replaced_fingerprint: Option<&str>,
    ) -> Result<(), StateError> {
        let line = known_hosts::line_to_remember(
            &known_hosts_in(&self.transaction)?,
            host,
            port,
            presented_key_in_openssh_form,
            replaced_fingerprint,
        )?;
        if let Some(line) = line {
            self.forget_the_lines_naming(host, port)?;
            self.add_known_hosts_line(&line)?;
        }
        Ok(())
    }

    fn forget_the_lines_naming(&self, host: &str, port: u16) -> Result<(), StateError> {
        let stored: Vec<(i64, String)> = self
            .transaction
            .prepare("SELECT rowid, line FROM known_hosts")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (row, line) in stored {
            if known_hosts::line_names_host(&line, host, port) {
                self.transaction
                    .execute("DELETE FROM known_hosts WHERE rowid = ?1", [row])?;
            }
        }
        Ok(())
    }

    fn add_known_hosts_line(&self, line: &str) -> Result<(), StateError> {
        self.transaction
            .execute("INSERT INTO known_hosts VALUES (?1)", [line])?;
        Ok(())
    }
}

fn known_hosts_in(connection: &Connection) -> Result<String, StateError> {
    if !is_imported(connection, OLD_FILE_IMPORT)? {
        return Err(StateError::HostKeysNotImported);
    }
    let lines: Vec<String> = connection
        .prepare("SELECT line FROM known_hosts ORDER BY rowid")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(lines.join("\n"))
}

fn read_the_old_file(old_file: Option<&Path>) -> Result<String, TransferError> {
    let Some(old_file) = old_file else {
        return Ok(String::new());
    };
    let named = |message: String| format!("{}: {message}", display_path(old_file));
    let text = match std::fs::read_to_string(old_file) {
        Ok(text) => text,
        Err(failure) if failure.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(failure) => {
            return Err(TransferError::KnownHostsUnreadable {
                message: named(failure.to_string()),
            });
        }
    };
    known_hosts::check_every_line(&text).map_err(|failure| TransferError::KnownHostsInvalid {
        message: named(failure.to_string()),
    })?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::open_or_start_over;

    const FIRST_KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
    const SECOND_KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMKzZQCqLPoy5yqJYhHlqPMKgeSWlIe2PJ7Ih3aOqzkF";

    fn database(path: &Path) -> StateDatabase {
        let mut database = open_or_start_over(path).unwrap().database;
        database.import_known_hosts(None).unwrap();
        database
    }

    fn trust(database: &mut StateDatabase, host: &str, key: &str) -> Result<(), StateError> {
        database.write(|writing| writing.trust_host_key(host, 22, key, None))
    }

    #[test]
    fn two_programs_trusting_at_once_keep_each_others_servers_and_one_key_per_server() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.sqlite");
        let start_together = std::sync::Barrier::new(2);

        let outcomes: Vec<bool> = std::thread::scope(|scope| {
            let programs: Vec<_> = [(FIRST_KEY, "one.example"), (SECOND_KEY, "two.example")]
                .map(|(key, own_server)| {
                    let mut database = database(&path);
                    let start_together = &start_together;
                    scope.spawn(move || {
                        start_together.wait();
                        trust(&mut database, own_server, key).unwrap();
                        trust(&mut database, "both.example", key).is_ok()
                    })
                })
                .into();
            (programs.into_iter())
                .map(|program| program.join().unwrap())
                .collect()
        });

        assert_eq!(outcomes.iter().filter(|trusted| **trusted).count(), 1);
        let stored = database(&path).known_hosts().unwrap();
        assert_eq!(stored.lines().count(), 3, "{stored}");
    }

    #[test]
    fn the_old_file_is_taken_in_once_by_the_first_connection_that_can_read_it() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.sqlite");
        let old_file = folder.path().join("known_hosts");
        std::fs::write(&old_file, "shoot.example not-a-key").unwrap();
        let connect = || read_trusted_host_keys(&path, Some(&old_file));

        assert!(matches!(
            connect(),
            Err(StateError::Transfer(
                TransferError::KnownHostsInvalid { .. }
            ))
        ));
        let old = format!("# by hand\n*.example {FIRST_KEY}");
        std::fs::write(&old_file, &old).unwrap();

        assert_eq!(connect().unwrap(), old);
        assert!(!old_file.exists());
        std::fs::write(&old_file, format!("other.org {SECOND_KEY}")).unwrap();
        assert_eq!(connect().unwrap(), old);
    }

    #[test]
    fn a_damaged_database_fails_a_connection_and_is_not_started_over() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.sqlite");
        std::fs::write(&path, "not a database".repeat(100)).unwrap();

        assert!(read_trusted_host_keys(&path, None).is_err());

        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "not a database".repeat(100)
        );
    }
}
