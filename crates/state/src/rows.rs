use std::collections::HashSet;
use std::hash::Hash;
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use crate::database::{StateDatabase, StateError};
use crate::path_column::{column_of, path_in};

const RECENT_FOLDERS: &str = "recent_folders";
const FOLDERS_BY_RECENCY: &str = "folders_by_recency";
const VIEWS_BY_RECENCY: &str = "views_by_recency";
const HIDDEN_VIEWS: &str = "views_hidden_from_the_switcher";
const RECENT_TEMPLATES: &str = "recent_templates";
const FORGOTTEN_TEMPLATES: &str = "forgotten_templates";

/// The folder lists, each in its order. A view is whatever text the caller keeps it as.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FolderHistoryRows {
    pub recent_folders: Vec<PathBuf>,
    pub folders_by_recency: Vec<PathBuf>,
    pub views_by_recency: Vec<String>,
    pub views_hidden_from_the_switcher: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TemplateRows {
    pub recent: Vec<PathBuf>,
    pub forgotten: Vec<PathBuf>,
}

/// How one set of folders was last looked at, under a name for that set.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderViewRow {
    pub folders: String,
    pub view: String,
}

/// One transaction: all of what is written through it lands, or none of it.
pub struct Writing<'database> {
    pub(crate) transaction: Transaction<'database>,
}

impl StateDatabase {
    pub fn write<Failure: From<StateError>>(
        &mut self,
        write: impl FnOnce(&Writing<'_>) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        // Deferred would fail at once, not wait, when another process writes in between.
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StateError::from)?;
        let writing = Writing { transaction };
        write(&writing)?;
        writing.transaction.commit().map_err(StateError::from)?;
        Ok(())
    }

    pub fn is_imported(&self, source: &str) -> Result<bool, StateError> {
        is_imported(&self.connection, source)
    }

    pub fn folder_history(&self) -> Result<FolderHistoryRows, StateError> {
        Ok(FolderHistoryRows {
            recent_folders: self.listed_paths(RECENT_FOLDERS)?,
            folders_by_recency: self.listed_paths(FOLDERS_BY_RECENCY)?,
            views_by_recency: self.listed_texts(VIEWS_BY_RECENCY)?,
            views_hidden_from_the_switcher: self.listed_texts(HIDDEN_VIEWS)?,
        })
    }

    pub fn templates(&self) -> Result<TemplateRows, StateError> {
        Ok(TemplateRows {
            recent: self.listed_paths(RECENT_TEMPLATES)?,
            forgotten: self.listed_paths(FORGOTTEN_TEMPLATES)?,
        })
    }

    pub fn folder_views_oldest_first(&self) -> Result<Vec<String>, StateError> {
        let mut statement = self
            .connection
            .prepare("SELECT view FROM folder_views ORDER BY used")?;
        let views = statement.query_map([], |row| row.get(0))?;
        Ok(views.collect::<Result<_, _>>()?)
    }

    pub fn dialog_folders(&self) -> Result<Vec<(String, PathBuf)>, StateError> {
        let mut statement = self
            .connection
            .prepare("SELECT place, folder FROM dialog_folders")?;
        let folders =
            statement.query_map([], |row| Ok((row.get(0)?, path_in(row.get_ref(1)?)?)))?;
        Ok(folders.collect::<Result<_, _>>()?)
    }

    pub fn last_destination(&self) -> Result<Option<String>, StateError> {
        self.only_text("SELECT name FROM last_destination")
    }

    pub fn panels(&self) -> Result<Option<String>, StateError> {
        self.only_text("SELECT panels FROM panels")
    }

    pub fn last_crop_shape(&self) -> Result<Option<String>, StateError> {
        self.only_text("SELECT shape FROM last_crop_shape")
    }

    pub fn sidebar_layout(&self) -> Result<Option<String>, StateError> {
        self.only_text("SELECT layout FROM sidebar_layout")
    }

    pub fn ingest_options(&self) -> Result<Option<String>, StateError> {
        self.only_text("SELECT options FROM ingest_options")
    }

    pub fn active_template(&self) -> Result<Option<PathBuf>, StateError> {
        Ok(self
            .connection
            .query_row("SELECT template FROM active_template", [], |row| {
                Ok(path_in(row.get_ref(0)?)?)
            })
            .optional()?)
    }

