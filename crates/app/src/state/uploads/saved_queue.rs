use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use photorig_meta::CodeReplacementSet;
use photorig_state::QueuedUploadKey;
use photorig_transfer::{JobId, UploadJob};

use super::{QueuedUpload, SendHistory, UploadJobView, UploadPhase, Uploads};
use crate::saved_state::{Change, StateWriter};
use crate::send::{restore_planned_file, save_planned_file};
use crate::upload::marks_file::KeptMark;
use crate::upload::queue_file::{ChangedJobs, SavedDestination, SavedJob, SavedPhase};

const SOURCE_MISSING: &str = "source file missing";
const CLOSED_WHILE_MOVING: &str =
    "PhotoRig closed while this photo was being renamed or moved. Send it again.";

struct SavedRow {
    key: QueuedUploadKey,
    last_given_to_the_writer: Option<SavedJob>,
}

pub(crate) struct SavedQueue {
    writer: StateWriter,
    unsaved_changes: bool,
    photos_are_moving: bool,
    run_of_new_rows: i64,
    rows: HashMap<JobId, SavedRow>,
}

impl SavedQueue {
    pub(super) fn new() -> Self {
        Self {
            writer: StateWriter::default(),
            unsaved_changes: false,
            photos_are_moving: false,
            run_of_new_rows: chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
            rows: HashMap::new(),
        }
    }

    pub(super) fn keep_the_queue_in(&mut self, writer: StateWriter) {
        self.writer = writer;
    }

    pub(super) fn note_a_change(&mut self) {
        self.unsaved_changes = true;
    }

    pub(super) fn note_that_nothing_is_moving(&mut self) {
        if std::mem::take(&mut self.photos_are_moving) {
            self.note_a_change();
        }
    }

    pub(super) fn list_in_place_of(&mut self, job: JobId, placeholder: JobId) {
        let key = self.new_key(placeholder, job);
        let row = SavedRow {
            key,
            last_given_to_the_writer: None,
        };
        self.rows.insert(job, row);
    }

    // Keeps `job` where `neighbour` is in the saved order.
    pub(super) fn list_beside(&mut self, job: JobId, neighbour: JobId) {
        let mut key =
            (self.rows.get(&neighbour)).map_or_else(|| self.new_key(neighbour, job), |row| row.key);
        key.job = job.0 as i64;
        let row = SavedRow {
            key,
            last_given_to_the_writer: None,
        };
        self.rows.insert(job, row);
    }

    fn new_key(&self, listed_as: JobId, job: JobId) -> QueuedUploadKey {
        QueuedUploadKey {
            run: self.run_of_new_rows,
            listed_as: listed_as.0 as i64,
            job: job.0 as i64,
        }
    }

    fn keep_the_row_of(&mut self, job_id: JobId, key: QueuedUploadKey, job: SavedJob) {
        self.run_of_new_rows = self.run_of_new_rows.max(key.run.saturating_add(1));
        let row = SavedRow {
            key,
            last_given_to_the_writer: Some(job),
        };
        self.rows.insert(job_id, row);
    }

    fn has_changes_to_write(&self) -> bool {
        self.writer.saves() && self.unsaved_changes
    }

    // Only the rows this PhotoRig added or restored are touched: another may share the queue.
    fn write(&mut self, queued: Vec<(JobId, SavedJob)>) {
        let changed = self.changed_rows(queued);
        self.unsaved_changes = false;
        if !changed.is_empty() {
            self.writer.save(Change::UploadQueue(changed));
        }
    }

    fn changed_rows(&mut self, queued: Vec<(JobId, SavedJob)>) -> ChangedJobs {
        let mut no_longer_queued: HashSet<JobId> = (self.rows.iter())
            .filter(|(_, row)| row.last_given_to_the_writer.is_some())
            .map(|(&job_id, _)| job_id)
            .collect();
        let mut changed = ChangedJobs::new();
        for (job_id, job) in queued {
            no_longer_queued.remove(&job_id);
            let key = self.new_key(job_id, job_id);
            let row = self.rows.entry(job_id).or_insert(SavedRow {
                key,
                last_given_to_the_writer: None,
            });
            if row.last_given_to_the_writer.as_ref() != Some(&job) {
                changed.insert(row.key, Some(job.clone()));
                row.last_given_to_the_writer = Some(job);
            }
        }
        for job_id in no_longer_queued {
            if let Some(row) = self.rows.get_mut(&job_id) {
                row.last_given_to_the_writer = None;
                changed.insert(row.key, None);
            }
        }
        changed
    }
}

impl Uploads {
    pub(crate) fn save_the_queue_if_changed(&mut self) {
        if !self.saved_queue.has_changes_to_write() {
            return;
        }
        let queued = self
            .jobs
            .iter()
            .filter_map(|view| Some((view.job, self.saved_job_of(view)?)))
            .collect();
        self.saved_queue.write(queued);
    }

    pub(crate) fn save_the_queue_and_wait(&mut self) {
        self.save_the_queue_if_changed();
        self.saved_queue.writer.wait_until_written();
    }

