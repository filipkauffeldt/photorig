use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use photorig_transfer::{JobId, SourceNow};

use super::saved_queue::saved_phase_of;
use super::{QueuedUpload, UploadPhase, Uploads};
use crate::file_ops::MovedFile;
use crate::metadata::SaveCheck;
use crate::state::photos::{follow_rename, follow_rename_of_optional, renames_by_origin};
use crate::upload::work::PhotoToPlan;

const PHOTO_DELETED: &str = "Photo deleted";
const PHOTO_NOT_FOUND: &str = "Photo no longer found";

impl Uploads {
    // Until `release`, nothing opens a file of these photos, so that no upload reads the file of
    // another photo that was given its name.
    pub(crate) fn hold(&mut self, files: &[PathBuf]) {
        let photos: HashSet<PathBuf> = files.iter().cloned().collect();
        let their_jobs = self.jobs_of(&photos);
        self.preparations.hold(photos, &their_jobs);
        self.hold_in_the_queue(&their_jobs);
    }

    pub(crate) fn release(&mut self, moves: &[MovedFile], deleted: &[PathBuf], check: SaveCheck) {
        self.saved_queue.note_that_nothing_is_moving();
        self.give_up_on_uploads_without_their_file(moves, deleted);
        self.follow_the_moves(moves);
        self.release_in_the_queue();
        for job in self.preparations.release() {
            self.submit_again(job, check.clone());
        }
        self.mark_the_photos_of_the_jobs();
    }

    // What the saved queue would get wrong if the app closed before `release`.
    pub(crate) fn holds_saved_uploads(&self) -> bool {
        (self.jobs.iter()).any(|view| {
            saved_phase_of(view.phase).is_some()
                && !self.without_a_file.contains_key(&view.job)
                && self
                    .recipes
                    .get(&view.job)
                    .is_some_and(|recipe| self.preparations.holds(&recipe.upload.photo))
        })
    }

    // The photo is known by another of its files from now on. What is sent stays as it was.
    pub(crate) fn follow_the_shown_file(&mut self, from: &Path, to: &Path) {
        for job in self.jobs_by_photo.rename(from, to) {
            if let Some(recipe) = self.recipes.get_mut(&job) {
                to.clone_into(&mut recipe.upload.photo);
            }
        }
        self.saved_queue.note_a_change();
        self.marks.carry_marks_along(&[MovedFile {
            from: from.to_owned(),
            to: to.to_owned(),
        }]);
    }

    pub(crate) fn has_lost_its_file(&self, job: JobId) -> bool {
        self.without_a_file.contains_key(&job)
    }

    fn hold_in_the_queue(&mut self, jobs: &[JobId]) {
        for &job in jobs {
            let reads_the_original = (self.recipes.get(&job))
                .is_some_and(|recipe| recipe.upload.temporary_file.is_none());
            let is_done = self
                .view_of(job)
                .is_none_or(|view| view.phase.is_finished());
            if reads_the_original && !is_done && !self.has_lost_its_file(job) {
                self.queue.hold_source(job);
                self.held_in_the_queue.insert(job);
            }
        }
    }

    fn release_in_the_queue(&mut self) {
        for job in std::mem::take(&mut self.held_in_the_queue) {
            let now = match self.recipes.get(&job) {
                Some(recipe) if !self.has_lost_its_file(job) => {
                    SourceNow::At(recipe.upload.job.local_path.clone())
                }
                _ => SourceNow::Deleted,
            };
            self.queue.release_source(job, now);
            let was_sent =
                (self.view_of(job)).is_some_and(|view| view.phase == UploadPhase::Succeeded);
            if was_sent {
                self.save_the_copy_of_a_sent_file(job);
            }
        }
    }

    // A photo that is deleted, or whose name another photo is given, has no file left to send.
    fn give_up_on_uploads_without_their_file(&mut self, moves: &[MovedFile], deleted: &[PathBuf]) {
        let left: HashSet<&Path> = moves.iter().map(|moved| moved.from.as_path()).collect();
        let deleted: HashSet<&Path> = deleted.iter().map(PathBuf::as_path).collect();
        let taken_over: HashSet<&Path> = (moves.iter())
            .map(|moved| moved.to.as_path())
            .filter(|to| !left.contains(to))
            .collect();
        for (gone, reason) in [(deleted, PHOTO_DELETED), (taken_over, PHOTO_NOT_FOUND)] {
            let jobs: Vec<JobId> = (self.jobs.iter())
                .map(|view| view.job)
                .filter(|&job| self.reads_one_of(job, &gone))
                .collect();
            for job in jobs {
                self.give_up_on(job, reason);
            }
        }
    }

