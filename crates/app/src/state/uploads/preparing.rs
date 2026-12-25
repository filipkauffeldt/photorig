use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use photorig_transfer::{DestinationPreset, JobId, UploadJob};

use super::{QueuedUpload, Recipe, SendHistory, UploadJobView, UploadPhase, Uploads};
use crate::library;
use crate::metadata::SaveCheck;
use crate::upload::work::{
    CancelFlag, NoticeSink, PhotoToPlan, PlanPhoto, PrepareFile, PreparePool, PrepareUpload,
    PrepareWork, PreparedUpload, UploadTarget, prepare_worker_limit,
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

pub(crate) struct Preparations {
    prepare_pool: PreparePool,
    preparing: HashMap<JobId, CancelFlag>,
    planning: HashMap<JobId, PhotoToPlan>,
    unplanned: HashMap<JobId, PhotoToPlan>,
    retried_while_waiting: HashSet<JobId>,
    // Work on a photo whose files are being moved is submitted once they are where they go.
    held_photos: HashSet<PathBuf>,
    parked: Vec<JobId>,
}

impl Preparations {
    pub(super) fn new() -> Self {
        Self {
            prepare_pool: PreparePool::new(prepare_worker_limit()),
            preparing: HashMap::new(),
            planning: HashMap::new(),
            unplanned: HashMap::new(),
            retried_while_waiting: HashSet::new(),
            held_photos: HashSet::new(),
            parked: Vec::new(),
        }
    }

    pub(super) fn start_planning(
        &mut self,
        placeholder: JobId,
        photo: PhotoToPlan,
        check: SaveCheck,
        sink: NoticeSink,
    ) -> Result<(), String> {
        if self.held_photos.contains(&photo.record.path) {
            self.park(placeholder);
        } else {
            let cancel = CancelFlag::default();
            let work = PrepareWork::PlanPhoto(Box::new(PlanPhoto {
                photo: photo.clone(),
                placeholder,
                cancel: cancel.clone(),
                check,
            }));
            self.submit(placeholder, work, cancel, sink)?;
        }
        self.planning.insert(placeholder, photo);
        self.unplanned.remove(&placeholder);
        Ok(())
    }

    pub(super) fn prepare(
        &mut self,
        request: PrepareUpload,
        check: SaveCheck,
        sink: NoticeSink,
    ) -> Result<(), String> {
        let job = request.job;
        if self.held_photos.contains(&request.photo) {
            self.park(job);
            return Ok(());
        }
        let cancel = CancelFlag::default();
        let work = PrepareWork::PrepareFile(Box::new(PrepareFile {
            request,
            cancel: cancel.clone(),
            check,
        }));
        self.submit(job, work, cancel, sink)
    }

    fn submit(
        &mut self,
        job: JobId,
        work: PrepareWork,
        cancel: CancelFlag,
        sink: NoticeSink,
    ) -> Result<(), String> {
        self.prepare_pool.submit(work, &sink)?;
        self.preparing.insert(job, cancel);
        Ok(())
    }

    fn park(&mut self, job: JobId) {
        self.preparing.insert(job, CancelFlag::default());
        if !self.parked.contains(&job) {
            self.parked.push(job);
        }
    }

    pub(super) fn hold(&mut self, photos: HashSet<PathBuf>, their_jobs: &[JobId]) {
        for &job in their_jobs {
            if let Some(cancel) = self.preparing.get(&job) {
                cancel.cancel();
                self.park(job);
            }
        }
        self.held_photos = photos;
    }

    pub(super) fn release(&mut self) -> Vec<JobId> {
        self.held_photos.clear();
        std::mem::take(&mut self.parked)
    }

    pub(crate) fn has_parked_work(&self) -> bool {
        !self.parked.is_empty()
    }

    pub(super) fn photos_not_yet_planned_mut(&mut self) -> impl Iterator<Item = &mut PhotoToPlan> {
        self.planning
            .values_mut()
            .chain(self.unplanned.values_mut())
    }

    pub(super) fn planning_of(&self, job: JobId) -> Option<&PhotoToPlan> {
        self.planning.get(&job)
    }

    pub(super) fn rows_to_plan(&self) -> impl Iterator<Item = (JobId, &PhotoToPlan)> {
        (self.planning.iter().chain(&self.unplanned)).map(|(&job, photo)| (job, photo))
    }

    // What was being planned for the job is thrown away, and it is planned as `change` leaves it.
    pub(super) fn plan_again(
        &mut self,
        job: JobId,
        change: impl FnOnce(&mut PhotoToPlan),
        check: SaveCheck,
        sink: NoticeSink,
    ) -> Result<(), String> {
        if let Some(photo) = self.unplanned.get_mut(&job) {
            change(photo);
            return Ok(());
        }
        let Some(mut photo) = self.planning.get(&job).cloned() else {
            return Ok(());
        };
        change(&mut photo);
        if let Some(cancel) = self.preparing.remove(&job) {
            cancel.cancel();
        }
        self.parked.retain(|&parked| parked != job);
        self.start_planning(job, photo, check, sink)
    }

    pub(super) fn photo_not_yet_planned(&self, job: JobId) -> Option<&PathBuf> {
        let photo = self.planning.get(&job).or_else(|| self.unplanned.get(&job));
        photo.map(|photo| &photo.record.path)
    }

    pub(super) fn holds(&self, photo: &Path) -> bool {
        self.held_photos.contains(photo)
    }

    pub(super) fn forget(&mut self, job: JobId) {
        self.cancel(job);
        self.unplanned.remove(&job);
    }

    fn keep_unplanned(&mut self, placeholder: JobId, photo: PhotoToPlan) {
        self.preparing.remove(&placeholder);
        self.planning.remove(&placeholder);
        self.unplanned.insert(placeholder, photo);
    }

    pub(crate) fn finish_planning(&mut self, placeholder: JobId) -> bool {
        let was_planning = self.planning.remove(&placeholder).is_some();
        if was_planning {
            self.preparing.remove(&placeholder);
        }
        was_planning
    }

    fn finish_preparing(&mut self, job: JobId) -> bool {
        self.preparing.remove(&job).is_some()
    }

    fn cancel(&mut self, job: JobId) -> Option<CanceledPreparation> {
        let cancel = self.preparing.remove(&job)?;
        cancel.cancel();
        self.parked.retain(|parked| *parked != job);
        if let Some(photo) = self.planning.remove(&job) {
            let photo = photo.record.path;
            return Some(CanceledPreparation::BeforePlanning { photo });
        }
        match self.retried_while_waiting.remove(&job) {
            true => Some(CanceledPreparation::OfARetryWhileWaiting),
            false => Some(CanceledPreparation::OfFile),
        }
    }

    fn note_a_retry(&mut self, job: JobId, while_waiting: bool) {
        if while_waiting {
            self.retried_while_waiting.insert(job);
        } else {
            self.retried_while_waiting.remove(&job);
        }
    }

    fn unplanned_photo(&self, job: JobId) -> Option<PhotoToPlan> {
        self.unplanned.get(&job).cloned()
    }

    pub(super) fn unplanned_photo_mut(&mut self, job: JobId) -> Option<&mut PhotoToPlan> {
        self.unplanned.get_mut(&job)
    }

    pub(super) fn photo_being_planned(&self, job: JobId) -> Option<&PathBuf> {
        self.planning.get(&job).map(|photo| &photo.record.path)
    }

    pub(crate) fn is_waiting_to_be_prepared(&self, job: JobId) -> bool {
        self.preparing.contains_key(&job)
    }

    pub(crate) fn is_preparing(&self) -> bool {
        !self.preparing.is_empty()
    }

    pub(super) fn stop_and_wait(&mut self) {
        for cancel in self.preparing.values() {
            cancel.cancel();
        }
        self.prepare_pool.stop_and_wait();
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
        !self.planning.is_empty()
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
            file_name: library::file_name(&photo.record.path),
            destination_name: photo.target.destination_name.clone(),
            phase: UploadPhase::Preparing,
            bytes_sent: 0,
            bytes_total: 0,
            failure: None,
        });
        self.jobs_revision += 1;
        let sink = self.sink();
        (self
            .preparations
            .start_planning(placeholder, photo, check, sink))
        .inspect_err(|_| self.remove_the_row(placeholder))
    }

    fn remove_the_row(&mut self, job: JobId) {
        self.jobs.retain(|view| view.job != job);
        self.jobs_revision += 1;
    }

    pub(crate) fn keep_unplanned(&mut self, placeholder: JobId, photo: PhotoToPlan, reason: &str) {
        self.preparations.keep_unplanned(placeholder, photo);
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
        if !self.preparations.finish_planning(placeholder) {
            return Vec::new();
        }
        self.jobs.remove(row);
        let first_new_row = self.jobs.len();
        let refused = files
            .into_iter()
            .filter_map(|upload| self.start_planned_file(upload))
            .collect();
        let new_rows: Vec<UploadJobView> = self.jobs.drain(first_new_row..).collect();
        for view in &new_rows {
            self.saved_queue.list_in_place_of(view.job, placeholder);
        }
        self.jobs.splice(row..row, new_rows);
        self.jobs_revision += 1;
        refused
    }

    pub(super) fn start_planned_file(
        &mut self,
        upload: QueuedUpload,
    ) -> Option<RefusedPreparation> {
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
        let sink = self.sink();
        match (self.preparations).prepare(request, SaveCheck::not_needed(), sink) {
            Ok(()) => Ok(job_id),
            Err(reason) => {
                self.fail_while_waiting(job_id, &reason);
                Err(reason)
            }
        }
    }

    pub(crate) fn enqueue_prepared(&mut self, prepared: PreparedUpload) -> Option<JobId> {
        let job_id = prepared.job;
        if !self.preparations.finish_preparing(job_id) {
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

    pub(crate) fn cancel_preparing(&mut self, job: JobId) -> Option<CanceledPreparation> {
        let canceled = self.preparations.cancel(job)?;
        match canceled {
            CanceledPreparation::BeforePlanning { .. } => self.remove_the_row(job),
            CanceledPreparation::OfFile => self.show_job_as_canceled(job),
            CanceledPreparation::OfARetryWhileWaiting => {
                self.show_job_as_canceled(job);
                self.queue.cancel(job);
            }
        }
        Some(canceled)
    }

    fn show_job_as_canceled(&mut self, job: JobId) {
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.phase = UploadPhase::Canceled;
        }
        self.saved_queue.note_a_change();
    }

    pub(crate) fn retry(
        &mut self,
        job: JobId,
        check: SaveCheck,
        presets: &[DestinationPreset],
    ) -> Result<(), String> {
        self.take_the_presets_current_settings(job, presets)?;
        let is_waiting = (self.view_of(job)).is_some_and(|view| view.phase == UploadPhase::Waiting);
        let sink = self.sink();
        match (
            self.preparations.unplanned_photo(job),
            self.recipes.get(&job),
        ) {
            (Some(photo), _) => {
                self.preparations.start_planning(job, photo, check, sink)?;
            }
            (None, Some(recipe)) => {
                let request = recipe.prepare_request(job);
                self.preparations.prepare(request, check, sink)?;
            }
            (None, None) => return Ok(()),
        }
        self.preparations.note_a_retry(job, is_waiting);
        self.show_job_as_preparing(job);
        Ok(())
    }

    fn show_job_as_preparing(&mut self, job: JobId) {
        if let Some(view) = self.jobs.iter_mut().find(|view| view.job == job) {
            view.phase = UploadPhase::Preparing;
            view.failure = None;
        }
        self.saved_queue.note_a_change();
    }

    pub(super) fn prepare_again(&mut self, job_id: JobId) {
        let request = self.recipes[&job_id].prepare_request(job_id);
        let sink = self.sink();
        if let Err(reason) = (self.preparations).prepare(request, SaveCheck::not_needed(), sink) {
            self.fail_while_waiting(job_id, &reason);
        }
    }

    pub(crate) fn fail_while_waiting(&mut self, job_id: JobId, reason: &str) {
        self.preparations.finish_preparing(job_id);
        let Some(recipe) = self.recipes.get(&job_id) else {
            return;
        };
        self.queue.restore_failed(job_id, recipe.upload.job.clone());
        self.show_job_as_failed(job_id, reason);
        self.saved_queue.note_a_change();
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
    use super::*;
    use crate::state::uploads::test_uploads::{queued_render_of, queued_send_of};

    fn photo_to_plan(path: &str) -> PhotoToPlan {
        let mut record = crate::state::tests::record_named("first");
        record.path = PathBuf::from(path);
        let upload = queued_send_of(path, "agency");
        PhotoToPlan {
            record,
            fields_in_memory: None,
            orientation: Default::default(),
            crop: Default::default(),
            options: Default::default(),
            sequence: 1,
            include_sidecar: false,
            codes: std::sync::Arc::new(photorig_meta::CodeReplacementSet::empty(None)),
            target: UploadTarget {
                destination: upload.job.destination,
                destination_name: upload.destination_name,
                preset_id: None,
                if_exists: Default::default(),
                log_folder: None,
            },
            sent_as: None,
            joined: None,
        }
    }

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
            cancel: CancelFlag::default(),
        }
    }

    #[test]
    fn a_file_to_render_shows_as_preparing_until_its_prepared_copy_arrives() {
        let folder = tempfile::tempdir().unwrap();
        let mut uploads = Uploads::new();
        uploads.preparations.hold_back_preparation();
        let upload = queued_render_of("/photos/1.NEF", "agency");

        let job = uploads.start_preparing(upload.clone()).unwrap();

        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Preparing);
        assert!(uploads.preparations.is_preparing());
        assert_eq!(uploads.unfinished_count(), 1);
        let prepared_copy = folder.path().join("1.jpg");
        std::fs::write(&prepared_copy, b"jpeg").unwrap();

        uploads.enqueue_prepared(prepared_in(&prepared_copy, job, &upload));

        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Queued);
        assert!(!uploads.preparations.is_preparing());
        assert_eq!(uploads.staged_file_count(), 1);
    }

    #[test]
    fn canceling_a_preparing_file_cancels_it_and_throws_away_a_copy_that_still_arrives() {
        let folder = tempfile::tempdir().unwrap();
        let mut uploads = Uploads::new();
        uploads.preparations.hold_back_preparation();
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
        assert!(!uploads.preparations.is_preparing());
        assert_eq!(uploads.staged_file_count(), 0);
    }

    #[test]
    fn a_canceled_preparing_file_is_prepared_again_by_retry() {
        let mut uploads = Uploads::new();
        uploads.preparations.hold_back_preparation();
        let job = uploads
            .start_preparing(queued_render_of("/photos/1.NEF", "agency"))
            .unwrap();
        uploads.cancel_preparing(job);

        uploads.retry(job, SaveCheck::not_needed(), &[]).unwrap();

        assert_eq!(uploads.view_of(job).unwrap().phase, UploadPhase::Preparing);
        let works = uploads.preparations.take_held_back_work();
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
            .preparations
            .planning
            .insert(placeholder, photo_to_plan("/photos/first.jpg"));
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
