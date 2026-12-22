use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::latest_request_worker::LatestRequestWorker;
use crate::upload::queue_file::{self, QueueFile, QueueFileError};
use crate::upload::work::{NoticeSink, WorkNotice};

pub(crate) struct QueueToWrite {
    pub(crate) destination: PathBuf,
    pub(crate) file: QueueFile,
    pub(crate) failures: NoticeSink,
}

pub(crate) struct QueueWriter {
    worker: LatestRequestWorker<QueueToWrite>,
    latest_write_failed: Arc<AtomicBool>,
}

impl QueueWriter {
    pub(crate) fn new() -> Self {
        Self::saving_with(|request| queue_file::save(&request.destination, &request.file))
    }

    fn saving_with(
        save: impl Fn(&QueueToWrite) -> Result<(), QueueFileError> + Send + Sync + 'static,
    ) -> Self {
        let latest_write_failed = Arc::new(AtomicBool::new(false));
        let noted_by_the_worker = latest_write_failed.clone();
        let worker =
            LatestRequestWorker::new("upload-queue-write", move |request: QueueToWrite| {
                let written = save(&request);
                report_the_first_failure_since_a_success(
                    written,
                    &noted_by_the_worker,
                    &request.failures,
                );
            });
        Self {
            worker,
            latest_write_failed,
        }
    }

    pub(crate) fn write_the_latest(&mut self, request: QueueToWrite) {
        let destination = request.destination.clone();
        let failures = request.failures.clone();
        if let Err(source) = self.worker.request(request) {
            let failure = QueueFileError::Unwritable {
                path: destination,
                source,
            };
            report_the_first_failure_since_a_success(
                Err(failure),
                &self.latest_write_failed,
                &failures,
            );
        }
    }

    pub(crate) fn wait_until_written(&self) {
        self.worker.wait_until_idle();
    }

    pub(crate) fn latest_write_failed(&self) -> bool {
        self.latest_write_failed.load(Ordering::Relaxed)
    }
}

fn report_the_first_failure_since_a_success(
    written: Result<(), QueueFileError>,
    latest_write_failed: &AtomicBool,
    failures: &NoticeSink,
) {
    match written {
        Ok(()) => latest_write_failed.store(false, Ordering::Relaxed),
        Err(failure) => {
            eprintln!("upload queue: {failure}");
            if !latest_write_failed.swap(true, Ordering::Relaxed) {
                failures.deliver(WorkNotice::QueueNotSaved(failure));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, mpsc};
    use std::time::Duration;

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(30);

    fn request_to_write_to(destination: &str, failures: &NoticeSink) -> QueueToWrite {
        QueueToWrite {
            destination: PathBuf::from(destination),
            file: QueueFile::new(Vec::new(), Vec::new()),
            failures: failures.clone(),
        }
    }

    fn refusal_to_write(request: &QueueToWrite) -> QueueFileError {
        QueueFileError::Unwritable {
            path: request.destination.clone(),
            source: std::io::ErrorKind::StorageFull.into(),
        }
    }

    #[test]
    fn asking_for_a_write_does_not_wait_and_only_the_newest_queue_follows_the_one_being_written() {
        let (started, busy) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        let (saved, writes) = mpsc::channel();
        let mut writer = QueueWriter::saving_with(move |request| {
            started.send(()).unwrap();
            released.lock().unwrap().recv_timeout(PATIENCE).ok();
            saved.send(request.destination.clone()).unwrap();
            Ok(())
        });
        let failures = NoticeSink::new(Arc::default(), None);
        writer.write_the_latest(request_to_write_to("first", &failures));
        busy.recv_timeout(PATIENCE).unwrap();

        for name in ["second", "third", "fourth"] {
            writer.write_the_latest(request_to_write_to(name, &failures));
        }
        assert!(writes.try_recv().is_err(), "the first write is still held");
        release.send(()).unwrap();
        release.send(()).unwrap();
        writer.wait_until_written();

        let written: Vec<PathBuf> = writes.try_iter().collect();
        assert_eq!(written, [PathBuf::from("first"), PathBuf::from("fourth")]);
    }

    #[test]
    fn a_failure_is_delivered_once_until_a_write_succeeds() {
        let notices = Arc::new(Mutex::new(Vec::new()));
        let failures = NoticeSink::new(notices.clone(), None);
        let mut writer =
            QueueWriter::saving_with(|request| match request.destination.ends_with("full") {
                true => Err(refusal_to_write(request)),
                false => Ok(()),
            });
        let mut write = |name: &str| {
            writer.write_the_latest(request_to_write_to(name, &failures));
            writer.wait_until_written();
            (notices.lock().unwrap().len(), writer.latest_write_failed())
        };

        assert_eq!(write("full"), (1, true));
        assert_eq!(write("full"), (1, true));
        assert_eq!(write("free"), (1, false));
        assert_eq!(write("full"), (2, true));
    }
}
