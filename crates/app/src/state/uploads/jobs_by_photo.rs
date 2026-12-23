use std::collections::HashMap;
use std::path::{Path, PathBuf};

use photorig_transfer::JobId;

#[derive(Default)]
pub(super) struct JobsByPhoto(HashMap<PathBuf, Vec<JobId>>);

impl JobsByPhoto {
    pub(super) fn of(&self, photo: &Path) -> &[JobId] {
        self.0.get(photo).map_or(&[], Vec::as_slice)
    }

    pub(super) fn add(&mut self, photo: &Path, job: JobId) {
        match self.0.get_mut(photo) {
            Some(jobs) if jobs.contains(&job) => {}
            Some(jobs) => jobs.push(job),
            None => {
                self.0.insert(photo.to_owned(), vec![job]);
            }
        }
    }

    pub(super) fn remove(&mut self, photo: &Path, job: JobId) {
        let Some(jobs) = self.0.get_mut(photo) else {
            return;
        };
        jobs.retain(|&listed| listed != job);
        if jobs.is_empty() {
            self.0.remove(photo);
        }
    }

    pub(super) fn rename(&mut self, from: &Path, to: &Path) -> Vec<JobId> {
        let Some(jobs) = self.0.remove(from) else {
            return Vec::new();
        };
        for &job in &jobs {
            self.add(to, job);
        }
        jobs
    }

    #[cfg(test)]
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}
