use std::mem::discriminant;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use rune::Waker;

use super::records::{Change, Records, SaveError};
use crate::contained_panic::contain_a_panic;
use crate::inbox::{Inbox, Post};

enum Work {
    Save(Change),
    RetryThenAnswer(Sender<()>),
}

#[derive(Default)]
pub(crate) struct StateWriter {
    work: Option<Sender<Work>>,
    thread: Option<JoinHandle<()>>,
    failures: Inbox<SaveError>,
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
        Ok(Self {
            work: Some(work),
            thread: Some(thread),
            failures,
        })
    }

    pub(crate) fn saves(&self) -> bool {
        self.work.is_some()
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
        self.failures.wake_through(waker);
    }

    pub(crate) fn take_failures(&self) -> Vec<SaveError> {
        self.failures.take()
    }

    fn send(&self, work: Work) {
        if let Some(sender) = &self.work {
            sender.send(work).ok();
        }
    }
}

impl Drop for StateWriter {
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
    report: &Post<SaveError>,
) {
    let mut unsaved = Unsaved::default();
    for work in received {
        match work {
            Work::Save(change) => {
                unsaved.add(change);
                unsaved.save_until_the_database_fails(&mut save, report);
            }
            Work::RetryThenAnswer(answer) => {
                unsaved.save_until_the_database_fails(&mut save, report);
                answer.send(()).ok();
            }
        }
    }
}

#[derive(Default)]
struct Unsaved {
    oldest_first: Vec<Change>,
    has_reported_a_failure: bool,
}

impl Unsaved {
    fn add(&mut self, change: Change) {
        let older_of_its_kind = (self.oldest_first.iter())
            .position(|unsaved| discriminant(unsaved) == discriminant(&change));
        let change = match older_of_its_kind {
            Some(position) => change.on_top_of(self.oldest_first.remove(position)),
            None => change,
        };
        self.oldest_first.push(change);
    }

    fn save_until_the_database_fails(
        &mut self,
        save: &mut impl FnMut(&Change) -> Result<(), SaveError>,
        report: &Post<SaveError>,
    ) {
        while let Some(change) = self.oldest_first.first() {
            let saved = contain_a_panic(|| save(change)).unwrap_or(Err(SaveError::WriterStopped));
            let is_worth_retrying = matches!(saved, Err(SaveError::Database(_)));
            self.note_the_outcome(saved, report);
            if is_worth_retrying {
                return;
            }
            self.oldest_first.remove(0);
        }
    }

    fn note_the_outcome(&mut self, saved: Result<(), SaveError>, report: &Post<SaveError>) {
        let had_reported_a_failure = self.has_reported_a_failure;
        self.has_reported_a_failure = saved.is_err();
        if let Err(failure) = saved {
            eprintln!("saved state: {failure}");
            if !had_reported_a_failure {
                report.send(failure);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use photorig_state::StateError;

    use super::*;
    use crate::saved_folder_view::SavedFolderView;
    use crate::saved_state::saved_in;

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
    fn a_failing_save_is_reported_once_until_a_save_succeeds() {
        let mut outcomes = [false, false, true, false].into_iter();
        let writer = StateWriter::start_saving_with(move |_| match outcomes.next() {
            Some(true) => Ok(()),
            _ => Err(database_failure()),
        })
        .unwrap();

        for _ in 0..4 {
            writer.save(Change::LastDestination("agency".into()));
        }
        writer.wait_until_written();

        assert_eq!(writer.take_failures().len(), 2);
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
        writer.save(Change::FolderViews(vec![view_of("/second")]));
        writer.wait_until_written();

        let saved: Vec<PathBuf> = (saved_in(&database).folder_views_oldest_first.into_iter())
            .map(|view| view.path)
            .collect();
        assert_eq!(saved, ["/first", "/second"].map(PathBuf::from));
    }
}
