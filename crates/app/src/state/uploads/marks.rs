use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use photorig_transfer::JobId;

use super::{UploadJobView, UploadPhase, Uploads};
use crate::file_ops::MovedFile;
use crate::upload::marks_file::{
    DestinationNames, KeptMark, MarkChange, MarksJournal, ReplayedMarks, SendAttempt, SendDetails,
};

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

#[derive(Default)]
pub(crate) struct UploadMarks {
    marks: HashMap<PathBuf, PhotoUploads>,
    waiting_photos: HashSet<PathBuf>,
    destination_names: DestinationNames,
    marks_journal: Option<MarksJournal>,
    marks_came_from_a_file: bool,
}

impl UploadMarks {
    pub(crate) fn mark_of(&self, photo: &Path) -> Option<UploadMark> {
        let mark = self.marks.get(photo).and_then(PhotoUploads::shown_mark)?;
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
        self.journal(MarkChange {
            photo: photo.clone(),
            attempt: Some(attempt.clone()),
        });
        self.marks.entry(photo).or_default().add_send(attempt);
    }

    pub(crate) fn keep_marks_in(&mut self, journal: MarksJournal, saved: Option<ReplayedMarks>) {
        if let Some(saved) = saved {
            self.marks_came_from_a_file = true;
            for (photo, attempt) in &saved.oldest_first {
                let uploads = self.marks.entry(photo.clone()).or_default();
                uploads.add_send(attempt.clone());
            }
            if saved.needs_rewriting {
                journal.rewrite(saved.oldest_first);
            }
        }
        self.marks_journal = Some(journal);
    }

    pub(super) fn mark_as_sent_unless_a_marks_file_was_read(
        &mut self,
        sent_photos: impl IntoIterator<Item = PathBuf>,
    ) {
        if self.marks_came_from_a_file {
            return;
        }
        for photo in sent_photos {
            if !self.has_sends(&photo) {
                self.add_send(photo, attempt_without_details(KeptMark::Sent));
            }
        }
    }

    pub(crate) fn carry_marks_along(&mut self, moves: &[MovedFile]) {
        for moved in moves {
            if let Some(uploads) = self.take_marks(&moved.from) {
                self.take_marks(&moved.to);
                self.put_marks(moved.to.clone(), uploads);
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

    fn put_marks(&mut self, photo: PathBuf, uploads: PhotoUploads) {
        for attempt in &uploads.sends_oldest_first {
            self.journal(MarkChange {
                photo: photo.clone(),
                attempt: Some(attempt.clone()),
            });
        }
        self.marks.insert(photo, uploads);
    }

    fn take_marks(&mut self, photo: &Path) -> Option<PhotoUploads> {
        let taken = self.marks.remove(photo)?;
        if taken.has_sends() {
            self.journal(MarkChange {
                photo: photo.to_owned(),
                attempt: None,
            });
        }
        Some(taken)
    }

    fn journal(&self, change: MarkChange) {
        if let Some(journal) = &self.marks_journal {
            journal.record(change);
        }
    }

    pub(super) fn has_sends(&self, photo: &Path) -> bool {
        self.marks.get(photo).is_some_and(PhotoUploads::has_sends)
    }
}

impl Uploads {
    pub(crate) fn find_the_waiting_photos(&mut self) {
        let waiting = self.photos_standing_still();
        self.marks.show_as_waiting(waiting);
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
    use crate::state::uploads::test_uploads::queued_send_of;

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
}
