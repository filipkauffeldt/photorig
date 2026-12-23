use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use photorig_transfer::JobId;

use super::{UploadJobView, UploadPhase, Uploads};
use crate::file_ops::MovedFile;
use crate::saved_state::{Change, StateWriter};
use crate::upload::marks_file::{DestinationNames, KeptMark, MarkWrite, SendAttempt, SendDetails};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UploadMark {
    Sending,
    Waiting,
    Sent,
    Failed,
}

#[derive(Default)]
struct PhotoUploads {
    sends_oldest_first: Vec<SendAttempt>,
    sending: bool,
}

impl PhotoUploads {
    fn shown_mark(&self) -> Option<UploadMark> {
        if self.was_ever_sent() {
            return Some(UploadMark::Sent);
        }
        if self.sending {
            return Some(UploadMark::Sending);
        }
        self.sends_oldest_first.last().map(|_| UploadMark::Failed)
    }

    fn was_ever_sent(&self) -> bool {
        (self.sends_oldest_first.iter()).any(|attempt| attempt.outcome == KeptMark::Sent)
    }

    fn has_sends(&self) -> bool {
        !self.sends_oldest_first.is_empty()
    }

    fn add_send(&mut self, attempt: SendAttempt) {
        self.sends_oldest_first.reserve_exact(1);
        self.sends_oldest_first.push(attempt);
        self.sending = false;
    }
}

// What the uploads list says of its photos, which outranks what was sent before.
#[derive(Default)]
struct JobMarks {
    unfinished: HashSet<PathBuf>,
    failed: HashSet<PathBuf>,
}

impl JobMarks {
    fn rename(&mut self, from: &Path, to: &Path) {
        rename_in(&mut self.unfinished, from, to);
        rename_in(&mut self.failed, from, to);
    }
}

fn rename_in(photos: &mut HashSet<PathBuf>, from: &Path, to: &Path) {
    if photos.remove(from) {
        photos.insert(to.to_owned());
    }
}

#[derive(Default)]
pub(crate) struct UploadMarks {
    marks: HashMap<PathBuf, PhotoUploads>,
    waiting_photos: HashSet<PathBuf>,
    jobs_say: JobMarks,
    destination_names: DestinationNames,
    writer: StateWriter,
}

impl UploadMarks {
    pub(crate) fn mark_of(&self, photo: &Path) -> Option<UploadMark> {
        let mark = if self.jobs_say.unfinished.contains(photo) {
            UploadMark::Sending
        } else if self.jobs_say.failed.contains(photo) {
            UploadMark::Failed
        } else {
            self.marks.get(photo).and_then(PhotoUploads::shown_mark)?
        };
        match mark {
            UploadMark::Sending if self.waiting_photos.contains(photo) => Some(UploadMark::Waiting),
            mark => Some(mark),
        }
    }

    pub(super) fn show_as_waiting(&mut self, waiting_photos: HashSet<PathBuf>) {
        self.waiting_photos = waiting_photos;
    }

    pub(crate) fn sends_newest_first(&self, photo: &Path) -> impl Iterator<Item = &SendAttempt> {
        (self.marks.get(photo).into_iter())
            .flat_map(|uploads| uploads.sends_oldest_first.iter().rev())
    }

    pub(crate) fn clear_sending_mark(&mut self, photo: &Path) {
        let Some(uploads) = self.marks.get_mut(photo) else {
            return;
        };
        uploads.sending = false;
        if !uploads.has_sends() {
            self.marks.remove(photo);
        }
    }

    pub(crate) fn set_mark(&mut self, photo: PathBuf, mark: UploadMark) {
        match mark {
            UploadMark::Sending => self.mark_sending(photo),
            UploadMark::Waiting => {
                self.waiting_photos.insert(photo.clone());
                self.mark_sending(photo);
            }
            UploadMark::Sent => self.add_send(photo, attempt_without_details(KeptMark::Sent)),
            UploadMark::Failed => self.add_send(photo, attempt_without_details(KeptMark::Failed)),
        }
    }

