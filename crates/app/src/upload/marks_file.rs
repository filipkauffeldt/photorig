use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use cull_core::path::display_path;

pub(crate) const KEPT_UPLOAD_MARKS: usize = 100_000;

const HEADER: &str = "cull upload marks 1";
const SENT: &str = "sent";
const FAILED: &str = "failed";
const CLEARED: &str = "cleared";
const PART_EXTENSION: &str = "part";
const BAD_EXTENSION: &str = "bad";
const STALE_LINES_ALLOWED: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeptMark {
    Sent,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MarkChange {
    pub(crate) photo: PathBuf,
    pub(crate) mark: Option<KeptMark>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ReplayedMarks {
    pub(crate) oldest_first: Vec<(PathBuf, KeptMark)>,
    pub(crate) needs_compacting: bool,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum MarksFileError {
    #[error("cannot read {}: {source}", display_path(path))]
    Unreadable {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{} is not an upload marks file", display_path(path))]
    NotAMarksFile { path: PathBuf },
    #[error("cannot start the upload marks writer: {source}")]
    NoWriter { source: std::io::Error },
}

pub(crate) fn load(path: &Path) -> Result<Option<ReplayedMarks>, MarksFileError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) if source.kind() == std::io::ErrorKind::InvalidData => {
            return Err(MarksFileError::NotAMarksFile {
                path: path.to_owned(),
            });
        }
        Err(source) => {
            return Err(MarksFileError::Unreadable {
                path: path.to_owned(),
                source,
            });
        }
    };
    let replayed = replay(&text).ok_or_else(|| MarksFileError::NotAMarksFile {
        path: path.to_owned(),
    })?;
    Ok(Some(replayed))
}

pub(crate) fn set_aside_as_bad(path: &Path) -> std::io::Result<PathBuf> {
    let bad = with_added_extension(path, BAD_EXTENSION);
    std::fs::rename(path, &bad)?;
    Ok(bad)
}

pub(crate) fn replay(text: &str) -> Option<ReplayedMarks> {
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) {
        return None;
    }
    let mut latest: HashMap<PathBuf, (KeptMark, usize)> = HashMap::new();
    let mut lines_read = 0;
    for (position, change) in lines.filter_map(change_on_line).enumerate() {
        lines_read += 1;
        match change.mark {
            Some(mark) => latest.insert(change.photo, (mark, position)),
            None => latest.remove(&change.photo),
        };
    }
    let mut oldest_first: Vec<(PathBuf, KeptMark, usize)> = latest
        .into_iter()
        .map(|(photo, (mark, position))| (photo, mark, position))
        .collect();
    oldest_first.sort_unstable_by_key(|(_, _, position)| *position);
    let beyond_the_bound = oldest_first.len().saturating_sub(KEPT_UPLOAD_MARKS);
    oldest_first.drain(..beyond_the_bound);
    let needs_compacting = lines_read > oldest_first.len() + STALE_LINES_ALLOWED;
    Some(ReplayedMarks {
        oldest_first: oldest_first
            .into_iter()
            .map(|(photo, mark, _)| (photo, mark))
            .collect(),
        needs_compacting,
    })
}

pub(crate) fn line_of(change: &MarkChange) -> Option<String> {
    let photo = change.photo.to_str().filter(|text| !text.contains('\n'))?;
    let keyword = match change.mark {
        Some(KeptMark::Sent) => SENT,
        Some(KeptMark::Failed) => FAILED,
        None => CLEARED,
    };
    Some(format!("{keyword} {photo}\n"))
}

fn change_on_line(line: &str) -> Option<MarkChange> {
    let (keyword, photo) = line.split_once(' ')?;
    let mark = match keyword {
        SENT => Some(KeptMark::Sent),
        FAILED => Some(KeptMark::Failed),
        CLEARED => None,
        _ => return None,
    };
    (!photo.is_empty()).then(|| MarkChange {
        photo: PathBuf::from(photo),
        mark,
    })
}

enum JournalWork {
    Append(MarkChange),
    Rewrite(Vec<(PathBuf, KeptMark)>),
}

pub(crate) struct MarksJournal {
    work: Option<Sender<JournalWork>>,
    writer: Option<JoinHandle<()>>,
}

impl MarksJournal {
    pub(crate) fn start(path: PathBuf) -> Result<Self, MarksFileError> {
        let (work, received) = mpsc::channel();
        let writer = std::thread::Builder::new()
            .name("upload-marks".into())
            .spawn(move || write_what_arrives(&path, received))
            .map_err(|source| MarksFileError::NoWriter { source })?;
        Ok(Self {
            work: Some(work),
            writer: Some(writer),
        })
    }

    pub(crate) fn record(&self, change: MarkChange) {
        self.send(JournalWork::Append(change));
    }

    pub(crate) fn rewrite(&self, oldest_first: Vec<(PathBuf, KeptMark)>) {
        self.send(JournalWork::Rewrite(oldest_first));
    }

    fn send(&self, work: JournalWork) {
        if let Some(sender) = &self.work {
            sender.send(work).ok();
        }
    }
}

impl Drop for MarksJournal {
    fn drop(&mut self) {
        self.work = None;
        if let Some(writer) = self.writer.take() {
            writer.join().ok();
        }
    }
}

