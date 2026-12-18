mod capture_time;
mod file_operations;

use capture_time::CaptureTimeHistory;

pub(crate) use file_operations::FileUndoStep;

pub(crate) struct FileHistory {
    file_undo: Vec<FileUndoStep>,
    capture_time_history: CaptureTimeHistory,
}

impl FileHistory {
    pub(super) fn new() -> Self {
        Self {
            file_undo: Vec::new(),
            capture_time_history: CaptureTimeHistory::default(),
        }
    }
}
