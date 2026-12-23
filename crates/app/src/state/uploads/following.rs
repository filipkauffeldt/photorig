use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use photorig_transfer::JobId;

use super::{QueuedUpload, Uploads};
use crate::file_ops::MovedFile;
use crate::metadata::SaveCheck;
use crate::state::photos::{follow_rename, follow_rename_of_optional, renames_by_origin};
use crate::upload::work::PhotoToPlan;

impl Uploads {
    // Until `release`, nothing opens a file of these photos, so that no upload reads the file of
    // another photo that was given its name.
    pub(crate) fn hold(&mut self, files: &[PathBuf]) {
        let photos: HashSet<PathBuf> = files.iter().cloned().collect();
        let their_jobs = self.jobs_of(&photos);
        self.preparations.hold(photos, &their_jobs);
    }

    pub(crate) fn follow_the_moves(&mut self, moves: &[MovedFile]) {
        if moves.is_empty() {
            return;
        }
        let renames = renames_by_origin(moves);
        for photo in self.preparations.photos_not_yet_planned_mut() {
            photo.follow(&renames);
        }
        for recipe in self.recipes.values_mut() {
            recipe.upload.follow(&renames);
        }
        self.saved_queue.note_a_change();
    }

    pub(crate) fn release(&mut self, check: SaveCheck) {
        for job in self.preparations.release() {
            self.submit_again(job, check.clone());
        }
    }

    fn jobs_of(&self, photos: &HashSet<PathBuf>) -> Vec<JobId> {
        (self.jobs.iter())
            .map(|view| view.job)
            .filter(|&job| {
                self.photo_of(job)
                    .is_some_and(|photo| photos.contains(&photo))
            })
            .collect()
    }

    fn submit_again(&mut self, job: JobId, check: SaveCheck) {
        let sink = self.sink();
        if let Some(photo) = self.preparations.planning_of(job).cloned() {
            let started = self
                .preparations
                .start_planning(job, photo.clone(), check, sink);
            if let Err(reason) = started {
                self.keep_unplanned(job, photo, &reason);
            }
        } else if let Some(recipe) = self.recipes.get(&job) {
            let request = recipe.prepare_request(job);
            if let Err(reason) = self.preparations.prepare(request, check, sink) {
                self.fail_while_waiting(job, &reason);
            }
        }
    }
}

impl QueuedUpload {
    fn follow(&mut self, renames: &HashMap<&Path, &Path>) {
        follow_rename(renames, &mut self.photo);
        follow_rename(renames, &mut self.planned.source);
        follow_rename_of_optional(renames, &mut self.planned.metadata_source);
        if self.temporary_file.is_none() {
            follow_rename(renames, &mut self.job.local_path);
        }
    }
}

impl PhotoToPlan {
    fn follow(&mut self, renames: &HashMap<&Path, &Path>) {
        let before = self.record.clone();
        let mut renamed = follow_rename(renames, &mut self.record.path);
        renamed |= follow_rename_of_optional(renames, &mut self.record.companion);
        renamed |= follow_rename_of_optional(renames, &mut self.record.voice_memo);
        if renamed {
            self.sent_as.get_or_insert_with(|| Box::new(before));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::uploads::test_uploads::queued_render_of;
    use crate::upload::work::run_prepare_work;

    #[test]
    fn what_work_found_before_the_photo_was_held_is_not_heard() {
        let mut uploads = Uploads::new();
        uploads.preparations.hold_back_preparation();
        uploads
            .start_preparing(queued_render_of("/photos/1.NEF", "agency"))
            .unwrap();
        for work in uploads.preparations.take_held_back_work() {
            uploads.sink().deliver(run_prepare_work(work).unwrap());
        }

        uploads.hold(&[PathBuf::from("/photos/1.NEF")]);

        assert!(uploads.take_notices().is_empty());
        assert!(uploads.preparations.is_preparing());
        uploads.release(SaveCheck::not_needed());
        assert_eq!(uploads.preparations.take_held_back_work().len(), 1);
    }
}
