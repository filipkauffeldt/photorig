use std::mem::discriminant;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use rune::Waker;

use super::records::{Change, Records, SaveError};
use crate::contained_panic::contain_a_panic;
use crate::inbox::{Inbox, Post};

enum Work {
    Save(Change),
    RetryThenAnswer(Sender<()>),
}

#[derive(Debug)]
pub(crate) enum NotSaved {
    UploadQueue(SaveError),
    State(SaveError),
}

#[derive(Clone, Default)]
pub(crate) struct StateWriter {
    thread: Option<Arc<WriterThread>>,
    failures: Arc<Mutex<Inbox<NotSaved>>>,
}

struct WriterThread {
    work: Option<Sender<Work>>,
    thread: Option<JoinHandle<()>>,
}

impl StateWriter {
    pub(super) fn start(mut records: Records) -> std::io::Result<Self> {
        Self::start_saving_with(move |change| records.save(change))
    }

    fn start_saving_with(
        save: impl FnMut(&Change) -> Result<(), SaveError> + Send + 'static,
    ) -> std::io::Result<Self> {
        let failures = Inbox::default();
        let report = failures.post();
        let (work, received) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("state-write".into())
            .spawn(move || save_what_arrives(received, save, &report))?;
        let thread = WriterThread {
            work: Some(work),
            thread: Some(thread),
        };
        Ok(Self {
            thread: Some(Arc::new(thread)),
            failures: Arc::new(Mutex::new(failures)),
        })
    }

    pub(crate) fn saves(&self) -> bool {
        self.thread.is_some()
    }

    pub(crate) fn save(&self, change: Change) {
        self.send(Work::Save(change));
    }

    pub(crate) fn wait_until_written(&self) {
        let (answer, answered) = mpsc::channel();
        self.send(Work::RetryThenAnswer(answer));
        answered.recv().ok();
    }

    pub(crate) fn wake_through(&self, waker: Waker) {
        let failures = self.failures.lock();
        failures
            .unwrap_or_else(PoisonError::into_inner)
            .wake_through(waker);
    }

    pub(crate) fn take_failures(&self) -> Vec<NotSaved> {
        let failures = self.failures.lock();
        failures.unwrap_or_else(PoisonError::into_inner).take()
    }

    fn send(&self, work: Work) {
        if let Some(sender) = self.thread.as_ref().and_then(|thread| thread.work.as_ref()) {
            sender.send(work).ok();
        }
    }
}