    pub fn thumbnails_per_row(&self) -> Result<Option<f32>, StateError> {
        Ok(self
            .connection
            .query_row("SELECT per_row FROM thumbnails_per_row", [], |row| {
                row.get(0)
            })
            .optional()?)
    }

    fn listed_paths(&self, table: &str) -> Result<Vec<PathBuf>, StateError> {
        let mut statement = self.connection.prepare(&in_list_order(table))?;
        let paths = statement.query_map([], |row| Ok(path_in(row.get_ref(0)?)?))?;
        Ok(paths.collect::<Result<_, _>>()?)
    }

    fn listed_texts(&self, table: &str) -> Result<Vec<String>, StateError> {
        let mut statement = self.connection.prepare(&in_list_order(table))?;
        let texts = statement.query_map([], |row| row.get(0))?;
        Ok(texts.collect::<Result<_, _>>()?)
    }

    fn only_text(&self, query: &str) -> Result<Option<String>, StateError> {
        Ok(self
            .connection
            .query_row(query, [], |row| row.get(0))
            .optional()?)
    }
}

impl Writing<'_> {
    pub fn is_imported(&self, source: &str) -> Result<bool, StateError> {
        is_imported(&self.transaction, source)
    }

    pub fn record_import(&self, source: &str) -> Result<(), StateError> {
        self.transaction
            .execute("INSERT INTO imported_sources VALUES (?1)", [source])?;
        Ok(())
    }

    /// `before` is what the caller last read or wrote: only what it changed since is written, so
    /// entries another process added or took away stay that way.
    pub fn change_folder_history(
        &self,
        before: &FolderHistoryRows,
        after: &FolderHistoryRows,
    ) -> Result<(), StateError> {
        let text = |view: &String| Value::Text(view.clone());
        let path = |folder: &PathBuf| column_of(folder);
        self.change_list(
            RECENT_FOLDERS,
            &before.recent_folders,
            &after.recent_folders,
            path,
        )?;
        self.change_list(
            FOLDERS_BY_RECENCY,
            &before.folders_by_recency,
            &after.folders_by_recency,
            path,
        )?;
        self.change_list(
            VIEWS_BY_RECENCY,
            &before.views_by_recency,
            &after.views_by_recency,
            text,
        )?;
        self.change_list(
            HIDDEN_VIEWS,
            &before.views_hidden_from_the_switcher,
            &after.views_hidden_from_the_switcher,
            text,
        )
    }

    pub fn change_templates(
        &self,
        before: &TemplateRows,
        after: &TemplateRows,
    ) -> Result<(), StateError> {
        let path = |template: &PathBuf| column_of(template);
        self.change_list(RECENT_TEMPLATES, &before.recent, &after.recent, path)?;
        self.change_list(
            FORGOTTEN_TEMPLATES,
            &before.forgotten,
            &after.forgotten,
            path,
        )
    }

    /// Keeps each view as the most recently used, and drops the least recently used beyond the cap.
    pub fn keep_folder_views(
        &self,
        oldest_first: &[FolderViewRow],
        kept_at_most: usize,
    ) -> Result<(), StateError> {
        for row in oldest_first {
            self.transaction.execute(
                "INSERT OR REPLACE INTO folder_views (folders, used, view)
                 VALUES (?1, (SELECT IFNULL(MAX(used), 0) + 1 FROM folder_views), ?2)",
                [&row.folders, &row.view],
            )?;
        }
        self.transaction.execute(
            "DELETE FROM folder_views WHERE folders NOT IN
             (SELECT folders FROM folder_views ORDER BY used DESC LIMIT ?1)",
            [kept_at_most as i64],
        )?;
        Ok(())
    }

    pub fn set_dialog_folder(&self, place: &str, folder: &Path) -> Result<(), StateError> {
        self.transaction.execute(
            "INSERT OR REPLACE INTO dialog_folders VALUES (?1, ?2)",
            params![place, column_of(folder)],
        )?;
        Ok(())
    }

    pub fn set_last_destination(&self, name: &str) -> Result<(), StateError> {
        self.set_only_text("last_destination", name)
    }

    pub fn set_panels(&self, panels: &str) -> Result<(), StateError> {
        self.set_only_text("panels", panels)
    }

    pub fn set_last_crop_shape(&self, shape: &str) -> Result<(), StateError> {
        self.set_only_text("last_crop_shape", shape)
    }

    pub fn set_sidebar_layout(&self, layout: &str) -> Result<(), StateError> {
        self.set_only_text("sidebar_layout", layout)
    }

    pub fn set_ingest_options(&self, options: &str) -> Result<(), StateError> {
        self.set_only_text("ingest_options", options)
    }

    pub fn set_active_template(&self, template: Option<&Path>) -> Result<(), StateError> {
        match template {
            Some(template) => self.transaction.execute(
                "INSERT OR REPLACE INTO active_template VALUES (0, ?1)",
                [column_of(template)],
            )?,
            None => self
                .transaction
                .execute("DELETE FROM active_template", [])?,
        };
        Ok(())
    }

    pub fn set_thumbnails_per_row(&self, per_row: f32) -> Result<(), StateError> {
        self.transaction.execute(
            "INSERT OR REPLACE INTO thumbnails_per_row VALUES (0, ?1)",
            [per_row],
        )?;
        Ok(())
    }

    fn set_only_text(&self, table: &str, text: &str) -> Result<(), StateError> {
        self.transaction.execute(
            &format!("INSERT OR REPLACE INTO {table} VALUES (0, ?1)"),
            [text],
        )?;
        Ok(())
    }

    fn change_list<Entry: Eq + Hash>(
        &self,
        table: &str,
        before: &[Entry],
        after: &[Entry],
        column: impl Fn(&Entry) -> Value,
    ) -> Result<(), StateError> {
        if before == after {
            return Ok(());
        }
        let was_listed: HashSet<&Entry> = before.iter().collect();
        let is_listed: HashSet<&Entry> = after.iter().collect();
        let mut remove = self
            .transaction
            .prepare(&format!("DELETE FROM {table} WHERE entry = ?1"))?;
        for entry in before.iter().filter(|entry| !is_listed.contains(entry)) {
            remove.execute([column(entry)])?;
        }
        let mut add = self
            .transaction
            .prepare(&format!("INSERT OR REPLACE INTO {table} VALUES (?1, ?2)"))?;
        let mut reorder = self.transaction.prepare(&format!(
            "UPDATE {table} SET position = ?2 WHERE entry = ?1"
        ))?;
        for (position, entry) in after.iter().enumerate() {
            let write = match was_listed.contains(entry) {
                true => &mut reorder,
                false => &mut add,
            };
            write.execute(params![column(entry), position as i64])?;
        }
        Ok(())
    }
}

