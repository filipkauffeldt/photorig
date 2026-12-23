use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use rune::Waker;

use super::records::{Change, Records, SaveError};
use crate::contained_panic::contain_a_panic;
use crate::inbox::{Inbox, Post};

enum Work {
    Save(Change),
    Answer(Sender<()>),
}

// The default has no database behind it and saves nothing.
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
        self.send(Work::Answer(answer));
        // Fails at once when there is no writer to answer.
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
    let mut has_reported_a_failure = false;
    for work in received {
        match work {
            Work::Save(change) => {
                let saved =
                    contain_a_panic(|| save(&change)).unwrap_or(Err(SaveError::WriterStopped));
                match saved {
                    Ok(()) => has_reported_a_failure = false,
                    Err(failure) => {
                        eprintln!("saved state: {failure}");
                        if !has_reported_a_failure {
                            report.send(failure);
                        }
                        has_reported_a_failure = true;
                    }
                }
            }
            Work::Answer(answer) => {
                answer.send(()).ok();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failing_save_is_reported_once_until_a_save_succeeds() {
        let mut outcomes = [false, false, true, false].into_iter();
        let writer = StateWriter::start_saving_with(move |_| match outcomes.next() {
            Some(true) => Ok(()),
            _ => Err(SaveError::WriterStopped),
        })
        .unwrap();

        for _ in 0..4 {
            writer.save(Change::LastDestination("agency".into()));
        }
        writer.wait_until_written();

        assert_eq!(writer.take_failures().len(), 2);
    }
}
