use std::collections::HashSet;
use std::path::Path;

use crate::file_ops::{MovedFile, PlacedPhoto};
use crate::metadata::KEPT_UNDO_STEPS;

use super::FileHistory;

#[derive(Debug, Clone)]
pub(crate) struct FileUndoStep {
    pub(crate) photos: Vec<PlacedPhoto>,
    pub(crate) left_the_folder: bool,
}

impl FileUndoStep {
    pub(crate) fn without_photos_undone_in(self, undone: &[PlacedPhoto]) -> Self {
        let undone: HashSet<&Path> = undone.iter().map(|placed| placed.photo.as_path()).collect();
        Self {
            photos: (self.photos.into_iter())
                .filter(|placed| !undone.contains(placed.photo.as_path()))
                .collect(),
            left_the_folder: self.left_the_folder,
        }
    }

    // An undo that could not roll back leaves some files where they came from already.
    pub(crate) fn without_files_put_back(mut self, put_back: &[MovedFile]) -> Self {
        for placed in &mut self.photos {
            placed
                .files
                .retain(|moved| put_back.iter().all(|back| back.from != moved.to));
        }
        self
    }
}

impl FileHistory {
    pub(crate) fn remember_file_undo(&mut self, step: FileUndoStep) {
        self.file_undo.push(step);
        if self.file_undo.len() > KEPT_UNDO_STEPS {
            self.file_undo.remove(0);
        }
    }

    pub(crate) fn take_latest_file_undo(&mut self) -> Option<FileUndoStep> {
        self.file_undo.pop()
    }

    pub(crate) fn restore_file_undo(&mut self, step: FileUndoStep) {
        self.file_undo.push(step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(name: &str) -> PlacedPhoto {
        PlacedPhoto {
            photo: format!("/shoot/{name}.NEF").into(),
            files: vec![MovedFile {
                from: format!("/shoot/{name}.NEF").into(),
                to: format!("/other/{name}.NEF").into(),
            }],
        }
    }

    #[test]
    fn a_step_keeps_the_photos_that_were_not_undone_in_their_order() {
        let step = FileUndoStep {
            photos: vec![placed("a"), placed("b"), placed("c")],
            left_the_folder: true,
        };

        let remaining = step.without_photos_undone_in(&[placed("b")]);

        assert_eq!(remaining.photos, [placed("a"), placed("c")]);
        assert!(remaining.left_the_folder);
    }
}
