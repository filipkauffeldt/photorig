use std::mem::discriminant;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use rune::Waker;

use super::records::{Change, Records, SaveError, UserSave};
use crate::contained_panic::contain_a_panic;
use crate::error::describe;
use crate::inbox::{Inbox, Post};
use crate::problem::Problem;

enum Work {
    Save(Change),
    SaveForTheUser(Box<UserSave>),
    RetryThenAnswer(Sender<()>),
}

#[derive(Debug)]
pub(crate) enum Report {
    NotSaved(Problem),
    Answered(Box<UserSave>, Result<(), SaveError>),
}

#[derive(Clone, Default)]
pub(crate) struct StateWriter {
    thread: Option<Arc<WriterThread>>,
    reports: Arc<Mutex<Inbox<Report>>>,
    why_nothing_can_be_saved: Option<String>,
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
        let reports = Inbox::default();
        let report = reports.post();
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
            reports: Arc::new(Mutex::new(reports)),
            why_nothing_can_be_saved: None,
        })
    }

    pub(crate) fn that_cannot_save(why: String) -> Self {
        Self {
            why_nothing_can_be_saved: Some(why),
            ..Self::default()
        }
    }

    pub(crate) fn saves(&self) -> bool {
        self.thread.is_some()
    }

    pub(crate) fn save(&self, change: Change) {
        self.send(Work::Save(change));
    }

    pub(crate) fn save_for_the_user(&self, save: UserSave) {
        let save = Box::new(save);
        if self.saves() {
            self.send(Work::SaveForTheUser(save));
            return;
        }
        let outcome = match &self.why_nothing_can_be_saved {
            Some(why) => Err(SaveError::NothingCanBeSaved(why.clone())),
            None => Ok(()),
        };
        self.inbox().post().send(Report::Answered(save, outcome));
    }

    pub(crate) fn wait_until_written(&self) {
        let (answer, answered) = mpsc::channel();
        self.send(Work::RetryThenAnswer(answer));
        answered.recv().ok();
    }

    pub(crate) fn wake_through(&self, waker: Waker) {
        self.inbox().wake_through(waker);
    }

    pub(crate) fn take_reports(&self) -> Vec<Report> {
        self.inbox().take()
    }

    fn inbox(&self) -> MutexGuard<'_, Inbox<Report>> {
        self.reports.lock().unwrap_or_else(PoisonError::into_inner)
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
    report: &Post<Report>,
) {
    let mut unsaved = Unsaved::default();
    while let Ok(first) = received.recv() {
        let mut for_the_user = Vec::new();
        let mut waiting = Vec::new();
        for work in std::iter::once(first).chain(received.try_iter()) {
            match work {
                Work::Save(change) => unsaved.add(change),
                Work::SaveForTheUser(save) => for_the_user.push(save),
                Work::RetryThenAnswer(answer) => waiting.push(answer),
            }
        }
        unsaved.save_until_the_database_fails(&mut save, report);
        for user_save in for_the_user {
            unsaved.save_once_and_answer(user_save, &mut save, report);
        }
        for answer in waiting {
            answer.send(()).ok();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    UploadQueue,
    Destinations,
    TheRest,
}

impl Group {
    fn of(change: &Change) -> Self {
        match change {
            Change::UploadQueue(_) => Self::UploadQueue,
            Change::SendOptions(_) => Self::Destinations,
            _ => Self::TheRest,
        }
    }

    fn summary(self) -> &'static str {
        match self {
            Self::UploadQueue => "Upload queue not saved",
            Self::Destinations => "Upload destinations not saved",
            Self::TheRest => "State not saved",
        }
    }
}

#[derive(Default)]
struct Unsaved {
    next_first: Vec<Change>,
    reported: Vec<Group>,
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
        report: &Post<Report>,
    ) {
        while let Some(change) = self.next_first.first() {
            match attempt(save, change) {
                Ok(()) => {
                    let saved = Group::of(change);
                    self.reported.retain(|&group| group != saved);
                    self.next_first.remove(0);
                }
                Err(failure @ SaveError::Database(_)) => {
                    let waiting: Vec<Group> = self.next_first.iter().map(Group::of).collect();
                    self.report_those_not_yet_reported(waiting, &failure, report);
                    return;
                }
                Err(failure) => {
                    let group = Group::of(change);
                    self.report_those_not_yet_reported(vec![group], &failure, report);
                    self.next_first.remove(0);
                }
            }
        }
    }

    fn save_once_and_answer(
        &mut self,
        user_save: Box<UserSave>,
        save: &mut impl FnMut(&Change) -> Result<(), SaveError>,
        report: &Post<Report>,
    ) {
        let change = Change::ByTheUser(user_save);
        let outcome = attempt(save, &change);
        if outcome.is_ok() {
            self.reported.retain(|&group| group != Group::Destinations);
        }
        if let Change::ByTheUser(user_save) = change {
            report.send(Report::Answered(user_save, outcome));
        }
    }

    fn report_those_not_yet_reported(
        &mut self,
        not_saved: Vec<Group>,
        failure: &SaveError,
        report: &Post<Report>,
    ) {
        for group in not_saved {
            if !self.reported.contains(&group) {
                self.reported.push(group);
                let problem = Problem::new(group.summary(), describe(failure));
                report.send(Report::NotSaved(problem));
            }
        }
    }
}

fn attempt(
    save: &mut impl FnMut(&Change) -> Result<(), SaveError>,
    change: &Change,
) -> Result<(), SaveError> {
    let saved = contain_a_panic(|| save(change)).unwrap_or(Err(SaveError::WriterStopped));
    if let Err(failure) = &saved {
        eprintln!("saved state: {failure}");
    }
    saved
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

        assert_eq!(writer.take_reports().len(), 2);
    }

    #[test]
    fn a_queue_change_waiting_behind_another_that_failed_is_reported_as_not_saved() {
        let writer = StateWriter::start_saving_with(|_| Err(database_failure())).unwrap();

        writer.save(Change::LastDestination("agency".into()));
        writer.wait_until_written();
        writer.save(Change::UploadQueue(Default::default()));
        writer.wait_until_written();

        let summaries: Vec<String> = (writer.take_reports().into_iter())
            .map(|report| match report {
                Report::NotSaved(problem) => problem.summary,
                answered => panic!("nothing was asked for: {answered:?}"),
            })
            .collect();
        assert_eq!(summaries, ["State not saved", "Upload queue not saved"]);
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