impl Drop for WriterThread {
    fn drop(&mut self) {
        self.work = None;
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

fn save_what_arrives(
    received: Receiver<Work>,
    mut save: impl FnMut(&Change) -> Result<(), SaveError>,
    report: &Post<NotSaved>,
) {
    let mut unsaved = Unsaved::default();
    while let Ok(first) = received.recv() {
        let mut waiting = Vec::new();
        for work in std::iter::once(first).chain(received.try_iter()) {
            match work {
                Work::Save(change) => unsaved.add(change),
                Work::RetryThenAnswer(answer) => waiting.push(answer),
            }
        }
        unsaved.save_until_the_database_fails(&mut save, report);
        for answer in waiting {
            answer.send(()).ok();
        }
    }
}

#[derive(Default)]
struct Unsaved {
    next_first: Vec<Change>,
    has_reported_the_queue: bool,
    has_reported_the_rest: bool,
}

impl Unsaved {
    fn add(&mut self, change: Change) {
        let older_of_its_kind = (self.next_first.iter())
            .position(|unsaved| discriminant(unsaved) == discriminant(&change));
        let change = match older_of_its_kind {
            Some(position) => change.on_top_of(self.next_first.remove(position)),
            None => change,
        };
        self.next_first.push(change);
    }

    fn save_until_the_database_fails(
        &mut self,
        save: &mut impl FnMut(&Change) -> Result<(), SaveError>,
        report: &Post<NotSaved>,
    ) {
        while let Some(change) = self.next_first.first() {
            let saved = contain_a_panic(|| save(change)).unwrap_or(Err(SaveError::WriterStopped));
            let is_worth_retrying = matches!(saved, Err(SaveError::Database(_)));
            let not_saved_now = match is_worth_retrying {
                true => &self.next_first[..],
                false => &self.next_first[..1],
            };
            let is_the_queue =
                (not_saved_now.iter()).any(|change| matches!(change, Change::UploadQueue(_)));
            self.note_the_outcome(saved, is_the_queue, report);
            if is_worth_retrying {
                return;
            }
            self.next_first.remove(0);
        }
    }

    fn note_the_outcome(
        &mut self,
        saved: Result<(), SaveError>,
        is_the_queue: bool,
        report: &Post<NotSaved>,
    ) {
        let (has_reported, not_saved): (_, fn(SaveError) -> NotSaved) = match is_the_queue {
            true => (&mut self.has_reported_the_queue, NotSaved::UploadQueue),
            false => (&mut self.has_reported_the_rest, NotSaved::State),
        };
        let had_reported_a_failure = *has_reported;
        *has_reported = saved.is_err();
        if let Err(failure) = saved {
            eprintln!("saved state: {failure}");
            if !had_reported_a_failure {
                report.send(not_saved(failure));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use photorig_state::StateError;

    use super::*;
    use crate::saved_folder_view::SavedFolderView;
    use crate::saved_state::saved_in;
    use crate::upload::marks_file::{KeptMark, MarkWrite, SendAttempt};

    fn database_failure() -> SaveError {
        SaveError::Database(StateError::Damaged {
            path: PathBuf::new(),
        })
    }

    #[test]
    fn a_change_that_can_never_be_saved_does_not_hold_up_the_others() {
        let (saved, saves) = mpsc::channel();
        let writer = StateWriter::start_saving_with(move |change| match change {
            Change::FolderViews(_) => panic!("cannot be saved"),
            _ => {
                saved.send(()).unwrap();
                Ok(())
            }
        })
        .unwrap();

        writer.save(Change::FolderViews(Vec::new()));
        writer.save(Change::LastDestination("agency".into()));
        writer.wait_until_written();

        assert_eq!(saves.try_iter().count(), 1);
    }

    #[test]
    fn values_that_change_during_a_save_are_saved_once_with_the_newest() {
        let (started, busy) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let (saved, saves) = mpsc::channel();
        let writer = StateWriter::start_saving_with(move |change| {
            started.send(()).unwrap();
            released.recv().ok();
            saved.send(format!("{change:?}")).unwrap();
            Ok(())
        })
        .unwrap();
        writer.save(Change::LastDestination("first".into()));
        busy.recv().unwrap();

        for name in ["second", "third", "newest"] {
            writer.save(Change::LastDestination(name.into()));
        }
        drop(release);
        writer.wait_until_written();

        let saves: Vec<String> = saves.try_iter().collect();
        assert_eq!(saves.len(), 2);
        assert!(saves[1].contains("newest"), "{saves:?}");
    }

    #[test]
    fn a_failing_save_is_reported_once_until_a_save_succeeds() {
        let database_works = Arc::new(AtomicBool::new(false));
        let works = database_works.clone();
        let writer = StateWriter::start_saving_with(move |_| match works.load(Ordering::Relaxed) {
            true => Ok(()),
            false => Err(database_failure()),
        })
        .unwrap();

        for works in [false, false, true, false] {
            database_works.store(works, Ordering::Relaxed);
            writer.save(Change::LastDestination("agency".into()));
            writer.wait_until_written();
        }

        assert_eq!(writer.take_failures().len(), 2);
    }

    #[test]
    fn a_queue_change_waiting_behind_another_that_failed_is_reported_as_not_saved() {
        let writer = StateWriter::start_saving_with(|_| Err(database_failure())).unwrap();

        writer.save(Change::LastDestination("agency".into()));
        writer.wait_until_written();
        writer.save(Change::UploadQueue(Default::default()));
        writer.wait_until_written();

        assert!(matches!(
            writer.take_failures()[..],
            [NotSaved::State(_), NotSaved::UploadQueue(_)]
        ));
    }

    #[test]
    fn marks_that_failed_to_save_are_saved_with_the_ones_that_follow() {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("state.sqlite");
        let opened = photorig_state::open_or_start_over(&database).unwrap();
        let (mut records, _) = Records::load(opened.database).unwrap();
        let database_works = Arc::new(AtomicBool::new(false));
        let works = database_works.clone();
        let writer =
            StateWriter::start_saving_with(move |change| match works.load(Ordering::Relaxed) {
                true => records.save(change),
                false => Err(database_failure()),
            })
            .unwrap();
        let marked = |photo: &str| {
            Change::UploadMarks(vec![MarkWrite::Add {
                photo: photo.into(),
                attempt: SendAttempt {
                    outcome: KeptMark::Sent,
                    details: None,
                },
            }])
        };

        writer.save(marked("/first"));
        writer.wait_until_written();
        database_works.store(true, Ordering::Relaxed);
        writer.save(marked("/second"));
        writer.wait_until_written();

        let marks: Vec<PathBuf> = (saved_in(&database).upload_marks.into_iter())
            .map(|(photo, _)| photo)
            .collect();
        assert_eq!(marks, ["/first", "/second"].map(PathBuf::from));
    }

    #[test]
    fn a_change_that_failed_to_save_is_saved_along_with_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("state.sqlite");
        let opened = photorig_state::open_or_start_over(&database).unwrap();
        let (mut records, _) = Records::load(opened.database).unwrap();
        let mut is_first = true;
        let writer =
            StateWriter::start_saving_with(move |change| match std::mem::take(&mut is_first) {
                true => Err(database_failure()),
                false => records.save(change),
            })
            .unwrap();
        let view_of = |path: &str| -> SavedFolderView {
            toml::from_str(&format!("path = {path:?}")).unwrap()
        };

        writer.save(Change::FolderViews(vec![view_of("/first")]));
        writer.wait_until_written();
        writer.save(Change::FolderViews(vec![view_of("/second")]));
        writer.wait_until_written();

        let saved: Vec<PathBuf> = (saved_in(&database).folder_views_oldest_first.into_iter())
            .map(|view| view.path)
            .collect();
        assert_eq!(saved, ["/first", "/second"].map(PathBuf::from));
    }
}
