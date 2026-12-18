use super::capture_time_shift::CaptureTimeHistory;
use super::file_commands::FileUndoStep;

pub(crate) struct FileHistory {
    pub(crate) file_undo: Vec<FileUndoStep>,
    pub(crate) capture_time_history: CaptureTimeHistory,
}

impl FileHistory {
    pub(super) fn new() -> Self {
        Self {
            file_undo: Vec::new(),
            capture_time_history: CaptureTimeHistory::default(),
        }
    }
}