pub(crate) fn is_imported(
    connection: &rusqlite::Connection,
    source: &str,
) -> Result<bool, StateError> {
    let recorded = connection
        .query_row(
            "SELECT 1 FROM imported_sources WHERE source = ?1",
            [source],
            |_| Ok(()),
        )
        .optional()?;
    Ok(recorded.is_some())
}

fn in_list_order(table: &str) -> String {
    // Two programs can each put an entry at the same position: the one added later goes first.
    format!("SELECT entry FROM {table} ORDER BY position, rowid DESC")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::open_or_start_over;

    fn folders(names: &[&str]) -> FolderHistoryRows {
        FolderHistoryRows {
            recent_folders: names.iter().map(PathBuf::from).collect(),
            ..FolderHistoryRows::default()
        }
    }

    fn change(database: &mut StateDatabase, before: &[&str], after: &[&str]) {
        database
            .write(|writing| writing.change_folder_history(&folders(before), &folders(after)))
            .map_err(|failure: StateError| failure)
            .unwrap();
    }

    #[test]
    fn two_programs_changing_a_list_keep_each_others_additions_and_removals() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.sqlite");
        let mut first = open_or_start_over(&path).unwrap().database;
        change(&mut first, &[], &["/a", "/b"]);
        let mut second = open_or_start_over(&path).unwrap().database;

        change(&mut first, &["/a", "/b"], &["/mine", "/b"]);
        change(&mut second, &["/a", "/b"], &["/theirs", "/a", "/b"]);

        let listed = second.folder_history().unwrap().recent_folders;
        assert_eq!(listed, ["/theirs", "/mine", "/b"].map(PathBuf::from));
    }
}