    fn reads_one_of(&self, job: JobId, files: &HashSet<&Path>) -> bool {
        let is_one = |file: &PathBuf| files.contains(file.as_path());
        match self.recipes.get(&job) {
            Some(recipe) => {
                let planned = &recipe.upload.planned;
                is_one(&planned.source) || planned.metadata_source.as_ref().is_some_and(is_one)
            }
            None => (self.preparations.photo_not_yet_planned(job)).is_some_and(is_one),
        }
    }

    fn give_up_on(&mut self, job: JobId, reason: &'static str) {
        if self.has_lost_its_file(job) {
            return;
        }
        if let Some(photo) = self.photo_of(job) {
            self.marks.clear_sending_mark(&photo);
        }
        // Released as deleted, so a worker that has not opened the file yet never will.
        self.hold_in_the_queue(&[job]);
        self.without_a_file.insert(job, reason);
        self.forget_the_copy_of_a_deleted_original(job);
        let Some(phase) = self.view_of(job).map(|view| view.phase) else {
            return;
        };
        // What is going out already, or has arrived, stays as it is.
        let is_left_alone = matches!(
            phase,
            UploadPhase::Sending | UploadPhase::Succeeded | UploadPhase::Skipped
        );
        if !is_left_alone {
            self.preparations.forget(job);
            self.queue.cancel(job);
            self.pending_copies.remove(&job);
            self.forget_temporary_file(job);
            // The user canceled it, and that is what it keeps saying.
            if phase != UploadPhase::Canceled {
                self.show_job_as_unsendable(job, reason);
            }
        }
    }

    fn forget_the_copy_of_a_deleted_original(&mut self, job: JobId) {
        let copies_the_original =
            (self.pending_copies.get(&job)).is_some_and(|copy| !copy.delete_source);
        if copies_the_original {
            self.pending_copies.remove(&job);
        }
    }

    fn show_job_as_unsendable(&mut self, job: JobId, reason: &str) {
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.phase = UploadPhase::Unsendable;
            view.failure = Some(reason.to_owned());
        }
        self.saved_queue.note_a_change();
    }

    // The job ends, or waits for a server, with no file to go on with.
    pub(super) fn end_an_upload_without_its_file(&mut self, job: JobId) {
        let Some(&reason) = self.without_a_file.get(&job) else {
            return;
        };
        let Some(phase) = self.view_of(job).map(|view| view.phase) else {
            return;
        };
        if matches!(
            phase,
            UploadPhase::Failed | UploadPhase::Waiting | UploadPhase::Retrying(_)
        ) {
            self.queue.cancel(job);
            self.show_job_as_unsendable(job, reason);
        }
    }

    fn follow_the_moves(&mut self, moves: &[MovedFile]) {
        if moves.is_empty() {
            return;
        }
        let renames = renames_by_origin(moves);
        for photo in self.preparations.photos_not_yet_planned_mut() {
            photo.follow(&renames);
        }
        let without_a_file = &self.without_a_file;
        for (job, recipe) in &mut self.recipes {
            if !without_a_file.contains_key(job) {
                let listed_under = recipe.upload.photo.clone();
                recipe.upload.follow(&renames);
                if recipe.upload.photo != listed_under {
                    self.jobs_by_photo.remove(&listed_under, *job);
                    self.jobs_by_photo.add(&recipe.upload.photo, *job);
                }
            }
        }
        for copy in self.pending_copies.values_mut() {
            if !copy.delete_source {
                follow_rename(&renames, &mut copy.source);
            }
        }
        if !self.recipes.is_empty() {
            self.saved_queue.note_a_change();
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
        uploads.release(&[], &[], SaveCheck::not_needed());
        assert_eq!(uploads.preparations.take_held_back_work().len(), 1);
    }
}
