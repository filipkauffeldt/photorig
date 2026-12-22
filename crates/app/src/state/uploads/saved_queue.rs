use std::path::PathBuf;
use std::sync::Arc;

use photorig_meta::CodeReplacementSet;
use photorig_transfer::{JobId, UploadJob};

use super::{
    QueuedUpload, SendHistory, UploadJobView, UploadPhase, Uploads, attempt_without_details,
};
use crate::send::{restore_planned_file, save_planned_file};
use crate::upload::marks_file::KeptMark;
use crate::upload::queue_file::{
    KEPT_SENT_RECORDS, QueueFile, SavedDestination, SavedJob, SavedPhase,
};
use crate::upload::queue_writer::QueueToWrite;

const SOURCE_MISSING: &str = "source file missing";

impl Uploads {
    pub(crate) fn keep_the_queue_in(&mut self, path: PathBuf) {
        self.queue_file = Some(path);
    }

    pub(crate) fn save_the_queue_if_changed(&mut self) {
        let Some(destination) = self.queue_file.clone().filter(|_| self.unsaved_changes) else {
            return;
        };
        let request = QueueToWrite {
            destination,
            file: self.to_queue_file(),
            failures: self.sink(),
        };
        self.unsaved_changes = false;
        self.queue_writer.write_the_latest(request);
    }

    pub(crate) fn save_the_queue_and_wait(&mut self) {
        self.queue_writer.wait_until_written();
        self.unsaved_changes |= self.queue_writer.latest_write_failed();
        self.save_the_queue_if_changed();
        self.queue_writer.wait_until_written();
    }

    fn to_queue_file(&self) -> QueueFile {
        let jobs = self
            .jobs
            .iter()
            .filter_map(|view| self.saved_job_of(view))
            .collect();
        QueueFile::new(jobs, self.sent.iter().cloned().collect())
    }

    fn saved_job_of(&self, view: &UploadJobView) -> Option<SavedJob> {
        let phase = saved_phase_of(view.phase)?;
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
        })
    }

    pub(crate) fn restore(&mut self, file: QueueFile, codes: &Arc<CodeReplacementSet>) {
        for saved in file.jobs {
            self.restore_job(saved, codes);
        }
        self.sent.extend(file.sent);
        while self.sent.len() > KEPT_SENT_RECORDS {
            self.sent.pop_front();
        }
        if !self.marks_came_from_a_file {
            let sent_photos: Vec<PathBuf> = self
                .sent
                .iter()
                .map(|record| record.photo.clone())
                .collect();
            for photo in sent_photos {
                if !self.has_sends(&photo) {
                    self.add_send(photo, attempt_without_details(KeptMark::Sent));
                }
            }
        }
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
        self.clear_sending_mark(&upload.photo);
        if !self.has_sends(&upload.photo) {
            self.record_send(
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
        self.mark_sending(upload.photo.clone());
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
        UploadPhase::Succeeded | UploadPhase::Skipped | UploadPhase::Canceled => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::state::uploads::UploadMark;
    use crate::state::uploads::test_uploads::{no_codes, queued_render_of, sent_record};
    use crate::upload::queue_file;

    #[test]
    fn only_the_last_ten_thousand_sent_photos_keep_their_mark() {
        let mut uploads = Uploads::new();
        let records = (0..KEPT_SENT_RECORDS + 5).map(sent_record).collect();

        uploads.restore(QueueFile::new(Vec::new(), records), &no_codes());

        assert_eq!(uploads.sent.len(), KEPT_SENT_RECORDS);
        assert_eq!(uploads.mark_of(Path::new("/photos/4.NEF")), None);
        assert_eq!(
            uploads.mark_of(Path::new("/photos/5.NEF")),
            Some(UploadMark::Sent)
        );
    }

    #[test]
    fn a_file_that_is_prepared_when_the_queue_is_saved_comes_back_as_queued_to_prepare() {
        let folder = tempfile::tempdir().unwrap();
        let queue_path = folder.path().join("queue.toml");
        let mut uploads = Uploads::new();
        uploads.hold_back_preparation();
        uploads.keep_the_queue_in(queue_path.clone());
        uploads
            .start_preparing(queued_render_of("/photos/1.NEF", "agency"))
            .unwrap();

        uploads.save_the_queue_and_wait();

        let saved = queue_file::load(&queue_path).unwrap().unwrap();
        assert_eq!(saved.jobs.len(), 1);
        assert_eq!(saved.jobs[0].phase, SavedPhase::Queued);
    }
}
