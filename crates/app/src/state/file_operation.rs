#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileOperation {
    Copy,
    Move,
    Rename,
}

impl FileOperation {
    pub(super) fn result_message(self, photos: usize, cancelled: bool) -> String {
        match (cancelled, photos) {
            (false, _) => format!("{} {}", self.past_tense(), counted(photos)),
            (true, 0) => format!("{} cancelled", self.noun()),
            (true, _) => format!("{} stopped after {}", self.noun(), counted(photos)),
        }
    }

    pub(super) fn failure_summary(self) -> &'static str {
        match self {
            FileOperation::Copy => "Cannot copy",
            FileOperation::Move => "Cannot move",
            FileOperation::Rename => "Cannot rename",
        }
    }

    fn past_tense(self) -> &'static str {
        match self {
            FileOperation::Copy => "Copied",
            FileOperation::Move => "Moved",
            FileOperation::Rename => "Renamed",
        }
    }

    fn noun(self) -> &'static str {
        match self {
            FileOperation::Copy => "Copy",
            FileOperation::Move => "Move",
            FileOperation::Rename => "Rename",
        }
    }
}

pub(super) fn counted(count: usize) -> String {
    match count {
        1 => "1 photo".to_owned(),
        _ => format!("{count} photos"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_operation_says_what_it_did_to_how_many_photos() {
        assert_eq!(
            FileOperation::Copy.result_message(1, false),
            "Copied 1 photo"
        );
        assert_eq!(
            FileOperation::Move.result_message(3, false),
            "Moved 3 photos"
        );
        assert_eq!(
            FileOperation::Rename.result_message(12, false),
            "Renamed 12 photos"
        );
    }

    #[test]
    fn a_cancelled_operation_that_did_nothing_says_it_was_cancelled() {
        assert_eq!(
            FileOperation::Copy.result_message(0, true),
            "Copy cancelled"
        );
        assert_eq!(
            FileOperation::Move.result_message(0, true),
            "Move cancelled"
        );
        assert_eq!(
            FileOperation::Rename.result_message(0, true),
            "Rename cancelled"
        );
    }

    #[test]
    fn a_cancelled_operation_says_how_many_photos_it_got_through() {
        assert_eq!(
            FileOperation::Copy.result_message(1, true),
            "Copy stopped after 1 photo"
        );
        assert_eq!(
            FileOperation::Move.result_message(7, true),
            "Move stopped after 7 photos"
        );
        assert_eq!(
            FileOperation::Rename.result_message(2, true),
            "Rename stopped after 2 photos"
        );
    }
}
