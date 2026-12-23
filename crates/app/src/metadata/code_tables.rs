use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use photorig_meta::{
    CodeReplacementSet, CodeReplacementTable, MetaError, load_code_replacement_file,
};

use super::known_words::KnownWords;

pub(crate) struct CodeFile {
    pub(crate) name: String,
    pub(crate) table: CodeReplacementTable,
}

static LATEST_REVISION: AtomicU64 = AtomicU64::new(0);

pub(super) fn fresh_revision() -> u64 {
    LATEST_REVISION.fetch_add(1, Ordering::Relaxed) + 1
}

pub(crate) struct CodeTables {
    revision: u64,
    files: Vec<PathBuf>,
    modified_when_read: Option<Vec<Option<SystemTime>>>,
    loaded: Vec<CodeFile>,
    set: Arc<CodeReplacementSet>,
    known_words: KnownWords,
}

impl Default for CodeTables {
    fn default() -> Self {
        Self::from_files(Vec::new())
    }
}

impl CodeTables {
    pub(crate) fn from_files(files: Vec<PathBuf>) -> Self {
        Self {
            revision: fresh_revision(),
            files,
            modified_when_read: None,
            loaded: Vec::new(),
            set: Arc::new(CodeReplacementSet::empty(None)),
            known_words: KnownWords::default(),
        }
    }

    pub(crate) fn from_tables(loaded: Vec<CodeFile>) -> Self {
        let tables: Vec<CodeReplacementTable> =
            loaded.iter().map(|file| file.table.clone()).collect();
        Self {
            revision: fresh_revision(),
            files: Vec::new(),
            modified_when_read: Some(Vec::new()),
            loaded,
            set: Arc::new(CodeReplacementSet::merged(&tables, None, None)),
            known_words: KnownWords::in_replacements(&tables),
        }
    }

    pub(crate) fn holding(set: CodeReplacementSet) -> Self {
        Self {
            revision: fresh_revision(),
            files: Vec::new(),
            modified_when_read: Some(Vec::new()),
            loaded: Vec::new(),
            set: Arc::new(set),
            known_words: KnownWords::default(),
        }
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn loaded(&self) -> &[CodeFile] {
        &self.loaded
    }

    pub(crate) fn set(&self) -> &CodeReplacementSet {
        &self.set
    }

    pub(crate) fn shared_set(&self) -> Arc<CodeReplacementSet> {
        self.set.clone()
    }

    pub(crate) fn known_words(&self) -> &KnownWords {
        &self.known_words
    }

    pub(crate) fn reload_if_changed(&mut self) -> Vec<MetaError> {
        let modified = self.files.iter().map(modification_time).collect();
        if self.modified_when_read.as_ref() == Some(&modified) {
            return Vec::new();
        }
        self.modified_when_read = Some(modified);
        let mut loaded = Vec::new();
        let mut unreadable = Vec::new();
        for file in &self.files {
            match load_code_replacement_file(file) {
                Ok(table) => loaded.push(CodeFile {
                    name: crate::library::file_name(file),
                    table,
                }),
                Err(error) => unreadable.push(error),
            }
        }
        let tables: Vec<CodeReplacementTable> =
            loaded.iter().map(|file| file.table.clone()).collect();
        self.set = Arc::new(CodeReplacementSet::merged(&tables, None, None));
        self.known_words = KnownWords::in_replacements(&tables);
        self.loaded = loaded;
        self.revision = fresh_revision();
        unreadable
    }
}

fn modification_time(file: &PathBuf) -> Option<SystemTime> {
    std::fs::metadata(file)
        .and_then(|file| file.modified())
        .ok()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn reads_the_files_again_only_once_they_changed() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("codes.txt");
        std::fs::write(&file, "jd\tJane Doe\n").unwrap();
        let mut tables = CodeTables::from_files(vec![file.clone()]);
        tables.reload_if_changed();

        std::fs::write(&file, "jd\tJohn Doe\n").unwrap();
        let later = SystemTime::now() + Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();
        tables.reload_if_changed();

        assert_eq!(tables.set().lookup("jd").unwrap(), ["John Doe"]);
    }

    #[test]
    fn reports_a_missing_file_once() {
        let mut tables = CodeTables::from_files(vec![PathBuf::from("no/such/codes.txt")]);

        let first = tables.reload_if_changed();
        let second = tables.reload_if_changed();

        assert_eq!((first.len(), second.len()), (1, 0));
    }
}