    // To be called before any file moves: after a crash the saved paths may name other photos.
    pub(crate) fn save_that_held_photos_are_moving(&mut self) {
        if !self.holds_saved_uploads() {
            return;
        }
        self.saved_queue.photos_are_moving = true;
        self.saved_queue.note_a_change();
        self.save_the_queue_and_wait();
    }

    fn saved_job_of(&self, view: &UploadJobView) -> Option<SavedJob> {
        let phase = saved_phase_of(view.phase).filter(|_| !self.has_lost_its_file(view.job))?;
        let recipe = self.recipes.get(&view.job)?;
        let upload = &recipe.upload;
        Some(SavedJob {
            photo: upload.photo.clone(),
            planned: save_planned_file(&upload.planned),
            destination_name: upload.destination_name.clone(),
            preset_id: upload.preset_id.clone(),
            destination: SavedDestination::of(&upload.job.destination)?,
            if_exists: upload.job.if_exists,
            log_folder: upload.log_folder.clone(),
            copy_folder: upload.copy_folder.clone(),
            local_path: upload.job.local_path.clone(),
            is_temporary: upload.temporary_file.is_some(),
            phase,
            failure: view.failure.clone().filter(|_| phase == SavedPhase::Failed),
            attempts: recipe.send_history.attempts,
            has_sent_bytes: recipe.send_history.has_sent_bytes,
            moving: self.saved_queue.photos_are_moving && self.preparations.holds(&upload.photo),
        })
    }

    pub(crate) fn restore(
        &mut self,
        queued: Vec<(QueuedUploadKey, SavedJob)>,
        codes: &Arc<CodeReplacementSet>,
    ) {
        for (key, saved) in queued {
            let job_id = self.restore_job(saved.clone(), codes);
            self.saved_queue.keep_the_row_of(job_id, key, saved);
        }
        self.mark_the_photos_of_the_jobs();
    }

    fn restore_job(&mut self, saved: SavedJob, codes: &Arc<CodeReplacementSet>) -> JobId {
        let planned = restore_planned_file(saved.planned, codes);
        let upload = QueuedUpload {
            photo: saved.photo,
            job: UploadJob {
                local_path: saved.local_path.clone(),
                destination: saved.destination.resolve(),
                remote_file_name: Some(planned.remote_file_name.clone()),
                if_exists: saved.if_exists,
            },
            planned,
            destination_name: saved.destination_name,
            preset_id: saved.preset_id,
            temporary_file: saved.is_temporary.then_some(saved.local_path),
            log_folder: saved.log_folder,
            copy_folder: saved.copy_folder,
        };
        let job_id = self.queue.reserve_job_id();
        // Where its file is now is not known, and its old path may hold another photo.
        if saved.moving {
            if let Some(rendered_copy) = &upload.temporary_file {
                std::fs::remove_file(rendered_copy).ok();
            }
            let reason = Some(CLOSED_WHILE_MOVING.to_owned());
            self.show_in_the_list(job_id, &upload, UploadPhase::Unsendable, reason);
            return job_id;
        }
        let send_history = SendHistory {
            attempts: saved.attempts,
            has_sent_bytes: saved.has_sent_bytes,
        };
        match saved.phase {
            SavedPhase::Failed => {
                self.restore_as_failed(job_id, upload, saved.failure, send_history)
            }
            _ => self.resume(job_id, upload, send_history),
        }
        job_id
    }

    fn restore_as_failed(
        &mut self,
        job_id: JobId,
        upload: QueuedUpload,
        failure: Option<String>,
        send_history: SendHistory,
    ) {
        self.marks.clear_sending_mark(&upload.photo);
        if !self.marks.has_sends(&upload.photo) {
            self.marks.record_send(
                upload.photo.clone(),
                KeptMark::Failed,
                &upload.destination_name,
            );
        }
        self.queue.restore_failed(job_id, upload.job.clone());
        self.register(job_id, upload, UploadPhase::Failed, failure, send_history);
    }

    fn resume(&mut self, job_id: JobId, upload: QueuedUpload, send_history: SendHistory) {
        if !upload.planned.source.exists() {
            let failure = Some(SOURCE_MISSING.to_owned());
            self.restore_as_failed(job_id, upload, failure, send_history);
            return;
        }
        self.marks.mark_sending(upload.photo.clone());
        match upload.needs_preparing() {
            false => {
                self.register(job_id, upload, UploadPhase::Queued, None, send_history);
                let job = self.recipes[&job_id].upload.job.clone();
                self.hand_to_the_queue(job_id, job);
            }
            true => {
                self.register(job_id, upload, UploadPhase::Preparing, None, send_history);
                self.prepare_again(job_id);
            }
        }
    }
}

