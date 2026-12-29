use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use crate::listing::{FileKind, SourceFile, Vanished, key_of_files_taken_together, list_files};
use crate::whole_file::{Completeness, completeness_of};
use crate::{Card, IngestError};

// A poll waits at least this many times as long as the last one took.
const PAUSES_PER_POLL_DURATION: u32 = 25;

/// How often a watched folder is looked at, and how long its files have to stay as they are.
#[derive(Debug, Clone, Copy)]
pub struct WatchPace {
    pub poll_every: Duration,
    /// Unchanged for this long, a file is looked into and taken if it is whole.
    pub steady_for: Duration,
    /// Unchanged for this long, a file that is not whole is reported and holds nothing back, and
    /// one whose end cannot be told is taken.
    pub incomplete_after: Duration,
}

impl Default for WatchPace {
    fn default() -> Self {
        Self {
            poll_every: Duration::from_secs(1),
            steady_for: Duration::from_secs(3),
            incomplete_after: Duration::from_secs(60),
        }
    }
}

#[derive(Debug)]
pub enum FolderEvent {
    Ready(FileBatch),
    /// The files that have stayed unfinished, sent whenever that list changes.
    Incomplete(Vec<PathBuf>),
    /// The folder cannot be listed; watching goes on until it can.
    Unavailable(String),
    /// A file or folder needed to ingest from it is missing; watching goes on once it is back.
    Missing(PathBuf),
    Available,
}

/// Finished files of a watched folder, with the finished partners of the new ones.
#[derive(Debug, Default)]
pub struct FileBatch {
    pub(crate) files: Vec<SourceFile>,
    // Set on the first batch alone, which holds what was there when watching began.
    pub(crate) restores_missing: bool,
}

impl FileBatch {
    /// Takes in the files of a later batch, which replace what this one holds under their names.
    pub fn absorb(&mut self, later: FileBatch) {
        let by_path: BTreeMap<PathBuf, SourceFile> = std::mem::take(&mut self.files)
            .into_iter()
            .chain(later.files)
            .map(|file| (file.relative_path.clone(), file))
            .collect();
        self.files = by_path.into_values().collect();
    }

    pub fn file_names(&self) -> impl Iterator<Item = String> + '_ {
        self.files
            .iter()
            .filter_map(|file| file.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
    }
}

/// One watched folder, looked at each time it is asked.
pub struct FolderPoll {
    root: PathBuf,
    pace: WatchPace,
    needed: Vec<PathBuf>,
    files: WatchedFiles,
    waits_for: Option<PathBuf>,
    reported_incomplete: Vec<PathBuf>,
    has_sent_a_batch: bool,
}

impl FolderPoll {
    pub fn new(card: &Card, pace: WatchPace) -> Self {
        Self {
            root: card.root().to_owned(),
            pace,
            needed: Vec::new(),
            files: WatchedFiles::default(),
            waits_for: None,
            reported_incomplete: Vec::new(),
            has_sent_a_batch: false,
        }
    }

    /// Offers no files while any of these files and folders is missing.
    pub fn needing(self, needed: Vec<PathBuf>) -> Self {
        Self { needed, ..self }
    }

    pub fn poll(&mut self, now: Instant) -> Vec<FolderEvent> {
        if let Some(missing) = self.first_missing() {
            let event = FolderEvent::Missing(missing.clone());
            return self.wait_for(missing, event).into_iter().collect();
        }
        let listing = match list_watched_files(&self.root, &self.files) {
            Ok(listing) => listing,
            Err(failure) => {
                let event = FolderEvent::Unavailable(failure.to_string());
                return self
                    .wait_for(self.root.clone(), event)
                    .into_iter()
                    .collect();
            }
        };
        let mut events = Vec::new();
        if self.waits_for.take().is_some() {
            events.push(FolderEvent::Available);
        }
        let observed = self.files.observe(now, listing, self.pace, examine);
        if observed.incomplete != self.reported_incomplete {
            self.reported_incomplete.clone_from(&observed.incomplete);
            events.push(FolderEvent::Incomplete(observed.incomplete));
        }
        if !observed.ready.is_empty() {
            events.push(FolderEvent::Ready(FileBatch {
                files: observed.ready,
                restores_missing: !std::mem::replace(&mut self.has_sent_a_batch, true),
            }));
        }
        events
    }

    /// Looks at every file as if it had just appeared; the ledger tells which were copied.
    pub fn offer_everything_again(&mut self) {
        self.files = WatchedFiles::default();
    }

    fn first_missing(&self) -> Option<PathBuf> {
        let missing = self.needed.iter().find(|path| fs::metadata(path).is_err());
        missing.cloned()
    }

