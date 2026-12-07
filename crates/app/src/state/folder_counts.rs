use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, SystemTime};

use rune::Waker;

use super::{FolderRow, Reach, State, reach_of};
use crate::error::{AppError, describe};
use crate::folder_identity::plain_folder;
use crate::inbox::{Inbox, Post};
use crate::library;
use crate::work_gate::WorkGate;

// FAT stamps folders to the nearest 2 s, so a change that soon after a count can keep the stamp.
const COARSEST_FOLDER_CLOCK: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq)]
struct CountedFolder {
    folder: PathBuf,
    photo_count: usize,
    modified: Option<SystemTime>,
    counted_at: SystemTime,
}

impl CountedFolder {
    fn of(folder: &Path) -> Option<Self> {
        let counted_at = SystemTime::now();
        let modified = last_modified(folder);
        let photo_count = library::items_in_folder(folder).ok()?.len();
        Some(Self {
            folder: folder.to_owned(),
            photo_count,
            modified,
            counted_at,
        })
    }

    fn without_a_stamp(folder: &Path, photo_count: usize) -> Self {
        Self {
            folder: folder.to_owned(),
            photo_count,
            modified: None,
            counted_at: SystemTime::now(),
        }
    }

    fn is_current_for(&self, modified: SystemTime) -> bool {
        let settled_before_the_count = (self.counted_at.duration_since(modified))
            .is_ok_and(|after_the_change| after_the_change > COARSEST_FOLDER_CLOCK);
        self.modified == Some(modified) && settled_before_the_count
    }
}

struct CountReport {
    folder: PathBuf,
    counted: Option<CountedFolder>,
}

impl CountReport {
    fn of(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            counted: CountedFolder::of(folder),
        }
    }
}

fn last_modified(folder: &Path) -> Option<SystemTime> {
    std::fs::metadata(folder).ok()?.modified().ok()
}

#[derive(Default)]
pub(crate) struct FolderCounts {
    known: HashMap<PathBuf, CountedFolder>,
    awaited: HashSet<PathBuf>,
    worker: Option<Sender<PathBuf>>,
    inbox: Inbox<CountReport>,
    gate: WorkGate,
}

impl FolderCounts {
    pub(crate) fn wake_through(&self, waker: Waker) {
        self.inbox.wake_through(waker);
    }

    #[cfg(test)]
    pub(crate) fn hold(&self) {
        self.gate.hold();
    }

    #[cfg(test)]
    pub(crate) fn release(&self) {
        self.gate.release();
    }

    fn row_of(&mut self, listed: &Path, counts_inline: bool) -> FolderRow {
        let folder = plain_folder(listed);
        let reach = reach_of(&folder);
        if reach != Reach::Readable {
            self.known.remove(&folder);
            return out_of_reach_row(folder, reach);
        }
        let modified = last_modified(&folder);
        let is_current = (self.known.get(&folder))
            .zip(modified)
            .is_some_and(|(known, modified)| known.is_current_for(modified));
        if !is_current {
            self.recount(&folder, counts_inline);
        }
        FolderRow {
            name: library::file_name(&folder),
            photo_count: self.known.get(&folder).map(|known| known.photo_count),
            path: folder,
            nesting: None,
            reach,
        }
    }

    fn recount(&mut self, folder: &Path, counts_inline: bool) {
        if counts_inline {
            self.learn(CountReport::of(folder));
            return;
        }
        if self.awaited.contains(folder) {
            return;
        }
        match self.send_to_the_worker(folder) {
            Ok(()) => {
                self.awaited.insert(folder.to_owned());
            }
            Err(error) => eprintln!("folder count: {}", describe(&error)),
        }
    }

    fn send_to_the_worker(&mut self, folder: &Path) -> Result<(), AppError> {
        let worker = match self.worker.take() {
            Some(worker) => worker,
            None => start_the_worker(self.inbox.post(), self.gate.clone())?,
        };
        (worker.send(folder.to_owned())).map_err(|_| AppError::FolderCountingStopped)?;
        self.worker = Some(worker);
        Ok(())
    }

    fn learn(&mut self, report: CountReport) {
        self.awaited.remove(&report.folder);
        match report.counted {
            Some(counted) => self.known.insert(report.folder, counted),
            None => self.known.remove(&report.folder),
        };
    }

