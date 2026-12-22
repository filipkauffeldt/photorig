use super::State;
use super::file_operation::counted;
use crate::library::file_name;
use crate::problem::Problem;

impl State {
    pub(crate) fn unsaved_metadata_notice(&self) -> Option<String> {
        match self.metadata.unsaved().one_file_per_photo().as_slice() {
            [] => None,
            [only] => Some(not_saved(only)),
            several => Some(format!("{} not saved", counted(several.len()))),
        }
    }

    pub(crate) fn unsaved_photo_count_line(&self) -> Option<String> {
        let count = self.metadata.unsaved().one_file_per_photo().len();
        (count > 0).then(|| format!("{} not saved", counted(count)))
    }

    pub(super) fn unsaved_metadata_detail(&self) -> Option<String> {
        let unsaved = self.metadata.unsaved();
        unsaved.reason_of(unsaved.one_file_per_photo().first()?)
    }

    pub(crate) fn retry_unsaved_metadata(&mut self) {
        self.metadata.retry_unsaved();
    }

    pub(super) fn log_newly_unsaved_metadata(&mut self) {
        for (file, reason) in self.metadata.unsaved().take_newly_failed() {
            self.notices
                .log_problem(&Problem::new(not_saved(&file), reason));
        }
    }
}

fn not_saved(file: &std::path::Path) -> String {
    format!("Metadata not saved: {}", file_name(file))
}
