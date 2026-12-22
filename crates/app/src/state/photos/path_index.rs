use std::collections::HashMap;
use std::path::{Path, PathBuf};

// A file deleted outside the app stays listed until a refresh, and another can be renamed onto its
// path: every index at a path is kept, and the first one answers.
#[derive(Debug, Default)]
pub(super) struct PathIndex {
    indices_by_path: HashMap<PathBuf, Vec<usize>>,
}

impl PathIndex {
    pub(super) fn insert(&mut self, path: &Path, index: usize) {
        match self.indices_by_path.get_mut(path) {
            Some(indices) => indices.push(index),
            None => {
                self.indices_by_path.insert(path.to_owned(), vec![index]);
            }
        }
    }

    pub(super) fn remove(&mut self, path: &Path, index: usize) {
        let Some(indices) = self.indices_by_path.get_mut(path) else {
            return;
        };
        indices.retain(|&listed| listed != index);
        if indices.is_empty() {
            self.indices_by_path.remove(path);
        }
    }

    pub(super) fn first_at(&self, path: &Path) -> Option<usize> {
        self.indices_by_path.get(path)?.iter().min().copied()
    }

    pub(super) fn holds(&self, path: &Path, index: usize) -> bool {
        (self.indices_by_path.get(path)).is_some_and(|indices| indices.contains(&index))
    }

    pub(super) fn entry_count(&self) -> usize {
        self.indices_by_path.values().map(Vec::len).sum()
    }
}
