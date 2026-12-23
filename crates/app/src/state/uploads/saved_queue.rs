use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use photorig_meta::CodeReplacementSet;
use photorig_transfer::{JobId, UploadJob};

use super::{QueuedUpload, SendHistory, UploadJobView, UploadPhase, Uploads};
use crate::send::{restore_planned_file, save_planned_file};
use crate::upload::marks_file::KeptMark;
use crate::upload::queue_file::{
    KEPT_SENT_RECORDS, QueueFile, SavedDestination, SavedJob, SavedPhase, SentRecord,
};
use crate::upload::queue_writer::{QueueToWrite, QueueWriter};
use crate::upload::work::NoticeSink;

const SOURCE_MISSING: &str = "source file missing";
const CLOSED_WHILE_MOVING: &str =
    "PhotoRig closed while this photo was being renamed or moved. Send it again.";

pub(crate) struct SavedQueue {
    queue_file: Option<PathBuf>,
    queue_writer: QueueWriter,
    unsaved_changes: bool,
    photos_are_moving: bool,
    sent: VecDeque<SentRecord>,
}

impl SavedQueue {
    pub(super) fn new() -> Self {
        Self {
            queue_file: None,
            queue_writer: QueueWriter::new(),
            unsaved_changes: false,
            photos_are_moving: false,
            sent: VecDeque::new(),
        }
    }

    pub(crate) fn keep_the_queue_in(&mut self, path: PathBuf) {
        self.queue_file = Some(path);
    }

    pub(super) fn note_a_change(&mut self) {
        self.unsaved_changes = true;
    }

    pub(super) fn note_that_nothing_is_moving(&mut self) {
        if std::mem::take(&mut self.photos_are_moving) {
            self.note_a_change();
        }
    }

    pub(super) fn remember_sent(&mut self, record: SentRecord) {
        self.sent.retain(|earlier| *earlier != record);
        self.sent.push_back(record);
        self.drop_the_oldest_sent_records();
        self.note_a_change();
    }

    pub(super) fn follow_sent_photo(&mut self, from: &Path, to: &Path) {
        for record in self.sent.iter_mut().filter(|record| record.photo == from) {
            record.photo = to.to_owned();
        }
        self.note_a_change();
    }

    fn restore_sent(&mut self, records: Vec<SentRecord>) {
        self.sent.extend(records);
        self.drop_the_oldest_sent_records();
    }

    fn drop_the_oldest_sent_records(&mut self) {
        while self.sent.len() > KEPT_SENT_RECORDS {
            self.sent.pop_front();
        }
    }

    fn sent_photos(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.sent.iter().map(|record| record.photo.clone())
    }

    fn has_changes_to_write(&self) -> bool {
        self.queue_file.is_some() && self.unsaved_changes
    }

    fn write(&mut self, jobs: Vec<SavedJob>, failures: NoticeSink) {
        let Some(destination) = self.queue_file.clone() else {
            return;
        };
        let request = QueueToWrite {
            destination,
            file: QueueFile::new(jobs, self.sent.iter().cloned().collect()),
            failures,
        };
        self.unsaved_changes = false;
        self.queue_writer.write_the_latest(request);
    }

    fn wait_and_take_back_a_failed_write(&mut self) {
        self.wait_until_written();
        self.unsaved_changes |= self.queue_writer.latest_write_failed();
    }

    fn wait_until_written(&mut self) {
        self.queue_writer.wait_until_written();
    }
}

impl Uploads {
    pub(crate) fn save_the_queue_if_changed(&mut self) {
        if !self.saved_queue.has_changes_to_write() {
            return;
        }
        let jobs = self
            .jobs
            .iter()
            .filter_map(|view| self.saved_job_of(view))
            .collect();
        let failures = self.sink();
        self.saved_queue.write(jobs, failures);
    }

