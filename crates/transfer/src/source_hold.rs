use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::job::JobId;
use crate::server_wait::CANCEL_POLL_INTERVAL;
use crate::{Result, TransferError};

/// Where the file of a held job is once it is released.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceNow {
    Unchanged,
    At(PathBuf),
    Deleted,
}

#[derive(Default)]
struct Source {
    held: bool,
    times_held: u64,
    moved_to: Option<PathBuf>,
    deleted: bool,
}

// What the owner of the files has said about them, for the jobs it has ever held.
#[derive(Clone, Default)]
pub(crate) struct Sources(Arc<Mutex<HashMap<JobId, Source>>>);

impl Sources {
    pub(crate) fn hold(&self, job: JobId) {
        let mut sources = self.lock();
        let source = sources.entry(job).or_default();
        source.held = true;
        source.times_held += 1;
    }

    pub(crate) fn release(&self, job: JobId, now: SourceNow) {
        let mut sources = self.lock();
        let Some(source) = sources.get_mut(&job) else {
            return;
        };
        source.held = false;
        match now {
            SourceNow::Unchanged => {}
            SourceNow::At(path) => source.moved_to = Some(path),
            SourceNow::Deleted => source.deleted = true,
        }
    }

    // A job handed in anew says where its file is, also for a worker still on the one before.
    pub(crate) fn follow_the_job_handed_in(&self, job: JobId, local_path: &Path) {
        if let Some(source) = self.lock().get_mut(&job) {
            source.moved_to = Some(local_path.to_owned());
            source.deleted = false;
        }
    }

    pub(crate) fn is_held(&self, job: JobId) -> bool {
        self.lock().get(&job).is_some_and(|source| source.held)
    }

    // Opening happens outside the lock, so that a slow drive never makes `hold` wait. A hold that
    // came meanwhile may have let a rename through, so what was opened then is thrown away.
    pub(crate) fn open_where_it_is_now<Opened>(
        &self,
        job: JobId,
        handed_in: &Path,
        interrupted: impl Fn() -> bool,
        open: impl Fn(&Path) -> Result<Opened>,
    ) -> Result<(PathBuf, Opened)> {
        loop {
            let Some((times_held, path)) = self.released_path(job, handed_in)? else {
                if interrupted() {
                    return Err(TransferError::Canceled);
                }
                std::thread::sleep(CANCEL_POLL_INTERVAL);
                continue;
            };
            let opened = open(&path);
            if self.times_held(job) == times_held {
                return opened.map(|opened| (path, opened));
            }
        }
    }

    fn released_path(&self, job: JobId, handed_in: &Path) -> Result<Option<(u64, PathBuf)>> {
        let sources = self.lock();
        let Some(source) = sources.get(&job) else {
            return Ok(Some((0, handed_in.to_owned())));
        };
        if source.held {
            return Ok(None);
        }
        if source.deleted {
            return Err(TransferError::SourceDeleted);
        }
        let path = source.moved_to.as_deref().unwrap_or(handed_in);
        Ok(Some((source.times_held, path.to_owned())))
    }

    fn times_held(&self, job: JobId) -> u64 {
        self.lock().get(&job).map_or(0, |source| source.times_held)
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<JobId, Source>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn a_file_opened_as_a_hold_came_is_opened_again_where_it_is_then() {
        let sources = Sources::default();
        let job = JobId(1);
        let renamed_meanwhile = Cell::new(false);

        let opened = sources.open_where_it_is_now(
            job,
            Path::new("2.jpg"),
            || false,
            |path| {
                if !renamed_meanwhile.replace(true) {
                    sources.hold(job);
                    sources.release(job, SourceNow::At("1.jpg".into()));
                }
                Ok(path.to_owned())
            },
        );

        assert_eq!(opened.unwrap().1, Path::new("1.jpg"));
    }
}