fn write_what_arrives(path: &Path, received: Receiver<JournalWork>) {
    while let Ok(first) = received.recv() {
        let waiting = std::iter::once(first).chain(received.try_iter());
        if let Err(failure) = write_batch(path, waiting) {
            eprintln!("upload marks: {failure}");
        }
    }
}

fn write_batch(path: &Path, batch: impl Iterator<Item = JournalWork>) -> std::io::Result<()> {
    let mut lines_to_append = String::new();
    for work in batch {
        match work {
            JournalWork::Append(change) => lines_to_append.extend(line_of(&change)),
            JournalWork::Rewrite(oldest_first) => {
                lines_to_append.clear();
                rewrite_through_a_part_file(path, &oldest_first)?;
            }
        }
    }
    append_lines(path, &lines_to_append)
}

fn append_lines(path: &Path, lines: &str) -> std::io::Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if file.metadata()?.len() == 0 {
        writeln!(file, "{HEADER}")?;
    }
    file.write_all(lines.as_bytes())
}

fn rewrite_through_a_part_file(
    path: &Path,
    oldest_first: &[(PathBuf, KeptMark)],
) -> std::io::Result<()> {
    let mut text = format!("{HEADER}\n");
    for (photo, mark) in oldest_first {
        text.extend(line_of(&MarkChange {
            photo: photo.clone(),
            mark: Some(*mark),
        }));
    }
    let part = with_added_extension(path, PART_EXTENSION);
    std::fs::write(&part, text)?;
    std::fs::rename(&part, path)
}

fn with_added_extension(path: &Path, extension: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(extension);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(photo: &str) -> MarkChange {
        MarkChange {
            photo: PathBuf::from(photo),
            mark: Some(KeptMark::Sent),
        }
    }

    fn journal_of(changes: &[MarkChange]) -> String {
        let lines: String = changes.iter().filter_map(line_of).collect();
        format!("{HEADER}\n{lines}")
    }

    fn marks_in(text: &str) -> Vec<(PathBuf, KeptMark)> {
        replay(text).unwrap().oldest_first
    }

    #[test]
    fn the_latest_change_of_each_photo_wins_and_a_cleared_mark_is_gone() {
        let text = journal_of(&[
            sent("/a/1.NEF"),
            MarkChange {
                photo: PathBuf::from("/a/2.NEF"),
                mark: Some(KeptMark::Failed),
            },
            sent("/a/3.NEF"),
            MarkChange {
                photo: PathBuf::from("/a/1.NEF"),
                mark: None,
            },
            sent("/a/2.NEF"),
        ]);

        assert_eq!(
            marks_in(&text),
            [
                (PathBuf::from("/a/3.NEF"), KeptMark::Sent),
                (PathBuf::from("/a/2.NEF"), KeptMark::Sent),
            ]
        );
    }

    #[test]
    fn only_the_most_recent_hundred_thousand_photos_keep_their_mark() {
        let changes: Vec<MarkChange> = (0..KEPT_UPLOAD_MARKS + 3)
            .map(|number| sent(&format!("/a/{number}.NEF")))
            .collect();

        let replayed = replay(&journal_of(&changes)).unwrap();

        assert_eq!(replayed.oldest_first.len(), KEPT_UPLOAD_MARKS);
        assert_eq!(replayed.oldest_first[0].0, PathBuf::from("/a/3.NEF"));
    }

    #[test]
    fn a_journal_mostly_made_of_stale_lines_asks_to_be_compacted() {
        let flipping: Vec<MarkChange> = (0..STALE_LINES_ALLOWED + 2)
            .map(|_| sent("/a/1.NEF"))
            .collect();

        assert!(replay(&journal_of(&flipping)).unwrap().needs_compacting);
        assert!(
            !replay(&journal_of(&flipping[..10]))
                .unwrap()
                .needs_compacting
        );
    }

    #[test]
    fn paths_with_spaces_and_unknown_lines_survive_the_trip() {
        let text = format!(
            "{}renamed /a/x.NEF\nsent\n",
            journal_of(&[sent(r"C:\Match day\_DSC0001.NEF")])
        );

        assert_eq!(
            marks_in(&text),
            [(PathBuf::from(r"C:\Match day\_DSC0001.NEF"), KeptMark::Sent)]
        );
    }

    #[test]
    fn a_file_without_the_header_is_not_a_marks_file() {
        assert_eq!(replay("sent /a/1.NEF\n"), None);
        assert_eq!(replay(""), None);
    }

    #[test]
    fn the_journal_appends_and_a_rewrite_replaces_what_came_before() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("upload-marks.txt");
        {
            let journal = MarksJournal::start(path.clone()).unwrap();
            journal.record(sent("/a/1.NEF"));
            journal.record(sent("/a/2.NEF"));
        }
        assert_eq!(load(&path).unwrap().unwrap().oldest_first.len(), 2);
        {
            let journal = MarksJournal::start(path.clone()).unwrap();
            journal.rewrite(vec![(PathBuf::from("/a/9.NEF"), KeptMark::Failed)]);
            journal.record(sent("/a/3.NEF"));
        }

        assert_eq!(
            load(&path).unwrap().unwrap().oldest_first,
            [
                (PathBuf::from("/a/9.NEF"), KeptMark::Failed),
                (PathBuf::from("/a/3.NEF"), KeptMark::Sent),
            ]
        );
    }
}
