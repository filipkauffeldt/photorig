use std::path::PathBuf;

use photorig_transfer::{DestinationPreset, JobId, UploadJob};

use super::{QueuedUpload, Recipe, SendHistory, UploadJobView, UploadPhase, Uploads};
use crate::metadata::SaveCheck;
use crate::upload::work::{
    CancelFlag, PhotoToPlan, PlanPhoto, PrepareFile, PrepareUpload, PrepareWork, PreparedUpload,
    UploadTarget, file_name_of,
};

pub(crate) enum CanceledPreparation {
    // The queue still holds the job and reports the cancellation itself.
    OfARetryWhileWaiting,
    BeforePlanning { photo: PathBuf },
    OfFile,
}

pub(crate) struct RefusedPreparation {
    pub(crate) file_name: String,
    pub(crate) reason: String,
}

impl Recipe {
    pub(super) fn prepare_request(&self, job: JobId) -> PrepareUpload {
        PrepareUpload {
            photo: self.upload.photo.clone(),
            planned: self.upload.planned.clone(),
            // The photo may have been captioned since, so a copy is made again. Only a photo that is
            // out of reach, on an ejected card, goes out as the earlier one.
            already_prepared: self
                .upload
                .temporary_file
                .clone()
                .filter(|file| file.exists() && !self.upload.planned.source.exists()),
            copy_folder: self.upload.copy_folder.clone(),
            target: UploadTarget {
                destination: self.upload.job.destination.clone(),
                destination_name: self.upload.destination_name.clone(),
                preset_id: self.upload.preset_id.clone(),
                if_exists: self.upload.job.if_exists,
                log_folder: self.upload.log_folder.clone(),
            },
            job,
        }
    }
}

impl Uploads {
    pub(crate) fn plan_photo(
        &mut self,
        photo: PhotoToPlan,
        check: SaveCheck,
    ) -> Result<(), String> {
        let placeholder = self.queue.reserve_job_id();
        self.jobs.push(UploadJobView {
            job: placeholder,
            file_name: file_name_of(&photo.record.path),
            destination_name: photo.target.destination_name.clone(),
            phase: UploadPhase::Preparing,
            bytes_sent: 0,
            bytes_total: 0,
            failure: None,
        });
        self.jobs_revision += 1;
        self.start_planning(placeholder, photo, check)
            .inspect_err(|_| {
                self.jobs.retain(|view| view.job != placeholder);
                self.jobs_revision += 1;
            })
    }

    fn start_planning(
        &mut self,
        placeholder: JobId,
        photo: PhotoToPlan,
        check: SaveCheck,
    ) -> Result<(), String> {
        let path = photo.record.path.clone();
        let cancel = CancelFlag::default();
        let work = PrepareWork::PlanPhoto(Box::new(PlanPhoto {
            photo,
            placeholder,
            cancel: cancel.clone(),
            check,
        }));
        self.submit(placeholder, work, cancel)?;
        self.placeholders.insert(placeholder, path);
        Ok(())
    }

    pub(crate) fn keep_unplanned(&mut self, placeholder: JobId, photo: PhotoToPlan, reason: &str) {
        self.preparing.remove(&placeholder);
        self.placeholders.remove(&placeholder);
        self.unplanned.insert(placeholder, photo);
        self.show_job_as_failed(placeholder, reason);
    }

    pub(crate) fn start_planned_files(
        &mut self,
        placeholder: JobId,
        files: Vec<QueuedUpload>,
    ) -> Vec<RefusedPreparation> {
        let Some(row) = self.jobs.iter().position(|view| view.job == placeholder) else {
            return Vec::new();
        };
        if self.placeholders.remove(&placeholder).is_none() {
            return Vec::new();
        }
        self.preparing.remove(&placeholder);
        self.jobs.remove(row);
        let first_new_row = self.jobs.len();
        let refused = files
            .into_iter()
            .filter_map(|upload| self.start_planned_file(upload))
            .collect();
        let new_rows: Vec<UploadJobView> = self.jobs.drain(first_new_row..).collect();
        self.jobs.splice(row..row, new_rows);
        self.jobs_revision += 1;
        refused
    }

    fn start_planned_file(&mut self, upload: QueuedUpload) -> Option<RefusedPreparation> {
        if !upload.needs_preparing() {
            self.enqueue(upload);
            return None;
        }
        let file_name = upload.planned.remote_file_name.clone();
        let started = self.start_preparing(upload);
        started
            .err()
            .map(|reason| RefusedPreparation { file_name, reason })
    }

    pub(crate) fn start_preparing(&mut self, upload: QueuedUpload) -> Result<JobId, String> {
        debug_assert!(upload.needs_preparing());
        let job_id = self.queue.reserve_job_id();
        let send_history = SendHistory::default();
        self.register(job_id, upload, UploadPhase::Preparing, None, send_history);
        let request = self.recipes[&job_id].prepare_request(job_id);
        match self.prepare(request, SaveCheck::not_needed()) {
            Ok(()) => Ok(job_id),
            Err(reason) => {
                self.fail_while_waiting(job_id, &reason);
                Err(reason)
            }
        }
    }