    fn remember_counted_rows(&mut self, rows: &[FolderRow]) {
        for row in rows {
            if let Some(photo_count) = row.photo_count {
                let counted = CountedFolder::without_a_stamp(&row.path, photo_count);
                self.known.insert(row.path.clone(), counted);
            }
        }
    }

    fn take_arrived_counts(&mut self) -> Vec<(PathBuf, Option<usize>)> {
        let reports = self.inbox.take();
        let arrived = (reports.iter())
            .map(|report| {
                let photo_count = report.counted.as_ref().map(|counted| counted.photo_count);
                (report.folder.clone(), photo_count)
            })
            .collect();
        for report in reports {
            self.learn(report);
        }
        arrived
    }
}

fn out_of_reach_row(folder: PathBuf, reach: Reach) -> FolderRow {
    FolderRow {
        name: library::file_name(&folder),
        path: folder,
        photo_count: Some(0),
        nesting: None,
        reach,
    }
}

fn start_the_worker(post: Post<CountReport>, gate: WorkGate) -> Result<Sender<PathBuf>, AppError> {
    let (sender, folders) = mpsc::channel();
    std::thread::Builder::new()
        .name("folder-counts".into())
        .spawn(move || count_each_folder_sent(&folders, &post, &gate))
        .map_err(|source| AppError::SpawnWorkerThread { source })?;
    Ok(sender)
}

fn count_each_folder_sent(folders: &Receiver<PathBuf>, post: &Post<CountReport>, gate: &WorkGate) {
    while let Ok(folder) = folders.recv() {
        gate.wait_while_held();
        if !post.delivers(CountReport::of(&folder)) {
            return;
        }
    }
}

impl State {
    pub(super) fn rows_of_the_listed_folders(&mut self) -> Vec<FolderRow> {
        let counts_inline = self.loader.decodes_inline();
        (self.settings.recent_folders.iter())
            .map(|listed| self.folder_counts.row_of(listed, counts_inline))
            .collect()
    }

    pub(super) fn remember_counts_of(&mut self, rows: &[FolderRow]) {
        self.folder_counts.remember_counted_rows(rows);
    }

    pub(crate) fn apply_arrived_folder_counts(&mut self) -> bool {
        let arrived = self.folder_counts.take_arrived_counts();
        for (folder, photo_count) in &arrived {
            let listed = (self.recent_folders.iter_mut()).filter(|row| row.path == *folder);
            for row in listed {
                show_the_count_or_that_it_cannot_be_read(row, *photo_count);
            }
        }
        !arrived.is_empty()
    }
}

fn show_the_count_or_that_it_cannot_be_read(row: &mut FolderRow, photo_count: Option<usize>) {
    match photo_count {
        Some(count) => row.photo_count = Some(count),
        None => {
            row.photo_count = Some(0);
            row.reach = Reach::Unreadable;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(modified: SystemTime, counted_at: SystemTime) -> CountedFolder {
        CountedFolder {
            folder: PathBuf::from("/day"),
            photo_count: 3,
            modified: Some(modified),
            counted_at,
        }
    }

    #[test]
    fn a_count_taken_well_after_the_last_change_stays_current_while_the_folder_is_untouched() {
        let changed = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let count = counted(changed, changed + Duration::from_secs(60));

        assert!(count.is_current_for(changed));
        assert!(!count.is_current_for(changed + Duration::from_secs(1)));
    }

    #[test]
    fn a_count_taken_right_after_a_change_is_taken_again() {
        let changed = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let count = counted(changed, changed + Duration::from_millis(500));

        assert!(!count.is_current_for(changed));
    }

    #[test]
    fn a_count_without_a_stamp_is_taken_again() {
        let count = CountedFolder::without_a_stamp(Path::new("/day"), 3);

        assert!(!count.is_current_for(SystemTime::now()));
    }

    #[test]
    fn counts_photos_the_way_the_library_does() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a.NEF", "a.jpg", "b.jpg", "memo.WAV", "notes.txt"] {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }

        let count = CountedFolder::of(folder.path()).expect("the folder can be listed");

        assert_eq!(count.photo_count, 2);
        assert!(count.modified.is_some());
    }
}