    pub(crate) fn mark_sending(&mut self, photo: PathBuf) {
        self.marks.entry(photo).or_default().sending = true;
    }

    pub(crate) fn record_send(&mut self, photo: PathBuf, outcome: KeptMark, destination: &str) {
        let details = SendDetails {
            finished_at: now_to_the_second(),
            destination: self.destination_names.share(destination),
        };
        self.add_send(
            photo,
            SendAttempt {
                outcome,
                details: Some(details),
            },
        );
    }

    pub(crate) fn add_send(&mut self, photo: PathBuf, attempt: SendAttempt) {
        self.save(MarkWrite::Add {
            photo: photo.clone(),
            attempt: attempt.clone(),
        });
        self.marks.entry(photo).or_default().add_send(attempt);
    }

    pub(super) fn restore(
        &mut self,
        oldest_first: Vec<(PathBuf, SendAttempt)>,
        writer: StateWriter,
    ) {
        for (photo, mut attempt) in oldest_first {
            if let Some(details) = &mut attempt.details {
                details.destination = self.destination_names.share(&details.destination);
            }
            self.marks.entry(photo).or_default().add_send(attempt);
        }
        self.writer = writer;
    }

    pub(crate) fn carry_marks_along(&mut self, moves: &[MovedFile]) {
        for moved in moves {
            self.jobs_say.rename(&moved.from, &moved.to);
            rename_in(&mut self.waiting_photos, &moved.from, &moved.to);
            if let Some(uploads) = self.marks.remove(&moved.from) {
                self.take_marks(&moved.to);
                self.put_marks(moved, uploads);
            }
        }
    }

    pub(crate) fn forget_marks_of_photos_gone_from(
        &mut self,
        folder: &Path,
        is_listed: impl Fn(&Path) -> bool,
    ) {
        let gone: Vec<PathBuf> = (self.marks.iter())
            .filter(|(photo, uploads)| uploads.has_sends() && photo.parent() == Some(folder))
            .map(|(photo, _)| photo)
            .filter(|photo| !is_listed(photo) && !photo.exists())
            .cloned()
            .collect();
        for photo in gone {
            self.take_marks(&photo);
        }
    }

    fn put_marks(&mut self, moved: &MovedFile, uploads: PhotoUploads) {
        if uploads.has_sends() {
            self.save(MarkWrite::Move {
                from: moved.from.clone(),
                to: moved.to.clone(),
            });
        }
        self.marks.insert(moved.to.clone(), uploads);
    }

    fn take_marks(&mut self, photo: &Path) -> Option<PhotoUploads> {
        let taken = self.marks.remove(photo)?;
        if taken.has_sends() {
            self.save(MarkWrite::Forget {
                photo: photo.to_owned(),
            });
        }
        Some(taken)
    }

    fn save(&self, write: MarkWrite) {
        self.writer.save(Change::UploadMarks(vec![write]));
    }

    pub(super) fn has_sends(&self, photo: &Path) -> bool {
        self.marks.get(photo).is_some_and(PhotoUploads::has_sends)
    }
}

impl Uploads {
    // To be called whenever a job is added or changes its phase.
    pub(crate) fn mark_the_photos_of_the_jobs(&mut self) {
        let jobs_say = self.what_the_jobs_say();
        let waiting = self.photos_standing_still();
        self.marks.jobs_say = jobs_say;
        self.marks.show_as_waiting(waiting);
    }

    fn what_the_jobs_say(&self) -> JobMarks {
        let mut jobs_say = JobMarks::default();
        for job in &self.jobs {
            let marked = match job.phase {
                UploadPhase::Failed => &mut jobs_say.failed,
                phase if !phase.is_finished() => &mut jobs_say.unfinished,
                _ => continue,
            };
            if let Some(photo) = self.photo_of_any(job.job)
                && !marked.contains(photo)
            {
                marked.insert(photo.clone());
            }
        }
        jobs_say
    }

    fn photo_of_any(&self, job: JobId) -> Option<&PathBuf> {
        (self.recipes.get(&job).map(|recipe| &recipe.upload.photo))
            .or_else(|| self.preparations.photo_not_yet_planned(job))
    }

