use std::path::Path;

use photorig_core::is_video_path;

use super::State;
use crate::view_text::{counted, counted_noun};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileOperation {
    Copy,
    Move,
    Rename,
    Undo,
}

impl FileOperation {
    pub(super) fn result_message(self, count: usize, counted_as: &str, cancelled: bool) -> String {
        match (cancelled, count) {
            (false, _) => format!("{} {}", self.past_tense(), counted(count, counted_as)),
            (true, 0) => format!("{} cancelled", self.noun()),
            (true, _) => format!(
                "{} stopped after {}",
                self.noun(),
                counted(count, counted_as)
            ),
        }
    }

    pub(super) fn can_be_undone(self) -> bool {
        matches!(self, FileOperation::Move | FileOperation::Rename)
    }

    pub(super) fn failure_summary(self) -> &'static str {
        match self {
            FileOperation::Copy => "Cannot copy",
            FileOperation::Move => "Cannot move",
            FileOperation::Rename => "Cannot rename",
            FileOperation::Undo => "Cannot undo",
        }
    }

    fn past_tense(self) -> &'static str {
        match self {
            FileOperation::Copy => "Copied",
            FileOperation::Move => "Moved",
            FileOperation::Rename => "Renamed",
            FileOperation::Undo => "Undid",
        }
    }

    fn noun(self) -> &'static str {
        match self {
            FileOperation::Copy => "Copy",
            FileOperation::Move => "Move",
            FileOperation::Rename => "Rename",
            FileOperation::Undo => "Undo",
        }
    }
}

impl State {
    // The files count too: the last video may have left the listing before its message is made.
    pub(super) fn noun_for<'a>(&self, files: impl IntoIterator<Item = &'a Path>) -> &'static str {
        match files.into_iter().any(is_video_path) {
            true => counted_noun(true),
            false => self.photos.counts().noun(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_operation_says_what_it_did_to_how_many_photos() {
        assert_eq!(
            FileOperation::Copy.result_message(1, "photo", false),
            "Copied 1 photo"
        );
        assert_eq!(
            FileOperation::Move.result_message(3, "photo", false),
            "Moved 3 photos"
        );
        assert_eq!(
            FileOperation::Rename.result_message(12, "photo", false),
            "Renamed 12 photos"
        );
        assert_eq!(
            FileOperation::Undo.result_message(2, "photo", false),
            "Undid 2 photos"
        );
    }

    #[test]
    fn a_cancelled_operation_that_did_nothing_says_it_was_cancelled() {
        assert_eq!(
            FileOperation::Copy.result_message(0, "photo", true),
            "Copy cancelled"
        );
        assert_eq!(
            FileOperation::Move.result_message(0, "photo", true),
            "Move cancelled"
        );
        assert_eq!(
            FileOperation::Rename.result_message(0, "photo", true),
            "Rename cancelled"
        );
        assert_eq!(
            FileOperation::Undo.result_message(0, "photo", true),
            "Undo cancelled"
        );
    }

    #[test]
    fn a_cancelled_operation_says_how_many_photos_it_got_through() {
        assert_eq!(
            FileOperation::Copy.result_message(1, "photo", true),
            "Copy stopped after 1 photo"
        );
        assert_eq!(
            FileOperation::Move.result_message(7, "photo", true),
            "Move stopped after 7 photos"
        );
        assert_eq!(
            FileOperation::Rename.result_message(2, "photo", true),
            "Rename stopped after 2 photos"
        );
        assert_eq!(
            FileOperation::Undo.result_message(1, "photo", true),
            "Undo stopped after 1 photo"
        );
    }

    #[test]
    fn only_moves_and_renames_offer_an_undo() {
        assert!(FileOperation::Move.can_be_undone());
        assert!(FileOperation::Rename.can_be_undone());
        assert!(!FileOperation::Copy.can_be_undone());
        assert!(!FileOperation::Undo.can_be_undone());
    }
}
