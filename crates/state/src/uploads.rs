use std::path::{Path, PathBuf};

use rusqlite::params;

use crate::database::{StateDatabase, StateError};
use crate::path_column::{column_of, path_in};
use crate::rows::Writing;

/// Names a queued job's row, and orders the queue. Two programs never make the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QueuedUploadKey {
    pub run: i64,
    pub listed_as: i64,
    pub job: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QueuedUploadRow {
    pub key: QueuedUploadKey,
    pub upload: String,
}

/// One send of a photo. The time is in seconds since 1970.
#[derive(Debug, Clone, PartialEq)]
pub struct SendRow {
    pub photo: PathBuf,
    pub was_sent: bool,
    pub finished_at: Option<i64>,
    pub destination: Option<String>,
}

impl StateDatabase {
    pub fn queued_uploads(&self) -> Result<Vec<QueuedUploadRow>, StateError> {
        let mut statement = self.connection.prepare(
            "SELECT run, listed_as, job, upload FROM upload_queue ORDER BY run, listed_as, job",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(QueuedUploadRow {
                key: QueuedUploadKey {
                    run: row.get(0)?,
                    listed_as: row.get(1)?,
                    job: row.get(2)?,
                },
                upload: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The sends, oldest first. Those older than the newest `kept_at_most` are deleted.
    pub fn sends_keeping_newest(
        &mut self,
        kept_at_most: usize,
    ) -> Result<Vec<SendRow>, StateError> {
        let mut numbered = self.numbered_sends()?;
        let beyond_the_cap = numbered.len().saturating_sub(kept_at_most);
        if let Some(&(newest_beyond, _)) = numbered[..beyond_the_cap].last() {
            self.connection
                .execute("DELETE FROM upload_marks WHERE send <= ?1", [newest_beyond])?;
        }
        Ok(numbered
            .drain(beyond_the_cap..)
            .map(|(_, send)| send)
            .collect())
    }

    fn numbered_sends(&self) -> Result<Vec<(i64, SendRow)>, StateError> {
        let mut statement = self.connection.prepare(
            "SELECT send, photo, was_sent, finished_at, destination FROM upload_marks ORDER BY send",
        )?;
        let sends = statement.query_map([], |row| {
            let send = SendRow {
                photo: path_in(row.get_ref(1)?)?,
                was_sent: row.get(2)?,
                finished_at: row.get(3)?,
                destination: row.get(4)?,
            };
            Ok((row.get(0)?, send))
        })?;
        Ok(sends.collect::<Result<_, _>>()?)
    }
}

impl Writing<'_> {
    pub fn keep_queued_upload(&self, key: QueuedUploadKey, upload: &str) -> Result<(), StateError> {
        self.transaction
            .prepare_cached("INSERT OR REPLACE INTO upload_queue VALUES (?1, ?2, ?3, ?4)")?
            .execute(params![key.run, key.listed_as, key.job, upload])?;
        Ok(())
    }

    pub fn forget_queued_upload(&self, key: QueuedUploadKey) -> Result<(), StateError> {
        self.transaction
            .prepare_cached(
                "DELETE FROM upload_queue WHERE run = ?1 AND listed_as = ?2 AND job = ?3",
            )?
            .execute([key.run, key.listed_as, key.job])?;
        Ok(())
    }

    pub fn add_send(&self, send: &SendRow) -> Result<(), StateError> {
        self.transaction
            .prepare_cached(
                "INSERT INTO upload_marks (photo, was_sent, finished_at, destination)
                 VALUES (?1, ?2, ?3, ?4)",
            )?
            .execute(params![
                column_of(&send.photo),
                send.was_sent,
                send.finished_at,
                send.destination
            ])?;
        Ok(())
    }

    pub fn forget_sends_of(&self, photo: &Path) -> Result<(), StateError> {
        self.transaction
            .prepare_cached("DELETE FROM upload_marks WHERE photo = ?1")?
            .execute([column_of(photo)])?;
        Ok(())
    }

    pub fn move_sends(&self, from: &Path, to: &Path) -> Result<(), StateError> {
        self.transaction
            .prepare_cached("UPDATE upload_marks SET photo = ?2 WHERE photo = ?1")?
            .execute([column_of(from), column_of(to)])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::open_or_start_over;

    fn database(folder: &tempfile::TempDir) -> StateDatabase {
        open_or_start_over(&folder.path().join("state.sqlite"))
            .unwrap()
            .database
    }

    fn write(database: &mut StateDatabase, write: impl FnOnce(&Writing<'_>)) {
        database
            .write(|writing| {
                write(writing);
                Ok::<_, StateError>(())
            })
            .unwrap();
    }

    fn send_of(photo: &str) -> SendRow {
        SendRow {
            photo: photo.into(),
            was_sent: true,
            finished_at: None,
            destination: None,
        }
    }

    #[test]
    fn only_the_newest_sends_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let mut database = database(&folder);
        write(&mut database, |writing| {
            for photo in ["/1", "/2", "/3"] {
                writing.add_send(&send_of(photo)).unwrap();
            }
        });

        let kept = database.sends_keeping_newest(2).unwrap();

        assert_eq!(kept, [send_of("/2"), send_of("/3")]);
        assert_eq!(database.sends_keeping_newest(10).unwrap(), kept);
    }
}