    pub(crate) fn enqueue_prepared(&mut self, prepared: PreparedUpload) -> Option<JobId> {
        let job_id = prepared.job;
        if self.preparing.remove(&job_id).is_none() {
            prepared.discard_temporary_file();
            return None;
        }
        let job = UploadJob {
            local_path: prepared.local_path.clone(),
            destination: prepared.target.destination,
            remote_file_name: Some(prepared.planned.remote_file_name.clone()),
            if_exists: prepared.target.if_exists,
        };
        let upload = QueuedUpload {
            photo: prepared.photo,
            job,
            planned: prepared.planned,
            destination_name: prepared.target.destination_name,
            preset_id: prepared.target.preset_id,
            temporary_file: prepared.is_temporary.then_some(prepared.local_path),
            log_folder: prepared.target.log_folder,
            copy_folder: prepared.copy_folder,
        };
        let send_history = self.send_history_of(job_id);
        self.register(
            job_id,
            upload.clone(),
            UploadPhase::Queued,
            None,
            send_history,
        );
        self.hand_to_the_queue(job_id, upload.job);
        Some(job_id)
    }

    fn send_history_of(&self, job: JobId) -> SendHistory {
        (self.recipes.get(&job)).map_or_else(SendHistory::default, |recipe| recipe.send_history)
    }

    pub(super) fn prepare(
        &mut self,
        request: PrepareUpload,
        check: SaveCheck,
    ) -> Result<(), String> {
        let cancel = CancelFlag::default();
        let job = request.job;
        let work = PrepareWork::PrepareFile(Box::new(PrepareFile {
            request,
            cancel: cancel.clone(),
            check,
        }));
        self.submit(job, work, cancel)
    }

    fn submit(&mut self, job: JobId, work: PrepareWork, cancel: CancelFlag) -> Result<(), String> {
        let sink = self.sink();
        self.prepare_pool.submit(work, &sink)?;
        self.preparing.insert(job, cancel);
        Ok(())
    }

