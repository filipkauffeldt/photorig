use crate::file_ops::MovedFile;
use crate::metadata::KEPT_UNDO_STEPS;

use super::FileHistory;

#[derive(Debug, Clone)]
pub(crate) struct FileUndoStep {
    pub(crate) moves: Vec<MovedFile>,
    pub(crate) left_the_folder: bool,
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