    pub(crate) fn save_the_queue_and_wait(&mut self) {
        self.saved_queue.wait_and_take_back_a_failed_write();
        self.save_the_queue_if_changed();
        self.saved_queue.wait_until_written();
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

    pub(crate) fn record_sent(&mut self, job: JobId) {
        let Some(recipe) = (self.recipes.get(&job)).filter(|_| !self.has_lost_its_file(job)) else {
            return;
        };
        let record = SentRecord {
            destination: recipe.upload.destination_name.clone(),
            photo: recipe.upload.photo.clone(),
        };
        self.saved_queue.remember_sent(record);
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

    pub(crate) fn restore(&mut self, file: QueueFile, codes: &Arc<CodeReplacementSet>) {
        for saved in file.jobs {
            self.restore_job(saved, codes);
        }
        self.saved_queue.restore_sent(file.sent);
        (self.marks).mark_as_sent_unless_a_marks_file_was_read(self.saved_queue.sent_photos());
    }

    fn restore_job(&mut self, saved: SavedJob, codes: &Arc<CodeReplacementSet>) {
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
            return;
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
        // A phase of its own would make an older PhotoRig set the whole queue aside as unreadable.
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
    use std::path::Path;

    use super::*;
    use crate::state::uploads::UploadMark;
    use crate::state::uploads::test_uploads::{
        no_codes, queued_render_of, queued_send_of, sent_record,
    };
    use crate::upload::queue_file;

    #[test]
    fn only_the_last_ten_thousand_sent_photos_keep_their_mark() {
        let mut uploads = Uploads::new();
        let records = (0..KEPT_SENT_RECORDS + 5).map(sent_record).collect();

        uploads.restore(QueueFile::new(Vec::new(), records), &no_codes());

        assert_eq!(uploads.saved_queue.sent.len(), KEPT_SENT_RECORDS);
        assert_eq!(uploads.marks.mark_of(Path::new("/photos/4.NEF")), None);
        assert_eq!(
            uploads.marks.mark_of(Path::new("/photos/5.NEF")),
            Some(UploadMark::Sent)
        );
    }

    #[test]
    fn a_file_that_is_prepared_when_the_queue_is_saved_comes_back_as_queued_to_prepare() {
        let folder = tempfile::tempdir().unwrap();
        let queue_path = folder.path().join("queue.toml");
        let mut uploads = Uploads::new();
        uploads.preparations.hold_back_preparation();
        uploads.saved_queue.keep_the_queue_in(queue_path.clone());
        uploads
            .start_preparing(queued_render_of("/photos/1.NEF", "agency"))
            .unwrap();

        uploads.save_the_queue_and_wait();

        let saved = queue_file::load(&queue_path).unwrap().unwrap();
        assert_eq!(saved.jobs.len(), 1);
        assert_eq!(saved.jobs[0].phase, SavedPhase::Queued);
    }

    #[test]
    fn a_job_saved_while_its_photo_was_moved_comes_back_asking_to_be_sent_again() {
        let folder = tempfile::tempdir().unwrap();
        let queue_path = folder.path().join("queue.toml");
        let mut before = Uploads::new();
        before.saved_queue.keep_the_queue_in(queue_path.clone());
        let rendered_copy = folder.path().join("1.jpg");
        std::fs::write(&rendered_copy, b"jpeg").unwrap();
        let mut upload = queued_send_of("/photos/1.NEF", "agency");
        upload.job.local_path = rendered_copy.clone();
        upload.temporary_file = Some(rendered_copy.clone());
        before.enqueue(upload);
        before.hold(&[PathBuf::from("/photos/1.NEF")]);
        before.save_that_held_photos_are_moving();
        let saved = queue_file::load(&queue_path).unwrap().unwrap();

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

    #[test]
    fn sending_the_same_photo_twice_keeps_one_record() {
        let mut uploads = Uploads::new();
        uploads.restore(
            QueueFile::new(Vec::new(), vec![sent_record(1), sent_record(2)]),
            &no_codes(),
        );
        let job = uploads.enqueue(queued_send_of("/photos/1.NEF", "agency"));

        uploads.record_sent(job);

        let remembered: Vec<_> = uploads
            .saved_queue
            .sent
            .iter()
            .map(|record| record.photo.clone())
            .collect();
        assert_eq!(
            remembered,
            [
                PathBuf::from("/photos/2.NEF"),
                PathBuf::from("/photos/1.NEF")
            ]
        );
    }
}