    // A spinner keeps the window drawing, and a server can be waited for during hours. So a photo
    // stands still while its jobs wait, or queue behind waiting ones with nothing else going on.
    fn photos_standing_still(&self) -> HashSet<PathBuf> {
        let a_job_waits = (self.jobs.iter()).any(|job| job.phase == UploadPhase::Waiting);
        if !a_job_waits {
            return HashSet::new();
        }
        let something_moves = self.jobs.iter().any(|job| job.phase.is_moving());
        let (still, moving): (Vec<_>, Vec<_>) = self
            .jobs
            .iter()
            .filter(|job| !job.phase.is_finished())
            .partition(|job| job.phase == UploadPhase::Waiting || !something_moves);
        let photo_of = |view: &UploadJobView| {
            (self.preparations.photo_being_planned(view.job))
                .or_else(|| Some(&self.recipes.get(&view.job)?.upload.photo))
        };
        let mut standing_still: HashSet<PathBuf> =
            still.into_iter().filter_map(photo_of).cloned().collect();
        for photo in moving.into_iter().filter_map(photo_of) {
            standing_still.remove(photo);
        }
        standing_still
    }

    pub(crate) fn mark_sending_again(&mut self, job: JobId) {
        if let Some(photo) = self.photo_of(job).filter(|_| !self.has_lost_its_file(job)) {
            self.marks.mark_sending(photo);
        }
    }

    pub(crate) fn record_the_send_of(&mut self, job: JobId, outcome: KeptMark) {
        if self.has_lost_its_file(job) {
            return;
        }
        let Some(upload) = self.recipes.get(&job).map(|recipe| &recipe.upload) else {
            return;
        };
        let (photo, destination) = (upload.photo.clone(), upload.destination_name.clone());
        self.marks.record_send(photo, outcome, &destination);
    }
}

fn attempt_without_details(outcome: KeptMark) -> SendAttempt {
    SendAttempt {
        outcome,
        details: None,
    }
}

