use std::sync::Arc;

use super::State;
use crate::error::describe;
use crate::problem::Problem;
use crate::upload::queue_file;

const UNREADABLE_QUEUE: &str = "Upload queue could not be read";
const UNSAVED_QUEUE: &str = "Upload queue not saved";

impl State {
    pub(crate) fn restore_the_upload_queue(&mut self) {
        let Some(path) = self
            .config
            .upload_queue
            .clone()
            .filter(|_| self.config.writable)
        else {
            return;
        };
        self.uploads.keep_the_queue_in(path.clone());
        match queue_file::load(&path) {
            Ok(Some(file)) => {
                let codes = Arc::new(self.codes.set().clone());
                self.uploads.restore(file, &codes);
            }
            Ok(None) => {}
            Err(failure) => {
                let kept = queue_file::set_aside_as_bad(&path);
                let detail = match kept {
                    Ok(bad) => format!(
                        "{}. The file was kept as {}.",
                        describe(&failure),
                        cull_core::path::display_path(&bad)
                    ),
                    Err(_) => describe(&failure),
                };
                self.show_failure(Problem::new(UNREADABLE_QUEUE, detail));
            }
        }
    }

    pub(crate) fn save_the_upload_queue(&mut self) {
        if let Err(failure) = self.uploads.save_the_queue_if_changed() {
            self.show_failure(Problem::new(UNSAVED_QUEUE, describe(&failure)));
        }
    }
}
