use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, SystemTime};

use rune::Waker;

use super::{FolderList, FolderRow, Reach, reach_of};
use crate::error::{AppError, describe};
use crate::folder_identity::plain_folder;
use crate::inbox::{Inbox, Post};
use crate::library;
use crate::work_gate::WorkGate;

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
        let photo_count = library::photo_count_in_folder(folder).ok()?;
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
pub(super) struct FolderCounts {
    known: HashMap<PathBuf, CountedFolder>,
    reach: HashMap<PathBuf, Reach>,
    awaited: HashSet<PathBuf>,
    worker: Option<Sender<PathBuf>>,
    inbox: Inbox<CountReport>,
    gate: WorkGate,
}

impl FolderCounts {
    pub(super) fn wake_through(&self, waker: Waker) {
        self.inbox.wake_through(waker);
    }

    #[cfg(test)]
    pub(super) fn hold(&self) {
        self.gate.hold();
    }

    #[cfg(test)]
    pub(super) fn release(&self) {
        self.gate.release();
    }

    fn row_of(&mut self, listed: &Path, counts_inline: bool) -> FolderRow {
        let folder = plain_folder(listed);
        let reach = self.reach_of_tracked(&folder);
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

    fn reach_of_tracked(&mut self, folder: &Path) -> Reach {
        *(self.reach)
            .entry(folder.to_owned())
            .or_insert_with(|| reach_of(folder))
    }

    fn note_reach(&mut self, folder: &Path, reach: Reach) {
        self.reach.insert(plain_folder(folder), reach);
    }

    fn stop_tracking_unlisted(&mut self, listed: &[PathBuf]) {
        let listed: HashSet<PathBuf> = listed.iter().map(|folder| plain_folder(folder)).collect();
        self.reach.retain(|folder, _| listed.contains(folder));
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
            None => {
                self.reach.remove(&report.folder);
                self.known.remove(&report.folder)
            }
        };
    }

    pub(super) fn remember_counted_rows(&mut self, rows: &[FolderRow]) {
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

impl FolderList {
    pub(in crate::state) fn rows_of_listed_folders(
        &mut self,
        counts_inline: bool,
    ) -> Vec<FolderRow> {
        let listed = &self.history.recent_folders;
        self.counts.stop_tracking_unlisted(listed);
        (listed.iter())
            .map(|listed| self.counts.row_of(listed, counts_inline))
            .collect()
    }

    pub(in crate::state) fn note_reach_of(&mut self, folder: &Path, reach: Reach) {
        self.counts.note_reach(folder, reach);
    }

    pub(crate) fn apply_arrived_folder_counts(&mut self) -> bool {
        let arrived = self.counts.take_arrived_counts();
        for (folder, photo_count) in &arrived {
            let listed = (self.folders.iter_mut()).filter(|row| row.path == *folder);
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
    fn a_listed_folder_keeps_its_reach_until_the_reach_is_noted_again() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("day");
        std::fs::create_dir(&folder).unwrap();
        let mut counts = FolderCounts::default();
        assert_eq!(counts.row_of(&folder, true).reach, Reach::Readable);
        std::fs::remove_dir(&folder).unwrap();

        let reused = counts.row_of(&folder, true);
        counts.note_reach(&folder, reach_of(&folder));
        let probed = counts.row_of(&folder, true);

        assert_eq!(reused.reach, Reach::Readable);
        assert_eq!(probed.reach, Reach::NotConnected);
    }

    #[test]
    fn a_folder_that_cannot_be_counted_is_probed_again_by_the_next_row() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("day");
        std::fs::create_dir(&folder).unwrap();
        let mut counts = FolderCounts::default();
        counts.row_of(&folder, true);
        std::fs::remove_dir(&folder).unwrap();
        counts.row_of(&folder, true);

        let probed = counts.row_of(&folder, true);

        assert_eq!(probed.reach, Reach::NotConnected);
    }

    #[test]
    fn a_folder_dropped_from_the_list_is_probed_afresh_when_listed_again() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("day");
        std::fs::create_dir(&folder).unwrap();
        let mut counts = FolderCounts::default();
        counts.row_of(&folder, true);
        counts.stop_tracking_unlisted(&[]);
        std::fs::remove_dir(&folder).unwrap();

        let relisted = counts.row_of(&folder, true);

        assert_eq!(relisted.reach, Reach::NotConnected);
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