fn now_to_the_second() -> chrono::DateTime<chrono::Utc> {
    let now = chrono::Utc::now();
    chrono::DateTime::from_timestamp(now.timestamp(), 0).unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved_state::{saved_in, writer_into};
    use crate::state::uploads::test_uploads::{no_codes, queued_send_of};
    use photorig_transfer::UploadEvent;

    fn outcomes_newest_first(uploads: &Uploads, photo: &str) -> Vec<KeptMark> {
        (uploads.marks.sends_newest_first(Path::new(photo)))
            .map(|attempt| attempt.outcome)
            .collect()
    }

    #[test]
    fn a_finished_job_records_when_and_where_it_went() {
        let mut uploads = Uploads::new();
        let before = now_to_the_second();
        let job = uploads.enqueue(queued_send_of("/photos/1.NEF", "TT Bild FTP"));

        uploads.record_the_send_of(job, KeptMark::Sent);

        let sends: Vec<&SendAttempt> = uploads
            .marks
            .sends_newest_first(Path::new("/photos/1.NEF"))
            .collect();
        let [send] = sends.as_slice() else {
            panic!("one send, not {sends:?}");
        };
        let details = send.details.as_ref().expect("a real send has details");
        assert_eq!(details.destination.as_ref(), "TT Bild FTP");
        assert!(details.finished_at >= before && details.finished_at <= chrono::Utc::now());
    }

    #[test]
    fn every_send_of_a_photo_is_kept_newest_first_and_one_success_keeps_it_sent() {
        let mut uploads = Uploads::new();
        let first = uploads.enqueue(queued_send_of("/photos/1.NEF", "Club Dropbox"));
        let second = uploads.enqueue(queued_send_of("/photos/1.NEF", "TT Bild FTP"));

        uploads.record_the_send_of(first, KeptMark::Sent);
        uploads.record_the_send_of(second, KeptMark::Failed);

        assert_eq!(
            outcomes_newest_first(&uploads, "/photos/1.NEF"),
            [KeptMark::Failed, KeptMark::Sent]
        );
        assert_eq!(
            uploads.marks.mark_of(Path::new("/photos/1.NEF")),
            Some(UploadMark::Sent)
        );
    }

    #[test]
    fn a_canceled_retry_of_a_failed_photo_leaves_it_failed() {
        let mut uploads = Uploads::new();
        let photo = PathBuf::from("/photos/1.NEF");
        uploads
            .marks
            .record_send(photo.clone(), KeptMark::Failed, "agency");
        uploads.marks.mark_sending(photo.clone());
        assert_eq!(uploads.marks.mark_of(&photo), Some(UploadMark::Sending));

        uploads.marks.clear_sending_mark(&photo);

        assert_eq!(uploads.marks.mark_of(&photo), Some(UploadMark::Failed));
        assert_eq!(
            outcomes_newest_first(&uploads, "/photos/1.NEF"),
            [KeptMark::Failed]
        );
    }

    #[test]
    fn a_moved_photo_takes_every_send_along() {
        let mut uploads = Uploads::new();
        uploads
            .marks
            .record_send(PathBuf::from("/a/1.NEF"), KeptMark::Sent, "Club Dropbox");
        uploads
            .marks
            .record_send(PathBuf::from("/a/1.NEF"), KeptMark::Failed, "TT Bild FTP");

        uploads.marks.carry_marks_along(&[MovedFile {
            from: PathBuf::from("/a/1.NEF"),
            to: PathBuf::from("/b/1.NEF"),
        }]);

        assert_eq!(outcomes_newest_first(&uploads, "/a/1.NEF"), []);
        assert_eq!(
            outcomes_newest_first(&uploads, "/b/1.NEF"),
            [KeptMark::Failed, KeptMark::Sent]
        );
    }

    #[test]
    fn a_failed_file_outranks_a_sent_one_once_nothing_is_going_also_after_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let photo = folder.path().join("1.NEF");
        std::fs::write(&photo, b"raw").unwrap();
        let photo_text = photo.to_str().unwrap();
        for failed_file in [0, 1] {
            for order in [[0, 1], [1, 0]] {
                let database = folder.path().join(format!("{failed_file}{order:?}.sqlite"));
                let mut uploads = Uploads::new();
                uploads.keep_saved_by(writer_into(&database), Vec::new());
                let jobs = [0, 1].map(|_| {
                    let mut upload = queued_send_of(photo_text, "agency");
                    upload.planned.source = photo.clone();
                    uploads.enqueue(upload)
                });
                let mut shown = Vec::new();
                for end in order {
                    let job = jobs[end];
                    let (event, outcome) = match end == failed_file {
                        true => (failed(job), KeptMark::Failed),
                        false => (succeeded(job), KeptMark::Sent),
                    };
                    uploads.apply(&event);
                    uploads.record_the_send_of(job, outcome);
                    uploads.mark_the_photos_of_the_jobs();
                    shown.push(uploads.marks.mark_of(&photo));
                }
                uploads.save_the_queue_and_wait();
                let saved = saved_in(&database);
                let mut restarted = Uploads::new();
                restarted.keep_saved_by(writer_into(&database), saved.upload_marks);
                restarted.restore(saved.upload_queue, &no_codes());

                let case = format!("file {failed_file} failed, ending {order:?}");
                assert_eq!(
                    shown,
                    [Some(UploadMark::Sending), Some(UploadMark::Failed)],
                    "{case}"
                );
                assert_eq!(
                    restarted.marks.mark_of(&photo),
                    Some(UploadMark::Failed),
                    "{case}, restarted"
                );
            }
        }
    }

    fn failed(job: JobId) -> UploadEvent {
        UploadEvent::Failed {
            job,
            file_name: "1.NEF".into(),
            reason: "refused".into(),
            trust_problem: None,
        }
    }

    fn succeeded(job: JobId) -> UploadEvent {
        UploadEvent::Succeeded {
            job,
            file_name: "1.NEF".into(),
            remote_file_name: "1.NEF".into(),
        }
    }
}