    pub(crate) fn cancel_preparing(&mut self, job: JobId) -> Option<CanceledPreparation> {
        let cancel = self.preparing.remove(&job)?;
        cancel.cancel();
        if let Some(photo) = self.placeholders.remove(&job) {
            self.jobs.retain(|view| view.job != job);
            self.jobs_revision += 1;
            return Some(CanceledPreparation::BeforePlanning { photo });
        }
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.phase = UploadPhase::Canceled;
        }
        self.unsaved_changes = true;
        if self.retried_while_waiting.remove(&job) {
            self.queue.cancel(job);
            return Some(CanceledPreparation::OfARetryWhileWaiting);
        }
        Some(CanceledPreparation::OfFile)
    }

    pub(crate) fn is_waiting_to_be_prepared(&self, job: JobId) -> bool {
        self.preparing.contains_key(&job)
    }

    pub(crate) fn is_preparing(&self) -> bool {
        !self.preparing.is_empty()
    }

    pub(crate) fn retry(
        &mut self,
        job: JobId,
        check: SaveCheck,
        presets: &[DestinationPreset],
    ) -> Result<(), String> {
        self.take_the_presets_current_settings(job, presets)?;
        let is_waiting = (self.view_of(job)).is_some_and(|view| view.phase == UploadPhase::Waiting);
        match (self.unplanned.get(&job).cloned(), self.recipes.get(&job)) {
            (Some(photo), _) => {
                self.start_planning(job, photo, check)?;
                self.unplanned.remove(&job);
            }
            (None, Some(recipe)) => {
                let request = recipe.prepare_request(job);
                self.prepare(request, check)?;
            }
            (None, None) => return Ok(()),
        }
        if is_waiting {
            self.retried_while_waiting.insert(job);
        } else {
            self.retried_while_waiting.remove(&job);
        }
        self.show_job_as_preparing(job);
        Ok(())
    }

    fn show_job_as_preparing(&mut self, job: JobId) {
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.phase = UploadPhase::Preparing;
            view.failure = None;
        }
        self.unsaved_changes = true;
    }

    #[cfg(test)]
    pub(crate) fn hold_back_preparation(&mut self) {
        self.prepare_pool.hold_back_work();
    }

    #[cfg(test)]
    pub(crate) fn take_held_back_work(&self) -> Vec<PrepareWork> {
        self.prepare_pool.take_held_back_work()
    }

    #[cfg(test)]
    pub(crate) fn is_planning(&self) -> bool {
        !self.placeholders.is_empty()
    }

    pub(super) fn prepare_again(&mut self, job_id: JobId) {
        let request = self.recipes[&job_id].prepare_request(job_id);
        if let Err(reason) = self.prepare(request, SaveCheck::not_needed()) {
            self.fail_while_waiting(job_id, &reason);
        }
    }

    pub(crate) fn fail_while_waiting(&mut self, job_id: JobId, reason: &str) {
        self.preparing.remove(&job_id);
        let Some(recipe) = self.recipes.get(&job_id) else {
            return;
        };
        self.queue.restore_failed(job_id, recipe.upload.job.clone());
        self.show_job_as_failed(job_id, reason);
        self.unsaved_changes = true;
    }

    fn show_job_as_failed(&mut self, job: JobId, reason: &str) {
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.phase = UploadPhase::Failed;
            view.failure = Some(reason.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::state::uploads::test_uploads::{queued_render_of, queued_send_of};

    fn prepared_in(path: &Path, job: JobId, upload: &QueuedUpload) -> PreparedUpload {
        PreparedUpload {
            photo: upload.photo.clone(),
            target: UploadTarget {
                destination: upload.job.destination.clone(),
                destination_name: upload.destination_name.clone(),
                preset_id: None,
                if_exists: Default::default(),
                log_folder: None,
            },
            planned: upload.planned.clone(),
            local_path: path.to_owned(),
            is_temporary: true,
            copy_folder: None,
            job,
        }
    }

    #[test]
    fn a_file_to_render_shows_as_preparing_until_its_prepared_copy_arrives() {
        let folder = tempfile::tempdir().unwrap();
        let mut uploads = Uploads::new();
        uploads.hold_back_preparation();
        let upload = queued_render_of("/photos/1.NEF", "agency");

        let job = uploads.start_preparing(upload.clone()).unwrap();

        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Preparing);
        assert!(uploads.is_preparing());
        assert_eq!(uploads.unfinished_count(), 1);
        let prepared_copy = folder.path().join("1.jpg");
        std::fs::write(&prepared_copy, b"jpeg").unwrap();

        uploads.enqueue_prepared(prepared_in(&prepared_copy, job, &upload));

        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Queued);
        assert!(!uploads.is_preparing());
        assert_eq!(uploads.staged_file_count(), 1);
    }

    #[test]
    fn canceling_a_preparing_file_cancels_it_and_throws_away_a_copy_that_still_arrives() {
        let folder = tempfile::tempdir().unwrap();
        let mut uploads = Uploads::new();
        uploads.hold_back_preparation();
        let upload = queued_render_of("/photos/1.NEF", "agency");
        let job = uploads.start_preparing(upload.clone()).unwrap();

        assert!(matches!(
            uploads.cancel_preparing(job),
            Some(CanceledPreparation::OfFile)
        ));
        let late_copy = folder.path().join("1.jpg");
        std::fs::write(&late_copy, b"jpeg").unwrap();
        let enqueued = uploads.enqueue_prepared(prepared_in(&late_copy, job, &upload));

        assert_eq!(enqueued, None);
        assert!(!late_copy.exists());
        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Canceled);
        assert!(!uploads.is_preparing());
        assert_eq!(uploads.staged_file_count(), 0);
    }

    #[test]
    fn a_canceled_preparing_file_is_prepared_again_by_retry() {
        let mut uploads = Uploads::new();
        uploads.hold_back_preparation();
        let job = uploads
            .start_preparing(queued_render_of("/photos/1.NEF", "agency"))
            .unwrap();
        uploads.cancel_preparing(job);

        uploads.retry(job, SaveCheck::not_needed(), &[]).unwrap();

        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Preparing);
        let works = uploads.take_held_back_work();
        let [first, second] = works.as_slice() else {
            panic!("two works, not {}", works.len());
        };
        assert!(first.cancel().is_cancelled());
        assert!(!second.cancel().is_cancelled());
    }

    #[test]
    fn replacing_a_placeholder_in_place_bumps_the_jobs_revision() {
        let mut uploads = Uploads::new();
        let placeholder = uploads.queue.reserve_job_id();
        uploads.jobs.push(UploadJobView {
            job: placeholder,
            file_name: "first.jpg".into(),
            destination_name: "agency".into(),
            phase: UploadPhase::Preparing,
            bytes_sent: 0,
            bytes_total: 0,
            failure: None,
        });
        uploads
            .placeholders
            .insert(placeholder, PathBuf::from("/photos/first.jpg"));
        uploads.enqueue(queued_send_of("/photos/second.jpg", "agency"));
        let count_before = uploads.jobs().len();
        let newest_before = uploads.jobs().last().unwrap().job;
        let revision_before = uploads.jobs_revision();

        uploads.start_planned_files(
            placeholder,
            vec![queued_send_of("/photos/first.jpg", "agency")],
        );

        assert_eq!(uploads.jobs().len(), count_before);
        assert_eq!(uploads.jobs().last().unwrap().job, newest_before);
        assert_ne!(uploads.jobs_revision(), revision_before);
    }
}
