use std::path::PathBuf;

use super::State;
use crate::library::file_name;
use crate::problem::Problem;
use crate::view_text::counted;

impl State {
    pub(crate) fn unsaved_metadata_notice(&self) -> Option<String> {
        match self.metadata.unsaved().one_file_per_photo().as_slice() {
            [] => None,
            [only] => Some(not_saved(only)),
            several => {
                let noun = self.photos.noun_for(several.iter().map(PathBuf::as_path));
                Some(format!("{} not saved", counted(several.len(), noun)))
            }
        }
    }

    pub(crate) fn unsaved_photo_count_line(&self) -> Option<String> {
        let files = self.metadata.unsaved().one_file_per_photo();
        let noun = self.photos.noun_for(files.iter().map(PathBuf::as_path));
        (!files.is_empty()).then(|| format!("{} not saved", counted(files.len(), noun)))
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