pub(super) fn saved_phase_of(phase: UploadPhase) -> Option<SavedPhase> {
    match phase {
        UploadPhase::Preparing | UploadPhase::Queued => Some(SavedPhase::Queued),
        UploadPhase::Sending => Some(SavedPhase::Sending),
        UploadPhase::Retrying(_) | UploadPhase::Waiting => Some(SavedPhase::Retrying),
        UploadPhase::Failed => Some(SavedPhase::Failed),
        UploadPhase::Succeeded
        | UploadPhase::Skipped
        | UploadPhase::Canceled
        | UploadPhase::Unsendable => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::metadata::SaveCheck;
    use crate::saved_state::{saved_in, writer_into};
    use crate::state::uploads::test_uploads::{no_codes, queued_render_of, queued_send_of};
    use crate::upload::work::{PhotoToPlan, UploadTarget};

    fn uploads_saving_into(database: &Path) -> Uploads {
        let mut uploads = Uploads::new();
        uploads.keep_saved_by(writer_into(database), Vec::new());
        uploads
    }

    fn queued_in(database: &Path) -> Vec<(QueuedUploadKey, SavedJob)> {
        saved_in(database).upload_queue
    }

    fn queued_photos(database: &Path) -> Vec<PathBuf> {
        let jobs = queued_in(database).into_iter();
        jobs.map(|(_, job)| job.photo).collect()
    }

    #[test]
    fn a_file_that_is_prepared_when_the_queue_is_saved_comes_back_as_queued_to_prepare() {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("state.sqlite");
        let mut uploads = uploads_saving_into(&database);
        uploads.preparations.hold_back_preparation();
        uploads
            .start_preparing(queued_render_of("/photos/1.NEF", "agency"))
            .unwrap();

        uploads.save_the_queue_and_wait();

        let saved = queued_in(&database);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].1.phase, SavedPhase::Queued);
    }

    #[test]
    fn a_job_saved_while_its_photo_was_moved_comes_back_asking_to_be_sent_again() {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("state.sqlite");
        let mut before = uploads_saving_into(&database);
        let rendered_copy = folder.path().join("1.jpg");
        std::fs::write(&rendered_copy, b"jpeg").unwrap();
        let mut upload = queued_send_of("/photos/1.NEF", "agency");
        upload.job.local_path = rendered_copy.clone();
        upload.temporary_file = Some(rendered_copy.clone());
        before.enqueue(upload);
        before.hold(&[PathBuf::from("/photos/1.NEF")]);
        before.save_that_held_photos_are_moving();
        let saved = queued_in(&database);

        let mut after = Uploads::new();
        after.restore(saved, &no_codes());

        let [job] = after.jobs() else {
            panic!("one job, not {}", after.jobs().len());
        };
        assert_eq!(job.phase, UploadPhase::Unsendable);
        assert_eq!(job.failure.as_deref(), Some(CLOSED_WHILE_MOVING));
        assert_eq!(after.marks.mark_of(Path::new("/photos/1.NEF")), None);
        assert!(!rendered_copy.exists());
    }

    fn a_photo_to_plan(name: &str) -> PhotoToPlan {
        PhotoToPlan {
            record: crate::state::tests::record_named(name),
            fields_in_memory: None,
            orientation: photorig_core::Orientation::Normal,
            crop: Default::default(),
            options: Arc::default(),
            sequence: 1,
            include_sidecar: false,
            codes: no_codes(),
            target: UploadTarget {
                destination: queued_send_of(name, "agency").job.destination,
                destination_name: "agency".into(),
                preset_id: None,
                if_exists: Default::default(),
                log_folder: None,
            },
            sent_as: None,
            joined: None,
        }
    }

    #[test]
    fn the_queue_keeps_the_order_of_the_list_when_a_later_photo_is_planned_first() {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("state.sqlite");
        let mut uploads = uploads_saving_into(&database);
        uploads.preparations.hold_back_preparation();
        for name in ["first", "second"] {
            uploads
                .plan_photo(a_photo_to_plan(name), SaveCheck::not_needed())
                .unwrap();
        }
        let placeholders: Vec<JobId> = uploads.jobs().iter().map(|view| view.job).collect();

        for (placeholder, photo) in [(placeholders[1], "/2.NEF"), (placeholders[0], "/1.NEF")] {
            uploads.start_planned_files(placeholder, vec![queued_send_of(photo, "agency")]);
            uploads.save_the_queue_and_wait();
        }

        assert_eq!(
            queued_photos(&database),
            ["/1.NEF", "/2.NEF"].map(PathBuf::from)
        );
    }

    #[test]
    fn two_photorigs_saving_one_queue_keep_each_others_jobs() {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("state.sqlite");
        let mut first = uploads_saving_into(&database);
        first.enqueue(queued_send_of("/photos/1.NEF", "agency"));
        first.save_the_queue_and_wait();
        let mut second = uploads_saving_into(&database);
        second.enqueue(queued_send_of("/photos/2.NEF", "agency"));
        second.save_the_queue_and_wait();

        first.enqueue(queued_send_of("/photos/3.NEF", "agency"));
        first.save_the_queue_and_wait();

        let mut queued = queued_photos(&database);
        queued.sort();
        assert_eq!(
            queued,
            ["/photos/1.NEF", "/photos/2.NEF", "/photos/3.NEF"].map(PathBuf::from)
        );
    }
}