    fn wait_for(&mut self, path: PathBuf, event: FolderEvent) -> Option<FolderEvent> {
        self.offer_everything_again();
        let is_news = self.waits_for.as_ref() != Some(&path);
        self.waits_for = Some(path);
        is_news.then_some(event)
    }
}

/// A thread that polls a folder until this is dropped. Dropping does not wait for it: a poll
/// stuck on a drive that no longer answers ends the thread when the system gives up on it.
pub struct FolderWatcher {
    offers_again: Sender<()>,
}

impl FolderWatcher {
    pub fn offer_everything_again(&self) {
        let _ = self.offers_again.send(());
    }
}

pub fn watch_folder(
    card: &Card,
    needed: Vec<PathBuf>,
    pace: WatchPace,
    on_event: impl Fn(FolderEvent) + Send + 'static,
) -> io::Result<FolderWatcher> {
    let (offers_again, commands) = mpsc::channel::<()>();
    let mut folder = FolderPoll::new(card, pace).needing(needed);
    thread::Builder::new()
        .name("folder-watch".into())
        .spawn(move || {
            loop {
                let started = Instant::now();
                let polled = catch_unwind(AssertUnwindSafe(|| folder.poll(started)));
                for event in polled.unwrap_or_default() {
                    on_event(event);
                }
                let pause = pace
                    .poll_every
                    .max(started.elapsed() * PAUSES_PER_POLL_DURATION);
                match commands.recv_timeout(pause) {
                    Ok(()) => folder.offer_everything_again(),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        })?;
    Ok(FolderWatcher { offers_again })
}

fn list_watched_files(root: &Path, known: &WatchedFiles) -> Result<Vec<SourceFile>, IngestError> {
    let mut files = list_files(root, Vanished::IsLeftOut)?;
    // Names that are no photo, video, memo or sidecar are mostly files still being sent.
    files.retain(|file| file.kind != FileKind::Other);
    files.retain_mut(|file| known.has_taken(file) || refresh_from_the_file_itself(file));
    Ok(files)
}

// NTFS brings a directory's sizes and times up to date only when the writer closes the file.
fn refresh_from_the_file_itself(file: &mut SourceFile) -> bool {
    let Ok(metadata) = fs::metadata(&file.path) else {
        return false;
    };
    let Ok(modified) = metadata.modified() else {
        return false;
    };
    file.size = metadata.len();
    file.modified = modified;
    true
}

fn examine(file: &SourceFile) -> io::Result<Completeness> {
    completeness_of(&mut File::open(&file.path)?, &file.extension())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileState {
    Settling,
    CutShort,
    Unopenable,
    Unproven,
    Whole,
    Taken,
}

struct Sighting {
    size: u64,
    modified: SystemTime,
    unchanged_since: Instant,
    state: FileState,
}

impl Sighting {
    fn is_of(&self, file: &SourceFile) -> bool {
        self.size == file.size && self.modified == file.modified
    }

    // A file found cut short is not read again until it changes; one that would not open is.
    fn is_due_for_a_look(&self, now: Instant, pace: WatchPace) -> bool {
        matches!(self.state, FileState::Settling | FileState::Unopenable)
            && now.duration_since(self.unchanged_since) >= pace.steady_for
    }

    fn is_incomplete(&self, now: Instant, pace: WatchPace) -> bool {
        matches!(self.state, FileState::CutShort | FileState::Unopenable)
            && now.duration_since(self.unchanged_since) >= pace.incomplete_after
    }

    // Nothing more will be learnt of its end than that it has stayed as it is.
    fn has_outwaited_its_doubt(&self, now: Instant, pace: WatchPace) -> bool {
        self.state == FileState::Unproven
            && now.duration_since(self.unchanged_since) >= pace.incomplete_after
    }

    fn may_still_be_finished(&self, now: Instant, pace: WatchPace) -> bool {
        !matches!(self.state, FileState::Whole | FileState::Taken) && !self.is_incomplete(now, pace)
    }
}

fn look_into(
    file: &SourceFile,
    examine: &mut impl FnMut(&SourceFile) -> io::Result<Completeness>,
) -> FileState {
    match catch_unwind(AssertUnwindSafe(|| examine(file))) {
        Ok(Ok(Completeness::Whole)) => FileState::Whole,
        Ok(Ok(Completeness::Unproven)) => FileState::Unproven,
        // A file that panics the look would do so again, so it waits for a change like a short one.
        Ok(Ok(Completeness::CutShort)) | Err(_) => FileState::CutShort,
        Ok(Err(_)) => FileState::Unopenable,
    }
}

#[derive(Default)]
struct WatchedFiles(HashMap<PathBuf, Sighting>);

struct Observed {
    ready: Vec<SourceFile>,
    incomplete: Vec<PathBuf>,
}

impl WatchedFiles {
    fn has_taken(&self, file: &SourceFile) -> bool {
        self.0
            .get(&file.relative_path)
            .is_some_and(|sighting| sighting.state == FileState::Taken && sighting.is_of(file))
    }

    fn observe(
        &mut self,
        now: Instant,
        listing: Vec<SourceFile>,
        pace: WatchPace,
        mut examine: impl FnMut(&SourceFile) -> io::Result<Completeness>,
    ) -> Observed {
        let mut previous = std::mem::take(&mut self.0);
        for file in &listing {
            let mut sighting = previous
                .remove(&file.relative_path)
                .filter(|sighting| sighting.is_of(file))
                .unwrap_or(Sighting {
                    size: file.size,
                    modified: file.modified,
                    unchanged_since: now,
                    state: FileState::Settling,
                });
            if sighting.is_due_for_a_look(now, pace) {
                sighting.state = look_into(file, &mut examine);
            }
            if sighting.has_outwaited_its_doubt(now, pace) {
                sighting.state = FileState::Whole;
            }
            self.0.insert(file.relative_path.clone(), sighting);
        }
        let incomplete = self.incomplete(now, pace);
        Observed {
            ready: self.take_finished_shots(listing, now, pace),
            incomplete,
        }
    }

    fn incomplete(&self, now: Instant, pace: WatchPace) -> Vec<PathBuf> {
        let mut incomplete: Vec<PathBuf> = self
            .0
            .iter()
            .filter(|(_, sighting)| sighting.is_incomplete(now, pace))
            .map(|(path, _)| path.clone())
            .collect();
        incomplete.sort();
        incomplete
    }

    // A shot waits for those of its files that may yet be finished, so that they go together.
    fn take_finished_shots(
        &mut self,
        listing: Vec<SourceFile>,
        now: Instant,
        pace: WatchPace,
    ) -> Vec<SourceFile> {
        if !self
            .0
            .values()
            .any(|sighting| sighting.state == FileState::Whole)
        {
            return Vec::new();
        }
        let mut shots: BTreeMap<PathBuf, Vec<SourceFile>> = BTreeMap::new();
        for file in listing {
            shots
                .entry(key_of_files_taken_together(&file))
                .or_default()
                .push(file);
        }
        let mut taken = Vec::new();
        for files in shots.into_values() {
            let state_of = |file: &SourceFile| &self.0[&file.relative_path];
            let is_held = files
                .iter()
                .any(|file| state_of(file).may_still_be_finished(now, pace));
            let has_news = files
                .iter()
                .any(|file| state_of(file).state == FileState::Whole);
            if is_held || !has_news {
                continue;
            }
            for file in files {
                let sighting = self
                    .0
                    .get_mut(&file.relative_path)
                    .expect("every listed file has a sighting");
                if matches!(sighting.state, FileState::Whole | FileState::Taken) {
                    sighting.state = FileState::Taken;
                    taken.push(file);
                }
            }
        }
        taken.sort_by(|first, second| first.relative_path.cmp(&second.relative_path));
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, Copy)]
    enum Looks {
        Whole,
        Short,
        Locked,
        Crashing,
        Endless,
    }

    // One poll: seconds since the first, each file with its size and what looking into it finds,
    // then what is taken and what is reported incomplete.
    type Step = (
        u64,
        &'static [(&'static str, u64, Looks)],
        &'static [&'static str],
        &'static [&'static str],
    );

    fn source_file(name: &str, size: u64) -> SourceFile {
        SourceFile {
            path: name.into(),
            relative_path: name.into(),
            kind: FileKind::Raw,
            size,
            modified: SystemTime::UNIX_EPOCH,
            locked: false,
        }
    }

    fn follow(case: &str, steps: &[Step]) {
        let mut watched = WatchedFiles::default();
        let started = Instant::now();
        for &(seconds, files, expected_taken, expected_incomplete) in steps {
            let listing = files
                .iter()
                .map(|&(name, size, _)| source_file(name, size))
                .collect();
            let observed = watched.observe(
                started + Duration::from_secs(seconds),
                listing,
                WatchPace::default(),
                |file| match files.iter().find(|(name, ..)| file.path == Path::new(name)) {
                    Some((_, _, Looks::Whole)) => Ok(Completeness::Whole),
                    Some((_, _, Looks::Short)) => Ok(Completeness::CutShort),
                    Some((_, _, Looks::Endless)) => Ok(Completeness::Unproven),
                    Some((_, _, Looks::Crashing)) => panic!("looking into the file fails"),
                    _ => Err(io::ErrorKind::PermissionDenied.into()),
                },
            );
            let names = |paths: Vec<PathBuf>| -> Vec<String> {
                paths
                    .iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect()
            };
            let taken = observed.ready.into_iter().map(|file| file.path).collect();
            assert_eq!(names(taken), expected_taken, "{case} at {seconds} s");
            assert_eq!(
                names(observed.incomplete),
                expected_incomplete,
                "{case} at {seconds} s"
            );
        }
    }

    #[test]
    fn a_file_is_taken_once_when_it_has_stopped_changing_and_is_whole() {
        use Looks::{Locked, Short, Whole};

        follow(
            "still being written",
            &[
                (0, &[("a.NEF", 1, Whole)], &[], &[]),
                (2, &[("a.NEF", 2, Whole)], &[], &[]),
                (4, &[("a.NEF", 2, Whole)], &[], &[]),
                (5, &[("a.NEF", 2, Whole)], &["a.NEF"], &[]),
                (9, &[("a.NEF", 2, Whole)], &[], &[]),
            ],
        );
        follow(
            "cut short until it grows",
            &[
                (0, &[("a.NEF", 1, Short)], &[], &[]),
                (3, &[("a.NEF", 1, Short)], &[], &[]),
                (59, &[("a.NEF", 1, Whole)], &[], &[]),
                (60, &[("a.NEF", 1, Short)], &[], &["a.NEF"]),
                (90, &[("a.NEF", 2, Whole)], &[], &[]),
                (93, &[("a.NEF", 2, Whole)], &["a.NEF"], &[]),
            ],
        );
        follow(
            "held by its writer",
            &[
                (0, &[("a.NEF", 1, Locked)], &[], &[]),
                (60, &[("a.NEF", 1, Locked)], &[], &["a.NEF"]),
                (61, &[("a.NEF", 1, Whole)], &["a.NEF"], &[]),
            ],
        );
        follow(
            "changed after it was taken",
            &[
                (0, &[("a.NEF", 1, Whole)], &[], &[]),
                (3, &[("a.NEF", 1, Whole)], &["a.NEF"], &[]),
                (4, &[("a.NEF", 2, Whole)], &[], &[]),
                (7, &[("a.NEF", 2, Whole)], &["a.NEF"], &[]),
            ],
        );
    }

    #[test]
    fn the_files_of_a_shot_go_together_unless_one_stays_unfinished() {
        use Looks::{Short, Whole};

        follow(
            "the second half arrives just after",
            &[
                (0, &[("a.NEF", 1, Whole)], &[], &[]),
                (2, &[("a.NEF", 1, Whole), ("a.JPG", 1, Whole)], &[], &[]),
                (3, &[("a.NEF", 1, Whole), ("a.JPG", 1, Whole)], &[], &[]),
                (
                    5,
                    &[("a.NEF", 1, Whole), ("a.JPG", 1, Whole)],
                    &["a.JPG", "a.NEF"],
                    &[],
                ),
            ],
        );
        follow(
            "the second half is broken, then sent again",
            &[
                (0, &[("a.NEF", 1, Whole), ("a.JPG", 1, Short)], &[], &[]),
                (3, &[("a.NEF", 1, Whole), ("a.JPG", 1, Short)], &[], &[]),
                (
                    60,
                    &[("a.NEF", 1, Whole), ("a.JPG", 1, Short)],
                    &["a.NEF"],
                    &["a.JPG"],
                ),
                (70, &[("a.NEF", 1, Whole), ("a.JPG", 2, Whole)], &[], &[]),
                (
                    73,
                    &[("a.NEF", 1, Whole), ("a.JPG", 2, Whole)],
                    &["a.JPG", "a.NEF"],
                    &[],
                ),
            ],
        );
    }

    #[test]
    fn a_file_that_cannot_be_proven_whole_is_taken_after_the_longer_wait() {
        use Looks::{Endless, Whole};

        follow(
            "left as it is",
            &[
                (0, &[("a.MTS", 1, Endless)], &[], &[]),
                (3, &[("a.MTS", 1, Endless)], &[], &[]),
                (59, &[("a.MTS", 1, Endless)], &[], &[]),
                (60, &[("a.MTS", 1, Endless)], &["a.MTS"], &[]),
                (90, &[("a.MTS", 1, Endless)], &[], &[]),
            ],
        );
        follow(
            "grown in between",
            &[
                (0, &[("a.MTS", 1, Endless)], &[], &[]),
                (40, &[("a.MTS", 2, Endless)], &[], &[]),
                (60, &[("a.MTS", 2, Endless)], &[], &[]),
                (99, &[("a.MTS", 2, Endless)], &[], &[]),
                (100, &[("a.MTS", 2, Endless)], &["a.MTS"], &[]),
            ],
        );
        follow(
            "holding its shot",
            &[
                (0, &[("a.NEF", 1, Whole), ("a.JPG", 1, Endless)], &[], &[]),
                (3, &[("a.NEF", 1, Whole), ("a.JPG", 1, Endless)], &[], &[]),
                (
                    60,
                    &[("a.NEF", 1, Whole), ("a.JPG", 1, Endless)],
                    &["a.JPG", "a.NEF"],
                    &[],
                ),
            ],
        );
    }

    #[test]
    fn a_file_that_panics_on_being_looked_into_holds_back_no_other() {
        use Looks::{Crashing, Whole};

        follow(
            "one of two files",
            &[
                (0, &[("a.NEF", 1, Crashing), ("b.NEF", 1, Whole)], &[], &[]),
                (
                    3,
                    &[("a.NEF", 1, Crashing), ("b.NEF", 1, Whole)],
                    &["b.NEF"],
                    &[],
                ),
                (
                    60,
                    &[("a.NEF", 1, Crashing), ("b.NEF", 1, Whole)],
                    &[],
                    &["a.NEF"],
                ),
            ],
        );
    }

    const AT_ONCE: WatchPace = WatchPace {
        poll_every: Duration::from_secs(1),
        steady_for: Duration::ZERO,
        incomplete_after: Duration::from_secs(60),
    };

    fn poll_in_words(folder: &mut FolderPoll) -> Vec<String> {
        let in_words = |event| match event {
            FolderEvent::Ready(batch) => {
                let names: Vec<String> = batch.file_names().collect();
                format!("{} {}", names.join(" "), batch.restores_missing)
            }
            FolderEvent::Incomplete(files) => format!("incomplete {}", files.len()),
            FolderEvent::Unavailable(_) => "unavailable".to_owned(),
            FolderEvent::Missing(path) => {
                format!("missing {}", path.file_name().unwrap().display())
            }
            FolderEvent::Available => "available".to_owned(),
        };
        let events = folder.poll(Instant::now());
        events.into_iter().map(in_words).collect()
    }

    #[test]
    fn a_folder_that_goes_away_is_reported_once_and_offered_again_when_back() {
        let root = tempfile::tempdir().unwrap();
        let incoming = root.path().join("incoming");
        fs::create_dir(&incoming).unwrap();
        fs::write(incoming.join("a.xmp"), "x").unwrap();
        fs::write(incoming.join("b.NEF.part"), "x").unwrap();
        let card = Card::open(&incoming).unwrap();
        let mut folder = FolderPoll::new(&card, AT_ONCE);
        let mut poll = || poll_in_words(&mut folder);

        assert_eq!(poll(), ["a.xmp true"]);
        fs::rename(&incoming, root.path().join("unplugged")).unwrap();
        assert_eq!(poll(), ["unavailable"]);
        assert!(poll().is_empty());
        fs::rename(root.path().join("unplugged"), &incoming).unwrap();
        assert_eq!(poll(), ["available", "a.xmp false"]);
        assert!(poll().is_empty());
    }

    #[test]
    fn files_are_offered_only_while_everything_needed_is_there() {
        let root = tempfile::tempdir().unwrap();
        let [incoming, destination, codes] =
            ["incoming", "destination", "codes.txt"].map(|name| root.path().join(name));
        fs::create_dir(&incoming).unwrap();
        fs::write(incoming.join("a.xmp"), "x").unwrap();
        let card = Card::open(&incoming).unwrap();
        let needed = vec![destination.clone(), codes.clone()];
        let mut folder = FolderPoll::new(&card, AT_ONCE).needing(needed);

        assert_eq!(poll_in_words(&mut folder), ["missing destination"]);
        assert!(poll_in_words(&mut folder).is_empty());
        fs::create_dir(&destination).unwrap();
        assert_eq!(poll_in_words(&mut folder), ["missing codes.txt"]);
        fs::write(&codes, "").unwrap();
        assert_eq!(poll_in_words(&mut folder), ["available", "a.xmp true"]);
        fs::remove_dir(&destination).unwrap();
        assert_eq!(poll_in_words(&mut folder), ["missing destination"]);
        fs::create_dir(&destination).unwrap();
        assert_eq!(poll_in_words(&mut folder), ["available", "a.xmp false"]);
    }
}
