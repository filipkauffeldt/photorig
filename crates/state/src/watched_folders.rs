use std::path::{Path, PathBuf};

use rusqlite::params;

use crate::database::{StateDatabase, StateError};
use crate::path_column::{column_of, path_in};
use crate::rows::Writing;

impl StateDatabase {
    /// Each watched folder with how it is watched, in the order they were started.
    pub fn watched_folders(&self) -> Result<Vec<(PathBuf, String)>, StateError> {
        let mut statement = self
            .connection
            .prepare("SELECT folder, watch FROM watched_folders ORDER BY rowid")?;
        let folders =
            statement.query_map([], |row| Ok((path_in(row.get_ref(0)?)?, row.get(1)?)))?;
        Ok(folders.collect::<Result<_, _>>()?)
    }
}

impl Writing<'_> {
    pub fn keep_watched_folder(&self, folder: &Path, watch: &str) -> Result<(), StateError> {
        self.transaction.execute(
            "INSERT OR REPLACE INTO watched_folders (folder, watch) VALUES (?1, ?2)",
            params![column_of(folder), watch],
        )?;
        Ok(())
    }

    pub fn forget_watched_folder(&self, folder: &Path) -> Result<(), StateError> {
        self.transaction.execute(
            "DELETE FROM watched_folders WHERE folder = ?1",
            [column_of(folder)],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::open_or_start_over;

    #[test]
    fn a_watched_folder_is_kept_until_it_is_forgotten() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.sqlite");
        let mut database = open_or_start_over(&path).unwrap().database;
        database
            .write(|writing| {
                writing.keep_watched_folder(Path::new("/ftp"), "first")?;
                writing.keep_watched_folder(Path::new("/tethered"), "second")?;
                writing.keep_watched_folder(Path::new("/ftp"), "started again")?;
                writing.keep_watched_folder(Path::new("/stopped"), "third")?;
                writing.forget_watched_folder(Path::new("/stopped"))
            })
            .unwrap();
        drop(database);

        let reopened = open_or_start_over(&path).unwrap().database;

        let kept = [("/tethered", "second"), ("/ftp", "started again")];
        let kept = kept.map(|(folder, watch)| (PathBuf::from(folder), watch.to_owned()));
        assert_eq!(reopened.watched_folders().unwrap(), kept);
    }
}
